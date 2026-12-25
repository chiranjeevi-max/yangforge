//! gNMI path grammar, canonical rendering, and schema resolution.
//!
//! The grammar is the one in `ARCHITECTURE.md` section 8.1. A path is an
//! optional origin followed by slash-separated elements; an element is a name
//! and zero or more `[key=value]` predicates. Keys are order-insensitive and
//! canonical rendering sorts them. Percent escapes decode to UTF-8; `/`, `[`,
//! `]`, and `%` must be encoded inside a value.

use crate::schema::Schema;
use crate::schema::node::NodeKind;
use std::collections::BTreeMap;
use std::fmt;

/// Maximum paths in one subscription.
pub const MAX_SUBSCRIPTION_PATHS: usize = 256;

/// One list key predicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyValue {
    /// Key leaf name.
    pub key: String,
    /// Decoded value.
    pub value: String,
}

/// One path element.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathElem {
    /// Element name, or `*` for a final wildcard.
    pub name: String,
    /// Key predicates as written; canonical rendering sorts them.
    pub keys: Vec<KeyValue>,
}

/// A parsed gNMI path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GnmiPath {
    /// Module origin, when present.
    pub origin: Option<String>,
    /// Elements from the root.
    pub elems: Vec<PathElem>,
}

/// Why a path does not follow the grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    /// Stable class, such as `path_trailing_slash`.
    pub class: &'static str,
    /// Byte offset in the input.
    pub offset: usize,
    /// Human-readable reason.
    pub message: String,
}

impl fmt::Display for PathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} at offset {}: {}",
            self.class, self.offset, self.message
        )
    }
}

impl std::error::Error for PathError {}

/// A node resolved from a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedElem {
    /// Schema node.
    pub node: u32,
    /// Keys in schema key order.
    pub keys: Vec<KeyValue>,
}

/// A resolved instance path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedPath {
    /// Module of the resolved root, or the requested origin for an empty path.
    pub origin: Option<String>,
    /// Resolved elements. Empty means the root.
    pub elems: Vec<ResolvedElem>,
}

impl ResolvedPath {
    /// The final schema node, or `None` at the root.
    pub fn node(&self) -> Option<u32> {
        self.elems.last().map(|elem| elem.node)
    }

    /// The final list keys.
    pub fn keys(&self) -> &[KeyValue] {
        self.elems.last().map_or(&[], |elem| elem.keys.as_slice())
    }

    /// Whether the path denotes the root.
    pub fn is_root(&self) -> bool {
        self.elems.is_empty()
    }
}

/// Why a path did not resolve against the schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// No child matches.
    NotFound {
        /// The element that failed.
        name: String,
        /// Up to three nearest child names.
        suggestions: Vec<String>,
        /// Key names the node requires, when the failure is at a list.
        keys: Vec<String>,
    },
    /// A root element matches more than one module.
    Ambiguous {
        /// Competing module names.
        origins: Vec<String>,
    },
    /// A key is not declared by the list.
    UnknownKey {
        /// The offending key.
        key: String,
        /// Declared key names.
        declared: Vec<String>,
    },
    /// A list element has no keys where they are required.
    KeyRequired {
        /// The list name.
        name: String,
        /// Declared key names.
        keys: Vec<String>,
    },
    /// Keys were supplied on a node that is not a list.
    KeysNotAllowed {
        /// The node name.
        name: String,
    },
    /// An operation or notification node is not datastore data.
    NotData {
        /// The node name.
        name: String,
    },
    /// A wildcard is not the final element or is refused here.
    Wildcard {
        /// Why the wildcard is refused.
        message: String,
    },
}

impl ResolveError {
    /// Stable lower-case class used by Get, Set, and Subscribe responses.
    pub const fn class(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "path_not_found",
            Self::Ambiguous { .. } => "ambiguous_node",
            Self::UnknownKey { .. } | Self::KeysNotAllowed { .. } => "path_unknown_key",
            Self::KeyRequired { .. } => "path_key_required",
            Self::NotData { .. } => "path_not_data",
            Self::Wildcard { .. } => "path_wildcard",
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound {
                name,
                suggestions,
                keys,
            } => {
                write!(formatter, "no schema node `{name}`")?;
                if !suggestions.is_empty() {
                    write!(formatter, "; nearest: {}", suggestions.join(", "))?;
                }
                if !keys.is_empty() {
                    write!(formatter, "; keys required: {}", keys.join(", "))?;
                }
                Ok(())
            }
            Self::Ambiguous { origins } => {
                write!(formatter, "ambiguous root; origins {}", origins.join(", "))
            }
            Self::UnknownKey { key, declared } => {
                write!(
                    formatter,
                    "unknown key `{key}`; declared {}",
                    declared.join(", ")
                )
            }
            Self::KeyRequired { name, keys } => {
                write!(formatter, "list `{name}` requires keys {}", keys.join(", "))
            }
            Self::KeysNotAllowed { name } => {
                write!(formatter, "`{name}` is not a list and takes no keys")
            }
            Self::NotData { name } => {
                write!(
                    formatter,
                    "`{name}` is an operation node, not datastore data"
                )
            }
            Self::Wildcard { message } => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ResolveError {}

/// Whether a byte may start or continue an element or key name.
fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

/// Whether a byte may appear raw in a value.
fn is_value_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'~' | b'=' | b':')
}

/// Parses one gNMI path.
pub fn parse_path(text: &str) -> Result<GnmiPath, PathError> {
    if text.is_empty() || text == "/" {
        return Ok(GnmiPath::default());
    }
    let bytes = text.as_bytes();
    let first_slash = bytes
        .iter()
        .position(|byte| *byte == b'/')
        .unwrap_or(bytes.len());
    let first_colon = bytes
        .iter()
        .position(|byte| *byte == b':')
        .unwrap_or(bytes.len());
    let (origin, body_start) = if first_colon < first_slash {
        let origin_text = text.get(..first_colon).unwrap_or("");
        if origin_text.is_empty() {
            return Err(PathError {
                class: "path_empty_origin",
                offset: 0,
                message: "origin is empty".to_string(),
            });
        }
        if !origin_text.bytes().all(is_name_byte) {
            return Err(PathError {
                class: "path_invalid_origin",
                offset: 0,
                message: format!("origin `{origin_text}` is not a module name"),
            });
        }
        (Some(origin_text.to_string()), first_colon.saturating_add(1))
    } else {
        (None, 0)
    };
    let body = text.get(body_start..).unwrap_or("");
    if body.is_empty() {
        return Ok(GnmiPath {
            origin,
            elems: Vec::new(),
        });
    }
    if !body.starts_with('/') {
        return Err(PathError {
            class: "path_invalid",
            offset: body_start,
            message: "path body must start with `/`".to_string(),
        });
    }
    if body.ends_with('/') {
        return Err(PathError {
            class: "path_trailing_slash",
            offset: text.len().saturating_sub(1),
            message: "a path must not end with `/`".to_string(),
        });
    }
    let mut elems = Vec::new();
    let mut offset = body_start.saturating_add(1);
    for part in body.split('/').skip(1) {
        let (elem, consumed) = parse_elem(part, offset)?;
        if elem.name == "*" && offset.saturating_add(consumed) < text.len() {
            return Err(PathError {
                class: "path_wildcard",
                offset,
                message: "`*` is accepted only as the final element".to_string(),
            });
        }
        elems.push(elem);
        offset = offset.saturating_add(consumed).saturating_add(1);
    }
    Ok(GnmiPath { origin, elems })
}

fn parse_elem(part: &str, offset: usize) -> Result<(PathElem, usize), PathError> {
    if part.is_empty() {
        return Err(PathError {
            class: "path_empty_elem",
            offset,
            message: "empty path element".to_string(),
        });
    }
    let bytes = part.as_bytes();
    let mut index = 0usize;
    if bytes.first() == Some(&b'*') {
        index = 1;
        if bytes.len() > 1 && bytes.get(1) != Some(&b'[') {
            return Err(PathError {
                class: "path_invalid_name",
                offset,
                message: "`*` must stand alone".to_string(),
            });
        }
    } else {
        while index < bytes.len() && is_name_byte(bytes[index]) {
            index = index.saturating_add(1);
        }
        if index == 0 {
            return Err(PathError {
                class: "path_invalid_name",
                offset,
                message: "element name must start with a letter, digit, `_`, `-`, or `.`"
                    .to_string(),
            });
        }
    }
    let name = part.get(..index).unwrap_or("").to_string();
    let mut keys = Vec::new();
    while index < bytes.len() {
        if bytes.get(index) != Some(&b'[') {
            return Err(PathError {
                class: "path_invalid",
                offset: offset.saturating_add(index),
                message: format!("unexpected byte after element `{name}`"),
            });
        }
        index = index.saturating_add(1);
        let key_start = index;
        while index < bytes.len() && is_name_byte(bytes[index]) {
            index = index.saturating_add(1);
        }
        if index == key_start || bytes.get(index) != Some(&b'=') {
            return Err(PathError {
                class: "path_unclosed_key",
                offset: offset.saturating_add(index),
                message: format!("key predicate in `{part}` is not `key=value`"),
            });
        }
        let key = part.get(key_start..index).unwrap_or("").to_string();
        index = index.saturating_add(1);
        let mut raw_value = Vec::new();
        let mut closed = false;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b']' {
                closed = true;
                index = index.saturating_add(1);
                break;
            }
            if byte == b'%' {
                let high = bytes.get(index.saturating_add(1)).copied();
                let low = bytes.get(index.saturating_add(2)).copied();
                let (Some(high), Some(low)) = (high, low) else {
                    return Err(PathError {
                        class: "path_invalid_escape",
                        offset: offset.saturating_add(index),
                        message: "percent escape is truncated".to_string(),
                    });
                };
                let Some(high) = hex_value(high) else {
                    return Err(PathError {
                        class: "path_invalid_escape",
                        offset: offset.saturating_add(index),
                        message: "percent escape is not hexadecimal".to_string(),
                    });
                };
                let Some(low) = hex_value(low) else {
                    return Err(PathError {
                        class: "path_invalid_escape",
                        offset: offset.saturating_add(index),
                        message: "percent escape is not hexadecimal".to_string(),
                    });
                };
                raw_value.push((high << 4) | low);
                index = index.saturating_add(3);
                continue;
            }
            if !is_value_byte(byte) {
                return Err(PathError {
                    class: "path_invalid_value",
                    offset: offset.saturating_add(index),
                    message: "value bytes `%`, `/`, `[`, and `]` must be percent-encoded"
                        .to_string(),
                });
            }
            raw_value.push(byte);
            index = index.saturating_add(1);
        }
        if !closed {
            return Err(PathError {
                class: "path_unclosed_key",
                offset: offset.saturating_add(index),
                message: format!("key predicate in `{part}` has no closing `]`"),
            });
        }
        let Some(value) = String::from_utf8(raw_value).ok() else {
            return Err(PathError {
                class: "path_invalid_value",
                offset: offset.saturating_add(index),
                message: "decoded value is not UTF-8".to_string(),
            });
        };
        if keys.iter().any(|existing: &KeyValue| existing.key == key) {
            return Err(PathError {
                class: "path_duplicate_key",
                offset: offset.saturating_add(index),
                message: format!("key `{key}` appears twice in one element"),
            });
        }
        keys.push(KeyValue { key, value });
    }
    Ok((PathElem { name, keys }, index))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte.saturating_sub(b'0')),
        b'a'..=b'f' => Some(byte.saturating_sub(b'a').saturating_add(10)),
        b'A'..=b'F' => Some(byte.saturating_sub(b'A').saturating_add(10)),
        _ => None,
    }
}

/// Percent-encodes a key value for canonical rendering.
pub fn escape_key_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if is_value_byte(byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(super) fn append_key(out: &mut String, name: &str, value: &str) {
    out.push('[');
    out.push_str(name);
    out.push('=');
    out.push_str(&escape_key_value(value));
    out.push(']');
}

impl Schema {
    /// The gNMI schema path without instance keys, empty for non-data nodes.
    pub fn gnmi_path(&self, id: u32) -> String {
        let mut path = String::new();
        for node in self.data_path(id) {
            append_node(&mut path, self, node);
        }
        path
    }
}

pub(super) fn append_node(out: &mut String, schema: &Schema, node: u32) {
    if out.is_empty()
        && let Some(module) = schema.module(node)
    {
        out.push_str(&module.name);
        out.push(':');
    }
    out.push('/');
    out.push_str(schema.name(node).unwrap_or(""));
}

impl GnmiPath {
    /// Renders the canonical form with keys sorted by name.
    pub fn canonical(&self) -> String {
        let mut out = String::new();
        if let Some(origin) = &self.origin {
            out.push_str(origin);
            out.push(':');
        }
        if self.elems.is_empty() {
            if self.origin.is_none() {
                out.push('/');
            }
            return out;
        }
        for elem in &self.elems {
            out.push('/');
            out.push_str(&elem.name);
            let mut keys: Vec<&KeyValue> = elem.keys.iter().collect();
            keys.sort_by(|left, right| left.key.cmp(&right.key));
            for key in keys {
                append_key(&mut out, &key.key, &key.value);
            }
        }
        out
    }
}

/// Resolves a parsed path against the schema.
pub fn resolve(
    schema: &Schema,
    path: &GnmiPath,
    allow_partial_keys_at_end: bool,
) -> Result<ResolvedPath, ResolveError> {
    let mut resolved = ResolvedPath {
        origin: path.origin.clone(),
        elems: Vec::new(),
    };
    let mut parent: Option<u32> = None;
    let last_index = path.elems.len().saturating_sub(1);
    for (index, elem) in path.elems.iter().enumerate() {
        if elem.name == "*" {
            if index != last_index {
                return Err(ResolveError::Wildcard {
                    message: "`*` is accepted only as the final element".to_string(),
                });
            }
            return Err(ResolveError::Wildcard {
                message: "wildcards are refused on this route".to_string(),
            });
        }
        let candidates = child_candidates(schema, parent);
        let mut matches: Vec<u32> = candidates
            .iter()
            .copied()
            .filter(|node| schema.name(*node) == Some(elem.name.as_str()))
            .collect();
        if parent.is_none()
            && let Some(origin) = &path.origin
        {
            matches.retain(|node| {
                schema
                    .module(*node)
                    .is_some_and(|module| module.name == *origin)
            });
        }
        let node = match matches.as_slice() {
            [] => {
                let suggestions = nearest(schema, &candidates, &elem.name);
                let keys = Vec::new();
                return Err(ResolveError::NotFound {
                    name: elem.name.clone(),
                    suggestions,
                    keys,
                });
            }
            [only] => *only,
            many => {
                let origins: Vec<String> = many
                    .iter()
                    .filter_map(|node| schema.module(*node).map(|module| module.name.clone()))
                    .collect();
                return Err(ResolveError::Ambiguous { origins });
            }
        };
        if parent.is_none() && resolved.origin.is_none() {
            resolved.origin = schema.module(node).map(|module| module.name.clone());
        }
        if schema.kind(node).is_some_and(NodeKind::is_operation) {
            return Err(ResolveError::NotData {
                name: elem.name.clone(),
            });
        }
        let key_ids = schema.key_ids(node);
        let is_list = schema.kind(node) == Some(NodeKind::List);
        if !is_list && !elem.keys.is_empty() {
            return Err(ResolveError::KeysNotAllowed {
                name: elem.name.clone(),
            });
        }
        let mut keys = Vec::new();
        if is_list {
            let declared: Vec<String> = key_ids
                .iter()
                .filter_map(|id| schema.name(*id).map(str::to_string))
                .collect();
            for supplied in &elem.keys {
                if !declared.contains(&supplied.key) {
                    return Err(ResolveError::UnknownKey {
                        key: supplied.key.clone(),
                        declared,
                    });
                }
            }
            let partial_ok = allow_partial_keys_at_end && index == last_index;
            for id in &key_ids {
                let Some(name) = schema.name(*id) else {
                    continue;
                };
                match elem.keys.iter().find(|key| key.key == name) {
                    Some(key) => keys.push(key.clone()),
                    None if partial_ok => {}
                    None => {
                        return Err(ResolveError::KeyRequired {
                            name: elem.name.clone(),
                            keys: declared,
                        });
                    }
                }
            }
        }
        resolved.elems.push(ResolvedElem { node, keys });
        parent = Some(node);
    }
    Ok(resolved)
}

/// Children of a node with choice and case nodes removed.
pub fn child_candidates(schema: &Schema, parent: Option<u32>) -> Vec<u32> {
    let mut out = Vec::new();
    match parent {
        None => {
            for root in &schema.roots {
                flatten(schema, *root, &mut out, 0);
            }
        }
        Some(node) => {
            for child in schema.children(node) {
                flatten(schema, child, &mut out, 0);
            }
        }
    }
    out
}

/// Finds one child by local name, passing through choice and case.
pub fn find_child(
    schema: &Schema,
    parent: Option<u32>,
    name: &str,
) -> Result<Option<u32>, ResolveError> {
    let candidates = child_candidates(schema, parent);
    let matches: Vec<u32> = candidates
        .into_iter()
        .filter(|node| schema.name(*node) == Some(name))
        .collect();
    match matches.as_slice() {
        [] => Ok(None),
        [only] => Ok(Some(*only)),
        many => {
            let origins: Vec<String> = many
                .iter()
                .filter_map(|node| schema.module(*node).map(|module| module.name.clone()))
                .collect();
            Err(ResolveError::Ambiguous { origins })
        }
    }
}

fn flatten(schema: &Schema, node: u32, out: &mut Vec<u32>, depth: u32) {
    if depth > 64 {
        return;
    }
    match schema.kind(node) {
        Some(NodeKind::Choice | NodeKind::Case) => {
            for child in schema.children(node) {
                flatten(schema, child, out, depth.saturating_add(1));
            }
        }
        _ => out.push(node),
    }
}

/// Up to three nearest names by edit distance.
pub fn nearest(schema: &Schema, candidates: &[u32], name: &str) -> Vec<String> {
    let mut scored: Vec<(usize, String)> = candidates
        .iter()
        .filter_map(|node| schema.name(*node))
        .map(|candidate| (edit_distance(candidate, name), candidate.to_string()))
        .collect();
    scored.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    scored.into_iter().take(3).map(|(_, name)| name).collect()
}

/// Levenshtein distance with a bounded row.
pub fn edit_distance(left: &str, right: &str) -> usize {
    let left_chars: Vec<char> = left.chars().take(128).collect();
    let right_chars: Vec<char> = right.chars().take(128).collect();
    if left_chars.is_empty() {
        return right_chars.len();
    }
    if right_chars.is_empty() {
        return left_chars.len();
    }
    let mut previous: Vec<usize> = (0..=right_chars.len()).collect();
    let mut current = vec![0usize; right_chars.len().saturating_add(1)];
    for (row, left_char) in left_chars.iter().enumerate() {
        if let Some(first) = current.first_mut() {
            *first = row.saturating_add(1);
        }
        for (column, right_char) in right_chars.iter().enumerate() {
            let substitution = previous
                .get(column)
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(usize::from(left_char != right_char));
            let insertion = current
                .get(column)
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            let deletion = previous
                .get(column.saturating_add(1))
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            if let Some(slot) = current.get_mut(column.saturating_add(1)) {
                *slot = substitution.min(insertion).min(deletion);
            }
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous.last().copied().unwrap_or(0)
}

/// Converts a path to an RFC 6901 pointer for error details.
pub fn pointer_of(path: &GnmiPath) -> String {
    let mut pointer = String::new();
    if let Some(origin) = &path.origin {
        pointer.push('/');
        pointer.push_str(&crate::json::escape_token(origin));
    }
    for elem in &path.elems {
        pointer.push('/');
        pointer.push_str(&crate::json::escape_token(&elem.name));
        for key in &elem.keys {
            pointer.push('/');
            pointer.push_str(&crate::json::escape_token(&key.key));
            pointer.push('/');
            pointer.push_str(&crate::json::escape_token(&key.value));
        }
    }
    pointer
}

/// Builds a map of key values for one element.
pub fn key_map(keys: &[KeyValue]) -> BTreeMap<String, String> {
    keys.iter()
        .map(|key| (key.key.clone(), key.value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{GnmiPath, KeyValue, PathElem, edit_distance, escape_key_value, parse_path};

    #[test]
    fn root_forms_are_empty() {
        for text in ["", "/"] {
            let path = parse_path(text);
            assert!(path.is_ok());
            assert_eq!(path.map(|path| path.elems.len()).unwrap_or(1), 0);
        }
    }

    #[test]
    fn keys_sort_in_canonical_rendering() {
        let path = GnmiPath {
            origin: Some("m".to_string()),
            elems: vec![PathElem {
                name: "list".to_string(),
                keys: vec![
                    KeyValue {
                        key: "b".to_string(),
                        value: "2".to_string(),
                    },
                    KeyValue {
                        key: "a".to_string(),
                        value: "1".to_string(),
                    },
                ],
            }],
        };
        assert_eq!(path.canonical(), "m:/list[a=1][b=2]");
    }

    #[test]
    fn trailing_slash_is_refused() {
        assert_eq!(
            parse_path("/a/").map_err(|error| error.class),
            Err("path_trailing_slash")
        );
    }

    #[test]
    fn duplicate_keys_are_refused() {
        assert_eq!(
            parse_path("/a[k=1][k=2]").map_err(|error| error.class),
            Err("path_duplicate_key")
        );
    }

    #[test]
    fn percent_escapes_decode_and_render() {
        let path = parse_path("/a[k=10%2F8]");
        assert!(path.is_ok());
        let decoded = path.map(|path| {
            path.elems
                .first()
                .and_then(|elem| elem.keys.first().map(|key| key.value.clone()))
        });
        assert_eq!(decoded.ok().flatten().as_deref(), Some("10/8"));
        assert_eq!(escape_key_value("10/8"), "10%2F8");
        // `=` and `:` are literal value bytes; only `%`, `/`, `[`, and `]`
        // need encoding. Round-tripping a key with `=` must not change it.
        assert_eq!(escape_key_value("a=b"), "a=b");
        let path = parse_path("/a[k=a=b]").expect("path");
        assert_eq!(
            path.elems
                .first()
                .and_then(|elem| elem.keys.first().map(|key| key.value.as_str())),
            Some("a=b")
        );
    }

    #[test]
    fn edit_distance_is_levenshtein() {
        assert_eq!(edit_distance("PORT_LIST", "PORT_LST"), 1);
    }
}
