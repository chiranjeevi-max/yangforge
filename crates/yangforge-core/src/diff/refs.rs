//! Reference edges for the diff engine.
//!
//! A row field can name another row through its binding manifest or through a
//! YANG `leafref`. The planner uses leafrefs to global row keys. A union
//! alternative contributes an edge when its value names a target row.

use crate::binding::references::{BoundLeaf, BoundLists, ValueComparison};
use crate::binding::{BindingSet, RefKind};
use crate::diff::model::PlanError;
use crate::instance::tree::Instance;
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::path::{LeafrefScope, Leafrefs};
use crate::schema::types::Value;
use std::collections::btree_map::Entry;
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
            let mut manifest: Vec<Reference> = binding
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
            let mut inferred = Vec::new();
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
                for &leafref in resolved {
                    if !leafref.required || leafref.scope != LeafrefScope::Global {
                        continue;
                    }
                    let Some(bound) = lists.target(schema, leafref, None) else {
                        continue;
                    };
                    let Some(table) = bound.global_row_key() else {
                        continue;
                    };
                    if bound.comparison == ValueComparison::Typed
                        && schema
                            .type_of(leafref.target)
                            .is_some_and(|ty| ty.is_unverifiable().is_some())
                    {
                        continue;
                    }
                    let target = Target {
                        table,
                        key: Some(BoundKey {
                            node: leafref.target,
                            leaf: bound,
                        }),
                    };
                    let covered_by_manifest = if source == RefSource::Leafref {
                        merge_manifest_target(&mut manifest, leaf, kind, target)
                    } else {
                        bound.comparison == ValueComparison::Text
                            && binding.refs.iter().any(|reference| {
                                reference.leaf == *leaf
                                    && reference.kind == kind
                                    && reference.tables.iter().any(|name| name == table)
                            })
                    };
                    if !covered_by_manifest && !targets.iter().any(|target| target.table == table) {
                        targets.push(target);
                    }
                }
                if !targets.is_empty() {
                    inferred.push(Reference {
                        leaf,
                        targets,
                        kind,
                        source,
                    });
                }
            }
            manifest.extend(inferred);
            by_table.insert(binding.table.as_str(), manifest);
        }
        Self { by_table }
    }

    pub(crate) fn for_table(&self, table: &str) -> &[Reference<'a>] {
        self.by_table.get(table).map(Vec::as_slice).unwrap_or(&[])
    }
}

fn merge_manifest_target<'a>(
    manifest: &mut [Reference<'a>],
    leaf: &str,
    kind: RefKind,
    target: Target<'a>,
) -> bool {
    let mut covered = false;
    for reference in manifest
        .iter_mut()
        .filter(|reference| reference.leaf == leaf)
    {
        if let [existing] = reference.targets.as_mut_slice()
            && existing.table == target.table
        {
            *existing = target;
            // A member reference reads both scalar and array values.
            covered |= reference.kind == kind || reference.kind == RefKind::Member;
        }
    }
    covered
}

type TypedKeys<'a> = HashMap<Value, &'a str>;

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
    ) -> Result<Self, PlanError> {
        let mut typed_keys = BTreeMap::new();
        for reference in references.by_table.values().flatten() {
            for target in &reference.targets {
                let Some(key) = target
                    .key
                    .filter(|key| key.leaf.comparison == ValueComparison::Typed)
                else {
                    continue;
                };
                if let Entry::Vacant(entry) = typed_keys.entry(key.node) {
                    let mut values = HashMap::new();
                    if let Some(ty) = schema.type_of(key.node)
                        && let Some(table) = instance.table(target.table)
                    {
                        for (row_key, row) in &table.rows {
                            if let [text] = key.leaf.values(row)
                                && let Ok(value) = ty.parse(text, &schema.types)
                                && values.insert(value, row_key.as_str()).is_some()
                            {
                                return Err(PlanError::Ambiguous {
                                    at: row.pointer.clone(),
                                    message: "two rows normalise to one key".to_string(),
                                });
                            }
                        }
                    }
                    entry.insert(values);
                }
            }
        }
        Ok(Self {
            instance,
            schema,
            typed_keys,
        })
    }

    pub(crate) fn matches<'r>(
        &self,
        reference: &Reference<'r>,
        value: &str,
    ) -> impl Iterator<Item = (&'r str, &'a str)> {
        reference
            .targets
            .iter()
            .filter_map(move |target| self.row_key(*target, value).map(|key| (target.table, key)))
    }

    fn row_key(&self, target: Target<'_>, value: &str) -> Option<&'a str> {
        if let Some(key) = target
            .key
            .filter(|key| key.leaf.comparison == ValueComparison::Typed)
        {
            let ty = self.schema.type_of(key.node)?;
            let value = ty.parse(value, &self.schema.types).ok()?;
            return self.typed_keys.get(&key.node)?.get(&value).copied();
        }
        self.instance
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
            .map(|(key, _)| key.as_str())
    }
}
