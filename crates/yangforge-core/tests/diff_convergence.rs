//! Diff replay convergence tests.

// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::BTreeMap;
use yangforge_core::Schema;
use yangforge_core::binding::{BindingSet, builtin};
use yangforge_core::configdb::project;
use yangforge_core::diff::{OpKind, diff};
use yangforge_core::instance::tree::Instance;

fn bindings() -> BindingSet {
    BindingSet::new(builtin()).expect("bindings")
}

fn instance(text: &str) -> Instance {
    project("snapshot.json", text.as_bytes(), &bindings())
        .expect("projection")
        .instance
}

fn semantic(
    instance: &Instance,
) -> BTreeMap<String, BTreeMap<String, BTreeMap<String, yangforge_core::FieldValue>>> {
    instance
        .tables
        .iter()
        .filter(|(_, table)| !table.rows.is_empty())
        .map(|(name, table)| {
            (
                name.clone(),
                table
                    .rows
                    .iter()
                    .map(|(key, row)| (key.clone(), row.fields.clone()))
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn skipped_values_cannot_turn_into_creates_or_deletes() {
    let valid = br#"{"PORT":{"Ethernet0":{"mtu":"1500"}}}"#.as_slice();
    let bindings = bindings();
    let schema = Schema::empty();
    for (bad, location) in [
        (r#"{"PORT":null}"#, "/PORT"),
        (r#"{"PORT":{"Eth/0~a|extra":{}}}"#, "/PORT/Eth~10~0a|extra"),
        (
            r#"{"VLAN_MEMBER":{"Ethernet0":{}}}"#,
            "/VLAN_MEMBER/Ethernet0",
        ),
        (r#"{"PORT":{"Ethernet0":[]}}"#, "/PORT/Ethernet0"),
        (
            r#"{"PORT":{"Ethernet0":{"mtu":9000}}}"#,
            "/PORT/Ethernet0/mtu",
        ),
        (
            r#"{"ACL_TABLE":{"a/b":{"ports":["Ethernet0",1]}}}"#,
            "/ACL_TABLE/a~1b/ports/1",
        ),
    ] {
        for (before, after) in [(valid, bad.as_bytes()), (bad.as_bytes(), valid)] {
            let result = diff(before, after, &bindings, &schema);
            assert!(
                matches!(&result, Err(yangforge_core::PlanError::InvalidInput { pointer, .. })
                if pointer == location),
                "{result:?}"
            );
        }
    }
    let removal = br#"{"PORT":{"Ethernet0":{}}}"#;
    let plan = diff(valid, removal, &bindings, &schema).expect("explicit removal");
    assert_eq!(plan.ops[0].delta[0].after, None);
    let unknown = br#"{"CUSTOM":{"key":{"value":"1"}}}"#;
    assert!(
        diff(b"{}", unknown, &bindings, &schema)
            .expect("unmapped table")
            .applicable
    );
}

#[test]
fn a_returned_plan_replays_to_the_after_snapshot() {
    let before_text = r#"{
      "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000"}},
      "VLAN": {"Vlan100": {"vlanid": "100"}}
    }"#;
    let after_text = r#"{
      "PORT": {"Ethernet0": {"lanes": "1", "speed": "1000", "mtu": "9100"}},
      "VLAN": {"Vlan100": {"vlanid": "100"}},
      "VLAN_MEMBER": {"Vlan100|Ethernet0": {"tagging_mode": "tagged"}}
    }"#;
    let before = instance(before_text);
    let after = instance(after_text);
    let plan = diff(
        before_text.as_bytes(),
        after_text.as_bytes(),
        &bindings(),
        &Schema::empty(),
    )
    .expect("plan");
    let mut state = before;
    for op in &plan.ops {
        match op.kind {
            OpKind::Create | OpKind::Update => {
                if let Some(row) = &op.after {
                    let table = state.tables.entry(op.table.clone()).or_insert_with(|| {
                        yangforge_core::Table {
                            name: op.table.clone(),
                            rows: BTreeMap::new(),
                        }
                    });
                    table.rows.insert(op.key.clone(), row.clone());
                }
            }
            OpKind::Delete => {
                if let Some(table) = state.tables.get_mut(&op.table) {
                    table.rows.remove(&op.key);
                }
            }
        }
    }
    assert_eq!(semantic(&state), semantic(&after));
    assert_eq!(plan.counts.update, 1);
    assert_eq!(plan.counts.create, 1);
}
