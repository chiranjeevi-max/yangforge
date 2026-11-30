//! Validation finding cap tests.

// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::BTreeMap;
use yangforge_core::binding::BindingSet;
use yangforge_core::binding::manifest::{Binding, ConstraintSpec, FORMAT, KeySpec};
use yangforge_core::configdb::project;
use yangforge_core::validate::{FindingClass, MAX_FINDINGS, validate};
use yangforge_core::{CompileOptions, LoadUnit, compile};

#[test]
fn the_finding_cap_keeps_exact_totals() {
    let module = r#"
module cap {
  yang-version 1.1;
  namespace "urn:cap";
  prefix c;
  container cap {
    list ROWS {
      key "name";
      leaf name { type string; }
      leaf value { type uint8 { range "0..10"; } }
    }
  }
}
"#;
    let schema = match compile(
        &[LoadUnit {
            filename: "cap.yang".to_string(),
            text: module.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    };
    let binding = Binding {
        format: FORMAT.to_string(),
        module: "cap".to_string(),
        table: "ROWS".to_string(),
        schema_path: "/cap:cap/ROWS".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [("value".to_string(), "value".to_string())]
            .into_iter()
            .collect(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 10,
    };
    let bindings = BindingSet::new(vec![binding]).expect("bindings");
    let mut rows = String::new();
    let total = MAX_FINDINGS.saturating_add(5);
    for index in 0..total {
        if index > 0 {
            rows.push(',');
        }
        rows.push_str(&format!("\"r{index}\": {{\"value\": \"99\"}}"));
    }
    let text = format!("{{\"ROWS\": {{{rows}}}}}");
    let projected = project("cap.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(report.findings.len(), MAX_FINDINGS);
    assert!(report.truncated);
    assert_eq!(report.findings_total, total as u64);
    assert_eq!(report.summary.error, total as u64);
    assert_eq!(
        report.by_class.get(FindingClass::RangeViolation.as_str()),
        Some(&(total as u64))
    );
}
