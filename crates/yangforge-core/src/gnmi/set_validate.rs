//! Whole-candidate checks after a Set applies to its clone.

use super::set::{SetError, SetOutcome, origin_for, record_unverifiable};
use crate::gnmi::path::{parse_path, resolve};
use crate::gnmi::store::{Datastore, append_resolved_elem};
use crate::schema::Schema;
use crate::schema::node::{NodeKind, flags};
use crate::schema::types::TypeError;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn validate_candidate(
    schema: &Schema,
    store: &Datastore,
    origins: &BTreeMap<String, String>,
    outcome: &mut SetOutcome,
) -> Result<(), SetError> {
    let mut checked_lists = BTreeSet::new();
    let mut first_missing = None;
    let mut prefix = String::new();
    for (key, entry) in &store.entries {
        let path = parse_path(key).map_err(|error| SetError {
            class: "invalid_path",
            path: key.clone(),
            pointer: origin_for(origins, key),
            message: error.to_string(),
        })?;
        let resolved = resolve(schema, &path, false).map_err(|error| SetError {
            class: "path_not_found",
            path: key.clone(),
            pointer: origin_for(origins, key),
            message: error.to_string(),
        })?;
        let Some(node) = resolved.node() else {
            continue;
        };
        if let Some(last_list) = resolved
            .elems
            .iter()
            .rposition(|elem| schema.kind(elem.node) == Some(NodeKind::List))
        {
            prefix.clear();
            if let Some(origin) = &resolved.origin {
                prefix.push_str(origin);
                prefix.push(':');
            }
            for elem in resolved.elems.iter().take(last_list + 1) {
                append_resolved_elem(&mut prefix, schema, elem);
                if schema.kind(elem.node) == Some(NodeKind::List)
                    && !checked_lists.contains(prefix.as_str())
                {
                    check_keys(schema, store, origins, elem.node, &prefix)?;
                    if first_missing.is_none() {
                        first_missing =
                            missing_mandatory(schema, store, origins, elem.node, &prefix);
                    }
                    checked_lists.insert(prefix.clone());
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
                pointer: origin_for(origins, key),
                message: "the candidate written under a state node".to_string(),
            });
        }
        if let Some(type_def) = schema.type_of(node) {
            for value in entry.value.values() {
                match type_def.parse(value, &schema.types) {
                    Ok(_) => {}
                    Err(TypeError::Unsupported { reason, .. }) => {
                        let name = schema.name(node).unwrap_or("");
                        let kind = if schema.is_key(node) { "key " } else { "" };
                        record_unverifiable(outcome, format!("{kind}{name}: {reason}"));
                    }
                    Err(error) => {
                        return Err(SetError {
                            class: error.class(),
                            path: key.clone(),
                            pointer: origin_for(origins, key),
                            message: error.to_string(),
                        });
                    }
                }
            }
        }
    }
    // Path, key and type errors take precedence anywhere in the candidate.
    first_missing.map_or(Ok(()), Err)
}

fn check_keys(
    schema: &Schema,
    store: &Datastore,
    origins: &BTreeMap<String, String>,
    list: u32,
    prefix: &str,
) -> Result<(), SetError> {
    for name in schema
        .key_ids(list)
        .into_iter()
        .filter_map(|key| schema.name(key))
    {
        let path = format!("{prefix}/{name}");
        if !store.entries.contains_key(&path) {
            return Err(SetError {
                class: "missing_key",
                path,
                pointer: origin_for(origins, prefix),
                message: format!("list key `{name}` is absent from the candidate"),
            });
        }
    }
    Ok(())
}

fn missing_mandatory(
    schema: &Schema,
    store: &Datastore,
    origins: &BTreeMap<String, String>,
    list: u32,
    prefix: &str,
) -> Option<SetError> {
    for child in schema.children(list) {
        if schema
            .node(child)
            .is_some_and(|node| node.has(flags::MANDATORY) && node.kind() == Some(NodeKind::Leaf))
            && let Some(name) = schema.name(child)
            && !store.entries.contains_key(&format!("{prefix}/{name}"))
        {
            return Some(SetError {
                class: "missing_mandatory",
                path: prefix.to_string(),
                pointer: origin_for(origins, prefix),
                message: format!("mandatory leaf `{name}` is absent"),
            });
        }
    }
    None
}
