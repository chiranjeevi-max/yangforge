//! Exports a projected instance as canonical config_db JSON.

use crate::instance::tree::Instance;
use crate::instance::value::FieldValue;
use crate::json::writer::string as json_string;

/// Renders canonical config_db JSON with sorted tables, keys, and fields.
///
/// Table, row, and field names are JSON member names, not RFC 6901 reference
/// tokens: they are JSON-escaped here and never pointer-escaped.
pub fn to_json(instance: &Instance) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    let tables: Vec<&String> = instance.tables.keys().collect();
    for (table_index, table_name) in tables.iter().enumerate() {
        let Some(table) = instance.tables.get(*table_name) else {
            continue;
        };
        out.push_str(&format!("  {}: {{\n", json_string(table_name)));
        let keys: Vec<&String> = table.rows.keys().collect();
        for (row_index, key) in keys.iter().enumerate() {
            let Some(row) = table.rows.get(*key) else {
                continue;
            };
            out.push_str(&format!("    {}: {{\n", json_string(key)));
            let fields: Vec<&String> = row.fields.keys().collect();
            for (field_index, field) in fields.iter().enumerate() {
                let Some(value) = row.fields.get(*field) else {
                    continue;
                };
                out.push_str(&format!("      {}: ", json_string(field)));
                match value {
                    FieldValue::Scalar(text) => {
                        out.push_str(&json_string(text));
                    }
                    FieldValue::Array(items) => {
                        out.push('[');
                        for (index, item) in items.iter().enumerate() {
                            if index > 0 {
                                out.push_str(", ");
                            }
                            out.push_str(&json_string(item));
                        }
                        out.push(']');
                    }
                }
                if field_index.saturating_add(1) < fields.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("    }");
            if row_index.saturating_add(1) < keys.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  }");
        if table_index.saturating_add(1) < tables.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");
    out
}
