//! Projects config_db JSON into the canonical instance tree.

use crate::binding::{Binding, BindingSet, RefKind};
use crate::instance::tree::{Instance, Row, Table};
use crate::instance::value::FieldValue;
use crate::json::{JsonDoc, JsonError, JsonKind, JsonValue, escape_token, join_pointer, parse};
use crate::limits::MAX_CONFIG_DB_ROWS;
use crate::span::Span;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

/// Why a table or row could not be projected exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectionKind {
    /// The key has more tokens than the manifest's key leaves.
    KeyShape,
    /// A key leaf has no token and no default.
    MissingKey,
    /// Two rows normalise to one key.
    DuplicateKey,
    /// A value is not a string or an array of strings.
    InvalidType,
    /// The table has no binding.
    UnmappedTable,
    /// The field is not mapped by the manifest.
    UnknownField,
}

impl ProjectionKind {
    /// Issues that leave a row without its identity or a submitted value.
    pub const LOSSY: [Self; 4] = [
        Self::KeyShape,
        Self::MissingKey,
        Self::DuplicateKey,
        Self::InvalidType,
    ];

    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeyShape => "key_shape",
            Self::MissingKey => "missing_key",
            Self::DuplicateKey => "duplicate_key",
            Self::InvalidType => "invalid_type",
            Self::UnmappedTable => "unmapped_table",
            Self::UnknownField => "unknown_field",
        }
    }
}

/// One projection issue with its exact pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionIssue {
    /// Failure class.
    pub kind: ProjectionKind,
    /// Table name.
    pub table: String,
    /// Row key as written.
    pub key: String,
    /// Field name, when the issue is a field.
    pub field: Option<String>,
    /// RFC 6901 pointer.
    pub pointer: String,
    /// Location.
    pub span: Span,
    /// Human-readable reason.
    pub message: String,
}

/// Counts that describe what was projected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Tables present in the document.
    pub tables_total: u32,
    /// Tables with a binding.
    pub tables_mapped: u32,
    /// Rows seen.
    pub rows: u32,
    /// Rows with a normalised key.
    pub rows_validated: u32,
    /// Rows skipped because the key shape was wrong.
    pub rows_skipped: u32,
    /// Fields with no manifest mapping.
    pub fields_unmapped: u32,
}

/// A projected snapshot.
#[derive(Debug, Clone)]
pub struct Projected {
    /// The parsed document.
    pub doc: JsonDoc,
    /// The projected tree.
    pub instance: Instance,
    /// Projection issues in document order.
    pub issues: Vec<ProjectionIssue>,
    /// Coverage counts.
    pub coverage: Coverage,
}

/// A snapshot that cannot satisfy the requested projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotError {
    /// Stable class.
    pub class: &'static str,
    /// RFC 6901 pointer.
    pub pointer: String,
    /// Location.
    pub span: Span,
    /// Human-readable reason.
    pub message: String,
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {} at `{}` line {} column {}",
            self.class, self.message, self.pointer, self.span.line, self.span.column
        )
    }
}

impl std::error::Error for SnapshotError {}

/// Projects a snapshot for consumers that cannot represent missing input.
/// Validation and diagnostic imports use [`project`] to retain every issue.
pub fn project_instance(
    source: &str,
    bytes: &[u8],
    bindings: &BindingSet,
) -> Result<Instance, SnapshotError> {
    project(source, bytes, bindings)?.into_instance()
}

/// Parses and projects one config_db document.
pub fn project(
    source: &str,
    bytes: &[u8],
    bindings: &BindingSet,
) -> Result<Projected, SnapshotError> {
    project_document(parse(source, bytes).map_err(snapshot_json_error)?, bindings)
}

/// Projects a parsed snapshot while preserving its original member spans.
pub fn project_document(doc: JsonDoc, bindings: &BindingSet) -> Result<Projected, SnapshotError> {
    let mut instance = Instance::new();
    let mut issues = Vec::new();
    let mut coverage = Coverage::default();
    let Some(members) = doc.root.as_object() else {
        return Err(SnapshotError {
            class: "invalid_type",
            pointer: String::new(),
            span: doc.root.span,
            message: "config_db root must be an object".to_string(),
        });
    };
    let rows = members
        .iter()
        .filter_map(|member| member.value.as_object())
        .map(|rows| u64::try_from(rows.len()).unwrap_or(u64::MAX))
        .fold(0u64, u64::saturating_add);
    if let Some(error) = row_limit_error(rows, doc.root.span) {
        return Err(error);
    }
    for member in members {
        coverage.tables_total = coverage.tables_total.saturating_add(1);
        let table_pointer = format!("/{}", crate::json::escape_token(&member.name));
        let Some(rows) = member.value.as_object() else {
            issues.push(ProjectionIssue {
                kind: ProjectionKind::InvalidType,
                table: member.name.clone(),
                key: String::new(),
                field: None,
                pointer: table_pointer,
                span: member.value.span,
                message: "table value must be an object".to_string(),
            });
            continue;
        };
        let binding = bindings.get(&member.name);
        if binding.is_some() {
            coverage.tables_mapped = coverage.tables_mapped.saturating_add(1);
        } else {
            issues.push(ProjectionIssue {
                kind: ProjectionKind::UnmappedTable,
                table: member.name.clone(),
                key: String::new(),
                field: None,
                pointer: table_pointer.clone(),
                span: member.value.span,
                message: format!("table `{}` has no binding", member.name),
            });
        }
        let mut table = Table {
            name: member.name.clone(),
            rows: BTreeMap::new(),
        };
        for row_member in rows {
            coverage.rows = coverage.rows.saturating_add(1);
            let row_pointer = format!(
                "{table_pointer}/{}",
                crate::json::escape_token(&row_member.name)
            );
            let Some(fields) = row_member.value.as_object() else {
                issues.push(ProjectionIssue {
                    kind: ProjectionKind::InvalidType,
                    table: member.name.clone(),
                    key: row_member.name.clone(),
                    field: None,
                    pointer: row_pointer,
                    span: row_member.value.span,
                    message: "row value must be an object".to_string(),
                });
                continue;
            };
            let (normalized, key_text) = match binding {
                Some(binding) => match normalize_key(binding, &row_member.name) {
                    Ok((normalized, key_text)) => {
                        coverage.rows_validated = coverage.rows_validated.saturating_add(1);
                        (normalized, key_text)
                    }
                    Err(issue) => {
                        coverage.rows_skipped = coverage.rows_skipped.saturating_add(1);
                        issues.push(ProjectionIssue {
                            kind: issue.0,
                            table: member.name.clone(),
                            key: row_member.name.clone(),
                            field: issue.1,
                            pointer: row_pointer.clone(),
                            span: row_member.name_span,
                            message: issue.2,
                        });
                        (BTreeMap::new(), row_member.name.clone())
                    }
                },
                None => (BTreeMap::new(), row_member.name.clone()),
            };
            let mut projected_fields = BTreeMap::new();
            let mut field_spans = BTreeMap::new();
            'fields: for field in fields {
                let field_pointer =
                    format!("{row_pointer}/{}", crate::json::escape_token(&field.name));
                let value = match &field.value.kind {
                    JsonKind::String(text) => FieldValue::Scalar(text.clone()),
                    JsonKind::Array(items) => {
                        let mut values = Vec::new();
                        for (index, item) in items.iter().enumerate() {
                            let Some(text) = item.as_str() else {
                                issues.push(ProjectionIssue {
                                    kind: ProjectionKind::InvalidType,
                                    table: member.name.clone(),
                                    key: key_text.clone(),
                                    field: Some(field.name.clone()),
                                    pointer: format!("{field_pointer}/{index}"),
                                    span: item.span,
                                    message: "array elements must be strings".to_string(),
                                });
                                continue 'fields;
                            };
                            values.push(text.to_string());
                        }
                        FieldValue::Array(values)
                    }
                    _ => {
                        issues.push(ProjectionIssue {
                            kind: ProjectionKind::InvalidType,
                            table: member.name.clone(),
                            key: key_text.clone(),
                            field: Some(field.name.clone()),
                            pointer: field_pointer,
                            span: field.value.span,
                            message: format!(
                                "config_db values must be strings, found {}",
                                field.value.type_name()
                            ),
                        });
                        continue;
                    }
                };
                if let Some(binding) = binding
                    && !binding.fields.contains_key(&field.name)
                    && !binding.key.leaves.contains(&field.name)
                {
                    coverage.fields_unmapped = coverage.fields_unmapped.saturating_add(1);
                    issues.push(ProjectionIssue {
                        kind: ProjectionKind::UnknownField,
                        table: member.name.clone(),
                        key: key_text.clone(),
                        field: Some(field.name.clone()),
                        pointer: field_pointer,
                        span: field.name_span,
                        message: format!("field `{}` is not mapped by the manifest", field.name),
                    });
                }
                projected_fields.insert(field.name.clone(), value);
                field_spans.insert(field.name.clone(), field.value.span);
            }
            let row = Row {
                key_text: key_text.clone(),
                normalized,
                pointer: row_pointer,
                fields: projected_fields,
                field_spans,
                span: row_member.value.span,
            };
            if let Some(existing) = table.rows.get(&key_text) {
                let first = existing.pointer.clone();
                issues.push(ProjectionIssue {
                    kind: ProjectionKind::DuplicateKey,
                    table: member.name.clone(),
                    key: key_text,
                    field: None,
                    pointer: row.pointer,
                    span: row.span,
                    message: format!("row normalises to the key of `{first}`"),
                });
            } else {
                table.rows.insert(key_text, row);
            }
        }
        instance.tables.insert(member.name.clone(), table);
    }
    Ok(Projected {
        doc,
        instance,
        issues,
        coverage,
    })
}

type KeyResult =
    Result<(BTreeMap<String, String>, String), (ProjectionKind, Option<String>, String)>;

fn normalize_key(binding: &Binding, key: &str) -> KeyResult {
    let tokens: Vec<&str> = key.split(&binding.key.separator).collect();
    if tokens.len() > binding.key.leaves.len() {
        return Err((
            ProjectionKind::KeyShape,
            None,
            format!(
                "key has {} tokens; `{}` declares {} leaves",
                tokens.len(),
                binding.table,
                binding.key.leaves.len()
            ),
        ));
    }
    let offset = binding.key.leaves.len().saturating_sub(tokens.len());
    let mut normalized = BTreeMap::new();
    for (index, leaf) in binding.key.leaves.iter().enumerate() {
        let value = if index >= offset {
            tokens.get(index.saturating_sub(offset)).copied()
        } else {
            binding.key.defaults.get(leaf).map(String::as_str)
        };
        match value {
            Some(value) => {
                normalized.insert(leaf.clone(), value.to_string());
            }
            None => {
                return Err((
                    ProjectionKind::MissingKey,
                    Some(leaf.clone()),
                    format!("key leaf `{leaf}` has no token and no default"),
                ));
            }
        }
    }
    let canonical = binding
        .key
        .leaves
        .iter()
        .filter_map(|leaf| normalized.get(leaf))
        .cloned()
        .collect::<Vec<_>>()
        .join(&binding.key.separator);
    Ok((normalized, canonical))
}

fn row_limit_error(rows: u64, span: Span) -> Option<SnapshotError> {
    (rows > MAX_CONFIG_DB_ROWS).then(|| SnapshotError {
        class: "limit_exceeded",
        pointer: "/".to_string(),
        span,
        message: format!("{rows} rows exceed the {MAX_CONFIG_DB_ROWS}-row limit"),
    })
}

fn snapshot_json_error(error: JsonError) -> SnapshotError {
    SnapshotError {
        class: error.code.as_str(),
        pointer: error.pointer,
        span: error.span,
        message: error.message,
    }
}

/// Builds a pointer for a field below a row.
pub fn field_pointer(table: &str, key: &str, field: &str) -> String {
    join_pointer(&[table.to_string(), key.to_string(), field.to_string()])
}

pub(crate) struct FieldSource<'a> {
    pointer: String,
    span: Span,
    members: &'a [JsonValue],
}

impl Projected {
    /// Return the instance only if every row identity and field value survived projection.
    pub fn into_instance(self) -> Result<Instance, SnapshotError> {
        if let Some(issue) = self
            .issues
            .into_iter()
            .find(|issue| ProjectionKind::LOSSY.contains(&issue.kind))
        {
            return Err(SnapshotError {
                class: issue.kind.as_str(),
                pointer: issue.pointer,
                span: issue.span,
                message: issue.message,
            });
        }
        Ok(self.instance)
    }

    pub(crate) fn field_source(&self, row: &Row, field: &str) -> FieldSource<'_> {
        let span = row.field_spans.get(field).copied().unwrap_or(row.span);
        let members = match row.fields.get(field) {
            Some(FieldValue::Array(_)) => self.array_at(span.offset).unwrap_or_default(),
            _ => &[],
        };
        FieldSource {
            pointer: format!("{}/{}", row.pointer, escape_token(field)),
            span,
            members,
        }
    }

    // Object members are in source order. Follow the offset through table,
    // row and field without copying every member span into the instance.
    fn array_at(&self, offset: u32) -> Option<&[JsonValue]> {
        let mut value = &self.doc.root;
        while value.span.offset != offset {
            let fields = value.as_object()?;
            let end = fields.partition_point(|field| field.value.span.offset <= offset);
            value = &fields.get(end.checked_sub(1)?)?.value;
        }
        value.as_array()
    }
}

impl FieldSource<'_> {
    pub(crate) fn at(&self, index: usize) -> (Cow<'_, str>, Span) {
        match self.members.get(index) {
            Some(item) => (Cow::Owned(format!("{}/{index}", self.pointer)), item.span),
            None => (Cow::Borrowed(&self.pointer), self.span),
        }
    }
}

/// Whether a reference is an array.
pub fn is_member_reference(kind: RefKind) -> bool {
    kind == RefKind::Member
}

/// Every table that has a binding.
pub fn bound_tables(bindings: &BindingSet) -> Vec<&str> {
    bindings.bindings.keys().map(String::as_str).collect()
}

#[cfg(test)]
mod tests {
    use super::row_limit_error;
    use crate::limits::MAX_CONFIG_DB_ROWS;
    use crate::span::Span;

    #[test]
    fn the_row_budget_is_refused_before_projection() {
        assert!(row_limit_error(MAX_CONFIG_DB_ROWS, Span::new(0, 1, 1, 1)).is_none());
        let error =
            row_limit_error(MAX_CONFIG_DB_ROWS + 1, Span::new(0, 1, 1, 1)).expect("limit error");
        assert_eq!(error.class, "limit_exceeded");
        assert!(error.message.contains("200001"), "{}", error.message);
    }
}
