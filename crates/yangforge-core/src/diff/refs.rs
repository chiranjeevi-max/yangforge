//! Reference edges for the diff engine.
//!
//! A row field can name another row through its binding manifest or through a
//! YANG `leafref`. The planner uses leafrefs to global row keys. A union
//! alternative contributes an edge when its value names a target row.

use crate::binding::references::{BoundLeaf, BoundLists, ValueComparison};
use crate::binding::{BindingSet, RefKind};
use crate::instance::tree::Instance;
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::path::{LeafrefScope, Leafrefs};
use crate::schema::types::Value;
use std::collections::{BTreeMap, HashMap};

/// Which model declared a reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefSource {
    /// A binding manifest.
    Manifest,
    /// A required YANG `leafref`.
    Leafref,
    /// A leafref alternative in a union.
    UnionMember,
}

/// One reference field and its target tables.
pub(crate) struct Reference<'a> {
    /// Field or key leaf name.
    pub leaf: &'a str,
    /// Bound target tables.
    pub targets: Vec<Target<'a>>,
    /// Identity or member semantics.
    pub kind: RefKind,
    /// Declaring model.
    pub source: RefSource,
}

#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub table: &'a str,
    key: Option<BoundKey<'a>>,
}

#[derive(Clone, Copy)]
struct BoundKey<'a> {
    node: u32,
    leaf: BoundLeaf<'a>,
}

/// References grouped by source table.
pub(crate) struct References<'a> {
    by_table: BTreeMap<&'a str, Vec<Reference<'a>>>,
}

impl<'a> References<'a> {
    pub(crate) fn new(schema: &Schema, bindings: &'a BindingSet) -> Self {
        let lists = BoundLists::new(schema, bindings);
        let mut by_table = BTreeMap::new();
        for binding in bindings.iter() {
            let mut references: Vec<Reference> = binding
                .refs
                .iter()
                .map(|reference| Reference {
                    leaf: &reference.leaf,
                    targets: reference
                        .tables
                        .iter()
                        .map(|table| Target { table, key: None })
                        .collect(),
                    kind: reference.kind,
                    source: RefSource::Manifest,
                })
                .collect();
            let fields = binding
                .fields
                .keys()
                .filter(|field| !binding.key.leaves.contains(field));
            for leaf in binding.key.leaves.iter().chain(fields) {
                let Some(node) = lists.source_leaf(schema, binding, leaf) else {
                    continue;
                };
                let Some(resolved) = schema.leafrefs.get(&node) else {
                    continue;
                };
                let kind = if schema.kind(node) == Some(NodeKind::LeafList) {
                    RefKind::Member
                } else {
                    RefKind::Identity
                };
                let (resolved, source) = match resolved {
                    Leafrefs::Direct(target) => (std::slice::from_ref(target), RefSource::Leafref),
                    Leafrefs::Union(targets) => (targets.as_ref(), RefSource::UnionMember),
                };
                let mut targets: Vec<Target<'_>> = Vec::new();
                for &target in resolved {
                    if !target.required || target.scope != LeafrefScope::Global {
                        continue;
                    }
                    let Some(bound) = lists.target(schema, target, None) else {
                        continue;
                    };
                    let Some(table) = bound.global_row_key() else {
                        continue;
                    };
                    if bound.comparison == ValueComparison::Typed
                        && schema
                            .type_of(target.target)
                            .is_some_and(|ty| ty.is_unverifiable().is_some())
                    {
                        continue;
                    }
                    let covered_by_manifest = bound.comparison == ValueComparison::Text
                        && binding.refs.iter().any(|reference| {
                            reference.leaf == *leaf
                                && reference.kind == kind
                                && (reference.tables.as_slice() == [table]
                                    || source == RefSource::UnionMember
                                        && reference.tables.iter().any(|name| name == table))
                        });
                    if !covered_by_manifest && !targets.iter().any(|target| target.table == table) {
                        targets.push(Target {
                            table,
                            key: Some(BoundKey {
                                node: target.target,
                                leaf: bound,
                            }),
                        });
                    }
                }
                if !targets.is_empty() {
                    references.push(Reference {
                        leaf,
                        targets,
                        kind,
                        source,
                    });
                }
            }
            by_table.insert(binding.table.as_str(), references);
        }
        Self { by_table }
    }

    pub(crate) fn for_table(&self, table: &str) -> &[Reference<'a>] {
        self.by_table.get(table).map(Vec::as_slice).unwrap_or(&[])
    }
}

type TypedKeys<'a> = HashMap<Value, Vec<&'a str>>;

pub(crate) struct TargetRows<'a> {
    instance: &'a Instance,
    schema: &'a Schema,
    typed_keys: BTreeMap<u32, TypedKeys<'a>>,
}

impl<'a> TargetRows<'a> {
    pub(crate) fn new(
        schema: &'a Schema,
        instance: &'a Instance,
        references: &References<'_>,
    ) -> Self {
        let mut typed_keys = BTreeMap::new();
        for reference in references.by_table.values().flatten() {
            for target in &reference.targets {
                let Some(key) = target
                    .key
                    .filter(|key| key.leaf.comparison == ValueComparison::Typed)
                else {
                    continue;
                };
                typed_keys.entry(key.node).or_insert_with(|| {
                    let mut values: TypedKeys<'a> = HashMap::new();
                    if let Some(ty) = schema.type_of(key.node)
                        && let Some(table) = instance.table(target.table)
                    {
                        for (row_key, row) in &table.rows {
                            for text in key.leaf.values(row) {
                                if let Ok(value) = ty.parse(text, &schema.types) {
                                    values.entry(value).or_default().push(row_key);
                                }
                            }
                        }
                    }
                    values
                });
            }
        }
        Self {
            instance,
            schema,
            typed_keys,
        }
    }

    pub(crate) fn keys(
        &self,
        target: Target<'_>,
        value: &str,
    ) -> impl Iterator<Item = &'a str> + '_ {
        let (text, typed) = if let Some(key) = target
            .key
            .filter(|key| key.leaf.comparison == ValueComparison::Typed)
        {
            let keys = self
                .schema
                .type_of(key.node)
                .and_then(|ty| ty.parse(value, &self.schema.types).ok())
                .and_then(|value| self.typed_keys.get(&key.node)?.get(&value));
            (None, keys.map_or(&[][..], Vec::as_slice))
        } else {
            let key = self
                .instance
                .table(target.table)
                .and_then(|table| table.rows.get_key_value(value))
                .filter(|(_, row)| {
                    target.key.is_none_or(|key| {
                        key.leaf
                            .values(row)
                            .iter()
                            .any(|candidate| candidate == value)
                    })
                })
                .map(|(key, _)| key.as_str());
            (key, &[][..])
        };
        text.into_iter().chain(typed.iter().copied())
    }
}
