//! Whole-candidate checks after a Set applies to its clone.

use super::set::{SetError, SetOutcome, origin_for, record_unverifiable};
use crate::gnmi::path::{ResolvedElem, ResolvedPath, parse_path, resolve};
use crate::gnmi::store::{Datastore, resolved_canonical};
use crate::schema::Schema;
use crate::schema::node::flags;
use crate::schema::types::TypeError;
use std::collections::BTreeMap;

pub(super) fn validate_candidate(
    schema: &Schema,
    store: &Datastore,
    origins: &BTreeMap<String, String>,
    outcome: &mut SetOutcome,
) -> Result<(), SetError> {
    for (key, entry) in &store.entries {
        let pointer = origin_for(origins, key);
        let path = parse_path(key).map_err(|error| SetError {
            class: "invalid_path",
            path: key.clone(),
            pointer: pointer.clone(),
            message: error.to_string(),
        })?;
        let resolved = resolve(schema, &path, false).map_err(|error| SetError {
            class: "path_not_found",
            path: key.clone(),
            pointer: pointer.clone(),
            message: error.to_string(),
        })?;
        let Some(node) = resolved.node() else {
            continue;
        };
        for (index, elem) in resolved.elems.iter().enumerate() {
            if schema.kind(elem.node) != Some(crate::schema::node::NodeKind::List) {
                continue;
            }
            let prefix = ResolvedPath {
                origin: resolved.origin.clone(),
                elems: resolved
                    .elems
                    .get(..=index)
                    .map(<[ResolvedElem]>::to_vec)
                    .unwrap_or_default(),
            };
            let list_path = resolved_canonical(schema, &prefix);
            for key in schema.key_ids(elem.node) {
                let Some(name) = schema.name(key) else {
                    continue;
                };
                let key_path = format!("{list_path}/{name}");
                if !store.entries.contains_key(&key_path) {
                    return Err(SetError {
                        class: "missing_key",
                        path: key_path,
                        pointer: origin_for(origins, &list_path),
                        message: format!("list key `{name}` is absent from the candidate"),
                    });
                }
            }
        }
        if !schema
            .node(node)
            .is_some_and(|node| node.has(flags::CONFIG))
        {
            return Err(SetError {
                class: "read_only",
                path: key.clone(),
                pointer,
                message: "the candidate written under a state node".to_string(),
            });
        }
        if let Some(type_def) = schema.type_of(node) {
            for value in entry.value.values() {
                match type_def.parse(value, &schema.types) {
                    Ok(_) => {}
                    Err(TypeError::Unsupported { reason, .. }) => {
                        let name = schema.name(node).unwrap_or("");
                        if schema.is_key(node) {
                            record_unverifiable(outcome, format!("key {name}: {reason}"));
                        } else {
                            record_unverifiable(outcome, format!("{name}: {reason}"));
                        }
                    }
                    Err(error) => {
                        return Err(SetError {
                            class: error.class(),
                            path: key.clone(),
                            pointer: pointer.clone(),
                            message: error.to_string(),
                        });
                    }
                }
            }
        }
    }
    check_mandatory(schema, store, origins)?;
    Ok(())
}

fn check_mandatory(
    schema: &Schema,
    store: &Datastore,
    origins: &BTreeMap<String, String>,
) -> Result<(), SetError> {
    let mut prefixes = std::collections::BTreeSet::new();
    for key in store.entries.keys() {
        let Ok(path) = parse_path(key) else {
            continue;
        };
        let Ok(resolved) = resolve(schema, &path, false) else {
            continue;
        };
        for (index, elem) in resolved.elems.iter().enumerate() {
            if schema.kind(elem.node) != Some(crate::schema::node::NodeKind::List) {
                continue;
            }
            let prefix = ResolvedPath {
                origin: resolved.origin.clone(),
                elems: resolved
                    .elems
                    .get(..=index)
                    .map(<[ResolvedElem]>::to_vec)
                    .unwrap_or_default(),
            };
            let canonical = resolved_canonical(schema, &prefix);
            if !prefixes.insert(canonical.clone()) {
                continue;
            }
            for child in schema.children(elem.node) {
                let Some(node) = schema.node(child) else {
                    continue;
                };
                if !node.has(flags::MANDATORY) {
                    continue;
                }
                if !matches!(node.kind(), Some(crate::schema::node::NodeKind::Leaf)) {
                    continue;
                }
                let Some(name) = schema.name(child) else {
                    continue;
                };
                let child_path = format!("{canonical}/{name}");
                if !store.entries.contains_key(&child_path) {
                    return Err(SetError {
                        class: "missing_mandatory",
                        path: canonical.clone(),
                        pointer: origin_for(origins, &canonical),
                        message: format!("mandatory leaf `{name}` is absent"),
                    });
                }
            }
        }
    }
    Ok(())
}
