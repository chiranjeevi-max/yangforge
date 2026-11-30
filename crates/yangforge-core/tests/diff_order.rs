// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Diff ordering rules and the fail-closed plan bounds.

use std::collections::BTreeMap;
use yangforge_core::Schema;
use yangforge_core::binding::manifest::{
    Binding, ConstraintSpec, FORMAT, KeySpec, RefKind, RefSpec,
};
use yangforge_core::binding::{BindingSet, builtin};
use yangforge_core::diff::{OpKind, PlanError, diff};

fn bindings() -> BindingSet {
    BindingSet::new(builtin()).expect("bindings")
}

fn plan(before: &str, after: &str) -> yangforge_core::Plan {
    match diff(
        before.as_bytes(),
        after.as_bytes(),
        &bindings(),
        &Schema::empty(),
    ) {
        Ok(plan) => plan,
        Err(error) => panic!("diff failed: {error}"),
    }
}

fn kinds(plan: &yangforge_core::Plan) -> Vec<(OpKind, String, String)> {
    plan.ops
        .iter()
        .map(|op| (op.kind, op.table.clone(), op.key.clone()))
        .collect()
}

const PORT: &str = r#"{
  "PORT": {"Ethernet0": {"lanes": "1,2", "speed": "1000"}}
}"#;

#[test]
fn a_target_is_created_before_its_referrer() {
    let after = r#"{
      "PORT": {"Ethernet0": {"lanes": "1,2", "speed": "1000"}},
      "VLAN": {"Vlan100": {"vlanid": "100"}},
      "VLAN_MEMBER": {"Vlan100|Ethernet0": {"tagging_mode": "tagged"}}
    }"#;
    let plan = plan("{}", after);
    let order = kinds(&plan);
    let vlan = order
        .iter()
        .position(|(_, table, key)| table == "VLAN" && key == "Vlan100")
        .expect("vlan");
    let member = order
        .iter()
        .position(|(_, table, _)| table == "VLAN_MEMBER")
        .expect("member");
    assert!(vlan < member);
    assert!(order.iter().all(|(kind, _, _)| *kind == OpKind::Create));
}

#[test]
fn a_referrer_is_deleted_before_its_target() {
    let before = r#"{
      "VLAN": {"Vlan100": {"vlanid": "100"}},
      "VLAN_MEMBER": {"Vlan100|Ethernet0": {"tagging_mode": "tagged"}},
      "PORT": {"Ethernet0": {"lanes": "1,2", "speed": "1000"}}
    }"#;
    let plan = plan(before, "{}");
    let order = kinds(&plan);
    let member = order
        .iter()
        .position(|(_, table, _)| table == "VLAN_MEMBER")
        .expect("member");
    let vlan = order
        .iter()
        .position(|(_, table, key)| table == "VLAN" && key == "Vlan100")
        .expect("vlan");
    assert!(member < vlan);
}

#[test]
fn a_detach_update_precedes_the_target_delete() {
    let before = r#"{
      "PORT": {"Ethernet0": {"lanes": "1,2", "speed": "1000"}},
      "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
    }"#;
    let after = r#"{
      "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": []}}
    }"#;
    let plan = plan(before, after);
    let order = kinds(&plan);
    let update = order
        .iter()
        .position(|(kind, table, _)| *kind == OpKind::Update && table == "ACL_TABLE")
        .expect("update");
    let delete = order
        .iter()
        .position(|(kind, table, _)| *kind == OpKind::Delete && table == "PORT")
        .expect("delete");
    assert!(update < delete);
    assert_eq!(plan.ops.get(update).map(|op| op.phase), Some(0));
}

#[test]
fn an_existing_target_trims_the_edge() {
    let before = PORT;
    let after = r#"{
      "PORT": {"Ethernet0": {"lanes": "1,2", "speed": "1000"}},
      "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
    }"#;
    let plan = plan(before, after);
    assert_eq!(plan.counts.create, 1);
    assert_eq!(plan.counts.trimmed, 1);
    assert!(
        plan.trimmed
            .iter()
            .any(|edge| edge.reason.contains("already exists"))
    );
}

#[test]
fn an_acl_rule_is_deleted_before_its_table() {
    let before = r#"{
      "ACL_TABLE": {"DATAACL": {"type": "L3"}},
      "ACL_RULE": {"DATAACL|RULE_1": {"PACKET_ACTION": "FORWARD", "PRIORITY": "10"}}
    }"#;
    let plan = plan(before, "{}");
    let order = kinds(&plan);
    let rule = order
        .iter()
        .position(|(_, table, _)| table == "ACL_RULE")
        .expect("rule");
    let table = order
        .iter()
        .position(|(_, table, _)| table == "ACL_TABLE")
        .expect("table");
    assert!(rule < table);
}

#[test]
fn a_delete_while_referenced_is_blocked() {
    let before = r#"{
      "PORT": {"Ethernet0": {"lanes": "1,2", "speed": "1000"}},
      "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
    }"#;
    let after = r#"{
      "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet0"]}}
    }"#;
    let error = diff(
        before.as_bytes(),
        after.as_bytes(),
        &bindings(),
        &Schema::empty(),
    );
    assert!(matches!(
        error,
        Err(PlanError::DeleteWhileReferenced { .. })
    ));
}

#[test]
fn a_dangling_create_is_blocked() {
    let after = r#"{
      "ACL_TABLE": {"DATAACL": {"type": "L3", "ports": ["Ethernet404"]}}
    }"#;
    let error = diff(b"{}", after.as_bytes(), &bindings(), &Schema::empty());
    assert!(matches!(error, Err(PlanError::DanglingAfter { .. })));
}

#[test]
fn a_plan_over_ten_thousand_operations_is_refused() {
    let mut rows = String::new();
    for index in 0..10_001 {
        if index > 0 {
            rows.push(',');
        }
        rows.push_str(&format!(
            "\"Ethernet{index}\": {{\"lanes\": \"1\", \"speed\": \"1000\"}}"
        ));
    }
    let after = format!("{{\"PORT\": {{{rows}}}}}");
    let error = diff(b"{}", after.as_bytes(), &bindings(), &Schema::empty());
    match error {
        Err(PlanError::TooLarge { count }) => assert_eq!(count, 10_001),
        other => panic!("expected plan_too_large, got {other:?}"),
    }
}

#[test]
fn a_two_table_reference_cycle_is_typed() {
    let a = Binding {
        format: FORMAT.to_string(),
        module: "m".to_string(),
        table: "A".to_string(),
        schema_path: "/m:a/A/LIST".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: BTreeMap::new(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: vec![RefSpec {
            leaf: "name".to_string(),
            tables: vec!["B".to_string()],
            kind: RefKind::Identity,
        }],
        rank: 10,
    };
    let b = Binding {
        format: FORMAT.to_string(),
        module: "m".to_string(),
        table: "B".to_string(),
        schema_path: "/m:a/B/LIST".to_string(),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: BTreeMap::new(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: vec![RefSpec {
            leaf: "name".to_string(),
            tables: vec!["A".to_string()],
            kind: RefKind::Identity,
        }],
        rank: 11,
    };
    let bindings = BindingSet::new(vec![a, b]).expect("bindings");
    let before = r#"{}"#;
    let after = r#"{"A": {"x": {}}, "B": {"x": {}}}"#;
    let error = diff(
        before.as_bytes(),
        after.as_bytes(),
        &bindings,
        &Schema::empty(),
    );
    assert!(
        matches!(error, Err(PlanError::Cycle { .. })),
        "got {error:?}"
    );
}

#[test]
fn regression_replay_missing_create() {
    let before =
        r#"{"PORT": {}, "VLAN": {"Vlan3": {"vlanid": "103"}}, "VLAN_MEMBER": {}, "ACL_TABLE": {}}"#;
    let after = r#"{"PORT": {"Ethernet3": {"lanes": "1", "speed": "1000", "mtu": "1"}}, "VLAN": {"Vlan3": {"vlanid": "103"}}, "VLAN_MEMBER": {}, "ACL_TABLE": {}}"#;
    let plan = plan(before, after);
    println!(
        "{:?}",
        plan.ops
            .iter()
            .map(|op| (&op.id, op.kind))
            .collect::<Vec<_>>()
    );
    assert_eq!(plan.counts.create, 1);
}
