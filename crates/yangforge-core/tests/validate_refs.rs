// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Unverifiable constraints, deviations, and the MAC probe.

use std::collections::BTreeMap;
use yangforge_core::binding::BindingSet;
use yangforge_core::binding::manifest::{
    Binding, ConstraintSpec, FORMAT, FieldKind, KeySpec, RefKind, RefSpec,
};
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
      must "name != 'bad'";
      leaf name { type string; }
      leaf text { type string { pattern '\p{L}+'; } }
      leaf limited { type string; must "deref(../name)"; }
      leaf deviated { type string; }
      leaf enabled { type boolean; }
      leaf detail {
        when "../enabled = 'true'";
        must "../enabled = 'true'";
        type string;
      }
      leaf level { type uint8; must "../level <= 10"; }
      container predicate {
        container item { leaf k { type string; } }
      }
      leaf numeric-test { type string; must "../predicate/item[k = 1]"; }
      leaf quoted-test { type string; must "../predicate/item[k = '1']"; }
      choice shape {
        case boxed {
          when "boolean(../enabled)";
          leaf width { type string; }
        }
      }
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
            ("enabled".to_string(), "enabled".to_string()),
            ("detail".to_string(), "detail".to_string()),
            ("level".to_string(), "level".to_string()),
            ("k".to_string(), "k".to_string()),
            ("numeric-test".to_string(), "numeric-test".to_string()),
            ("quoted-test".to_string(), "quoted-test".to_string()),
            ("width".to_string(), "width".to_string()),
        ]
        .into_iter()
        .collect(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 10,
    }
}

#[test]
fn xpath_numeric_predicates_coerce_node_values_and_quoted_predicates_do_not() {
    let schema = compile_probe();
    let bindings = BindingSet::new(vec![probe_binding()]).expect("bindings");
    let text = br#"{"ROWS": {
        "leading-zero": {"k": "01", "numeric-test": "x", "quoted-test": "x"},
        "decimal": {"k": " 1.0 ", "numeric-test": "x"},
        "exponent": {"k": "1e0", "numeric-test": "x"}
    }}"#;
    let projected = project("config_db.json", text, &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| (finding.class, finding.pointer.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (FindingClass::MustViolation, "/ROWS/exponent/numeric-test"),
            (
                FindingClass::MustViolation,
                "/ROWS/leading-zero/quoted-test"
            ),
        ],
        "{}",
        report.to_json()
    );
}

fn compile_leafref_probe() -> yangforge_core::Schema {
    let text = r#"
module refprobe {
  yang-version 1.1;
  namespace "urn:refprobe";
  prefix r;
  feature extra;
  container refprobe {
    list TARGETS {
      key "name";
      leaf name { type string; }
      leaf code { type string; }
      leaf rate { type decimal64 { fraction-digits 2; } }
    }
    list ALIASES {
      key "name";
      leaf name { type leafref { path "/r:refprobe/r:TARGETS/r:name"; } }
    }
    list SOURCES {
      key "name";
      leaf name { type string; }
      leaf target {
        type leafref { path "/r:refprobe/r:TARGETS/r:name"; }
      }
      leaf code {
        type leafref { path "/r:refprobe/r:TARGETS/r:code"; }
      }
      leaf rate { type leafref { path "/r:refprobe/r:TARGETS/r:rate"; } }
      leaf alias {
        type leafref { path "/r:refprobe/r:ALIASES/r:name"; }
      }
      leaf own-name { type leafref { path "../name"; } }
      leaf restricted-code {
        type leafref { path "/r:refprobe/r:TARGETS[r:name=current()/../name]/r:code"; }
      }
      leaf gated { if-feature extra; type string; }
      leaf identity { type string; }
    }
  }
}
"#;
    match compile(
        &[LoadUnit {
            filename: "refprobe.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    }
}

fn leafref_probe_binding(table: &str, list: &str, fields: &[(&str, &str)]) -> Binding {
    Binding {
        format: FORMAT.to_string(),
        module: "refprobe".to_string(),
        table: table.to_string(),
        schema_path: format!("/refprobe:refprobe/{list}"),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: fields
            .iter()
            .map(|(field, leaf)| ((*field).to_string(), (*leaf).to_string()))
            .collect(),
        constraints: BTreeMap::new(),
        refs: Vec::new(),
        rank: 10,
    }
}

#[test]
fn a_leafref_to_any_bound_table_is_checked() {
    let schema = compile_leafref_probe();
    let bindings = BindingSet::new(vec![
        leafref_probe_binding("TARGETS", "TARGETS", &[]),
        leafref_probe_binding("SOURCES", "SOURCES", &[("target", "target")]),
    ])
    .expect("bindings");
    let text = r#"{"TARGETS": {"t1": {}}, "SOURCES": {"s1": {"target": "missing"}}}"#;
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert!(
        report.findings().iter().any(|finding| {
            finding.class == FindingClass::BrokenLeafref && finding.pointer == "/SOURCES/s1/target"
        }),
        "{}",
        report.to_json()
    );
}

#[test]
fn a_leafref_uses_the_target_field_value() {
    let schema = compile_leafref_probe();
    let bindings = BindingSet::new(vec![
        leafref_probe_binding("TARGETS", "TARGETS", &[("mapped-code", "code")]),
        leafref_probe_binding("SOURCES", "SOURCES", &[("code", "code")]),
    ])
    .expect("bindings");
    let text = br#"{
        "TARGETS": {"row-a": {"mapped-code": "actual"}},
        "SOURCES": {"valid": {"code": "actual"}, "invalid": {"code": "row-a"}}
    }"#;
    let projected = project("config_db.json", text, &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| (finding.class, finding.pointer.as_str()))
            .collect::<Vec<_>>(),
        vec![(FindingClass::BrokenLeafref, "/SOURCES/invalid/code")],
        "{}",
        report.to_json()
    );
}

#[test]
fn a_decimal_leafref_compares_values_at_the_target_scale() {
    let schema = compile_leafref_probe();
    let bindings = BindingSet::new(vec![
        leafref_probe_binding("TARGETS", "TARGETS", &[("rate", "rate")]),
        leafref_probe_binding("SOURCES", "SOURCES", &[("rate", "rate")]),
    ])
    .expect("bindings");
    let text = br#"{
        "TARGETS": {"row-a": {"rate": "1.00"}},
        "SOURCES": {"valid": {"rate": "1"}, "invalid": {"rate": "1.01"}}
    }"#;
    let projected = project("config_db.json", text, &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| (finding.class, finding.pointer.as_str()))
            .collect::<Vec<_>>(),
        vec![(FindingClass::BrokenLeafref, "/SOURCES/invalid/rate")],
        "{}",
        report.to_json()
    );
}

#[test]
fn a_leafref_chain_requires_the_immediate_target() {
    let schema = compile_leafref_probe();
    let bindings = BindingSet::new(vec![
        leafref_probe_binding("TARGETS", "TARGETS", &[]),
        leafref_probe_binding("ALIASES", "ALIASES", &[]),
        leafref_probe_binding("SOURCES", "SOURCES", &[("alias", "alias")]),
    ])
    .expect("bindings");
    let text = br#"{
        "TARGETS": {"row-a": {}, "row-b": {}},
        "ALIASES": {"row-b": {}},
        "SOURCES": {"valid": {"alias": "row-b"}, "invalid": {"alias": "row-a"}}
    }"#;
    let projected = project("config_db.json", text, &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| (finding.class, finding.pointer.as_str()))
            .collect::<Vec<_>>(),
        vec![(FindingClass::BrokenLeafref, "/SOURCES/invalid/alias")],
        "{}",
        report.to_json()
    );
}

#[test]
fn a_relative_leafref_checks_the_current_row() {
    let schema = compile_leafref_probe();
    let bindings = BindingSet::new(vec![leafref_probe_binding(
        "SOURCES",
        "SOURCES",
        &[("own-name", "own-name")],
    )])
    .expect("bindings");
    let text =
        br#"{"SOURCES": {"valid": {"own-name": "valid"}, "invalid": {"own-name": "valid"}}}"#;
    let projected = project("config_db.json", text, &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| (finding.class, finding.pointer.as_str()))
            .collect::<Vec<_>>(),
        vec![(FindingClass::BrokenLeafref, "/SOURCES/invalid/own-name")],
        "{}",
        report.to_json()
    );
}

#[test]
fn a_predicated_leafref_reports_the_projection_limit() {
    let schema = compile_leafref_probe();
    let bindings = BindingSet::new(vec![
        leafref_probe_binding("TARGETS", "TARGETS", &[("code", "code")]),
        leafref_probe_binding(
            "SOURCES",
            "SOURCES",
            &[("restricted-code", "restricted-code")],
        ),
    ])
    .expect("bindings");
    let text = br#"{"TARGETS": {"other": {"code": "matched"}}, "SOURCES": {"source": {"restricted-code": "matched"}}}"#;
    let projected = project("config_db.json", text, &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| (finding.class, finding.pointer.as_str()))
            .collect::<Vec<_>>(),
        vec![(
            FindingClass::LeafrefUnverifiable,
            "/SOURCES/source/restricted-code"
        )],
        "{}",
        report.to_json()
    );
}

#[test]
fn manifest_references_use_projected_values_and_the_declared_shape() {
    let schema = compile_leafref_probe();
    let mut source = leafref_probe_binding(
        "SOURCES",
        "SOURCES",
        &[("gated", "gated"), ("identity", "identity")],
    );
    source.refs = ["gated", "identity"]
        .map(|leaf| RefSpec {
            leaf: leaf.to_string(),
            tables: vec!["TARGETS".to_string()],
            kind: RefKind::Identity,
        })
        .into();
    let bindings = BindingSet::new(vec![
        leafref_probe_binding("TARGETS", "TARGETS", &[]),
        source,
    ])
    .expect("bindings");
    let text = br#"{
        "TARGETS": {"actual": {}},
        "SOURCES": {"disabled": {"gated": "missing"}, "array": {"identity": ["missing"]}}
    }"#;
    let projected = project("config_db.json", text, &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| (finding.class, finding.pointer.as_str()))
            .collect::<Vec<_>>(),
        vec![(FindingClass::UnreferencedBinding, "/SOURCES/disabled/gated")],
        "{}",
        report.to_json()
    );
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

#[test]
fn a_container_must_above_and_inside_a_bound_list_is_evaluated() {
    let text = r#"
module container-probe {
  yang-version 1.1;
  namespace "urn:container-probe";
  prefix cp;
  container probe {
    must "ROWS/name = 'never'";
    list ROWS {
      key "name";
      leaf name { type string; }
      container sub {
        must "nested = '9100'";
        when "nested = '9100'";
        leaf nested { type string; }
      }
    }
  }
}
"#;
    let schema = match compile(
        &[LoadUnit {
            filename: "container-probe.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    };
    let binding = Binding {
        format: FORMAT.to_string(),
        module: "container-probe".to_string(),
        table: "ROWS".to_string(),
        schema_path: "/container-probe:probe/ROWS".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [("nested".to_string(), "nested".to_string())]
            .into_iter()
            .collect(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 10,
    };
    let bindings = BindingSet::new(vec![binding]).expect("bindings");
    let text = r#"{"ROWS": {"r1": {"nested": "9000"}}}"#;
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    let messages: Vec<(&str, String)> = report
        .findings()
        .iter()
        .filter(|finding| finding.class == FindingClass::MustViolation)
        .map(|finding| {
            (
                finding.schema_path.as_deref().unwrap_or(""),
                finding.message.clone(),
            )
        })
        .collect();
    assert!(
        messages.iter().any(|(path, message)| {
            *path == "/cp:probe" && message.contains("ROWS/name = 'never'")
        }),
        "the container above the list must be evaluated: {}",
        report.to_json()
    );
    assert!(
        messages.iter().any(|(path, message)| {
            path.ends_with("/ROWS/sub") && message.contains("nested = '9100'")
        }),
        "the container inside the list must be evaluated: {}",
        report.to_json()
    );
    assert!(
        report.findings().iter().any(|finding| {
            finding.class == FindingClass::WhenViolation
                && finding
                    .schema_path
                    .as_deref()
                    .is_some_and(|path| path.ends_with("/ROWS/sub"))
        }),
        "a container when inside the list must be evaluated: {}",
        report.to_json()
    );
    assert_eq!(report.summary.error, 3, "{}", report.to_json());
}

#[test]
fn a_container_must_above_a_bound_list_is_not_skipped_without_one_below() {
    let text = r#"
module above-probe {
  yang-version 1.1;
  namespace "urn:above-probe";
  prefix ap;
  container probe {
    must "ROWS/name = 'never'";
    list ROWS {
      key "name";
      leaf name { type string; }
      leaf text { type string; }
    }
  }
}
"#;
    let schema = match compile(
        &[LoadUnit {
            filename: "above-probe.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    };
    let binding = Binding {
        format: FORMAT.to_string(),
        module: "above-probe".to_string(),
        table: "ROWS".to_string(),
        schema_path: "/above-probe:probe/ROWS".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [("text".to_string(), "text".to_string())]
            .into_iter()
            .collect(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 10,
    };
    let bindings = BindingSet::new(vec![binding]).expect("bindings");
    let text = r#"{"ROWS": {"r1": {"text": "x"}}}"#;
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    assert!(
        report.findings().iter().any(|finding| {
            finding.class == FindingClass::MustViolation
                && finding.schema_path.as_deref() == Some("/ap:probe")
        }),
        "the container above the list must be evaluated without a constrained container below it: {}",
        report.to_json()
    );
    assert_eq!(report.summary.error, 1, "{}", report.to_json());
}

#[test]
fn a_constraint_on_an_absent_container_is_not_evaluated_at_the_row() {
    let text = r#"
module absent-probe {
  yang-version 1.1;
  namespace "urn:absent-probe";
  prefix ab;
  container probe {
    list ROWS {
      key "name";
      leaf name { type string; }
      leaf text { type string; }
      container sub {
        must "nested = '9100'";
        when "nested = '9100'";
        leaf nested { type string; }
      }
    }
  }
}
"#;
    let schema = match compile(
        &[LoadUnit {
            filename: "absent-probe.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    };
    let binding = Binding {
        format: FORMAT.to_string(),
        module: "absent-probe".to_string(),
        table: "ROWS".to_string(),
        schema_path: "/absent-probe:probe/ROWS".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [
            ("text".to_string(), "text".to_string()),
            ("nested".to_string(), "nested".to_string()),
        ]
        .into_iter()
        .collect(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 10,
    };
    let bindings = BindingSet::new(vec![binding]).expect("bindings");

    let absent_text = r#"{"ROWS": {"r1": {"text": "x"}}}"#;
    let absent =
        project("config_db.json", absent_text.as_bytes(), &bindings).expect("project absent");
    let absent_report = validate(&schema, &bindings, &absent, false);
    assert!(
        absent_report.findings().is_empty(),
        "an absent optional container carries no constraint to evaluate: {}",
        absent_report.to_json()
    );
    assert_eq!(
        absent_report.summary.error,
        0,
        "{}",
        absent_report.to_json()
    );

    let present_text = r#"{"ROWS": {"r1": {"nested": "9000"}}}"#;
    let present =
        project("config_db.json", present_text.as_bytes(), &bindings).expect("project present");
    let present_report = validate(&schema, &bindings, &present, false);
    let sub_findings: Vec<(FindingClass, String)> = present_report
        .findings()
        .iter()
        .filter(|finding| {
            finding
                .schema_path
                .as_deref()
                .is_some_and(|path| path.ends_with("/ROWS/sub"))
        })
        .map(|finding| (finding.class, finding.message.clone()))
        .collect();
    assert_eq!(
        sub_findings,
        vec![
            (
                FindingClass::MustViolation,
                "must `nested = '9100'` is false".to_string()
            ),
            (
                FindingClass::WhenViolation,
                "when `nested = '9100'` is false".to_string()
            ),
        ],
        "a present container still evaluates its own constraints: {}",
        present_report.to_json()
    );
    assert_eq!(
        present_report.summary.error,
        2,
        "{}",
        present_report.to_json()
    );
}

#[test]
fn an_above_list_container_constraint_is_reported_once_for_its_instance() {
    let text = r#"
module above-rows {
  yang-version 1.1;
  namespace "urn:above-rows";
  prefix ar;
  container probe {
    must "ROWS/name = 'never'";
    list ROWS {
      key "name";
      leaf name { type string; }
      container sub {
        must "nested = '9100'";
        leaf nested { type string; }
      }
    }
    list EXTRA {
      key "name";
      leaf name { type string; }
    }
  }
}
"#;
    let schema = match compile(
        &[LoadUnit {
            filename: "above-rows.yang".to_string(),
            text: text.to_string(),
        }],
        &CompileOptions::default(),
    ) {
        Ok(compiled) => compiled.schema,
        Err(error) => panic!("compile: {error}"),
    };
    let rows = Binding {
        format: FORMAT.to_string(),
        module: "above-rows".to_string(),
        table: "ROWS".to_string(),
        schema_path: "/above-rows:probe/ROWS".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: [("nested".to_string(), "nested".to_string())]
            .into_iter()
            .collect(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 10,
    };
    let extra = Binding {
        format: FORMAT.to_string(),
        module: "above-rows".to_string(),
        table: "EXTRA".to_string(),
        schema_path: "/above-rows:probe/EXTRA".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: BTreeMap::new(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: Vec::new(),
        rank: 11,
    };
    let bindings = BindingSet::new(vec![rows, extra]).expect("bindings");
    let text = r#"{
        "ROWS": {
            "r1": {"nested": "9000"},
            "r2": {"nested": "9000"},
            "r3": {"nested": "9000"}
        },
        "EXTRA": {"e1": {}}
    }"#;
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);

    let above: Vec<&str> = report
        .findings()
        .iter()
        .filter(|finding| finding.message.contains("ROWS/name = 'never'"))
        .map(|finding| finding.schema_path.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(
        above,
        vec!["/ar:probe"],
        "one container instance carries one finding: {}",
        report.to_json()
    );
    let below: Vec<&str> = report
        .findings()
        .iter()
        .filter(|finding| finding.message.contains("nested = '9100'"))
        .map(|finding| finding.key.as_str())
        .collect();
    assert_eq!(
        below,
        vec!["r1", "r2", "r3"],
        "a container inside the list is still reported per row: {}",
        report.to_json()
    );
    assert_eq!(report.summary.error, 4, "{}", report.to_json());
}

#[test]
fn supported_must_and_when_are_evaluated_and_unsupported_ancestors_are_reported() {
    let schema = compile_probe();
    let bindings = BindingSet::new(vec![probe_binding()]).expect("bindings");
    let text =
        r#"{"ROWS": {"r1": {"enabled": "false", "detail": "x", "level": "20", "width": "w"}}}"#;
    let projected = project("config_db.json", text.as_bytes(), &bindings).expect("project");
    let report = validate(&schema, &bindings, &projected, false);
    let classes: Vec<(FindingClass, String)> = report
        .findings()
        .iter()
        .map(|finding| (finding.class, finding.pointer.clone()))
        .collect();

    assert!(
        classes.contains(&(FindingClass::WhenViolation, "/ROWS/r1/detail".to_string())),
        "{}",
        report.to_json()
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::MustViolation
                && finding.pointer == "/ROWS/r1/detail"),
        "{}",
        report.to_json()
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::MustViolation
                && finding.pointer == "/ROWS/r1/level"),
        "{}",
        report.to_json()
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.class == FindingClass::XPathUnsupported
                && finding.pointer == "/ROWS/r1/width"),
        "{}",
        report.to_json()
    );
    assert_eq!(report.summary.error, 3, "{}", report.to_json());

    let list_text = r#"{"ROWS": {"bad": {"enabled": "true", "detail": "x", "level": "5"}}}"#;
    let list_projected =
        project("config_db.json", list_text.as_bytes(), &bindings).expect("project");
    let list_report = validate(&schema, &bindings, &list_projected, false);
    assert!(
        list_report.findings().iter().any(|finding| {
            finding.class == FindingClass::MustViolation && finding.pointer == "/ROWS/bad"
        }),
        "{}",
        list_report.to_json()
    );

    let ok_text = r#"{"ROWS": {"r2": {"enabled": "true", "detail": "x", "level": "5"}}}"#;
    let ok_projected = project("config_db.json", ok_text.as_bytes(), &bindings).expect("project");
    let ok_report = validate(&schema, &bindings, &ok_projected, false);
    assert!(
        !ok_report.findings().iter().any(|finding| matches!(
            finding.class,
            FindingClass::MustViolation | FindingClass::WhenViolation
        )),
        "{}",
        ok_report.to_json()
    );
}
