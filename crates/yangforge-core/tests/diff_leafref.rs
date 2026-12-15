// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Diff edges declared by YANG leafrefs, in addition to manifest references.

use std::sync::OnceLock;
use yangforge_core::binding::manifest::{FORMAT, KeySpec, RefKind, RefSpec};
use yangforge_core::binding::{Binding, BindingSet, builtin};
use yangforge_core::diff::{OpKind, PlanError, diff};
use yangforge_core::{CompileOptions, LoadUnit, Schema, compile};

fn schema() -> &'static Schema {
    static SCHEMA: OnceLock<Schema> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/yang");
        let mut units = Vec::new();
        for directory in ["real", "sonic"] {
            let path = format!("{root}/{directory}");
            let mut entries: Vec<_> = std::fs::read_dir(&path)
                .expect("fixture directory")
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "yang")
                })
                .collect();
            entries.sort();
            for entry in entries {
                let name = entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .expect("file name");
                let text = std::fs::read_to_string(&entry).expect("fixture");
                units.push(LoadUnit {
                    filename: name.to_string(),
                    text,
                });
            }
        }
        compile(&units, &CompileOptions::default())
            .expect("schema compile")
            .schema
    })
}

fn bindings() -> BindingSet {
    BindingSet::new(builtin()).expect("bindings")
}

fn plan(before: &str, after: &str) -> Result<yangforge_core::Plan, PlanError> {
    diff(before.as_bytes(), after.as_bytes(), &bindings(), schema())
}

const REFERENCED_PORT: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}},
  "BGP_NEIGHBOR": {
    "default|10.0.0.1": {"asn": "65001", "local_addr": "Ethernet0"}
  }
}"#;

const REFERRER_ONLY: &str = r#"{
  "BGP_NEIGHBOR": {
    "default|10.0.0.1": {"asn": "65001", "local_addr": "Ethernet0"}
  }
}"#;

#[test]
fn a_port_delete_is_blocked_while_a_yang_leafref_names_it() {
    let error = plan(REFERENCED_PORT, REFERRER_ONLY).expect_err("delete must be blocked");
    let PlanError::DeleteWhileReferenced { target, referrers } = error else {
        panic!("expected delete_while_referenced, got {error:?}");
    };
    assert_eq!(target, "delete:PORT:Ethernet0");
    assert!(
        referrers
            .iter()
            .any(|pointer| pointer == "/BGP_NEIGHBOR/default|10.0.0.1"),
        "{referrers:?}"
    );
}

#[test]
fn a_yang_leafref_orders_the_create_of_its_target() {
    let plan = plan("{}", REFERENCED_PORT).expect("plan");
    assert!(plan.applicable);
    let port = plan
        .ops
        .iter()
        .position(|operation| operation.table == "PORT")
        .expect("port");
    let neighbor = plan
        .ops
        .iter()
        .position(|operation| operation.table == "BGP_NEIGHBOR")
        .expect("neighbor");
    assert!(port < neighbor);
    assert!(plan.edges.iter().any(|edge| {
        edge.to == "create:BGP_NEIGHBOR:default|10.0.0.1" && edge.from == "create:PORT:Ethernet0"
    }));
}

#[test]
fn a_yang_leafref_deletes_the_referrer_before_its_target() {
    let plan = plan(REFERENCED_PORT, "{}").expect("plan");
    let neighbor = plan
        .ops
        .iter()
        .position(|operation| operation.table == "BGP_NEIGHBOR")
        .expect("neighbor");
    let port = plan
        .ops
        .iter()
        .position(|operation| operation.table == "PORT")
        .expect("port");
    assert!(neighbor < port);
    assert!(plan.ops.iter().any(|operation| {
        operation.table == "PORT"
            && operation.kind == OpKind::Delete
            && operation
                .reason
                .as_deref()
                .is_some_and(|reason| reason.contains("Ethernet0"))
    }));
}

fn imported_leafref_plan(field: &str) -> Result<yangforge_core::Plan, PlanError> {
    let units = [
        LoadUnit {
            filename: "dependency.yang".to_string(),
            text: r#"
module dependency {
  yang-version 1.1;
  namespace "urn:dependency";
  prefix declared;
  container root { list targets { key "name"; leaf name { type string; } } }
}
"#
            .to_string(),
        },
        LoadUnit {
            filename: "referrer.yang".to_string(),
            text: r#"
module referrer {
  yang-version 1.1;
  namespace "urn:referrer";
  prefix rf;
  import dependency { prefix alias; }
  container root {
    list sources {
      key "name";
      leaf name { type string; }
      leaf direct { type leafref { path "/alias:root/alias:targets/alias:name"; } }
      leaf member {
        type union {
          type leafref { path "/alias:root/alias:targets/alias:name"; }
          type uint32;
        }
      }
      leaf optional {
        type leafref { path "/alias:root/alias:targets/alias:name"; require-instance false; }
      }
    }
  }
}
"#
            .to_string(),
        },
    ];
    let schema = compile(&units, &CompileOptions::default())
        .expect("schema")
        .schema;
    let binding = |table: &str, module: &str, list: &str, fields: &[&str]| Binding {
        format: FORMAT.to_string(),
        module: module.to_string(),
        table: table.to_string(),
        schema_path: format!("/{module}:root/{list}"),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: Default::default(),
        },
        fields: fields
            .iter()
            .map(|name| (name.to_string(), name.to_string()))
            .collect(),
        constraints: Default::default(),
        refs: Vec::new(),
        rank: 10,
    };
    let bindings = BindingSet::new(vec![
        binding("TARGETS", "dependency", "targets", &[]),
        binding("SOURCES", "referrer", "sources", &[field]),
    ])
    .expect("bindings");
    let source = format!(r#""SOURCES": {{"from": {{"{field}": "row-a"}}}}"#);
    let before = format!(r#"{{"TARGETS": {{"row-a": {{}}}}, {source}}}"#);
    let after = format!(r#"{{{source}}}"#);
    diff(before.as_bytes(), after.as_bytes(), &bindings, &schema)
}

#[test]
fn a_direct_leafref_blocks_deleting_its_target() {
    assert!(
        matches!(imported_leafref_plan("direct"), Err(PlanError::DeleteWhileReferenced { target, .. }) if target == "delete:TARGETS:row-a")
    );
}

#[test]
fn a_union_leafref_resolves_the_import_alias_before_planning() {
    assert!(
        matches!(imported_leafref_plan("member"), Err(PlanError::DeleteWhileReferenced { target, .. }) if target == "delete:TARGETS:row-a")
    );
}

#[test]
fn an_optional_leafref_allows_deleting_its_target() {
    assert!(
        imported_leafref_plan("optional")
            .expect("optional leafref")
            .applicable
    );
}

fn graph_plan(before: &str, after: &str) -> Result<yangforge_core::Plan, PlanError> {
    graph_plan_with_refs(before, after, Vec::new())
}

fn graph_plan_with_refs(
    before: &str,
    after: &str,
    refs: Vec<RefSpec>,
) -> Result<yangforge_core::Plan, PlanError> {
    let schema = compile(
        &[LoadUnit {
            filename: "graph.yang".to_string(),
            text: r#"
module graph {
  yang-version 1.1;
  namespace "urn:graph";
  prefix g;
  container graph {
    list nodes {
      key "name";
      leaf name { type string; }
      leaf-list peers { type leafref { path "/g:graph/g:nodes/g:name"; } }
    }
    list other { key "name"; leaf name { type string; } }
    list rates { key "name"; leaf name { type decimal64 { fraction-digits 2; } } }
    list tags {
      key "name";
      leaf name { type bits { bit a; bit b; } }
    }
    list sources {
      key "name";
      leaf name { type string; }
      leaf text-ref { type leafref { path "/g:graph/g:nodes/g:name"; } }
      leaf direct { type leafref { path "/g:graph/g:rates/g:name"; } }
      leaf tags-ref { type leafref { path "/g:graph/g:tags/g:name"; } }
      leaf member {
        type union {
          type leafref { path "/g:graph/g:rates/g:name"; }
          type string;
        }
      }
    }
  }
}
"#
            .to_string(),
        }],
        &CompileOptions::default(),
    )
    .expect("schema")
    .schema;
    let binding = |table: &str, list: &str, fields: &[&str]| Binding {
        format: FORMAT.to_string(),
        module: "graph".to_string(),
        table: table.to_string(),
        schema_path: format!("/g:graph/{list}"),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: Default::default(),
        },
        fields: fields
            .iter()
            .map(|name| (name.to_string(), name.to_string()))
            .collect(),
        constraints: Default::default(),
        refs: Vec::new(),
        rank: 0,
    };
    let mut sources = binding(
        "SOURCES",
        "sources",
        &["direct", "member", "tags-ref", "text-ref"],
    );
    sources.refs = refs;
    let bindings = BindingSet::new(vec![
        binding("NODES", "nodes", &["peers"]),
        binding("NODES:scope", "other", &[]),
        binding("RATES", "rates", &[]),
        binding("TAGS", "tags", &[]),
        sources,
    ])
    .expect("bindings");
    diff(before.as_bytes(), after.as_bytes(), &bindings, &schema)
}

#[test]
fn a_self_referencing_member_does_not_hide_edges_to_other_rows() {
    let snapshot = r#"{"NODES":{"a":{"peers":["a","b"]},"b":{}}}"#;
    for (before, after, from, to) in [
        ("{}", snapshot, "create:NODES:b", "create:NODES:a"),
        (snapshot, "{}", "delete:NODES:a", "delete:NODES:b"),
    ] {
        let plan = graph_plan(before, after).expect("self reference has no ordering constraint");
        assert_eq!(plan.edges.len(), 1);
        assert_eq!(plan.edges[0].from, from);
        assert_eq!(plan.edges[0].to, to);
        assert_eq!(plan.ops[0].id, from);
        assert_eq!(plan.ops[1].id, to);
    }
}

#[test]
fn a_decimal_union_leafref_blocks_deleting_its_typed_target() {
    let before = r#"{"RATES":{"1.00":{}},"SOURCES":{"s":{"member":"1.0"}}}"#;
    let after = r#"{"SOURCES":{"s":{"member":"1.0"}}}"#;
    assert!(
        matches!(graph_plan(before, after), Err(PlanError::DeleteWhileReferenced { target, referrers })
        if target == "delete:RATES:1.00" && referrers == ["/SOURCES/s"])
    );
}

#[test]
fn equal_decimal_keys_are_ambiguous_in_either_snapshot() {
    let duplicate = r#"{"RATES":{"1.0":{},"1.00":{}},"SOURCES":{"s":{"direct":"1"}}}"#;
    let unique = r#"{"RATES":{"1.0":{}},"SOURCES":{"s":{"direct":"1"}}}"#;
    for (before, after) in [(unique, duplicate), (duplicate, unique)] {
        let result = graph_plan(before, after);
        assert!(
            matches!(&result, Err(PlanError::Ambiguous { at, message })
                if at == "/RATES/1.00" && message == "two rows normalise to one key"),
            "{result:?}"
        );
    }
}

#[test]
fn bits_key_order_does_not_distinguish_rows() {
    let after = r#"{"TAGS":{"a b":{},"b a":{}},"SOURCES":{"s":{"tags-ref":"a b"}}}"#;
    let result = graph_plan("{}", after);
    assert!(
        matches!(&result, Err(PlanError::Ambiguous { at, .. }) if at == "/TAGS/b a"),
        "{result:?}"
    );
}

#[test]
fn update_trimmed_edges_identify_each_target_table() {
    let before = r#"{"NODES":{"1":{}},"RATES":{"1":{}},"SOURCES":{"s":{}}}"#;
    let after =
        r#"{"NODES":{"1":{}},"RATES":{"1":{}},"SOURCES":{"s":{"direct":"1","text-ref":"1"}}}"#;
    let plan = graph_plan(before, after).expect("update plan");
    assert!(plan.edges.is_empty());
    assert_eq!(
        plan.trimmed
            .iter()
            .map(|edge| (edge.from.as_str(), edge.to.as_str(), edge.reason.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (
                "existing:NODES:1",
                "update:SOURCES:s",
                "1 already exists in NODES"
            ),
            (
                "existing:RATES:1",
                "update:SOURCES:s",
                "1 already exists in RATES"
            ),
        ]
    );
}

#[test]
fn overlapping_direct_and_manifest_references_share_typed_key_matching() {
    let before = r#"{"RATES":{"1.00":{}},"SOURCES":{"s":{}}}"#;
    let after = r#"{"RATES":{"1.00":{}},"SOURCES":{"s":{"direct":"1"}}}"#;
    let refs = vec![RefSpec {
        leaf: "direct".to_string(),
        tables: vec!["RATES".to_string()],
        kind: RefKind::Member,
    }];
    let plan = graph_plan_with_refs(before, after, refs).expect("typed reference plan");
    assert!(plan.edges.is_empty());
    assert_eq!(plan.trimmed.len(), 1);
    assert_eq!(plan.trimmed[0].from, "existing:RATES:1.00");
}

#[test]
fn typed_key_edges_match_values_across_create_update_and_delete() {
    let before = r#"{"RATES":{"1.00":{}},"SOURCES":{"s":{"direct":"1.0"}}}"#;
    let after = r#"{"RATES":{"2.00":{}},"SOURCES":{"s":{"direct":"2"}}}"#;
    for (plan, expected) in [
        (
            graph_plan("{}", before),
            vec![("create:RATES:1.00", "create:SOURCES:s")],
        ),
        (
            graph_plan(before, after),
            vec![
                ("create:RATES:2.00", "update:SOURCES:s"),
                ("update:SOURCES:s", "delete:RATES:1.00"),
            ],
        ),
        (
            graph_plan(after, "{}"),
            vec![("delete:SOURCES:s", "delete:RATES:2.00")],
        ),
    ] {
        let plan = plan.expect("typed reference plan");
        assert_eq!(
            plan.edges
                .iter()
                .map(|edge| (edge.from.as_str(), edge.to.as_str()))
                .collect::<Vec<_>>(),
            expected
        );
        assert!(plan.applicable);
    }
}

#[test]
fn a_colon_in_a_table_name_cannot_satisfy_a_different_reference() {
    let after = r#"{"NODES:scope":{"x":{}},"SOURCES":{"s":{"text-ref":"scope:x"}}}"#;
    assert!(
        matches!(graph_plan("{}", after), Err(PlanError::DanglingAfter { target, .. })
        if target == "NODES:scope:x")
    );
}

#[test]
fn distinct_table_key_pairs_keep_distinct_operation_ids_and_edges() {
    let after =
        r#"{"NODES":{"scope:x":{}},"NODES:scope":{"x":{}},"SOURCES":{"s":{"text-ref":"scope:x"}}}"#;
    let plan = graph_plan("{}", after).expect("exact row identities");
    let target = plan
        .ops
        .iter()
        .find(|op| op.table == "NODES")
        .expect("target row");
    let unrelated = plan
        .ops
        .iter()
        .find(|op| op.table == "NODES:scope")
        .expect("unrelated row");
    assert_ne!(target.id, unrelated.id);
    assert_eq!(plan.edges.len(), 1);
    assert_eq!(plan.edges[0].from, target.id);
    assert_eq!(plan.edges[0].to, "create:SOURCES:s");
}

#[test]
fn a_new_target_can_make_a_retained_member_ambiguous() {
    let base = serde_json::json!({
        "PORT": {"PortChannel100": {"lanes": "1", "speed": "1000"}},
        "ACL_TABLE": {"T": {"type": "L3", "ports": ["PortChannel100"]}}
    });
    let before = base.to_string();
    for stage in [None, Some("INGRESS")] {
        let mut snapshot = base.clone();
        if let Some(stage) = stage {
            snapshot["ACL_TABLE"]["T"]["stage"] = stage.into();
        }
        snapshot["PORTCHANNEL"] = serde_json::json!({"PortChannel100": {}});
        let after = snapshot.to_string();
        for start in [before.as_str(), "{}", after.as_str()] {
            assert!(matches!(plan(start, &after),
                Err(PlanError::Ambiguous { at, .. }) if at == "ACL_TABLE:T"));
        }
        snapshot["PORTCHANNEL"] = serde_json::json!({"PortChannel200": {}});
        assert!(
            plan(&before, &snapshot.to_string())
                .expect("unrelated create")
                .applicable
        );
    }
}

#[test]
fn repeated_target_tables_count_once_for_retained_and_new_references() {
    let mut manifests = builtin();
    let ports = manifests
        .iter_mut()
        .find(|b| b.table == "ACL_TABLE")
        .and_then(|b| b.refs.iter_mut().find(|r| r.leaf == "ports"))
        .expect("ACL ports");
    ports.tables = vec!["PORT".into(), "PORTCHANNEL".into(), "PORT".into()];
    let bindings = BindingSet::new(manifests).expect("bindings");
    assert!(bindings.check(schema()).is_empty());
    let snapshot = br#"{
        "PORT":{"Ethernet0":{"lanes":"1","speed":"1000"}},
        "ACL_TABLE":{"T":{"type":"L3","ports":["Ethernet0"]}}
    }"#;
    let retained = diff(snapshot, snapshot, &bindings, schema()).expect("one matching table");
    assert!(retained.ops.is_empty());
    let created = diff(b"{}", snapshot, &bindings, schema()).expect("single dependency");
    assert_eq!(created.edges.len(), 1);
    assert_eq!(created.edges[0].from, "create:PORT:Ethernet0");
}

#[test]
fn adding_a_self_reference_trims_only_an_existing_row() {
    let after = r#"{"NODES":{"1":{"peers":["1"]}}}"#;
    let update = graph_plan(r#"{"NODES":{"1":{}}}"#, after).expect("update");
    assert!(update.edges.is_empty());
    assert_eq!(update.counts.trimmed, 1);
    assert_eq!(update.trimmed[0].from, "existing:NODES:1");
    assert_eq!(update.trimmed[0].to, "update:NODES:1");

    let create = graph_plan("{}", after).expect("create");
    assert!(create.edges.is_empty());
    assert!(create.trimmed.is_empty());
}
