//! The simulated gNMI datastore: flat canonical instance paths with typed values.
//!
//! A datastore entry is keyed by its canonical gNMI instance path, including
//! list keys, so a concurrent reader sees one complete generation when a `Set`
//! swaps the map. Values stay lexical; rendering under the schema type happens
//! on read, which is also where a default is materialised.

use crate::binding::BindingSet;
use crate::gnmi::path::{
    GnmiPath, KeyValue, PathError, ResolveError, ResolvedPath, parse_path, pointer_of, resolve,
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

/// The flat datastore.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Datastore {
    /// Entries by canonical instance path.
    pub entries: BTreeMap<String, Entry>,
    /// Server generation whose schema node ids the entries carry.
    ///
    /// Zero for a store built outside the server. A reader that pairs a
    /// generation with a store whose marker differs is looking at a swap in
    /// progress and must re-read.
    pub schema_generation: u64,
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
        // The store is ordered by path, so every key that starts with `prefix`
        // is contiguous; the range avoids scanning unrelated entries while the
        // prefix check still rejects a sibling such as `.../PORT_LIST2`.
        let mut matches = Vec::new();
        for (key, entry) in self.entries.range(prefix.to_string()..) {
            if !key.starts_with(prefix) {
                break;
            }
            if key_matches_prefix(key, prefix) {
                matches.push((key, entry));
            }
        }
        matches
    }

    /// Re-resolves stored node ids against a new schema generation.
    ///
    /// An entry whose path no longer resolves is dropped rather than rendered
    /// against a stale node id.
    pub fn rebase(&mut self, schema: &Schema) {
        let mut rebuilt = BTreeMap::new();
        for (key, entry) in &self.entries {
            let Ok(path) = parse_path(key) else {
                continue;
            };
            let Ok(resolved) = resolve(schema, &path, false) else {
                continue;
            };
            let Some(node) = resolved.node() else {
                continue;
            };
            rebuilt.insert(
                key.clone(),
                Entry {
                    node,
                    value: entry.value.clone(),
                    state: entry.state,
                },
            );
        }
        self.entries = rebuilt;
    }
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
    /// A path denotes the root, which has no value.
    RootNotAValue,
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
            Self::RootNotAValue => formatter.write_str("the root path has no value"),
            Self::BadView(view) => write!(formatter, "unknown read view `{view}`"),
        }
    }
}

impl std::error::Error for StoreError {}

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
        for row in table.rows.values() {
            let mut keys = Vec::new();
            for (index, leaf) in binding.key.leaves.iter().enumerate() {
                let value = row.normalized.get(leaf).cloned().unwrap_or_default();
                if key_nodes.get(index).is_none() {
                    return Err(StoreError::MissingLeaf(leaf.clone()));
                }
                keys.push(KeyValue {
                    key: leaf.clone(),
                    value,
                });
            }
            let list_path = resolved_to_path(schema, list, &keys)?;
            for (index, node) in key_nodes.iter().enumerate() {
                let Some(leaf) = binding.key.leaves.get(index) else {
                    continue;
                };
                let Some(value) = row.normalized.get(leaf) else {
                    continue;
                };
                let child = child_path(schema, &list_path, list, *node)?;
                store.entries.insert(
                    child,
                    Entry {
                        node: *node,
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
                store.entries.insert(
                    path,
                    Entry {
                        node: leaf,
                        value: store_value,
                        state: false,
                    },
                );
            }
        }
    }
    Ok(store)
}

fn resolved_to_path(schema: &Schema, node: u32, keys: &[KeyValue]) -> Result<String, StoreError> {
    let mut chain = Vec::new();
    let mut current = Some(node);
    let mut guard = 0u32;
    while let Some(id) = current {
        guard = guard.saturating_add(1);
        if guard > 4096 {
            return Err(StoreError::MissingList(
                "node chain is too deep".to_string(),
            ));
        }
        let Some(entry) = schema.node(id) else {
            return Err(StoreError::MissingList("node is absent".to_string()));
        };
        chain.push(id);
        current = if entry.parent == crate::schema::node::NO_NODE {
            None
        } else {
            Some(entry.parent)
        };
    }
    chain.reverse();
    let mut out = String::new();
    if let Some(root) = chain.first()
        && let Some(module) = schema.module(*root)
    {
        out.push_str(&module.name);
        out.push(':');
    }
    for id in chain {
        let name = schema.name(id).unwrap_or("");
        let may_skip = matches!(schema.kind(id), Some(NodeKind::Choice | NodeKind::Case));
        if may_skip {
            continue;
        }
        out.push('/');
        out.push_str(name);
        if id == node {
            let ordered = schema.key_ids(node);
            for key in ordered {
                let Some(key_name) = schema.name(key) else {
                    continue;
                };
                if let Some(value) = keys.iter().find(|item| item.key == key_name) {
                    out.push('[');
                    out.push_str(key_name);
                    out.push('=');
                    out.push_str(&crate::gnmi::path::escape_key_value(&value.value));
                    out.push(']');
                }
            }
        }
    }
    Ok(out)
}

fn child_path(schema: &Schema, parent: &str, list: u32, leaf: u32) -> Result<String, StoreError> {
    let mut chain = Vec::new();
    let mut current = Some(leaf);
    let mut guard = 0u32;
    while let Some(id) = current {
        guard = guard.saturating_add(1);
        if guard > 4096 {
            return Err(StoreError::MissingLeaf(
                "leaf chain is too deep".to_string(),
            ));
        }
        if id == list {
            break;
        }
        if schema.node(id).is_none() {
            return Err(StoreError::MissingLeaf(
                "leaf chain names an absent node".to_string(),
            ));
        }
        chain.push(id);
        current = schema.node(id).and_then(|node| {
            if node.parent == crate::schema::node::NO_NODE {
                None
            } else {
                Some(node.parent)
            }
        });
    }
    chain.reverse();
    let mut out = parent.to_string();
    for id in chain {
        if matches!(schema.kind(id), Some(NodeKind::Choice | NodeKind::Case)) {
            continue;
        }
        let name = schema.name(id).unwrap_or("");
        out.push('/');
        out.push_str(name);
    }
    Ok(out)
}

/// The canonical instance path of a resolved path, using schema names.
pub fn resolved_canonical(schema: &Schema, path: &ResolvedPath) -> String {
    let mut out = String::new();
    if let Some(origin) = &path.origin {
        out.push_str(origin);
        out.push(':');
    }
    for elem in &path.elems {
        if matches!(
            schema.kind(elem.node),
            Some(NodeKind::Choice | NodeKind::Case)
        ) {
            continue;
        }
        let name = schema.name(elem.node).unwrap_or("");
        out.push('/');
        out.push_str(name);
        for key in &elem.keys {
            out.push('[');
            out.push_str(&key.key);
            out.push('=');
            out.push_str(&crate::gnmi::path::escape_key_value(&key.value));
            out.push(']');
        }
    }
    if out.is_empty()
        && let Some(origin) = &path.origin
    {
        out.push_str(origin);
        out.push(':');
    }
    out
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
        let pointer = pointer_of(path);
        let (resolved, prefix) = match path.elems.last() {
            Some(last) if last.name == "*" => {
                let mut base = path.clone();
                base.elems.pop();
                let resolved = resolve(schema, &base, true)
                    .map_err(|error| resolve_error(&error, &pointer))?;
                let prefix = resolved_canonical(schema, &resolved);
                (Some(resolved), prefix)
            }
            _ => {
                let resolved =
                    resolve(schema, path, true).map_err(|error| resolve_error(&error, &pointer))?;
                let prefix = resolved_canonical(schema, &resolved);
                (Some(resolved), prefix)
            }
        };
        let mut updates: BTreeMap<String, Update> = BTreeMap::new();
        if matches!(read_type, ReadType::All | ReadType::Config) {
            for (key, entry) in config.matching(&prefix) {
                if entry.state {
                    continue;
                }
                add_update(schema, &mut updates, key, entry, false);
            }
            materialize_defaults(schema, config, &resolved, &prefix, &mut updates);
        }
        if matches!(
            read_type,
            ReadType::All | ReadType::State | ReadType::Operational
        ) {
            for (key, entry) in state.matching(&prefix) {
                // `ALL` is the union of configuration and state. A value the
                // configuration datastore actually stores is configuration
                // data even when the fixture overlays a reading for it, so the
                // write is the value a default read reports. A read-time
                // default is not a stored write and must not mask the overlay.
                if read_type == ReadType::All
                    && updates.get(key).is_some_and(|update| !update.defaulted)
                {
                    continue;
                }
                add_update(schema, &mut updates, key, entry, false);
            }
        }
        notifications.push(Notification {
            path: prefix,
            updates: updates.into_values().collect(),
            timestamp_ns,
        });
    }
    Ok(notifications)
}

fn add_update(
    schema: &Schema,
    updates: &mut BTreeMap<String, Update>,
    key: &str,
    entry: &Entry,
    defaulted: bool,
) {
    let Some(node) = schema.node(entry.node) else {
        return;
    };
    if !matches!(node.kind(), Some(NodeKind::Leaf | NodeKind::LeafList)) {
        return;
    }
    updates.insert(
        key.to_string(),
        Update {
            path: key.to_string(),
            values: render_store_value(schema, entry.node, &entry.value),
            defaulted,
            is_list: schema.kind(entry.node) == Some(NodeKind::LeafList),
        },
    );
}

fn materialize_defaults(
    schema: &Schema,
    config: &Datastore,
    resolved: &Option<ResolvedPath>,
    prefix: &str,
    updates: &mut BTreeMap<String, Update>,
) {
    let Some(resolved) = resolved else {
        return;
    };
    let Some(node) = resolved.node() else {
        return;
    };
    if schema.kind(node) == Some(NodeKind::List) && resolved.keys().is_empty() {
        // A prefix-expanded list has one default per instance; fabricating one
        // keyless path would report a value at a path that does not exist.
        return;
    }
    if let Some(entry) = list_entry_prefix(schema, resolved)
        && config.matching(&entry).is_empty()
    {
        // A default exists only when its containing list entry exists.
        return;
    }
    if matches!(schema.kind(node), Some(NodeKind::Leaf | NodeKind::LeafList)) {
        if !config.matching(prefix).is_empty() {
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
        if !config.matching(&child_path).is_empty() {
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
    let mut out = String::new();
    if let Some(origin) = &resolved.origin {
        out.push_str(origin);
        out.push(':');
    }
    for elem in resolved.elems.get(..=index)? {
        if matches!(
            schema.kind(elem.node),
            Some(NodeKind::Choice | NodeKind::Case)
        ) {
            continue;
        }
        let name = schema.name(elem.node).unwrap_or("");
        out.push('/');
        out.push_str(name);
        for key in &elem.keys {
            out.push('[');
            out.push_str(&key.key);
            out.push('=');
            out.push_str(&crate::gnmi::path::escape_key_value(&key.value));
            out.push(']');
        }
    }
    Some(out)
}

fn resolve_error(error: &ResolveError, pointer: &str) -> GetError {
    let class = match error {
        ResolveError::NotFound { .. } => "path_not_found",
        ResolveError::Ambiguous { .. } => "ambiguous_node",
        ResolveError::UnknownKey { .. } => "path_unknown_key",
        ResolveError::KeyRequired { .. } => "path_key_required",
        ResolveError::KeysNotAllowed { .. } => "path_unknown_key",
        ResolveError::NotData { .. } => "path_not_data",
        ResolveError::Wildcard { .. } => "path_wildcard",
    };
    GetError {
        class,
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
