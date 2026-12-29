//! The simulated gNMI datastore: flat canonical instance paths with typed values.
//!
//! A datastore entry is keyed by its canonical gNMI instance path, including
//! list keys, so a concurrent reader sees one complete generation when a `Set`
//! swaps the map. Values stay lexical; rendering under the schema type happens
//! on read, which is also where a default is materialised.

use crate::binding::BindingSet;
use crate::gnmi::path::{
    GnmiPath, PathError, ResolveError, ResolvedElem, ResolvedPath, append_key, append_node,
    parse_path, pointer_of, resolve,
};
use crate::gnmi::value::{Rendered, StoreValue, render_scalar, render_store_value};
use crate::instance::tree::Instance;
use crate::instance::value::FieldValue;
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use std::collections::BTreeMap;
use std::fmt;

/// One stored leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Schema node id in the generation the store was built against.
    pub node: u32,
    /// The stored value.
    pub value: StoreValue,
    /// Whether the value came from a state overlay.
    pub state: bool,
}

/// What to do with stored paths absent from a replacement schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnresolvedPaths {
    /// Reject the replacement and identify the first missing path.
    Reject,
    /// Drop only paths that no longer resolve.
    Discard,
}

/// The flat datastore.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Datastore {
    /// Entries by canonical instance path.
    pub entries: BTreeMap<String, Entry>,
}

impl Datastore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of stored leaves.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the store has no leaves.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// One entry by canonical path.
    pub fn get(&self, path: &str) -> Option<&Entry> {
        self.entries.get(path)
    }

    /// Inserts a resolved path and value, parsing the path from text.
    pub fn insert_path(
        &mut self,
        schema: &Schema,
        text: &str,
        value: StoreValue,
        state: bool,
    ) -> Result<(), StoreError> {
        let path = parse_path(text).map_err(StoreError::Path)?;
        let resolved = resolve(schema, &path, false).map_err(StoreError::Resolve)?;
        let key = resolved_canonical(schema, &resolved);
        let Some(node) = resolved.node() else {
            return Err(StoreError::RootNotAValue);
        };
        let value = value_for_node(schema, node, &key, value)?;
        self.entries.insert(key, Entry { node, value, state });
        Ok(())
    }

    /// Removes one key and every descendant.
    pub fn remove_subtree(&mut self, prefix: &str) -> usize {
        let keys: Vec<String> = self
            .entries
            .keys()
            .filter(|key| key_matches_prefix(key, prefix))
            .cloned()
            .collect();
        let count = keys.len();
        for key in keys {
            self.entries.remove(&key);
        }
        count
    }

    /// Entries matching a prefix, sorted by path.
    pub fn matching(&self, prefix: &str) -> Vec<(&String, &Entry)> {
        self.matching_entries(prefix).collect()
    }

    fn matching_entries<'a>(
        &'a self,
        prefix: &str,
    ) -> impl Iterator<Item = (&'a String, &'a Entry)> {
        // A sibling such as PORT_LIST2 can share the byte prefix.
        self.entries
            .range(prefix.to_string()..)
            .take_while(move |(key, _)| key.starts_with(prefix))
            .filter(move |(key, _)| key_matches_prefix(key, prefix))
    }

    /// Re-resolves surviving entries without changing the live store on failure.
    pub fn rebased(
        &self,
        schema: &Schema,
        unresolved: UnresolvedPaths,
    ) -> Result<Self, StoreError> {
        let mut rebased = Self::new();
        for (key, entry) in &self.entries {
            let Some(node) = stored_node(schema, key) else {
                if unresolved == UnresolvedPaths::Discard {
                    continue;
                }
                return Err(StoreError::UnresolvedPath(key.clone()));
            };
            let value = value_for_node(schema, node, key, entry.value.clone())?;
            rebased.entries.insert(
                key.clone(),
                Entry {
                    node,
                    value,
                    state: entry.state,
                },
            );
        }
        Ok(rebased)
    }
}

fn stored_node(schema: &Schema, key: &str) -> Option<u32> {
    let path = parse_path(key).ok()?;
    resolve(schema, &path, false).ok()?.node()
}

/// Why the store could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// A path in the snapshot or fixture is malformed.
    Path(PathError),
    /// A path does not resolve.
    Resolve(ResolveError),
    /// A binding names a list the schema lacks.
    MissingList(String),
    /// A binding names a leaf the schema lacks.
    MissingLeaf(String),
    /// A diagnostic import retained a row without all its normalized keys.
    MissingKey {
        /// RFC 6901 pointer to the row.
        pointer: String,
        /// Required list key.
        leaf: String,
    },
    /// A path denotes the root, which has no value.
    RootNotAValue,
    /// A stored path would disappear on schema replacement.
    UnresolvedPath(String),
    /// The stored value does not match a leaf or leaf-list.
    ValueShape(String),
    /// A read requested an unknown view.
    BadView(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(error) => write!(formatter, "{error}"),
            Self::Resolve(error) => write!(formatter, "{error}"),
            Self::MissingList(path) => write!(formatter, "binding list `{path}` is absent"),
            Self::MissingLeaf(name) => write!(formatter, "binding leaf `{name}` is absent"),
            Self::MissingKey { pointer, leaf } => {
                write!(formatter, "missing key leaf `{leaf}` at `{pointer}`")
            }
            Self::RootNotAValue => formatter.write_str("the root path has no value"),
            Self::UnresolvedPath(path) => {
                write!(
                    formatter,
                    "replacement schema cannot resolve stored path `{path}`"
                )
            }
            Self::ValueShape(path) => {
                write!(formatter, "invalid datastore value shape at `{path}`")
            }
            Self::BadView(view) => write!(formatter, "unknown read view `{view}`"),
        }
    }
}

impl std::error::Error for StoreError {}

fn value_for_node(
    schema: &Schema,
    node: u32,
    path: &str,
    value: StoreValue,
) -> Result<StoreValue, StoreError> {
    match (schema.kind(node), value) {
        (Some(NodeKind::Leaf), value @ StoreValue::Scalar(_))
        | (Some(NodeKind::LeafList), value @ StoreValue::List(_)) => Ok(value),
        (Some(NodeKind::LeafList), StoreValue::Scalar(text)) => Ok(StoreValue::List(vec![text])),
        // Earlier datastore manifests stored every leaf as a singleton array.
        (Some(NodeKind::Leaf), StoreValue::List(mut items)) if items.len() == 1 => {
            Ok(StoreValue::Scalar(items.remove(0)))
        }
        _ => Err(StoreError::ValueShape(path.to_owned())),
    }
}

/// Builds a configuration datastore from a projected config_db instance.
pub fn from_instance(
    schema: &Schema,
    bindings: &BindingSet,
    instance: &Instance,
) -> Result<Datastore, StoreError> {
    let mut store = Datastore::new();
    for binding in bindings.iter() {
        let list = schema
            .find_display(&binding.schema_path)
            .map_err(|_| StoreError::MissingList(binding.schema_path.clone()))?;
        let Some(table) = instance.tables.get(&binding.table) else {
            continue;
        };
        if table.rows.is_empty() {
            continue;
        }
        let key_nodes = schema.key_ids(list);
        let base = schema.gnmi_path(list);
        if base.is_empty() {
            return Err(StoreError::MissingList(binding.schema_path.clone()));
        }
        for name in &binding.key.leaves {
            if !key_nodes
                .iter()
                .any(|id| schema.name(*id) == Some(name.as_str()))
            {
                return Err(StoreError::MissingLeaf(name.clone()));
            }
        }
        let mut keys = Vec::with_capacity(key_nodes.len());
        for row in table.rows.values() {
            let mut list_path = base.clone();
            for &node in &key_nodes {
                let name = schema
                    .name(node)
                    .ok_or_else(|| StoreError::MissingLeaf(base.clone()))?;
                let value = row
                    .normalized
                    .get(name)
                    .ok_or_else(|| StoreError::MissingKey {
                        pointer: row.pointer.clone(),
                        leaf: name.to_owned(),
                    })?;
                append_key(&mut list_path, name, value);
                keys.push((node, value));
            }
            for (node, value) in keys.drain(..) {
                let child = child_path(schema, &list_path, list, node)?;
                store.entries.insert(
                    child,
                    Entry {
                        node,
                        value: StoreValue::Scalar(value.clone()),
                        state: false,
                    },
                );
            }
            for (field, leaf_name) in &binding.fields {
                let Some(value) = row.fields.get(field) else {
                    continue;
                };
                let Some(leaf) = crate::binding::find_leaf_under(schema, list, leaf_name) else {
                    return Err(StoreError::MissingLeaf(leaf_name.clone()));
                };
                let path = child_path(schema, &list_path, list, leaf)?;
                let store_value = match value {
                    FieldValue::Scalar(text) => StoreValue::Scalar(text.clone()),
                    FieldValue::Array(items) => StoreValue::List(items.clone()),
                };
                let value = value_for_node(schema, leaf, &path, store_value)?;
                store.entries.insert(
                    path,
                    Entry {
                        node: leaf,
                        value,
                        state: false,
                    },
                );
            }
        }
    }
    Ok(store)
}

fn child_path(schema: &Schema, parent: &str, list: u32, leaf: u32) -> Result<String, StoreError> {
    let steps = schema.data_path(leaf);
    let mut path = parent.to_owned();
    let mut nodes = steps.into_iter();
    if !nodes.any(|id| id == list) {
        return Err(StoreError::MissingLeaf(
            schema.name(leaf).unwrap_or("").to_owned(),
        ));
    }
    for node in nodes {
        append_node(&mut path, schema, node);
    }
    Ok(path)
}

/// The canonical instance path of a resolved path, using schema names.
pub fn resolved_canonical(schema: &Schema, path: &ResolvedPath) -> String {
    resolved_prefix(schema, path, path.elems.len())
}

fn resolved_prefix(schema: &Schema, path: &ResolvedPath, len: usize) -> String {
    let mut out = String::new();
    if let Some(origin) = &path.origin {
        out.push_str(origin);
        out.push(':');
    }
    for elem in path.elems.iter().take(len) {
        append_resolved_elem(&mut out, schema, elem);
    }
    out
}

pub(super) fn append_resolved_elem(out: &mut String, schema: &Schema, elem: &ResolvedElem) {
    if matches!(
        schema.kind(elem.node),
        Some(NodeKind::Choice | NodeKind::Case)
    ) {
        return;
    }
    append_node(out, schema, elem.node);
    for key in &elem.keys {
        append_key(out, &key.key, &key.value);
    }
}

/// Whether an entry key is the prefix itself or lies below it.
pub fn key_matches_prefix(key: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    if key == prefix {
        return true;
    }
    if let Some(rest) = key.strip_prefix(prefix)
        && (rest.starts_with('/') || rest.starts_with('['))
    {
        return true;
    }
    false
}

/// A read view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadType {
    /// Configuration data.
    All,
    /// Configuration only.
    Config,
    /// State only.
    State,
    /// State; declared equal to `State` in the simulator.
    Operational,
}

impl ReadType {
    /// Parses the request spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ALL" | "all" => Some(Self::All),
            "CONFIG" | "config" => Some(Self::Config),
            "STATE" | "state" => Some(Self::State),
            "OPERATIONAL" | "operational" => Some(Self::Operational),
            _ => None,
        }
    }

    /// Stable request spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "ALL",
            Self::Config => "CONFIG",
            Self::State => "STATE",
            Self::Operational => "OPERATIONAL",
        }
    }
}

/// One update in a Get response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// Canonical instance path.
    pub path: String,
    /// Rendered values; one for a leaf, several for a leaf-list.
    pub values: Vec<Rendered>,
    /// Whether the value came from a default rather than the store.
    pub defaulted: bool,
    /// Whether the path ends at a leaf-list.
    pub is_list: bool,
}

/// One notification in a Get response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// The longest common prefix of the updates.
    pub path: String,
    /// Updates below the prefix.
    pub updates: Vec<Update>,
    /// Simulated timestamp.
    pub timestamp_ns: u64,
}

/// Why a Get request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GetError {
    /// Stable class.
    pub class: &'static str,
    /// Pointer into the request.
    pub pointer: String,
    /// Human-readable reason.
    pub message: String,
}

impl fmt::Display for GetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {} at `{}`",
            self.class, self.message, self.pointer
        )
    }
}

impl std::error::Error for GetError {}

/// Runs one simulated Get over the configuration and state stores.
pub fn get(
    schema: &Schema,
    config: &Datastore,
    state: &Datastore,
    paths: &[GnmiPath],
    read_type: ReadType,
    timestamp_ns: u64,
) -> Result<Vec<Notification>, GetError> {
    if paths.is_empty() {
        return Err(GetError {
            class: "path_empty",
            pointer: String::new(),
            message: "Get needs at least one path".to_string(),
        });
    }
    let mut notifications = Vec::new();
    for path in paths {
        let mut base;
        let request = if path.elems.last().is_some_and(|elem| elem.name == "*") {
            base = path.clone();
            base.elems.pop();
            &base
        } else {
            path
        };
        let resolved = resolve(schema, request, true)
            .map_err(|error| resolve_error(&error, &pointer_of(path)))?;
        let prefix = resolved_canonical(schema, &resolved);
        let updates = read_updates(schema, config, state, &resolved, &prefix, read_type, false);
        notifications.push(Notification {
            path: prefix,
            updates,
            timestamp_ns,
        });
    }
    Ok(notifications)
}

/// Reads current values with the schema that validated the subscription.
/// Only matching descendants need resolving when a new generation is installed.
pub fn subscription_updates(
    pinned: &Schema,
    current: &Schema,
    config: &Datastore,
    state: &Datastore,
    path: &super::subscribe::ValidatedPath,
) -> Vec<Update> {
    read_updates(
        pinned,
        config,
        state,
        &path.path,
        &path.canonical,
        ReadType::All,
        !std::ptr::eq(pinned, current),
    )
}

fn read_updates(
    schema: &Schema,
    config: &Datastore,
    state: &Datastore,
    resolved: &ResolvedPath,
    prefix: &str,
    read_type: ReadType,
    remap: bool,
) -> Vec<Update> {
    let mut updates = BTreeMap::new();
    let render = |key: &str, entry: &Entry| {
        let node = if !remap {
            entry.node
        } else if key == prefix {
            resolved.node()?
        } else {
            stored_node(schema, key)?
        };
        let kind = schema.kind(node)?;
        if !matches!(kind, NodeKind::Leaf | NodeKind::LeafList) {
            return None;
        }
        Some(Update {
            path: key.to_owned(),
            values: render_store_value(schema, node, &entry.value),
            defaulted: false,
            is_list: kind == NodeKind::LeafList,
        })
    };
    if matches!(read_type, ReadType::All | ReadType::Config) {
        for (key, entry) in config.matching_entries(prefix) {
            if !entry.state
                && let Some(update) = render(key, entry)
            {
                updates.insert(key.clone(), update);
            }
        }
        materialize_defaults(schema, config, resolved, prefix, &mut updates);
    }
    if matches!(
        read_type,
        ReadType::All | ReadType::State | ReadType::Operational
    ) {
        for (key, entry) in state.matching_entries(prefix) {
            // Stored configuration takes precedence over the overlay, but a read-time default does not.
            if updates.get(key).is_some_and(|update| !update.defaulted) {
                continue;
            }
            if let Some(update) = render(key, entry) {
                updates.insert(key.clone(), update);
            }
        }
    }
    updates.into_values().collect()
}

fn materialize_defaults(
    schema: &Schema,
    config: &Datastore,
    resolved: &ResolvedPath,
    prefix: &str,
    updates: &mut BTreeMap<String, Update>,
) {
    let Some(node) = resolved.node() else {
        return;
    };
    if schema.kind(node) == Some(NodeKind::List) && resolved.keys().is_empty() {
        // A prefix-expanded list has one default per instance; fabricating one
        // keyless path would report a value at a path that does not exist.
        return;
    }
    if let Some(entry) = list_entry_prefix(schema, resolved)
        && config.matching_entries(&entry).next().is_none()
    {
        // A default exists only when its containing list entry exists.
        return;
    }
    if matches!(schema.kind(node), Some(NodeKind::Leaf | NodeKind::LeafList)) {
        if config.get(prefix).is_some() {
            return;
        }
        if let Some(defaults) = schema.defaults.get(&node) {
            let path = prefix.to_string();
            let values: Vec<Rendered> = defaults
                .iter()
                .map(|text| render_scalar(schema.type_of(node), &schema.types, text))
                .collect();
            updates.insert(
                path.clone(),
                Update {
                    path,
                    values,
                    defaulted: true,
                    is_list: schema.kind(node) == Some(NodeKind::LeafList),
                },
            );
        }
        return;
    }
    for child in schema.children(node) {
        let Some(child_node) = schema.node(child) else {
            continue;
        };
        if !matches!(child_node.kind(), Some(NodeKind::Leaf | NodeKind::LeafList)) {
            continue;
        }
        let Some(defaults) = schema.defaults.get(&child) else {
            continue;
        };
        let Some(name) = schema.name(child) else {
            continue;
        };
        let child_path = format!("{prefix}/{name}");
        if config.get(&child_path).is_some() {
            continue;
        }
        let values: Vec<Rendered> = defaults
            .iter()
            .map(|text| render_scalar(schema.type_of(child), &schema.types, text))
            .collect();
        updates.insert(
            child_path.clone(),
            Update {
                path: child_path,
                values,
                defaulted: true,
                is_list: schema.kind(child) == Some(NodeKind::LeafList),
            },
        );
    }
}

fn list_entry_prefix(schema: &Schema, resolved: &ResolvedPath) -> Option<String> {
    let index = resolved.elems.iter().rposition(|elem| {
        schema.kind(elem.node) == Some(NodeKind::List) && !elem.keys.is_empty()
    })?;
    Some(resolved_prefix(schema, resolved, index + 1))
}

fn resolve_error(error: &ResolveError, pointer: &str) -> GetError {
    GetError {
        class: error.class(),
        pointer: pointer.to_string(),
        message: error.to_string(),
    }
}

/// Counts of config and state entries for a health or subscription summary.
pub fn counts(store: &Datastore) -> (usize, usize) {
    let mut config = 0usize;
    let mut state = 0usize;
    for entry in store.entries.values() {
        if entry.state {
            state = state.saturating_add(1);
        } else {
            config = config.saturating_add(1);
        }
    }
    (config, state)
}

#[cfg(test)]
mod tests {
    use super::{Datastore, Entry, StoreValue};

    fn store() -> Datastore {
        let mut store = Datastore::new();
        for key in ["/a", "/a[x=1]", "/a[x=1]/b", "/a2", "/ab", "/b[x=1]"] {
            store.entries.insert(
                key.to_string(),
                Entry {
                    node: 0,
                    value: StoreValue::Scalar("v".to_string()),
                    state: false,
                },
            );
        }
        store
    }

    #[test]
    fn a_prefix_range_matches_exactly_the_boundary_keys() {
        let store = store();
        let keys: Vec<&str> = store
            .matching("/a")
            .iter()
            .map(|(key, _)| key.as_str())
            .collect();
        assert_eq!(keys, vec!["/a", "/a[x=1]", "/a[x=1]/b"]);
        assert_eq!(store.matching("").len(), 6);
        assert!(store.matching("/a[x=1]/c").is_empty());
    }
}
