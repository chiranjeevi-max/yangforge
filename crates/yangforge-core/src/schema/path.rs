//! Schema node identifiers and leafref paths.

use crate::syntax::statement::{is_identifier, is_identifier_ref};

/// One `prefix:name` segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Prefix as written, when present.
    pub prefix: Option<String>,
    /// Local name.
    pub name: String,
}

/// A parsed schema node identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaNodeId {
    /// Whether the identifier started with `/`.
    pub absolute: bool,
    /// Segments in order.
    pub segments: Vec<Segment>,
}

/// One leafref path step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeafrefStep {
    /// `..`
    Parent,
    /// A child step with optional key predicates.
    Child {
        /// Prefix as written.
        prefix: Option<String>,
        /// Local name.
        name: String,
        /// Equality predicates, in source order.
        predicates: Vec<Predicate>,
    },
}

/// One `[key = current()/../name]` predicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Predicate {
    /// Key leaf name.
    pub key: String,
    /// The `current()` path, starting after `current()/`.
    pub current: Vec<Segment>,
}

/// A parsed leafref path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafrefPath {
    /// Whether the path starts with `/`.
    pub absolute: bool,
    /// Steps in order.
    pub steps: Vec<LeafrefStep>,
}

/// The instance context that constrains a resolved leafref path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeafrefScope {
    Global,
    WithinList(u32),
    Contextual,
}

/// The immediate schema target, independent of the inherited value type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResolvedLeafref {
    pub target: u32,
    pub scope: LeafrefScope,
    pub required: bool,
}

/// A direct reference or dependency targets from unresolved union alternatives.
#[derive(Debug, Clone)]
pub(crate) enum Leafrefs {
    Direct(ResolvedLeafref),
    Union(Box<[ResolvedLeafref]>),
}

/// Why a path did not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    /// Byte offset in the source.
    pub offset: usize,
    /// Human-readable reason.
    pub message: String,
}

/// Parses a schema node identifier.
pub fn parse_schema_node_id(text: &str) -> Result<SchemaNodeId, PathError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(PathError {
            offset: 0,
            message: "empty schema node identifier".to_string(),
        });
    }
    let absolute = text.starts_with('/');
    let body = if absolute {
        text.get(1..).unwrap_or("")
    } else {
        text
    };
    if body.is_empty() {
        return Err(PathError {
            offset: 0,
            message: "schema node identifier has no segments".to_string(),
        });
    }
    let mut segments = Vec::new();
    let mut offset = usize::from(absolute);
    for part in body.split('/') {
        if part.is_empty() {
            return Err(PathError {
                offset,
                message: "empty path segment".to_string(),
            });
        }
        let segment = parse_segment(part, offset)?;
        offset = offset.saturating_add(part.len()).saturating_add(1);
        segments.push(segment);
    }
    Ok(SchemaNodeId { absolute, segments })
}

/// Parses a leafref path.
pub fn parse_leafref_path(text: &str) -> Result<LeafrefPath, PathError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(PathError {
            offset: 0,
            message: "empty leafref path".to_string(),
        });
    }
    let absolute = text.starts_with('/');
    let body = if absolute {
        text.get(1..).unwrap_or("")
    } else {
        text
    };
    let mut steps = Vec::new();
    let mut offset = usize::from(absolute);
    for part in split_steps(body) {
        if part.is_empty() {
            return Err(PathError {
                offset,
                message: "empty path segment".to_string(),
            });
        }
        if part == ".." {
            steps.push(LeafrefStep::Parent);
            offset = offset.saturating_add(3);
            continue;
        }
        let (name_part, predicates) = split_predicates(part, offset)?;
        let segment = parse_segment(name_part, offset)?;
        steps.push(LeafrefStep::Child {
            prefix: segment.prefix,
            name: segment.name,
            predicates,
        });
        offset = offset.saturating_add(part.len()).saturating_add(1);
    }
    if steps.is_empty() {
        return Err(PathError {
            offset: 0,
            message: "leafref path has no steps".to_string(),
        });
    }
    Ok(LeafrefPath { absolute, steps })
}

fn parse_segment(text: &str, offset: usize) -> Result<Segment, PathError> {
    let mut parts = text.split(':');
    let Some(first) = parts.next() else {
        return Err(PathError {
            offset,
            message: "empty segment".to_string(),
        });
    };
    let second = parts.next();
    if parts.next().is_some() {
        return Err(PathError {
            offset,
            message: "a segment has at most one colon".to_string(),
        });
    }
    let (prefix, name) = match second {
        Some(name) => (Some(first.to_string()), name),
        None => (None, first),
    };
    if !is_identifier(name)
        || prefix
            .as_deref()
            .is_some_and(|prefix| !is_identifier(prefix))
    {
        return Err(PathError {
            offset,
            message: format!("`{text}` is not a schema node identifier"),
        });
    }
    Ok(Segment {
        prefix,
        name: name.to_string(),
    })
}

fn split_steps(body: &str) -> Vec<&str> {
    let mut steps = Vec::new();
    let mut start = 0usize;
    let mut depth = 0u32;
    for (index, ch) in body.char_indices() {
        match ch {
            '[' => depth = depth.saturating_add(1),
            ']' => depth = depth.saturating_sub(1),
            '/' if depth == 0 => {
                if let Some(step) = body.get(start..index) {
                    steps.push(step);
                }
                start = index.saturating_add(1);
            }
            _ => {}
        }
    }
    if let Some(step) = body.get(start..) {
        steps.push(step);
    }
    steps
}

fn split_predicates(part: &str, offset: usize) -> Result<(&str, Vec<Predicate>), PathError> {
    let Some(open) = part.find('[') else {
        return Ok((part, Vec::new()));
    };
    let name = part.get(..open).unwrap_or("");
    let mut predicates = Vec::new();
    let mut rest = part.get(open..).unwrap_or("");
    let mut consumed = open;
    while let Some(stripped) = rest.strip_prefix('[') {
        let Some(close) = stripped.find(']') else {
            return Err(PathError {
                offset: offset.saturating_add(consumed),
                message: "unclosed predicate".to_string(),
            });
        };
        let predicate = stripped.get(..close).unwrap_or("");
        predicates.push(parse_predicate(predicate, offset.saturating_add(consumed))?);
        rest = stripped.get(close.saturating_add(1)..).unwrap_or("");
        consumed = consumed.saturating_add(close).saturating_add(2);
    }
    if !rest.is_empty() {
        return Err(PathError {
            offset: offset.saturating_add(consumed),
            message: "text after a predicate".to_string(),
        });
    }
    Ok((name, predicates))
}

fn parse_predicate(text: &str, offset: usize) -> Result<Predicate, PathError> {
    let Some((key, value)) = text.split_once('=') else {
        return Err(PathError {
            offset,
            message: "a predicate must be `[key = current()/../name]`".to_string(),
        });
    };
    let key = key.trim();
    if !is_identifier_ref(key) {
        return Err(PathError {
            offset,
            message: "predicate key is not an identifier".to_string(),
        });
    }
    let value = value.trim();
    let Some(path) = value.strip_prefix("current()") else {
        return Err(PathError {
            offset,
            message: "only `current()/...` predicate values are supported".to_string(),
        });
    };
    let path = path.strip_prefix('/').unwrap_or("");
    let mut segments = Vec::new();
    for part in path.split('/') {
        if part.is_empty() {
            continue;
        }
        if part == ".." {
            // Parent steps are legal in a current() path; the predicate's
            // value is not used to select the schema target.
            continue;
        }
        segments.push(parse_segment(part, offset)?);
    }
    Ok(Predicate {
        key: key.to_string(),
        current: segments,
    })
}

#[cfg(test)]
mod tests {
    use super::{LeafrefStep, parse_leafref_path, parse_schema_node_id};

    #[test]
    fn absolute_schema_node_ids_keep_their_prefixes() {
        let path = parse_schema_node_id("/sonic-port:sonic-port/PORT/PORT_LIST");
        assert!(path.is_ok());
        let Ok(path) = path else { return };
        assert!(path.absolute);
        assert_eq!(path.segments.len(), 3);
        assert_eq!(
            path.segments.first().and_then(|s| s.prefix.as_deref()),
            Some("sonic-port")
        );
        assert_eq!(
            path.segments.last().map(|s| s.name.as_str()),
            Some("PORT_LIST")
        );
    }

    #[test]
    fn relative_schema_node_ids_are_allowed() {
        let path = parse_schema_node_id("state/name");
        assert!(path.is_ok());
        let Ok(path) = path else { return };
        assert!(!path.absolute);
    }

    #[test]
    fn leafref_paths_keep_parent_steps_and_predicates() {
        let path = parse_leafref_path("../../port[port_name=current()/../port]/port_name");
        assert!(path.is_ok());
        let Ok(path) = path else { return };
        assert_eq!(path.steps.len(), 4);
        assert_eq!(path.steps.first(), Some(&LeafrefStep::Parent));
        let Some(LeafrefStep::Child { predicates, .. }) = path.steps.get(2) else {
            return;
        };
        assert_eq!(predicates.len(), 1);
        assert_eq!(
            predicates.first().map(|p| p.key.as_str()),
            Some("port_name")
        );
    }

    #[test]
    fn absolute_leafref_paths_parse() {
        let path = parse_leafref_path("/if:interfaces/interface/name");
        assert!(path.is_ok());
        let Ok(path) = path else { return };
        assert!(path.absolute);
        assert_eq!(path.steps.len(), 3);
    }

    #[test]
    fn malformed_paths_are_refused() {
        assert!(parse_schema_node_id("").is_err());
        assert!(parse_schema_node_id("/").is_err());
        assert!(parse_schema_node_id("a//b").is_err());
        assert!(parse_schema_node_id("a:b:c").is_err());
        assert!(parse_leafref_path("a[b=1]").is_err());
        assert!(parse_leafref_path("a[b=current()/../c").is_err());
    }
}
