//! SONiC-specific snapshot rules that are not expressible as a manifest
//! constraint.

use crate::configdb::Projected;
use crate::instance::value::FieldValue;
use crate::validate::findings::{FindingBuilder, FindingClass, Findings};

pub(super) fn validate_vlan_conflicts(projected: &Projected, findings: &mut Findings, text: &str) {
    let Some(table) = projected.instance.table("VLAN") else {
        return;
    };
    let mut by_id: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for row in table.rows.values() {
        let Some(vlanid) = row.fields.get("vlanid").and_then(FieldValue::scalar) else {
            continue;
        };
        if let Some(first) = by_id.insert(vlanid.to_string(), row.key_text.clone()) {
            findings.push(
                FindingBuilder {
                    class: FindingClass::ValueConflict,
                    severity: None,
                    pointer: row.pointer.clone(),
                    table: "VLAN",
                    key: &row.key_text,
                    field: Some("vlanid"),
                    value: Some(vlanid.to_string()),
                    schema_path: None,
                    module: None,
                    span: row.field_spans.get("vlanid").copied().unwrap_or(row.span),
                    message: format!("VLAN id {vlanid} is also used by `{first}`"),
                    source: None,
                }
                .build(text),
            );
        }
        let name_number = row
            .key_text
            .strip_prefix("Vlan")
            .and_then(|digits| digits.parse::<u32>().ok());
        if let Some(number) = name_number
            && number.to_string() != vlanid
        {
            findings.push(
                FindingBuilder {
                    class: FindingClass::ValueConflict,
                    severity: None,
                    pointer: row.pointer.clone(),
                    table: "VLAN",
                    key: &row.key_text,
                    field: Some("vlanid"),
                    value: Some(vlanid.to_string()),
                    schema_path: None,
                    module: None,
                    span: row.span,
                    message: format!("key `{}` and vlanid `{vlanid}` disagree", row.key_text),
                    source: None,
                }
                .build(text),
            );
        }
    }
}
