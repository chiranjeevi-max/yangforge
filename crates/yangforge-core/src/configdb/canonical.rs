//! Canonical ordering of projected rows and fields.

use crate::instance::tree::Instance;

/// Sorted table names.
pub fn table_order(instance: &Instance) -> Vec<String> {
    instance.tables.keys().cloned().collect()
}

/// Sorted row keys in one table.
pub fn row_order(instance: &Instance, table: &str) -> Vec<String> {
    instance
        .tables
        .get(table)
        .map(|table| table.rows.keys().cloned().collect())
        .unwrap_or_default()
}

/// Sorted field names in one row.
pub fn field_order(instance: &Instance, table: &str, key: &str) -> Vec<String> {
    instance
        .row(table, key)
        .map(|row| row.fields.keys().cloned().collect())
        .unwrap_or_default()
}
