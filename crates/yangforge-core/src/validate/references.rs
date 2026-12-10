//! Reference checks against the projected snapshot.

use crate::binding::references::{
    BoundLeaf, BoundLists, ReferenceValues, ValueComparison, reference_values, source_leaf,
};
use crate::binding::{Binding, BindingSet, RefKind};
use crate::configdb::Projected;
use crate::configdb::import::field_pointer;
use crate::instance::tree::{Instance, Row};
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::path::{LeafrefScope, Leafrefs, ResolvedLeafref};
use crate::schema::types::{TypeError, UnsupportedKind, Value};
use crate::validate::findings::{ConstraintSource, FindingBuilder, FindingClass, Findings};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub(super) struct ReferenceChecks<'a> {
    schema: &'a Schema,
    instance: &'a Instance,
    text: &'a str,
    lists: BoundLists<'a>,
    targets: BTreeMap<u32, Option<BoundLeaf<'a>>>,
    text_values: BTreeMap<u32, BTreeSet<&'a str>>,
    typed_values: BTreeMap<u32, HashSet<Value>>,
}

impl<'a> ReferenceChecks<'a> {
    pub(super) fn new(
        schema: &'a Schema,
        bindings: &'a BindingSet,
        projected: &'a Projected,
    ) -> Self {
        Self {
            schema,
            instance: &projected.instance,
            text: &projected.doc.text,
            lists: BoundLists::new(schema, bindings),
            targets: BTreeMap::new(),
            text_values: BTreeMap::new(),
            typed_values: BTreeMap::new(),
        }
    }

    fn direct(&self, source: u32) -> Option<ResolvedLeafref> {
        match self.schema.leafrefs.get(&source)? {
            Leafrefs::Direct(reference) if reference.required => Some(*reference),
            _ => None,
        }
    }

    fn target(&mut self, source: u32, reference: ResolvedLeafref) -> Option<BoundLeaf<'a>> {
        *self
            .targets
            .entry(source)
            .or_insert_with(|| self.lists.target(self.schema, reference))
    }

    pub(super) fn leafref(
        &mut self,
        source: u32,
        row: &Row,
        value: &str,
    ) -> Option<(FindingClass, String)> {
        let reference = self.direct(source)?;
        let type_def = self.schema.type_of(source)?;
        let path = type_def.leafref_path.as_deref()?;
        let unverifiable = || {
            (
                FindingClass::LeafrefUnverifiable,
                format!("leafref target `{path}` cannot be checked in the projected snapshot"),
            )
        };
        let Some(target) = self.target(source, reference) else {
            return Some(unverifiable());
        };
        let same_row = matches!(target.scope, LeafrefScope::WithinList(_));
        let matches = if target.comparison == ValueComparison::Typed {
            let parse = |candidate: &str| type_def.parse(candidate, &self.schema.types);
            let value = match parse(value) {
                Ok(value) => value,
                Err(TypeError::Unsupported { .. }) => return Some(unverifiable()),
                Err(_) => return None,
            };
            if same_row {
                target
                    .values(row)
                    .iter()
                    .filter_map(|candidate| parse(candidate).ok())
                    .any(|candidate| candidate == value)
            } else {
                self.typed_values
                    .entry(reference.target)
                    .or_insert_with(|| {
                        projected_values(self.instance, target)
                            .filter_map(|candidate| parse(candidate).ok())
                            .collect()
                    })
                    .contains(&value)
            }
        } else if same_row {
            target
                .values(row)
                .iter()
                .any(|candidate| candidate == value)
        } else if let Some(table) = target.global_row_key() {
            self.instance.row(table, value).is_some()
        } else {
            self.text_values
                .entry(reference.target)
                .or_insert_with(|| projected_values(self.instance, target).collect())
                .contains(value)
        };
        (!matches).then(|| {
            (
                FindingClass::BrokenLeafref,
                format!("leafref `{path}` has no instance in `{}`", target.table),
            )
        })
    }

    pub(super) fn manifest(
        &mut self,
        binding: &Binding,
        list: Option<u32>,
        row: &Row,
        findings: &mut Findings,
    ) {
        for reference in &binding.refs {
            let leaf = &reference.leaf;
            let Some(values) = reference_values(binding, row, leaf, reference.kind) else {
                continue;
            };
            let node = list.and_then(|list| source_leaf(self.schema, list, binding, leaf));
            if let Some(node) = node
                && let Some(direct) = self.direct(node)
                && let Some(table) = self
                    .target(node, direct)
                    .and_then(BoundLeaf::global_row_key)
                && reference.tables.as_slice() == [table]
                && match reference.kind {
                    RefKind::Identity => self.schema.kind(node) == Some(NodeKind::Leaf),
                    RefKind::Member => self.schema.kind(node) == Some(NodeKind::LeafList),
                }
            {
                // The required YANG reference covers the same projected values.
                continue;
            }
            let union_leafref =
                node.and_then(|node| self.schema.type_of(node))
                    .is_some_and(|type_def| {
                        type_def.leafref_path.is_none()
                            && type_def
                                .unsupported
                                .iter()
                                .any(|item| item.kind == UnsupportedKind::Leafref)
                    });
            for (index, value) in values.values().iter().enumerate() {
                let matches = reference
                    .tables
                    .iter()
                    .filter(|table| self.instance.row(table, value).is_some())
                    .count();
                let (class, message) = match matches {
                    0 => (
                        if union_leafref && reference.kind == RefKind::Identity {
                            FindingClass::BrokenLeafref
                        } else {
                            FindingClass::UnreferencedBinding
                        },
                        format!(
                            "`{value}` names no row in {}",
                            reference.tables.join(" or ")
                        ),
                    ),
                    1 => continue,
                    _ => (
                        FindingClass::RefAmbiguous,
                        format!("`{value}` matches rows in more than one target table"),
                    ),
                };
                let pointer = match values {
                    ReferenceValues::Key(_) => row.pointer.clone(),
                    ReferenceValues::Scalar(_) => {
                        field_pointer(&binding.table, &row.key_text, leaf)
                    }
                    ReferenceValues::Members(_) => format!(
                        "{}/{index}",
                        field_pointer(&binding.table, &row.key_text, leaf)
                    ),
                };
                findings.push(
                    FindingBuilder {
                        class,
                        severity: None,
                        pointer,
                        table: &binding.table,
                        key: &row.key_text,
                        field: Some(leaf),
                        value: Some(value.clone()),
                        schema_path: node.map(|node| self.schema.display_path(node)),
                        module: list
                            .and_then(|list| self.schema.module(list))
                            .map(|module| module.name.clone()),
                        span: row.field_spans.get(leaf).copied().unwrap_or(row.span),
                        message,
                        source: Some(if union_leafref {
                            ConstraintSource::Yang
                        } else {
                            ConstraintSource::Binding
                        }),
                    }
                    .build(self.text),
                );
            }
        }
    }
}

fn projected_values<'a>(
    instance: &'a Instance,
    target: BoundLeaf<'_>,
) -> impl Iterator<Item = &'a str> {
    instance
        .table(target.table)
        .into_iter()
        .flat_map(|table| table.rows.values())
        .flat_map(move |row| target.values(row))
        .map(String::as_str)
}
