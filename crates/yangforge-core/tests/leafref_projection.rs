//! Reference checks for the flattened config_db projection.

#![allow(clippy::expect_used)]

use std::collections::BTreeMap;
use std::fmt::Write;
use yangforge_core::binding::manifest::{Binding, BindingSet, FORMAT, KeySpec, RefKind, RefSpec};
use yangforge_core::configdb::project;
use yangforge_core::validate::{FindingClass, ValidationReport, validate};
use yangforge_core::{CompileOptions, LoadUnit, compile};

const MODULE: &str = r#"
module projection {
  yang-version 1.1;
  namespace "urn:projection";
  prefix p;
  container config {
    list parents {
      key "name";
      leaf name { type string; }
      leaf label { type string; default "default"; }
      leaf label-ref { type leafref { path "../label"; } }
      leaf pattern-target { type string { pattern '\p{L}+'; } }
      leaf pattern-ref { type leafref { path "../pattern-target"; } }
      leaf-list labels { type string; default "label-default"; }
      leaf-list aliases { type leafref { path "../labels"; } }
      leaf-list rates { type decimal64 { fraction-digits 2; } }
      leaf-list rate-refs { type leafref { path "../rates"; } }
      list children {
        key "child";
        leaf child { type string; }
        leaf parent-ref { type leafref { path "../../name"; } }
        leaf self-ref { type leafref { path "../child"; } }
      }
    }
    list sources {
      key "scope name";
      leaf scope { type string; }
      leaf name { type string; }
      leaf target { type leafref { path "/p:config/p:parents/p:name"; } }
      leaf label-ref { type leafref { path "/p:config/p:parents/p:label"; } }
      leaf rate-ref { type leafref { path "/p:config/p:rate-keys/p:name"; } }
      leaf scalar { type string; }
      leaf-list members { type string; }
    }
    list rate-keys {
      key "name";
      leaf name { type decimal64 { fraction-digits 2; } }
    }
  }
}
"#;

fn binding(table: &str, path: &str, keys: &[&str], fields: &[(&str, &str)]) -> Binding {
    Binding {
        format: FORMAT.to_string(),
        module: "projection".to_string(),
        table: table.to_string(),
        schema_path: format!("/p:config/{path}"),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: keys.iter().map(|key| (*key).to_string()).collect(),
            defaults: BTreeMap::new(),
        },
        fields: fields
            .iter()
            .map(|&(field, leaf)| (field.to_string(), leaf.to_string()))
            .collect(),
        constraints: BTreeMap::new(),
        refs: Vec::new(),
        rank: 0,
    }
}

fn report(bindings: Vec<Binding>, json: &[u8]) -> ValidationReport {
    report_with_module(MODULE, bindings, json)
}

fn report_with_module(module: &str, bindings: Vec<Binding>, json: &[u8]) -> ValidationReport {
    let schema = compile(
        &[LoadUnit {
            filename: "projection.yang".to_string(),
            text: module.to_string(),
        }],
        &CompileOptions::default(),
    )
    .expect("compile")
    .schema;
    let bindings = BindingSet::new(bindings).expect("bindings");
    let projected = project("config_db.json", json, &bindings).expect("project");
    validate(&schema, &bindings, &projected, false)
}

fn findings(report: &ValidationReport) -> Vec<(FindingClass, &str)> {
    report
        .findings()
        .iter()
        .map(|finding| (finding.class, finding.pointer.as_str()))
        .collect()
}

#[test]
fn a_present_defaulted_leaf_is_checkable() {
    let report = report(
        vec![binding(
            "PARENTS",
            "parents",
            &["name"],
            &[("label", "label"), ("ref", "label-ref")],
        )],
        br#"{"PARENTS": {
            "missing": {"ref": "default"},
            "mismatch": {"label": "explicit", "ref": "default"},
            "match": {"label": "explicit", "ref": "explicit"}
        }}"#,
    );
    assert_eq!(
        findings(&report),
        vec![
            (FindingClass::BrokenLeafref, "/PARENTS/mismatch/ref"),
            (FindingClass::LeafrefUnverifiable, "/PARENTS/missing/ref"),
        ]
    );
}

#[test]
fn a_global_reference_can_match_an_explicit_target_despite_an_omitted_default() {
    let report = report(
        vec![
            binding("PARENTS", "parents", &["name"], &[("label", "label")]),
            binding(
                "SOURCES",
                "sources",
                &["scope", "name"],
                &[("ref", "label-ref")],
            ),
        ],
        br#"{"PARENTS":{"explicit":{"label":"present"},"omitted":{}},
             "SOURCES":{"s|matched":{"ref":"present"},"s|unknown":{"ref":"default"}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![(FindingClass::LeafrefUnverifiable, "/SOURCES/s|unknown/ref")]
    );
}

#[test]
fn an_empty_leaf_list_leaves_its_default_unverifiable() {
    let report = report(
        vec![binding(
            "PARENTS",
            "parents",
            &["name"],
            &[("labels", "labels"), ("aliases", "aliases")],
        )],
        br#"{"PARENTS":{"empty":{"labels":[],"aliases":["label-default"]}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![(
            FindingClass::LeafrefUnverifiable,
            "/PARENTS/empty/aliases/0"
        )]
    );
}

#[test]
fn same_row_resolution_uses_each_tables_own_mapping() {
    let report = report(
        vec![
            binding(
                "A",
                "parents",
                &["name"],
                &[("a_label", "label"), ("ref", "label-ref")],
            ),
            binding(
                "B",
                "parents",
                &["name"],
                &[("b_label", "label"), ("ref", "label-ref")],
            ),
            binding(
                "SOURCES",
                "sources",
                &["scope", "name"],
                &[("ref", "label-ref")],
            ),
        ],
        br#"{"A":{"a":{"a_label":"actual","ref":"wrong"}},
             "B":{"b":{"b_label":"actual","ref":"actual"}},
             "SOURCES":{"scope|row":{"ref":"actual"}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![
            (FindingClass::BrokenLeafref, "/A/a/ref"),
            (FindingClass::LeafrefUnverifiable, "/SOURCES/scope|row/ref"),
        ]
    );
}

#[test]
fn ambiguous_field_mappings_stay_unverifiable() {
    let report = report(
        vec![binding(
            "PARENTS",
            "parents",
            &["name"],
            &[
                ("label-a", "label"),
                ("label-b", "label"),
                ("ref", "label-ref"),
            ],
        )],
        br#"{"PARENTS":{"p":{"label-a":"x","label-b":"y","ref":"x"}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![(FindingClass::LeafrefUnverifiable, "/PARENTS/p/ref")]
    );
}

#[test]
fn a_reference_to_an_outer_list_needs_parent_identity() {
    let report = report(
        vec![
            binding("PARENTS", "parents", &["name"], &[]),
            binding(
                "CHILDREN",
                "parents/children",
                &["child"],
                &[("parent", "parent-ref"), ("self", "self-ref")],
            ),
        ],
        br#"{"PARENTS":{"p":{}},"CHILDREN":{"c":{"parent":"p","self":"c"}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![(FindingClass::LeafrefUnverifiable, "/CHILDREN/c/parent")]
    );
}

#[test]
fn a_malformed_row_name_does_not_supply_a_target_key_leaf() {
    let report = report(
        vec![
            binding("PARENTS", "parents", &["name"], &[]),
            binding(
                "SOURCES",
                "sources",
                &["scope", "name"],
                &[("ref", "target")],
            ),
        ],
        br#"{"PARENTS":{"bad|key":{}},"SOURCES":{"scope|row":{"ref":"bad|key"}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![
            (FindingClass::KeyShape, "/PARENTS/bad|key"),
            (FindingClass::BrokenLeafref, "/SOURCES/scope|row/ref"),
        ]
    );
}

#[test]
fn overlapping_manifest_references_share_the_required_leafref_check() {
    let mut source = binding(
        "SOURCES",
        "sources",
        &["scope", "name"],
        &[
            ("rate", "rate-ref"),
            ("text", "target"),
            ("other", "rate-ref"),
        ],
    );
    source.refs = [
        ("rate", "RATES", RefKind::Identity),
        ("text", "PARENTS", RefKind::Member),
        ("other", "PARENTS", RefKind::Identity),
    ]
    .into_iter()
    .map(|(leaf, table, kind)| RefSpec {
        leaf: leaf.to_string(),
        tables: vec![table.to_string()],
        kind,
    })
    .collect();
    let report = report(
        vec![binding("PARENTS", "parents", &["name"], &[]), binding("RATES", "rate-keys", &["name"], &[]), source],
        br#"{"PARENTS":{"p":{}},"RATES":{"1.00":{}},"SOURCES":{"s|row":{"rate":"1","text":"missing","other":"1"}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![
            (FindingClass::UnreferencedBinding, "/SOURCES/s|row/other"),
            (FindingClass::BrokenLeafref, "/SOURCES/s|row/text"),
        ]
    );
}

#[test]
fn reference_findings_name_the_submitted_row_and_escaped_field() {
    let mut source = binding(
        "SOURCES",
        "sources",
        &["scope", "name"],
        &[
            ("direct/~", "target"),
            ("scalar/~", "scalar"),
            ("members/~", "members"),
        ],
    );
    source
        .key
        .defaults
        .insert("scope".to_string(), "default".to_string());
    source.refs = [
        ("scalar/~", RefKind::Identity),
        ("members/~", RefKind::Member),
    ]
    .into_iter()
    .map(|(leaf, kind)| RefSpec {
        leaf: leaf.to_string(),
        tables: vec!["PARENTS".to_string()],
        kind,
    })
    .collect();
    let report = report(
        vec![binding("PARENTS", "parents", &["name"], &[]), source],
        br#"{"PARENTS":{"p":{}},"SOURCES":{"row/~":{"direct/~":"missing","scalar/~":"missing","members/~":["missing"]}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![
            (FindingClass::BrokenLeafref, "/SOURCES/row~1~0/direct~1~0"),
            (
                FindingClass::UnreferencedBinding,
                "/SOURCES/row~1~0/members~1~0/0"
            ),
            (
                FindingClass::UnreferencedBinding,
                "/SOURCES/row~1~0/scalar~1~0"
            ),
        ]
    );
    assert!(
        report
            .findings()
            .iter()
            .all(|finding| finding.key == "default|row/~")
    );
}

#[test]
fn a_direct_leafref_still_reports_its_inherited_unsupported_pattern() {
    let report = report(
        vec![binding(
            "PARENTS",
            "parents",
            &["name"],
            &[
                ("pattern-target", "pattern-target"),
                ("pattern-ref", "pattern-ref"),
            ],
        )],
        br#"{"PARENTS":{"p":{"pattern-target":"abc","pattern-ref":"abc"}}}"#,
    );
    assert_eq!(
        findings(&report),
        vec![
            (FindingClass::PatternUnsupported, "/PARENTS/p/pattern-ref"),
            (
                FindingClass::PatternUnsupported,
                "/PARENTS/p/pattern-target"
            ),
        ]
    );
}

#[test]
fn large_leaf_lists_compare_in_their_own_row_and_value_type() {
    let labels: Vec<String> = (0..8192).map(|index| format!("label-{index}")).collect();
    let rates: Vec<String> = (0..8192).map(|index| format!("{index}.00")).collect();
    let rate_refs: Vec<String> = (0..8192).map(|index| index.to_string()).collect();
    let json = serde_json::to_vec(&serde_json::json!({"PARENTS": {
        "first": {"labels": labels, "aliases": labels, "rates": rates, "rate-refs": rate_refs},
        "second": {"labels": ["other"], "aliases": ["label-0"], "rates": ["0.10"], "rate-refs": ["0"]},
    }})).expect("serialize fixture");
    let report = report(
        vec![binding(
            "PARENTS",
            "parents",
            &["name"],
            &[
                ("labels", "labels"),
                ("aliases", "aliases"),
                ("rates", "rates"),
                ("rate-refs", "rate-refs"),
            ],
        )],
        &json,
    );
    assert_eq!(
        findings(&report),
        vec![
            (FindingClass::BrokenLeafref, "/PARENTS/second/aliases/0"),
            (FindingClass::BrokenLeafref, "/PARENTS/second/rate-refs/0"),
        ]
    );
}

#[test]
fn many_leafrefs_resolve_their_mapped_target_fields() {
    let mut leaves = String::new();
    let mut refs = String::new();
    let mut target = BTreeMap::new();
    let mut source = BTreeMap::new();
    let target_fields: Vec<_> = (0..512)
        .map(|index| (format!("mapped-{index}"), format!("leaf-{index}")))
        .collect();
    let source_fields: Vec<_> = (0..512).map(|index| format!("ref-{index}")).collect();
    for ((field, leaf), reference) in target_fields.iter().zip(&source_fields) {
        write!(&mut leaves, "leaf {leaf} {{ type string; }}").expect("write schema");
        write!(
            &mut refs,
            "leaf {reference} {{ type leafref {{ path \"/p:config/p:target/p:{leaf}\"; }} }}"
        )
        .expect("write schema");
        target.insert(field.as_str(), leaf.as_str());
        source.insert(reference.as_str(), leaf.as_str());
    }
    source.insert("ref-511", "missing");
    let module = format!(
        r#"
module projection {{
  yang-version 1.1;
  namespace "urn:projection";
  prefix p;
  container config {{
    list target {{ key "name"; leaf name {{ type string; }} {leaves} }}
    list source {{ key "name"; leaf name {{ type string; }} {refs} }}
  }}
}}
"#
    );
    let json =
        serde_json::to_vec(&serde_json::json!({"TARGET": {"t": target}, "SOURCE": {"s": source}}))
            .expect("serialize fixture");
    let target_fields: Vec<_> = target_fields
        .iter()
        .map(|(field, leaf)| (field.as_str(), leaf.as_str()))
        .collect();
    let source_fields: Vec<_> = source_fields
        .iter()
        .map(|leaf| (leaf.as_str(), leaf.as_str()))
        .collect();
    let report = report_with_module(
        &module,
        vec![
            binding("TARGET", "target", &["name"], &target_fields),
            binding("SOURCE", "source", &["name"], &source_fields),
        ],
        &json,
    );
    assert_eq!(
        findings(&report),
        vec![(FindingClass::BrokenLeafref, "/SOURCE/s/ref-511")]
    );
}

#[test]
fn member_findings_locate_each_submitted_value() {
    let mut source = binding(
        "SOURCES",
        "sources",
        &["scope", "name"],
        &[("ports/~", "members")],
    );
    source.refs.push(RefSpec {
        leaf: "ports/~".into(),
        tables: vec!["PARENTS".into()],
        kind: RefKind::Member,
    });
    let report = report(
        vec![binding("PARENTS", "parents", &["name"], &[]), source],
        br#"{
  "SOURCES": {
    "s|t": {"ports/~": [
      "Ethernet404",
      "Ethernet405"
    ]}
  }
}"#,
    );
    let locations = report
        .findings()
        .iter()
        .map(|f| (f.pointer.as_str(), f.line, f.column, f.excerpt.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        locations,
        [
            ("/SOURCES/s|t/ports~1~0/0", 4, 7, r#""Ethernet404""#),
            ("/SOURCES/s|t/ports~1~0/1", 5, 7, r#""Ethernet405""#)
        ]
    );
}

#[test]
fn list_type_errors_locate_the_invalid_member_before_and_after_projection() {
    for invalid in [r#""bad""#, "42"] {
        let input = format!(
            r#"{{"PARENTS":{{"r":{{"rates":["1.20",
  {invalid}]}}}}}}"#
        );
        let report = report(
            vec![binding(
                "PARENTS",
                "parents",
                &["name"],
                &[("rates", "rates")],
            )],
            input.as_bytes(),
        );
        assert_eq!(report.findings().len(), 1);
        let finding = report.findings().first().expect("type error");
        assert_eq!(finding.pointer, "/PARENTS/r/rates/1");
        assert_eq!((finding.line, finding.column), (2, 3));
        assert_eq!(finding.excerpt, invalid);
    }
}
