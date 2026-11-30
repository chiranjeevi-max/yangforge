// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Unverifiable constraints, deviations, and the MAC probe.

use std::collections::BTreeMap;
use yangforge_core::binding::BindingSet;
use yangforge_core::binding::manifest::{Binding, ConstraintSpec, FORMAT, FieldKind, KeySpec};
use yangforge_core::configdb::project;
use yangforge_core::validate::{FindingClass, validate};
use yangforge_core::{CompileOptions, LoadUnit, compile};

fn compile_probe() -> yangforge_core::Schema {
    let text = r#"
module probe {
  yang-version 1.1;
  namespace "urn:probe";
  prefix p;
  container probe {
    list ROWS {
      key "name";
      leaf name { type string; }
      leaf text { type string { pattern '\p{L}+'; } }
      leaf limited { type string; must "deref(../name)"; }
      leaf deviated { type string; }
    }
  }
  deviation "/p:probe/p:ROWS/p:deviated" { deviate not-supported; }
}
"#;
    match compile(
        &[LoadUnit {
            filename: "probe.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    }
}

fn probe_binding() -> Binding {
    Binding {
        format: FORMAT.to_string(),
        module: "probe".to_string(),
        table: "ROWS".to_string(),
        schema_path: "/probe:probe/ROWS".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [
            ("text".to_string(), "text".to_string()),
            ("limited".to_string(), "limited".to_string()),
            ("deviated".to_string(), "deviated".to_string()),
        ]
        .into_iter()
        .collect(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 10,
    }
}

#[test]
fn unsupported_patterns_and_xpath_and_deviations_are_unverifiable() {
    let schema = compile_probe();
    let bindings = BindingSet::new(vec![probe_binding()]).expect("bindings");
    let text = r#"{"ROWS": {"r1": {"text": "abc", "limited": "x", "deviated": "y"}}}"#;
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::PatternUnsupported
                && finding.pointer == "/ROWS/r1/text"),
        "{}",
        report.to_json()
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::XPathUnsupported
                && finding.pointer == "/ROWS/r1/limited"),
        "{}",
        report.to_json()
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::DeviationUnapplied
                && finding.pointer == "/ROWS/r1/deviated"),
        "{}",
        report.to_json()
    );
    assert_eq!(report.summary.error, 0);
    assert!(report.summary.unverifiable >= 3);
}

#[test]
fn a_mac_constraint_reports_the_group_bit_and_canonical_form() {
    let text = r#"
module mac-probe {
  yang-version 1.1;
  namespace "urn:mac-probe";
  prefix m;
  container mac-probe {
    list MAC_PROBE_LIST {
      key "name";
      leaf name { type string; }
      leaf address { type string; }
    }
  }
}
"#;
    let schema = match compile(
        &[LoadUnit {
            filename: "mac-probe.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    };
    let binding = Binding {
        format: FORMAT.to_string(),
        module: "mac-probe".to_string(),
        table: "MAC_PROBE".to_string(),
        schema_path: "/mac-probe:mac-probe/MAC_PROBE_LIST".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [("address".to_string(), "address".to_string())]
            .into_iter()
            .collect(),
        constraints: [(
            "address".to_string(),
            ConstraintSpec {
                range: None,
                pattern: None,
                kind: Some(FieldKind::Mac),
                canonical: true,
                unicast: true,
            },
        )]
        .into_iter()
        .collect(),
        refs: Vec::new(),
        rank: 10,
    };
    let bindings = BindingSet::new(vec![binding]).expect("bindings");
    let text = r#"{"MAC_PROBE": {"bad": {"address": "01:00:5e:00:00:01"}}}"#;
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::InvalidMac
                && finding.pointer == "/MAC_PROBE/bad/address")
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::NoncanonicalValue)
    );
}
