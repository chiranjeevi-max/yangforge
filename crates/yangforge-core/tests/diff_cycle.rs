//! Diff cycle detection tests.

// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh, which
// excludes tests.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::BTreeMap;
use yangforge_core::Schema;
use yangforge_core::binding::BindingSet;
use yangforge_core::binding::manifest::{
    Binding, ConstraintSpec, FORMAT, KeySpec, RefKind, RefSpec,
};
use yangforge_core::diff::{PlanError, diff};

fn binding(table: &str, target: &str, rank: u32) -> Binding {
    Binding {
        format: FORMAT.to_string(),
        module: "m".to_string(),
        table: table.to_string(),
        schema_path: format!("/m:m/{table}/LIST"),
        key: KeySpec {
            separator: "|".to_string(),
            leaves: vec!["name".to_string()],
            defaults: BTreeMap::new(),
        },
        fields: BTreeMap::new(),
        constraints: BTreeMap::<String, ConstraintSpec>::new(),
        refs: vec![RefSpec {
            leaf: "name".to_string(),
            tables: vec![target.to_string()],
            kind: RefKind::Identity,
        }],
        rank,
    }
}

#[test]
fn a_reference_cycle_is_a_typed_error() {
    let bindings =
        BindingSet::new(vec![binding("A", "B", 10), binding("B", "A", 11)]).expect("bindings");
    let error = diff(
        b"{}",
        br#"{"A": {"x": {}}, "B": {"x": {}}}"#,
        &bindings,
        &Schema::empty(),
    );
    match error {
        Err(PlanError::Cycle { members, edges }) => {
            assert_eq!(members.len(), 2);
            assert_eq!(edges.len(), 2);
        }
        other => panic!("expected plan_cycle, got {other:?}"),
    }
}

#[test]
fn a_self_reference_is_a_typed_error() {
    let bindings = BindingSet::new(vec![binding("A", "A", 10)]).expect("bindings");
    let error = diff(b"{}", br#"{"A": {"x": {}}}"#, &bindings, &Schema::empty());
    assert!(
        matches!(error, Err(PlanError::Cycle { .. })),
        "got {error:?}"
    );
}
