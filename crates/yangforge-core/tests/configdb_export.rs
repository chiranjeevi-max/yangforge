// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! config_db export: JSON member names, not RFC 6901 pointer tokens.

use std::collections::BTreeMap;
use yangforge_core::Span;
use yangforge_core::binding::{BindingSet, RefKind};
use yangforge_core::configdb::export;
use yangforge_core::configdb::import::{bound_tables, is_member_reference};
use yangforge_core::instance::{FieldValue, Instance, Row, Table};

fn row(fields: &[(&str, &str)]) -> Row {
    let mut values = BTreeMap::new();
    for (name, value) in fields {
        values.insert(
            (*name).to_string(),
            FieldValue::Scalar((*value).to_string()),
        );
    }
    Row {
        key_text: String::new(),
        normalized: BTreeMap::new(),
        pointer: String::new(),
        fields: values,
        field_spans: BTreeMap::new(),
        span: Span::new(0, 0, 1, 1),
    }
}

#[test]
fn import_helpers_remain_public() {
    assert!(bound_tables(&BindingSet::default()).is_empty());
    assert!(is_member_reference(RefKind::Member));
    assert!(!is_member_reference(RefKind::Identity));
}

#[test]
fn export_emits_valid_json_for_member_names_that_are_not_pointers() {
    let mut instance = Instance::new();
    let mut table = Table {
        name: "P\"ORT".to_string(),
        rows: BTreeMap::new(),
    };
    for key in ["Eth/0", "Eth\"0", "Eth\\0", "Eth~1"] {
        table.rows.insert(
            key.to_string(),
            row(&[("speed/\"1~1\"", "1000"), ("alias", "e0")]),
        );
    }
    instance.tables.insert(table.name.clone(), table);

    let text = export::to_json(&instance);
    let parsed: serde_json::Value = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("export is not valid JSON ({error}): {text}"));
    let table = parsed
        .get("P\"ORT")
        .unwrap_or_else(|| panic!("the table name is a JSON member, not a pointer: {text}"));
    for key in ["Eth/0", "Eth\"0", "Eth\\0", "Eth~1"] {
        let row = table
            .get(key)
            .unwrap_or_else(|| panic!("row `{key}` is missing: {text}"));
        assert_eq!(row.get("speed/\"1~1\""), Some(&serde_json::json!("1000")));
        assert_eq!(row.get("alias"), Some(&serde_json::json!("e0")));
    }
    assert!(
        !text.contains("Eth~10") && !text.contains("Eth~01"),
        "a JSON member name must not be pointer-escaped: {text}"
    );
}
