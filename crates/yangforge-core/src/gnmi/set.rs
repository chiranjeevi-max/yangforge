//! Atomic `Set`: delete, replace, and update over a candidate datastore.
//!
//! Every operation applies to a clone; the caller swaps the clone only when the
//! whole request succeeds. A rejected request reports the first failure with
//! the request path and an RFC 6901 pointer into the Set request body.

use crate::gnmi::path::{
    GnmiPath, ResolveError, ResolvedElem, ResolvedPath, find_child, parse_path, resolve,
};
use crate::gnmi::store::{Datastore, Entry, resolved_canonical};
use crate::gnmi::value::StoreValue;
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::node::flags;
use crate::schema::types::TypeError;
use std::collections::BTreeMap;
use std::fmt;

/// A value supplied by a Set request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetValue {
    /// A JSON string or a lexical scalar.
    String(String),
    /// A JSON number, kept as its source text.
    Number(String),
    /// A JSON boolean.
    Boolean(bool),
    /// JSON null, accepted only by the `empty` type.
    Null,
    /// A JSON array, for a leaf-list or a list of entries.
    Array(Vec<SetValue>),
    /// A JSON object, for a container or one list entry.
    Object(Vec<(String, SetValue)>),
}

impl SetValue {
    /// A short name for diagnostics.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::String(_) => "string",
            Self::Number(_) => "number",
            Self::Boolean(_) => "boolean",
            Self::Null => "null",
            Self::Array(_) => "array",
            Self::Object(_) => "object",
        }
    }

    /// The lexical form for a scalar type.
    pub fn lexical(&self) -> Option<String> {
        match self {
            Self::String(text) | Self::Number(text) => Some(text.clone()),
            Self::Boolean(value) => Some(if *value { "true" } else { "false" }.to_string()),
            Self::Null => Some(String::new()),
            Self::Array(_) | Self::Object(_) => None,
        }
    }
}

/// One replace or update operand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetUpdate {
    /// The request path.
    pub path: GnmiPath,
    /// The supplied value.
    pub value: SetValue,
}

/// A whole Set request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetRequest {
    /// Paths to delete.
    pub delete: Vec<GnmiPath>,
    /// Subtrees to replace.
    pub replace: Vec<SetUpdate>,
    /// Leaves to update.
    pub update: Vec<SetUpdate>,
}

/// One applied change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// `delete`, `replace`, or `update`.
    pub op: &'static str,
    /// Canonical path.
    pub path: String,
    /// Previous value, when one existed.
    pub previous: Option<StoreValue>,
    /// New value, when one exists.
    pub value: Option<StoreValue>,
}

/// The result of a successful Set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetOutcome {
    /// Changes in application order.
    pub changes: Vec<Change>,
    /// Whether every requested operation was already satisfied.
    pub noop: bool,
    /// Values that were stored but whose type is outside the subset.
    pub unverifiable: Vec<String>,
    /// Whether leaf types were checked.
    pub types_checked: bool,
    /// Whether list keys were checked.
    pub keys_checked: bool,
    /// Whether direct mandatory leaves of a list entry were checked.
    pub mandatory_checked: bool,
    /// Whether manifest references were checked.
    pub references_checked: bool,
    /// Whether `must` and `when` were evaluated.
    pub constraints_checked: bool,
}

/// A rejected Set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetError {
    /// Stable class, such as `read_only`.
    pub class: &'static str,
    /// Request path as written, when available.
    pub path: String,
    /// RFC 6901 pointer into the Set request body.
    ///
    /// A path failure points at `/delete/{i}` or `/{replace|update}/{i}/path`;
    /// a value failure points at `/{replace|update}/{i}/value` and the member
    /// inside it. A whole-candidate check points at the operand that wrote the
    /// failing entry, or at the whole document (`""`) when no operand did.
    pub pointer: String,
    /// Human-readable reason.
    pub message: String,
}

impl fmt::Display for SetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {} at `{}` (pointer `{}`)",
            self.class, self.message, self.path, self.pointer
        )
    }
}

impl std::error::Error for SetError {}

/// The RFC 6901 location of one replace or update operand in the request body.
struct Operand {
    /// `/replace/{i}` or `/update/{i}`.
    base: String,
}

impl Operand {
    fn new(field: &str, index: usize) -> Self {
        Self {
            base: format!("/{field}/{index}"),
        }
    }

    /// The pointer to the operand's `path` member.
    fn path_pointer(&self) -> String {
        format!("{}/path", self.base)
    }

    /// The pointer to the operand's `value` member.
    fn value_pointer(&self) -> String {
        format!("{}/value", self.base)
    }
}

/// Applies a Set to a clone of the datastore.
pub fn apply(
    schema: &Schema,
    store: &Datastore,
    request: &SetRequest,
) -> Result<(Datastore, SetOutcome), SetError> {
    let mut candidate = store.clone();
    let mut origins: BTreeMap<String, String> = BTreeMap::new();
    let mut outcome = SetOutcome {
        types_checked: true,
        keys_checked: true,
        mandatory_checked: true,
        references_checked: false,
        constraints_checked: false,
        ..SetOutcome::default()
    };
    for (index, path) in request.delete.iter().enumerate() {
        let pointer = format!("/delete/{index}");
        delete_path(schema, &mut candidate, path, &pointer, &mut outcome)?;
    }
    for (index, update) in request.replace.iter().enumerate() {
        let operand = Operand::new("replace", index);
        replace_path(
            schema,
            &mut candidate,
            update,
            &operand,
            &mut origins,
            &mut outcome,
        )?;
    }
    for (index, update) in request.update.iter().enumerate() {
        let operand = Operand::new("update", index);
        update_leaf(
            schema,
            &mut candidate,
            update,
            &operand,
            &mut origins,
            &mut outcome,
        )?;
    }
    validate_candidate(schema, &candidate, &origins, &mut outcome)?;
    outcome.noop = outcome.changes.is_empty();
    Ok((candidate, outcome))
}

/// Applies a Set to a store in place only when it succeeds.
pub fn apply_in_place(
    schema: &Schema,
    store: &mut Datastore,
    request: &SetRequest,
) -> Result<SetOutcome, SetError> {
    let (candidate, outcome) = apply(schema, store, request)?;
    *store = candidate;
    Ok(outcome)
}

fn delete_path(
    schema: &Schema,
    store: &mut Datastore,
    path: &GnmiPath,
    pointer: &str,
    outcome: &mut SetOutcome,
) -> Result<(), SetError> {
    let resolved =
        resolve(schema, path, false).map_err(|error| resolve_set_error(&error, path, pointer))?;
    if resolved.is_root() {
        let keys: Vec<String> = store
            .entries
            .iter()
            .filter(|(_, entry)| !entry.state)
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            store.entries.remove(&key);
            outcome.changes.push(Change {
                op: "delete",
                path: key,
                previous: None,
                value: None,
            });
        }
        return Ok(());
    }
    let Some(node) = resolved.node() else {
        return Ok(());
    };
    ensure_config(schema, node, &path.canonical(), pointer)?;
    if schema.is_key(node) {
        return Err(SetError {
            class: "key_delete",
            path: path.canonical(),
            pointer: pointer.to_string(),
            message: "a list key leaf cannot be deleted".to_string(),
        });
    }
    let prefix = resolved_canonical(schema, &resolved);
    let matching = store.matching(&prefix).len();
    if matching == 0 {
        return Ok(());
    }
    store.remove_subtree(&prefix);
    outcome.changes.push(Change {
        op: "delete",
        path: prefix,
        previous: None,
        value: None,
    });
    Ok(())
}

fn update_leaf(
    schema: &Schema,
    store: &mut Datastore,
    update: &SetUpdate,
    operand: &Operand,
    origins: &mut BTreeMap<String, String>,
    outcome: &mut SetOutcome,
) -> Result<(), SetError> {
    let path_pointer = operand.path_pointer();
    let value_pointer = operand.value_pointer();
    let resolved = resolve(schema, &update.path, false)
        .map_err(|error| resolve_set_error(&error, &update.path, &path_pointer))?;
    let Some(node) = resolved.node() else {
        return Err(SetError {
            class: "path_not_data",
            path: update.path.canonical(),
            pointer: path_pointer,
            message: "the root cannot be updated; use replace".to_string(),
        });
    };
    ensure_config(schema, node, &update.path.canonical(), &path_pointer)?;
    if schema.is_key(node) {
        return Err(SetError {
            class: "key_conflict",
            path: update.path.canonical(),
            pointer: path_pointer,
            message: "a list key leaf is part of the identity and cannot be updated".to_string(),
        });
    }
    let kind = schema.kind(node);
    if !matches!(kind, Some(NodeKind::Leaf | NodeKind::LeafList)) {
        return Err(SetError {
            class: "invalid_type",
            path: update.path.canonical(),
            pointer: path_pointer,
            message: format!(
                "update targets a {}; only leaves and leaf-lists take a scalar",
                kind.map_or("unknown", NodeKind::as_str)
            ),
        });
    }
    let value = scalar_value(schema, node, &update.value, outcome).map_err(|message| SetError {
        class: type_class(schema, node, &update.value),
        path: update.path.canonical(),
        pointer: value_pointer.clone(),
        message,
    })?;
    let key = resolved_canonical(schema, &resolved);
    set_entry(
        store,
        outcome,
        origins,
        LeafWrite {
            key,
            node,
            value,
            op: "update",
        },
        &value_pointer,
    );
    Ok(())
}

fn replace_path(
    schema: &Schema,
    store: &mut Datastore,
    update: &SetUpdate,
    operand: &Operand,
    origins: &mut BTreeMap<String, String>,
    outcome: &mut SetOutcome,
) -> Result<(), SetError> {
    let path_pointer = operand.path_pointer();
    let value_pointer = operand.value_pointer();
    let resolved = resolve(schema, &update.path, false)
        .map_err(|error| resolve_set_error(&error, &update.path, &path_pointer))?;
    if resolved.is_root() {
        let SetValue::Object(members) = &update.value else {
            return Err(SetError {
                class: "invalid_type",
                path: update.path.canonical(),
                pointer: value_pointer,
                message: "replacing the root takes an object".to_string(),
            });
        };
        let keys: Vec<String> = store
            .entries
            .iter()
            .filter(|(_, entry)| !entry.state)
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            store.entries.remove(&key);
        }
        apply_object(
            schema,
            store,
            None,
            &ObjectLocation {
                path: "",
                pointer: &value_pointer,
            },
            members,
            origins,
            outcome,
        )?;
        return Ok(());
    }
    let Some(node) = resolved.node() else {
        return Ok(());
    };
    ensure_config(schema, node, &update.path.canonical(), &path_pointer)?;
    if schema.is_key(node) {
        return Err(SetError {
            class: "key_conflict",
            path: update.path.canonical(),
            pointer: path_pointer,
            message: "a list key leaf is part of the identity and cannot be replaced".to_string(),
        });
    }
    match schema.kind(node) {
        Some(NodeKind::Leaf | NodeKind::LeafList) => {
            let value =
                scalar_value(schema, node, &update.value, outcome).map_err(|message| SetError {
                    class: type_class(schema, node, &update.value),
                    path: update.path.canonical(),
                    pointer: value_pointer.clone(),
                    message,
                })?;
            let key = resolved_canonical(schema, &resolved);
            set_entry(
                store,
                outcome,
                origins,
                LeafWrite {
                    key,
                    node,
                    value,
                    op: "replace",
                },
                &value_pointer,
            );
            Ok(())
        }
        Some(NodeKind::Container | NodeKind::List) => {
            let SetValue::Object(members) = &update.value else {
                return Err(SetError {
                    class: "invalid_type",
                    path: update.path.canonical(),
                    pointer: value_pointer,
                    message: format!(
                        "replacing a {} takes an object",
                        schema.kind(node).map_or("node", NodeKind::as_str)
                    ),
                });
            };
            check_key_conflict(&resolved, members, &update.path, &value_pointer)?;
            let prefix = resolved_canonical(schema, &resolved);
            store.remove_subtree(&prefix);
            // The addressed list entry's keys live below the subtree that was
            // just removed, and `apply_object` skips key members because they
            // are identity rather than payload. Re-seed them from the path so
            // the candidate still names an entry.
            if schema.kind(node) == Some(NodeKind::List) {
                seed_path_keys(schema, store, node, &prefix, resolved.keys());
                origins.insert(prefix.clone(), value_pointer.clone());
            }
            outcome.changes.push(Change {
                op: "replace",
                path: prefix.clone(),
                previous: None,
                value: None,
            });
            apply_object(
                schema,
                store,
                Some(node),
                &ObjectLocation {
                    path: &prefix,
                    pointer: &value_pointer,
                },
                members,
                origins,
                outcome,
            )
        }
        Some(kind) => Err(SetError {
            class: "path_not_data",
            path: update.path.canonical(),
            pointer: path_pointer,
            message: format!("`{}` nodes are not datastore data", kind.as_str()),
        }),
        None => Err(SetError {
            class: "path_not_found",
            path: update.path.canonical(),
            pointer: path_pointer,
            message: "the path has no schema node".to_string(),
        }),
    }
}

fn check_key_conflict(
    resolved: &ResolvedPath,
    members: &[(String, SetValue)],
    path: &GnmiPath,
    value_pointer: &str,
) -> Result<(), SetError> {
    for key in resolved.keys() {
        let supplied = members.iter().find(|(name, _)| *name == key.key);
        if let Some((_, value)) = supplied
            && let Some(text) = value.lexical()
            && text != key.value
        {
            return Err(SetError {
                class: "key_conflict",
                path: path.canonical(),
                pointer: format!("{value_pointer}/{}", crate::json::escape_token(&key.key)),
                message: format!(
                    "key `{}` is `{}` in the path and `{text}` in the payload",
                    key.key, key.value
                ),
            });
        }
    }
    Ok(())
}

/// The request-path and request-pointer pair for one object being applied.
struct ObjectLocation<'a> {
    /// Path text used in `SetError.path`.
    path: &'a str,
    /// RFC 6901 pointer into the request value.
    pointer: &'a str,
}

fn apply_object(
    schema: &Schema,
    store: &mut Datastore,
    base: Option<u32>,
    location: &ObjectLocation,
    members: &[(String, SetValue)],
    origins: &mut BTreeMap<String, String>,
    outcome: &mut SetOutcome,
) -> Result<(), SetError> {
    for (name, value) in members {
        let member_pointer = format!("{}/{}", location.pointer, crate::json::escape_token(name));
        let child = match find_child(schema, base, name) {
            Ok(Some(node)) => node,
            Ok(None) => {
                return Err(SetError {
                    class: "path_not_found",
                    path: format!("{}/{name}", location.path),
                    pointer: member_pointer,
                    message: format!("`{name}` is not a child of the target node"),
                });
            }
            Err(error) => {
                return Err(SetError {
                    class: "ambiguous_node",
                    path: format!("{}/{name}", location.path),
                    pointer: member_pointer,
                    message: error.to_string(),
                });
            }
        };
        match schema.kind(child) {
            Some(NodeKind::Leaf | NodeKind::LeafList) => {
                ensure_config(
                    schema,
                    child,
                    &format!("{}/{name}", location.path),
                    &member_pointer,
                )?;
                if schema.is_key(child) {
                    continue;
                }
                let scalar =
                    scalar_value(schema, child, value, outcome).map_err(|message| SetError {
                        class: type_class(schema, child, value),
                        path: format!("{}/{name}", location.path),
                        pointer: member_pointer.clone(),
                        message,
                    })?;
                let path = join_path(schema, location.path, child, name);
                set_entry(
                    store,
                    outcome,
                    origins,
                    LeafWrite {
                        key: path,
                        node: child,
                        value: scalar,
                        op: "replace",
                    },
                    &member_pointer,
                );
            }
            Some(NodeKind::Container) => {
                ensure_config(
                    schema,
                    child,
                    &format!("{}/{name}", location.path),
                    &member_pointer,
                )?;
                let SetValue::Object(children) = value else {
                    return Err(SetError {
                        class: "invalid_type",
                        path: format!("{}/{name}", location.path),
                        pointer: member_pointer,
                        message: format!("container `{name}` takes an object"),
                    });
                };
                let child_path = join_path(schema, location.path, child, name);
                apply_object(
                    schema,
                    store,
                    Some(child),
                    &ObjectLocation {
                        path: &child_path,
                        pointer: &member_pointer,
                    },
                    children,
                    origins,
                    outcome,
                )?;
            }
            Some(NodeKind::List) => {
                ensure_config(
                    schema,
                    child,
                    &format!("{}/{name}", location.path),
                    &member_pointer,
                )?;
                let SetValue::Array(entries) = value else {
                    return Err(SetError {
                        class: "invalid_type",
                        path: join_path(schema, location.path, child, name),
                        pointer: member_pointer,
                        message: format!("list `{name}` takes an array of objects"),
                    });
                };
                let list_base = join_path(schema, location.path, child, name);
                for (index, entry) in entries.iter().enumerate() {
                    let entry_pointer = format!("{member_pointer}/{index}");
                    let SetValue::Object(children) = entry else {
                        return Err(SetError {
                            class: "invalid_type",
                            path: list_base.clone(),
                            pointer: entry_pointer,
                            message: format!("each `{name}` entry must be an object"),
                        });
                    };
                    let Some((key_path, key_values)) = list_entry_path(
                        schema,
                        child,
                        &list_base,
                        children,
                        &entry_pointer,
                        outcome,
                    )?
                    else {
                        return Err(SetError {
                            class: "path_key_required",
                            path: list_base.clone(),
                            pointer: entry_pointer,
                            message: format!("list `{name}` needs every key in the payload"),
                        });
                    };
                    origins.insert(key_path.clone(), entry_pointer.clone());
                    for key in &key_values {
                        let key_path_value = format!("{key_path}/{}", key.key);
                        if let Some(key_node) = list_key_node(schema, child, &key.key) {
                            set_entry(
                                store,
                                outcome,
                                origins,
                                LeafWrite {
                                    key: key_path_value,
                                    node: key_node,
                                    value: StoreValue::Scalar(key.value.clone()),
                                    op: "replace",
                                },
                                &entry_pointer,
                            );
                        }
                    }
                    apply_object(
                        schema,
                        store,
                        Some(child),
                        &ObjectLocation {
                            path: &key_path,
                            pointer: &entry_pointer,
                        },
                        children,
                        origins,
                        outcome,
                    )?;
                }
            }
            Some(kind) => {
                return Err(SetError {
                    class: "path_not_data",
                    path: format!("{}/{name}", location.path),
                    pointer: member_pointer,
                    message: format!("`{name}` is a {} and cannot be set", kind.as_str()),
                });
            }
            None => {}
        }
    }
    Ok(())
}

fn join_path(schema: &Schema, base: &str, node: u32, name: &str) -> String {
    if base.is_empty() {
        let origin = schema
            .module(node)
            .map_or("", |module| module.name.as_str());
        format!("{origin}:/{name}")
    } else {
        format!("{base}/{name}")
    }
}

fn list_entry_path(
    schema: &Schema,
    list: u32,
    base_path: &str,
    children: &[(String, SetValue)],
    value_pointer: &str,
    outcome: &mut SetOutcome,
) -> Result<Option<(String, Vec<crate::gnmi::path::KeyValue>)>, SetError> {
    let key_ids = schema.key_ids(list);
    let mut path = base_path.to_string();
    let mut values = Vec::new();
    for key_id in key_ids {
        let Some(name) = schema.name(key_id) else {
            return Ok(None);
        };
        let Some((_, value)) = children.iter().find(|(field, _)| field == name) else {
            return Ok(None);
        };
        let Some(text) = value.lexical() else {
            return Ok(None);
        };
        if let Some(type_def) = schema.type_of(key_id) {
            match type_def.parse(&text, &schema.types) {
                Ok(_) => {}
                Err(TypeError::Unsupported { reason }) => {
                    record_unverifiable(outcome, format!("key {name}: {reason}"));
                }
                Err(error) => {
                    return Err(SetError {
                        class: error.class(),
                        path: format!("{base_path}/{name}"),
                        pointer: format!("{value_pointer}/{}", crate::json::escape_token(name)),
                        message: format!("key `{name}` is not a valid value: {}", error.class()),
                    });
                }
            }
        }
        values.push(crate::gnmi::path::KeyValue {
            key: name.to_string(),
            value: text,
        });
    }
    for key in &values {
        path.push('[');
        path.push_str(&key.key);
        path.push('=');
        path.push_str(&crate::gnmi::path::escape_key_value(&key.value));
        path.push(']');
    }
    Ok(Some((path, values)))
}

fn list_key_node(schema: &Schema, list: u32, name: &str) -> Option<u32> {
    schema
        .key_ids(list)
        .into_iter()
        .find(|id| schema.name(*id) == Some(name))
}

/// Restores the key leaves of a replaced list entry from the request path.
///
/// The key is the entry's identity and is not part of the replacement payload;
/// writing it directly keeps the change list to the payload's own effect.
fn seed_path_keys(
    schema: &Schema,
    store: &mut Datastore,
    list: u32,
    prefix: &str,
    keys: &[crate::gnmi::path::KeyValue],
) {
    for key in keys {
        let Some(key_node) = list_key_node(schema, list, &key.key) else {
            continue;
        };
        store.entries.insert(
            format!("{prefix}/{}", key.key),
            Entry {
                node: key_node,
                value: StoreValue::Scalar(key.value.clone()),
                state: false,
            },
        );
    }
}

/// One leaf write into the candidate.
struct LeafWrite {
    key: String,
    node: u32,
    value: StoreValue,
    op: &'static str,
}

fn set_entry(
    store: &mut Datastore,
    outcome: &mut SetOutcome,
    origins: &mut BTreeMap<String, String>,
    write: LeafWrite,
    origin: &str,
) {
    let LeafWrite {
        key,
        node,
        value,
        op,
    } = write;
    let previous = store.entries.get(&key).map(|entry| entry.value.clone());
    if previous.as_ref() == Some(&value) {
        origins.insert(key, origin.to_string());
        return;
    }
    outcome.changes.push(Change {
        op,
        path: key.clone(),
        previous,
        value: Some(value.clone()),
    });
    origins.insert(key.clone(), origin.to_string());
    store.entries.insert(
        key,
        Entry {
            node,
            value,
            state: false,
        },
    );
}

fn scalar_value(
    schema: &Schema,
    node: u32,
    value: &SetValue,
    outcome: &mut SetOutcome,
) -> Result<StoreValue, String> {
    let is_leaf_list = schema.kind(node) == Some(NodeKind::LeafList);
    match (is_leaf_list, value) {
        (false, SetValue::Array(_) | SetValue::Object(_)) => Err(format!(
            "a leaf takes a scalar, found {}",
            value.type_name()
        )),
        (true, SetValue::Array(items)) => {
            let mut values = Vec::new();
            for item in items {
                let Some(text) = item.lexical() else {
                    return Err(format!(
                        "a leaf-list entry must be scalar, found {}",
                        item.type_name()
                    ));
                };
                values.push(check_lexical(schema, node, &text, outcome)?);
            }
            Ok(StoreValue::List(values))
        }
        (_, SetValue::Null)
            if schema
                .type_of(node)
                .is_some_and(|type_def| type_def.base != crate::schema::types::BaseType::Empty) =>
        {
            Err("JSON null is accepted only by the empty type".to_string())
        }
        (_, other) => {
            let Some(text) = other.lexical() else {
                return Err(format!(
                    "a value must be scalar, found {}",
                    other.type_name()
                ));
            };
            let checked = check_lexical(schema, node, &text, outcome)?;
            if is_leaf_list {
                Ok(StoreValue::List(vec![checked]))
            } else {
                Ok(StoreValue::Scalar(checked))
            }
        }
    }
}

fn check_lexical(
    schema: &Schema,
    node: u32,
    text: &str,
    outcome: &mut SetOutcome,
) -> Result<String, String> {
    let Some(type_def) = schema.type_of(node) else {
        return Ok(text.to_string());
    };
    match type_def.parse(text, &schema.types) {
        Ok(_) => Ok(text.to_string()),
        Err(TypeError::Unsupported { reason }) => {
            record_unverifiable(
                outcome,
                format!("{}: {reason}", schema.name(node).unwrap_or("")),
            );
            Ok(text.to_string())
        }
        Err(error) => Err(format!("{}: {error:?}", error.class())),
    }
}

fn type_class(schema: &Schema, node: u32, value: &SetValue) -> &'static str {
    match value {
        SetValue::Array(_) | SetValue::Object(_) => "invalid_type",
        _ => schema.type_of(node).map_or("invalid_type", |type_def| {
            let text = value.lexical().unwrap_or_default();
            type_def
                .parse(&text, &schema.types)
                .err()
                .map_or("invalid_type", |error| error.class())
        }),
    }
}

/// Records one value the subset cannot verify, without repeating an earlier
/// record of the same path and reason.
fn record_unverifiable(outcome: &mut SetOutcome, message: String) {
    if !outcome.unverifiable.contains(&message) {
        outcome.unverifiable.push(message);
    }
}

/// The request pointer of the operand that wrote `path`, or the closest
/// ancestor's operand, or the whole request when the entry predates this Set.
fn origin_for(origins: &BTreeMap<String, String>, path: &str) -> String {
    let mut current = path;
    loop {
        if let Some(origin) = origins.get(current) {
            return origin.clone();
        }
        match current.rfind('/') {
            Some(index) if index > 0 => current = current.get(..index).unwrap_or(""),
            _ => return String::new(),
        }
    }
}

fn validate_candidate(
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
                    Err(TypeError::Unsupported { reason }) => {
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
                            message: format!("{error:?}"),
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

fn ensure_config(schema: &Schema, node: u32, path: &str, pointer: &str) -> Result<(), SetError> {
    let writable = schema
        .node(node)
        .is_some_and(|node| node.has(flags::CONFIG));
    if writable {
        return Ok(());
    }
    Err(SetError {
        class: "read_only",
        path: path.to_string(),
        pointer: pointer.to_string(),
        message: "the target is `config false` and cannot be written".to_string(),
    })
}

fn resolve_set_error(error: &ResolveError, path: &GnmiPath, pointer: &str) -> SetError {
    let class = match error {
        ResolveError::NotFound { .. } => "path_not_found",
        ResolveError::Ambiguous { .. } => "ambiguous_node",
        ResolveError::UnknownKey { .. } => "path_unknown_key",
        ResolveError::KeyRequired { .. } => "path_key_required",
        ResolveError::KeysNotAllowed { .. } => "path_unknown_key",
        ResolveError::NotData { .. } => "path_not_data",
        ResolveError::Wildcard { .. } => "path_wildcard",
    };
    SetError {
        class,
        path: path.canonical(),
        pointer: pointer.to_string(),
        message: error.to_string(),
    }
}
