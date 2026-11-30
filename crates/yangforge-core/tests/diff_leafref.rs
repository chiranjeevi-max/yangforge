// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Diff edges declared by YANG leafrefs, in addition to manifest references.

use std::sync::OnceLock;
use yangforge_core::binding::{BindingSet, builtin};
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
