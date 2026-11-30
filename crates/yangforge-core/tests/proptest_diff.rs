// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Proptest: every returned plan replays to the after snapshot.

#![cfg(feature = "proptest-corpus")]

use proptest::prelude::*;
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

fn snapshot(rows: &[(bool, bool, bool, bool, u32)]) -> String {
    let mut port = Vec::new();
    let mut vlan = Vec::new();
    let mut member = Vec::new();
    let mut acl = Vec::new();
    for (index, (has_port, has_vlan, has_member, has_acl, mtu)) in rows.iter().enumerate() {
        if *has_port {
            port.push(format!(
                "\"Ethernet{index}\": {{\"lanes\": \"1\", \"speed\": \"1000\", \"mtu\": \"{mtu}\"}}"
            ));
        }
        if *has_vlan {
            vlan.push(format!(
                "\"Vlan{index}\": {{\"vlanid\": \"{}\"}}",
                100 + index
            ));
        }
        if *has_member && *has_port && *has_vlan {
            member.push(format!(
                "\"Vlan{index}|Ethernet{index}\": {{\"tagging_mode\": \"tagged\"}}"
            ));
        }
        if *has_acl {
            let ports = if *has_port {
                format!("[\"Ethernet{index}\"]")
            } else {
                "[]".to_string()
            };
            acl.push(format!(
                "\"ACL{index}\": {{\"type\": \"L3\", \"ports\": {ports}}}"
            ));
        }
    }
    format!(
        "{{\"PORT\": {{{}}}, \"VLAN\": {{{}}}, \"VLAN_MEMBER\": {{{}}}, \"ACL_TABLE\": {{{}}}}}",
        port.join(","),
        vlan.join(","),
        member.join(","),
        acl.join(",")
    )
}

fn rows() -> impl Strategy<Value = Vec<(bool, bool, bool, bool, u32)>> {
    prop::collection::vec(
        (
            any::<bool>(),
            any::<bool>(),
            any::<bool>(),
            any::<bool>(),
            1u32..9217,
        ),
        0..8,
    )
}

fn semantic(
    instance: &Instance,
) -> std::collections::BTreeMap<
    String,
    std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, yangforge_core::FieldValue>,
    >,
> {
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

fn replay(mut state: Instance, ops: &[yangforge_core::Operation]) -> Instance {
    for op in ops {
        match op.kind {
            OpKind::Create | OpKind::Update => {
                if let Some(row) = &op.after {
                    let table = state.tables.entry(op.table.clone()).or_insert_with(|| {
                        yangforge_core::Table {
                            name: op.table.clone(),
                            rows: Default::default(),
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
    state
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn a_returned_plan_replays_to_the_after_snapshot(
        before_rows in rows(),
        after_rows in rows(),
    ) {
        let before_text = snapshot(&before_rows);
        let after_text = snapshot(&after_rows);
        let before = instance(&before_text);
        let after = instance(&after_text);
        match diff(
            before_text.as_bytes(),
            after_text.as_bytes(),
            &bindings(),
            &Schema::empty(),
        ) {
            Ok(plan) => {
                let replayed = replay(before, &plan.ops);
                prop_assert_eq!(semantic(&replayed), semantic(&after));
            }
            Err(_) => {
                // A refused plan is allowed: the engine fails closed rather
                // than emitting an order it cannot prove.
            }
        }
    }
}
