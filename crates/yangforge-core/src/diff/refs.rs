//! Reference edges for the diff engine.
//!
//! A row field can name another row through its binding manifest or through a
//! YANG `leafref`. Both become the same ordering edge; a YANG reference only
//! counts when the value actually names a row in one of its target tables, so
//! a union member such as an address is not mistaken for an interface name.

use crate::binding::manifest::RefKind;
use crate::binding::{BindingSet, find_leaf_under};
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::path::{LeafrefStep, parse_leafref_path};
use crate::schema::types::{BaseType, TypeDef};
use std::collections::BTreeMap;

/// Which model declared a reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefSource {
    /// A binding manifest.
    Manifest,
    /// A YANG `leafref`.
    Yang,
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
        let mut list_tables = BTreeMap::new();
        for binding in bindings.iter() {
            if let Ok(list) = schema.find_display(&binding.schema_path) {
                list_tables.insert(list, binding.table.clone());
            }
        }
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
                let mut leaves: Vec<(String, u32)> = Vec::new();
                for key in &binding.key.leaves {
                    if let Some(node) = schema.child(list, key) {
                        leaves.push((key.clone(), node));
                    }
                }
                for (field, schema_leaf) in &binding.fields {
                    if let Some(node) = find_leaf_under(schema, list, schema_leaf) {
                        leaves.push((field.clone(), node));
                    }
                }
                for (leaf, node) in leaves {
                    let Some(type_def) = schema.type_of(node) else {
                        continue;
                    };
                    let mut targets = Vec::new();
                    collect_leafref_targets(schema, node, type_def, &mut targets, 0);
                    for target in targets {
                        let Some(table) = target_table(schema, target, &list_tables) else {
                            continue;
                        };
                        add_yang_reference(&mut references, &leaf, table);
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

fn add_yang_reference(references: &mut Vec<Reference>, leaf: &str, table: String) {
    if references.iter().any(|reference| {
        reference.source == RefSource::Manifest
            && reference.leaf == leaf
            && reference.tables.iter().any(|target| target == &table)
    }) {
        return;
    }
    if let Some(reference) = references
        .iter_mut()
        .find(|reference| reference.source == RefSource::Yang && reference.leaf == leaf)
    {
        if !reference.tables.iter().any(|target| target == &table) {
            reference.tables.push(table);
        }
        return;
    }
    references.push(Reference {
        leaf: leaf.to_string(),
        tables: vec![table],
        kind: RefKind::Identity,
        source: RefSource::Yang,
    });
}

fn collect_leafref_targets(
    schema: &Schema,
    leaf: u32,
    type_def: &TypeDef,
    targets: &mut Vec<u32>,
    depth: u32,
) {
    if depth > 16 {
        return;
    }
    if type_def.base == BaseType::Leafref
        && let Some(path) = type_def.leafref_path.as_deref()
    {
        if let Some(target) = type_def.leafref_target {
            targets.push(target);
        } else if let Some(target) = runtime_target(schema, leaf, path) {
            // A union member is not flattened, so its target is resolved here.
            targets.push(target);
        }
    }
    for member in &type_def.members {
        if let Some(member) = schema
            .types
            .get(usize::try_from(*member).unwrap_or(usize::MAX))
        {
            collect_leafref_targets(schema, leaf, member, targets, depth.saturating_add(1));
        }
    }
}

fn runtime_target(schema: &Schema, leaf: u32, path: &str) -> Option<u32> {
    let path = parse_leafref_path(path).ok()?;
    let mut current = if path.absolute { None } else { Some(leaf) };
    for step in &path.steps {
        match step {
            LeafrefStep::Parent => current = current.and_then(|id| schema.data_parent(id)),
            LeafrefStep::Child { name, prefix, .. } => {
                let matches = |id: &u32| {
                    schema.name(*id) == Some(name)
                        && prefix.as_deref().is_none_or(|prefix| {
                            schema.module(*id).is_some_and(|module| {
                                module.prefix == prefix || module.name == prefix
                            })
                        })
                };
                current = match current {
                    Some(parent) => schema.children(parent).find(matches),
                    None => schema.roots.iter().copied().find(matches),
                };
            }
        }
        current?;
    }
    current
}

fn target_table(
    schema: &Schema,
    target: u32,
    list_tables: &BTreeMap<u32, String>,
) -> Option<String> {
    let mut list = Some(target);
    while let Some(id) = list {
        if schema.kind(id) == Some(NodeKind::List) {
            return list_tables.get(&id).cloned();
        }
        list = schema.data_parent(id);
    }
    None
}
