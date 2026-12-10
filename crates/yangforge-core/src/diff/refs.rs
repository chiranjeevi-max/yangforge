//! Reference edges for the diff engine.
//!
//! A row field can name another row through its binding manifest or through a
//! YANG `leafref`. The planner uses leafrefs to global row keys. A union
//! alternative contributes an edge when its value names a target row.

use crate::binding::references::{BoundLists, source_leaf};
use crate::binding::{BindingSet, RefKind};
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::path::Leafrefs;
use std::collections::BTreeMap;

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
#[derive(Debug, Clone)]
pub(crate) struct Reference {
    /// Field or key leaf name.
    pub leaf: String,
    /// Bound target tables.
    pub tables: Vec<String>,
    /// Identity or member semantics.
    pub kind: RefKind,
    /// Declaring model.
    pub source: RefSource,
}

/// References grouped by source table.
#[derive(Debug, Clone, Default)]
pub(crate) struct References {
    by_table: BTreeMap<String, Vec<Reference>>,
}

impl References {
    pub(crate) fn new(schema: &Schema, bindings: &BindingSet) -> Self {
        let lists = BoundLists::new(schema, bindings);
        let mut by_table: BTreeMap<String, Vec<Reference>> = BTreeMap::new();
        for binding in bindings.iter() {
            let mut references: Vec<Reference> = binding
                .refs
                .iter()
                .map(|reference| Reference {
                    leaf: reference.leaf.clone(),
                    tables: reference.tables.clone(),
                    kind: reference.kind,
                    source: RefSource::Manifest,
                })
                .collect();
            if let Ok(list) = schema.find_display(&binding.schema_path) {
                for leaf in binding.key.leaves.iter().chain(binding.fields.keys()) {
                    let Some(node) = source_leaf(schema, list, binding, leaf) else {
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
                    let (targets, source) = match resolved {
                        Leafrefs::Direct(target) => {
                            (std::slice::from_ref(target), RefSource::Leafref)
                        }
                        Leafrefs::Union(targets) => (targets.as_ref(), RefSource::UnionMember),
                    };
                    for &target in targets {
                        if target.required
                            && let Some(table) = lists
                                .target(schema, target)
                                .and_then(|target| target.global_row_key())
                        {
                            add_yang_reference(&mut references, leaf, table, kind, source);
                        }
                    }
                }
            }
            by_table.insert(binding.table.clone(), references);
        }
        Self { by_table }
    }

    pub(crate) fn for_table(&self, table: &str) -> &[Reference] {
        self.by_table.get(table).map(Vec::as_slice).unwrap_or(&[])
    }
}

fn add_yang_reference(
    references: &mut Vec<Reference>,
    leaf: &str,
    table: &str,
    kind: RefKind,
    source: RefSource,
) {
    if references.iter().any(|reference| {
        reference.source == RefSource::Manifest
            && reference.leaf == leaf
            && reference.kind == kind
            && (reference.tables.as_slice() == [table]
                || source == RefSource::UnionMember
                    && reference.tables.iter().any(|name| name == table))
    }) {
        return;
    }
    if let Some(reference) = references
        .iter_mut()
        .find(|reference| reference.source == source && reference.leaf == leaf)
    {
        if !reference.tables.iter().any(|name| name == table) {
            reference.tables.push(table.to_string());
        }
        return;
    }
    references.push(Reference {
        leaf: leaf.to_string(),
        tables: vec![table.to_string()],
        kind,
        source,
    });
}
