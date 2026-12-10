//! Reference checks against the projected snapshot.

use crate::binding::references::{
    BoundLeaf, BoundLists, ReferenceValues, ValueComparison, reference_values,
};
use crate::binding::{Binding, RefKind};
use crate::configdb::Projected;
use crate::configdb::import::row_field_pointer;
use crate::instance::tree::{Instance, Row};
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::path::{LeafrefScope, Leafrefs, ResolvedLeafref};
use crate::schema::types::{TypeError, UnsupportedKind, Value};
use crate::validate::findings::{ConstraintSource, FindingBuilder, FindingClass, Findings};
use std::borrow::Borrow;
use std::collections::{BTreeMap, HashSet};
use std::hash::Hash;

pub(super) struct ReferenceChecks<'a> {
    schema: &'a Schema,
    instance: &'a Instance,
    text: &'a str,
    pub(super) lists: &'a BoundLists<'a>,
    targets: BTreeMap<(Option<&'a str>, u32), Option<BoundLeaf<'a>>>,
    text_values: BTreeMap<u32, TargetIndex<&'a str>>,
    typed_values: BTreeMap<u32, TargetIndex<Value>>,
}

#[derive(Default)]
pub(super) struct RowTargets<'a> {
    text: BTreeMap<u32, HashSet<&'a str>>,
    typed: BTreeMap<u32, HashSet<Value>>,
}

struct TargetIndex<T> {
    values: HashSet<T>,
    omitted_default: bool,
}

impl<'a> ReferenceChecks<'a> {
    pub(super) fn new(
        schema: &'a Schema,
        lists: &'a BoundLists<'a>,
        projected: &'a Projected,
    ) -> Self {
        Self {
            schema,
            instance: &projected.instance,
            text: &projected.doc.text,
            lists,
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

    fn target(
        &mut self,
        binding: &'a Binding,
        source: u32,
        reference: ResolvedLeafref,
    ) -> Option<BoundLeaf<'a>> {
        let source_table = matches!(reference.scope, LeafrefScope::WithinList(_))
            .then_some(binding.table.as_str());
        *self
            .targets
            .entry((source_table, source))
            .or_insert_with(|| self.lists.target(self.schema, reference, source_table))
    }

    pub(super) fn leafref(
        &mut self,
        binding: &'a Binding,
        source: u32,
        row: &'a Row,
        value: &str,
        row_targets: &mut RowTargets<'a>,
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
        let Some(target) = self.target(binding, source, reference) else {
            return Some(unverifiable());
        };
        let same_row = matches!(target.scope, LeafrefScope::WithinList(_));
        let (matches, omitted_default) = if target.comparison == ValueComparison::Typed {
            let target_type = self.schema.type_of(reference.target)?;
            let parse = |candidate: &str| target_type.parse(candidate, &self.schema.types);
            let value = match parse(value) {
                Ok(value) => value,
                Err(TypeError::Unsupported { .. }) => return Some(unverifiable()),
                Err(_) => return None,
            };
            if same_row {
                let matched = contains_in_row(
                    &mut row_targets.typed,
                    reference.target,
                    target.values(row),
                    &value,
                    |candidate| parse(candidate).ok(),
                );
                (matched, target.omitted_default(row))
            } else {
                let index = self
                    .typed_values
                    .entry(reference.target)
                    .or_insert_with(|| {
                        index_target(self.instance, target, |candidate| parse(candidate).ok())
                    });
                (index.values.contains(&value), index.omitted_default)
            }
        } else if same_row {
            let matched = contains_in_row(
                &mut row_targets.text,
                reference.target,
                target.values(row),
                value,
                Some,
            );
            (matched, target.omitted_default(row))
        } else if let Some(table) = target.global_row_key() {
            let matched = self.instance.row(table, value).is_some_and(|row| {
                target
                    .values(row)
                    .iter()
                    .any(|candidate| candidate == value)
            });
            (matched, false)
        } else {
            let index = self
                .text_values
                .entry(reference.target)
                .or_insert_with(|| index_target(self.instance, target, Some));
            (index.values.contains(value), index.omitted_default)
        };
        match (matches, omitted_default) {
            (true, _) => None,
            (false, true) => Some(unverifiable()),
            (false, false) => Some((
                FindingClass::BrokenLeafref,
                format!("leafref `{path}` has no instance in `{}`", target.table),
            )),
        }
    }

    pub(super) fn manifest(
        &mut self,
        binding: &'a Binding,
        list: Option<u32>,
        row: &Row,
        findings: &mut Findings,
    ) {
        for reference in &binding.refs {
            let leaf = &reference.leaf;
            let Some(values) = reference_values(binding, row, leaf, reference.kind) else {
                continue;
            };
            let node = self.lists.source_leaf(self.schema, binding, leaf);
            if let Some(node) = node
                && let Some(direct) = self.direct(node)
                && let Some(table) = self
                    .target(binding, node, direct)
                    .filter(|target| target.comparison == ValueComparison::Text)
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
                    ReferenceValues::Scalar(_) => row_field_pointer(row, leaf),
                    ReferenceValues::Members(_) => {
                        format!("{}/{index}", row_field_pointer(row, leaf))
                    }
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

fn index_target<'a, T: Eq + Hash>(
    instance: &'a Instance,
    target: BoundLeaf<'_>,
    parse: impl Fn(&'a str) -> Option<T>,
) -> TargetIndex<T> {
    let mut index = TargetIndex {
        values: HashSet::new(),
        omitted_default: false,
    };
    for row in instance
        .table(target.table)
        .into_iter()
        .flat_map(|table| table.rows.values())
    {
        index.omitted_default |= target.omitted_default(row);
        index
            .values
            .extend(target.values(row).iter().filter_map(|value| parse(value)));
    }
    index
}

fn contains_in_row<'a, T, Q>(
    cache: &mut BTreeMap<u32, HashSet<T>>,
    target: u32,
    values: &'a [String],
    expected: &Q,
    parse: impl Fn(&'a str) -> Option<T>,
) -> bool
where
    T: Borrow<Q> + Eq + Hash,
    Q: Eq + Hash + ?Sized,
{
    match values {
        [] => false,
        [value] => parse(value).is_some_and(|value| value.borrow() == expected),
        _ => cache
            .entry(target)
            .or_insert_with(|| values.iter().filter_map(|value| parse(value)).collect())
            .contains(expected),
    }
}
