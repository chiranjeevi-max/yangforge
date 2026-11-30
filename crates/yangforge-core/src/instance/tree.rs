//! The projected instance tree shared by the validator and the diff engine.

use crate::instance::value::FieldValue;
use crate::span::Span;
use std::collections::BTreeMap;

/// One projected row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Key as written in config_db.
    pub key_text: String,
    /// Key leaf to normalized value.
    pub normalized: BTreeMap<String, String>,
    /// RFC 6901 pointer to the row object.
    pub pointer: String,
    /// Fields in config_db spelling.
    pub fields: BTreeMap<String, FieldValue>,
    /// Span of each field value.
    pub field_spans: BTreeMap<String, Span>,
    /// Span of the row object.
    pub span: Span,
}

/// One projected table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// Table name.
    pub name: String,
    /// Rows keyed by normalized key text.
    pub rows: BTreeMap<String, Row>,
}

/// A whole projected snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// Tables by name.
    pub tables: BTreeMap<String, Table>,
}

impl Instance {
    /// An empty instance.
    pub fn new() -> Self {
        Self {
            tables: BTreeMap::new(),
        }
    }

    /// A table by name.
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.get(name)
    }

    /// A row by table and normalized key.
    pub fn row(&self, table: &str, key: &str) -> Option<&Row> {
        self.tables.get(table)?.rows.get(key)
    }

    /// A field value.
    pub fn field(&self, table: &str, key: &str, field: &str) -> Option<&FieldValue> {
        self.row(table, key)?.fields.get(field)
    }
}

impl Default for Instance {
    fn default() -> Self {
        Self::new()
    }
}
