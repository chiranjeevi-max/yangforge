// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Datastore projection, Get, atomic Set, subscription validation, and clock.

use std::collections::BTreeSet;
use yangforge_core::binding::{BindingSet, builtin};
use yangforge_core::configdb::project;
use yangforge_core::gnmi::{
    Clock, Datastore, Encoding, Mode, PathSubscription, ReadType, SetRequest, SetUpdate, SetValue,
    StoreValue, SubscribeRequest, Telemetry, TelemetryKind, apply, from_instance, get, parse_path,
    validate_request,
};
use yangforge_core::{CompileOptions, LoadUnit, Schema, compile};

fn sonic_schema() -> Schema {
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
}

fn bindings() -> BindingSet {
    BindingSet::new(builtin()).expect("bindings")
}

fn store() -> Datastore {
    let schema = sonic_schema();
    let text = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/config_db/clean.json"
    );
    let bytes = std::fs::read(text).expect("clean snapshot");
    let projected = project("clean.json", &bytes, &bindings()).expect("project");
    from_instance(&schema, &bindings(), &projected.instance).expect("datastore")
}

#[test]
fn datastore_requires_every_key_leaf_even_after_diagnostic_import() {
    let schema = sonic_schema();
    let bindings = bindings();
    for (raw, class, pointer) in [
        (
            r#"{"PORT":{"Eth/0~a|extra":{"alias":"bad"}}}"#,
            "key_shape",
            "/PORT/Eth~10~0a|extra",
        ),
        (
            r#"{"VLAN_MEMBER":{"Ethernet0":{"tagging_mode":"tagged"}}}"#,
            "missing_key",
            "/VLAN_MEMBER/Ethernet0",
        ),
    ] {
        let diagnostic = project("input", raw.as_bytes(), &bindings).expect("diagnostic import");
        assert_eq!(diagnostic.issues[0].kind.as_str(), class);
        assert_eq!(diagnostic.coverage.rows_skipped, 1);
        let error =
            from_instance(&schema, &bindings, &diagnostic.instance).expect_err("invalid key");
        assert!(error.to_string().contains(pointer), "{error}");
    }
}

#[test]
fn datastore_cardinality_follows_the_schema_without_losing_values() {
    let schema = sonic_schema();
    let bindings = bindings();
    let load = |bytes: &[u8]| {
        let projected = project("config_db.json", bytes, &bindings).expect("snapshot");
        from_instance(&schema, &bindings, &projected.instance)
    };
    let mtu = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
    let ports = "sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=DATAACL]/ports";
    let bad = load(br#"{"PORT":{"Ethernet0":{"mtu":["9000","9100"]}}}"#);
    assert!(
        bad.expect_err("two values on a scalar leaf")
            .to_string()
            .contains(mtu)
    );
    let store = load(
        br#"{"ACL_TABLE":{"DATAACL":{"ports":"Ethernet0"}},"PORT":{"Ethernet0":{"mtu":["9000"]}}}"#,
    )
    .expect("single values");
    assert_eq!(
        store.get(ports).expect("ports").value,
        StoreValue::List(vec!["Ethernet0".to_owned()])
    );
    assert_eq!(store.get(mtu).expect("mtu").value.scalar(), Some("9000"));
}

#[test]
fn a_clean_snapshot_projects_into_gnmi_paths() {
    let schema = sonic_schema();
    let store = store();
    let path =
        parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu").expect("path");
    let notifications = get(
        &schema,
        &store,
        &Datastore::new(),
        &[path],
        ReadType::All,
        1,
    )
    .expect("get");
    assert_eq!(notifications.len(), 1);
    let updates = &notifications.first().expect("notification").updates;
    assert_eq!(updates.len(), 1);
    assert_eq!(
        updates
            .first()
            .expect("update")
            .values
            .first()
            .map(|value| value.display()),
        Some("9100".to_string())
    );
}

#[test]
fn a_failing_set_leaves_the_store_unchanged() {
    let schema = sonic_schema();
    let before = store();
    let request = SetRequest {
        delete: Vec::new(),
        replace: Vec::new(),
        update: vec![SetUpdate {
            path: parse_path("sonic-vlan:/sonic-vlan/VLAN/VLAN_LIST[name=Vlan100]/vlanid")
                .expect("path"),
            value: SetValue::String("5000".to_string()),
        }],
    };
    let error = apply(&schema, &before, &request).expect_err("range");
    assert_eq!(error.class, "range_violation", "{error}");
    assert_eq!(before, store());
}

#[test]
fn a_valid_set_updates_one_leaf() {
    let schema = sonic_schema();
    let before = store();
    let request = SetRequest {
        delete: Vec::new(),
        replace: Vec::new(),
        update: vec![SetUpdate {
            path: parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu")
                .expect("path"),
            value: SetValue::String("9000".to_string()),
        }],
    };
    let (after, outcome) = apply(&schema, &before, &request).expect("set");
    assert_eq!(outcome.changes.len(), 1);
    assert_eq!(
        after
            .get("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu")
            .and_then(|entry| entry.value.scalar()),
        Some("9000")
    );
}

#[test]
fn replace_at_a_keyed_list_entry_keeps_the_entry_identity() {
    let schema = sonic_schema();
    let before = store();
    let entry = "sonic-vlan:/sonic-vlan/VLAN/VLAN_LIST[name=Vlan100]";
    let request = SetRequest {
        delete: Vec::new(),
        replace: vec![SetUpdate {
            path: parse_path(entry).expect("path"),
            value: SetValue::Object(vec![(
                "description".to_string(),
                SetValue::String("replaced".to_string()),
            )]),
        }],
        update: Vec::new(),
    };
    let (after, outcome) = apply(&schema, &before, &request).expect("replace entry");
    assert!(
        outcome
            .changes
            .iter()
            .any(|change| change.op == "replace" && change.path == entry && change.value.is_none()),
        "the replaced subtree is one change: {:?}",
        outcome.changes
    );
    assert!(
        !outcome
            .changes
            .iter()
            .any(|change| change.path == format!("{entry}/name")),
        "the key is identity, not a payload change: {:?}",
        outcome.changes
    );
    assert_eq!(
        after
            .get(&format!("{entry}/name"))
            .and_then(|entry| entry.value.scalar()),
        Some("Vlan100")
    );
    assert_eq!(
        after
            .get(&format!("{entry}/description"))
            .and_then(|entry| entry.value.scalar()),
        Some("replaced")
    );
    assert!(
        after.get(&format!("{entry}/mtu")).is_none(),
        "a replace removes the leaves the payload omits"
    );

    let path = parse_path("sonic-vlan:/sonic-vlan/VLAN/VLAN_LIST[name=Vlan100]/*").expect("path");
    let notifications = get(
        &schema,
        &after,
        &Datastore::new(),
        &[path],
        ReadType::Config,
        0,
    )
    .expect("get");
    assert!(
        notifications
            .first()
            .is_some_and(|notification| !notification.updates.is_empty()),
        "the replaced entry must still be readable"
    );
}

#[test]
fn replace_of_the_whole_list_swaps_its_entries() {
    let schema = sonic_schema();
    let before = store();
    let request = SetRequest {
        delete: Vec::new(),
        replace: vec![SetUpdate {
            path: parse_path("sonic-vlan:/sonic-vlan/VLAN").expect("path"),
            value: SetValue::Object(vec![(
                "VLAN_LIST".to_string(),
                SetValue::Array(vec![SetValue::Object(vec![
                    ("name".to_string(), SetValue::String("Vlan200".to_string())),
                    ("vlanid".to_string(), SetValue::Number("200".to_string())),
                ])]),
            )]),
        }],
        update: Vec::new(),
    };
    let (after, _) = apply(&schema, &before, &request).expect("replace list");
    assert!(
        after
            .get("sonic-vlan:/sonic-vlan/VLAN/VLAN_LIST[name=Vlan100]/vlanid")
            .is_none(),
        "the previous entry is gone"
    );
    assert_eq!(
        after
            .get("sonic-vlan:/sonic-vlan/VLAN/VLAN_LIST[name=Vlan200]/name")
            .and_then(|entry| entry.value.scalar()),
        Some("Vlan200")
    );
}

#[test]
fn a_union_leafref_key_is_accepted_as_unverifiable() {
    let schema = sonic_schema();
    let before = store();
    let request = SetRequest {
        delete: Vec::new(),
        replace: vec![SetUpdate {
            path: parse_path("sonic-vlan:/sonic-vlan/VLAN_MEMBER").expect("path"),
            value: SetValue::Object(vec![(
                "VLAN_MEMBER_LIST".to_string(),
                SetValue::Array(vec![SetValue::Object(vec![
                    ("name".to_string(), SetValue::String("Vlan100".to_string())),
                    (
                        "port".to_string(),
                        SetValue::String("Ethernet0".to_string()),
                    ),
                    (
                        "tagging_mode".to_string(),
                        SetValue::String("untagged".to_string()),
                    ),
                ])]),
            )]),
        }],
        update: Vec::new(),
    };
    let (after, outcome) = apply(&schema, &before, &request).expect("create VLAN_MEMBER");
    let entry = "sonic-vlan:/sonic-vlan/VLAN_MEMBER/VLAN_MEMBER_LIST[name=Vlan100][port=Ethernet0]";
    assert_eq!(
        after
            .get(&format!("{entry}/port"))
            .and_then(|entry| entry.value.scalar()),
        Some("Ethernet0")
    );
    assert_eq!(
        after
            .get(&format!("{entry}/tagging_mode"))
            .and_then(|entry| entry.value.scalar()),
        Some("untagged")
    );
    assert!(
        outcome
            .unverifiable
            .iter()
            .any(|item| item.contains("port")),
        "the union key must be reported unverifiable: {:?}",
        outcome.unverifiable
    );
}

#[test]
fn a_union_leafref_key_is_accepted_on_a_named_entry() {
    let schema = sonic_schema();
    let before = store();
    let entry = "sonic-vlan:/sonic-vlan/VLAN_MEMBER/VLAN_MEMBER_LIST[name=Vlan100][port=Ethernet0]";
    let request = SetRequest {
        delete: Vec::new(),
        replace: vec![SetUpdate {
            path: parse_path(entry).expect("path"),
            value: SetValue::Object(vec![(
                "tagging_mode".to_string(),
                SetValue::String("untagged".to_string()),
            )]),
        }],
        update: Vec::new(),
    };
    let (after, outcome) = apply(&schema, &before, &request).expect("replace VLAN_MEMBER");
    assert!(
        after.get(&format!("{entry}/port")).is_some(),
        "the path key is the entry identity"
    );
    assert!(
        outcome
            .unverifiable
            .iter()
            .any(|item| item.contains("port")),
        "the union key must be reported unverifiable: {:?}",
        outcome.unverifiable
    );
}

#[test]
fn a_union_key_lets_a_bgp_neighbor_be_created() {
    let schema = sonic_schema();
    let before = store();
    let list = "sonic-bgp-neighbor:/sonic-bgp-neighbor/BGP_NEIGHBOR/BGP_NEIGHBOR_LIST";
    let request = SetRequest {
        delete: Vec::new(),
        replace: vec![SetUpdate {
            path: parse_path("sonic-bgp-neighbor:/sonic-bgp-neighbor/BGP_NEIGHBOR").expect("path"),
            value: SetValue::Object(vec![(
                "BGP_NEIGHBOR_LIST".to_string(),
                SetValue::Array(vec![SetValue::Object(vec![
                    (
                        "vrf_name".to_string(),
                        SetValue::String("default".to_string()),
                    ),
                    (
                        "neighbor".to_string(),
                        SetValue::String("10.0.0.1".to_string()),
                    ),
                ])]),
            )]),
        }],
        update: Vec::new(),
    };
    let (after, outcome) = apply(&schema, &before, &request).expect("create BGP_NEIGHBOR");
    let entry = format!("{list}[vrf_name=default][neighbor=10.0.0.1]");
    assert_eq!(
        after
            .get(&format!("{entry}/neighbor"))
            .and_then(|entry| entry.value.scalar()),
        Some("10.0.0.1")
    );
    assert!(
        outcome
            .unverifiable
            .iter()
            .any(|item| item.contains("neighbor")),
        "the union key must be reported unverifiable: {:?}",
        outcome.unverifiable
    );
}

#[test]
fn a_set_error_pointer_addresses_the_request_operand() {
    let schema = sonic_schema();
    let before = store();
    let mtu = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";

    let request = SetRequest {
        delete: Vec::new(),
        replace: Vec::new(),
        update: vec![SetUpdate {
            path: parse_path(mtu).expect("path"),
            value: SetValue::String("not-a-number".to_string()),
        }],
    };
    let error = apply(&schema, &before, &request).expect_err("value");
    assert_eq!(error.class, "invalid_type", "{error}");
    assert_eq!(error.pointer, "/update/0/value", "{error}");

    let request = SetRequest {
        delete: Vec::new(),
        replace: Vec::new(),
        update: vec![SetUpdate {
            path: parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[bogus=Ethernet0]/mtu")
                .expect("path"),
            value: SetValue::Number("9000".to_string()),
        }],
    };
    let error = apply(&schema, &before, &request).expect_err("path");
    assert_eq!(error.class, "path_unknown_key", "{error}");
    assert_eq!(error.pointer, "/update/0/path", "{error}");

    let request = SetRequest {
        delete: Vec::new(),
        replace: vec![SetUpdate {
            path: parse_path("sonic-vlan:/sonic-vlan/VLAN").expect("path"),
            value: SetValue::Object(vec![(
                "VLAN_LIST".to_string(),
                SetValue::Array(vec![SetValue::Object(vec![
                    ("name".to_string(), SetValue::String("Vlan200".to_string())),
                    ("vlanid".to_string(), SetValue::Number("5000".to_string())),
                ])]),
            )]),
        }],
        update: Vec::new(),
    };
    let error = apply(&schema, &before, &request).expect_err("member");
    assert_eq!(error.class, "range_violation", "{error}");
    assert_eq!(
        error.pointer, "/replace/0/value/VLAN_LIST/0/vlanid",
        "{error}"
    );

    let request = SetRequest {
        delete: vec![
            parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/name").expect("path"),
        ],
        replace: Vec::new(),
        update: Vec::new(),
    };
    let error = apply(&schema, &before, &request).expect_err("key");
    assert_eq!(error.class, "key_delete", "{error}");
    assert_eq!(error.pointer, "/delete/0", "{error}");

    let request = SetRequest {
        delete: Vec::new(),
        replace: vec![SetUpdate {
            path: parse_path("sonic-vlan:/sonic-vlan/VLAN_MEMBER").expect("path"),
            value: SetValue::Object(vec![(
                "VLAN_MEMBER_LIST".to_string(),
                SetValue::Array(vec![SetValue::Object(vec![
                    ("name".to_string(), SetValue::String("Vlan100".to_string())),
                    (
                        "port".to_string(),
                        SetValue::String("Ethernet0".to_string()),
                    ),
                ])]),
            )]),
        }],
        update: Vec::new(),
    };
    let error = apply(&schema, &before, &request).expect_err("mandatory");
    assert_eq!(error.class, "missing_mandatory", "{error}");
    assert_eq!(
        error.pointer, "/replace/0/value/VLAN_MEMBER_LIST/0",
        "{error}"
    );
}

#[test]
fn set_checks_other_entries_before_reporting_missing_mandatory() {
    let unit = LoadUnit {
        filename: "candidate.yang".to_string(),
        text: r#"
module candidate {
  yang-version 1.1;
  namespace "urn:candidate";
  prefix c;
  container root {
    list outer {
      key "name";
      leaf name { type string; }
      list inner {
        key "name";
        leaf name { type string; }
        leaf required { type string; mandatory true; }
      }
    }
    leaf z-number { type uint8; }
  }
}
"#
        .to_string(),
    };
    let schema = compile(&[unit], &CompileOptions::default())
        .expect("schema")
        .schema;
    let mut store = Datastore::new();
    let outer = "candidate:/root/outer[name=a%2Fb]";
    let inner = format!("{outer}/inner[name=x%5Dy]");
    for (path, value) in [
        (format!("{outer}/name"), "a/b"),
        (format!("{inner}/name"), "x]y"),
        ("candidate:/root/z-number".to_string(), "300"),
    ] {
        store
            .insert_path(&schema, &path, StoreValue::Scalar(value.to_string()), false)
            .expect("datastore entry");
    }

    let request = SetRequest::default();
    let bad_value = apply(&schema, &store, &request).expect_err("late value error");
    assert_eq!(bad_value.class, "range_violation");
    assert_eq!(bad_value.path, "candidate:/root/z-number");
    store.entries.remove("candidate:/root/z-number");

    let missing = apply(&schema, &store, &request).expect_err("nested mandatory leaf");
    assert_eq!(missing.class, "missing_mandatory");
    assert_eq!(missing.path, inner);
    assert_eq!(missing.pointer, "");
}

#[test]
fn deleting_a_leaf_materialises_its_default_on_read() {
    let schema = sonic_schema();
    let before = store();
    let request = SetRequest {
        delete: vec![
            parse_path(
                "sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=DATAACL]/stage",
            )
            .expect("path"),
        ],
        replace: Vec::new(),
        update: Vec::new(),
    };
    let (after, _) = apply(&schema, &before, &request).expect("delete");
    let path =
        parse_path("sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=DATAACL]/stage")
            .expect("path");
    let notifications = get(
        &schema,
        &after,
        &Datastore::new(),
        &[path],
        ReadType::Config,
        0,
    )
    .expect("get");
    let update = notifications
        .first()
        .and_then(|notification| notification.updates.first())
        .expect("default update");
    assert!(update.defaulted);
    assert_eq!(
        update.values.first().map(|value| value.display()),
        Some("INGRESS".to_string())
    );
}

#[test]
fn a_key_leaf_cannot_be_deleted() {
    let schema = sonic_schema();
    let request = SetRequest {
        delete: vec![
            parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/name").expect("path"),
        ],
        replace: Vec::new(),
        update: Vec::new(),
    };
    let error = apply(&schema, &store(), &request).expect_err("key");
    assert_eq!(error.class, "key_delete");
}

#[test]
fn deleting_an_absent_path_is_a_successful_noop() {
    let schema = sonic_schema();
    let request = SetRequest {
        delete: vec![
            parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet9]/mtu").expect("path"),
        ],
        replace: Vec::new(),
        update: Vec::new(),
    };
    let (_, outcome) = apply(&schema, &store(), &request).expect("noop");
    assert!(outcome.noop);
}

#[test]
fn sample_needs_an_explicit_interval_and_on_change_refuses_a_counter() {
    let schema = sonic_schema();
    let counter = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu".to_string();
    let mut counters = BTreeSet::new();
    counters.insert(counter);
    let request = SubscribeRequest {
        prefix: None,
        subscriptions: vec![PathSubscription {
            path: parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu")
                .expect("path"),
            mode: Mode::Sample,
            sample_interval_ms: None,
            heartbeat_interval_ms: None,
            suppress_redundant: false,
            updates_only: false,
        }],
        encoding: Encoding::Json,
    };
    let error = validate_request(&schema, &request, &counters).expect_err("interval");
    assert_eq!(error.class, "sample_interval_required");

    let request = SubscribeRequest {
        prefix: None,
        subscriptions: vec![PathSubscription {
            path: parse_path("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu")
                .expect("path"),
            mode: Mode::OnChange,
            sample_interval_ms: None,
            heartbeat_interval_ms: None,
            suppress_redundant: false,
            updates_only: false,
        }],
        encoding: Encoding::Json,
    };
    let error = validate_request(&schema, &request, &counters).expect_err("counter");
    assert_eq!(error.class, "on_change_unsupported");
    let mut bare = request;
    bare.subscriptions[0].path =
        parse_path("/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu").expect("bare path");
    let error = validate_request(&schema, &bare, &counters).expect_err("bare counter");
    assert_eq!(error.class, "on_change_unsupported");
}

#[test]
fn a_config_false_leaf_refuses_a_write() {
    let module = r#"module m {
      yang-version 1.1;
      namespace "urn:m";
      prefix m;
      container state {
        config false;
        leaf counter { type uint32; }
      }
    }"#;
    let compiled = compile(
        &[LoadUnit {
            filename: "m.yang".to_string(),
            text: module.to_string(),
        }],
        &CompileOptions::default(),
    )
    .expect("compile");
    let schema = compiled.schema;
    let request = SetRequest {
        delete: Vec::new(),
        replace: Vec::new(),
        update: vec![SetUpdate {
            path: parse_path("m:/state/counter").expect("path"),
            value: SetValue::Number("1".to_string()),
        }],
    };
    let error = apply(&schema, &Datastore::new(), &request).expect_err("read-only");
    assert_eq!(error.class, "read_only");
}

#[test]
fn the_clock_and_telemetry_are_closed_form() {
    let mut clock = Clock::new();
    clock.advance_ms(1_000);
    assert_eq!(clock.elapsed_ms(), 1_000);
    let telemetry = Telemetry {
        path: "m:/a".to_string(),
        kind: TelemetryKind::Gauge,
        base: 10,
        step: 2,
        period: 4,
        max: 100,
    };
    assert_eq!(telemetry.sample(0), 10);
    assert_eq!(telemetry.sample(1), 12);
    assert_eq!(telemetry.sample(2), 14);
    assert_eq!(telemetry.sample(3), 12);
}

#[test]
fn a_default_does_not_mask_a_state_overlay_on_an_all_read() {
    let schema = sonic_schema();
    let stage = "sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=DATAACL]/stage";
    let mut config = store();
    assert_eq!(
        config.remove_subtree(stage),
        1,
        "the clean snapshot holds an explicit stage to remove"
    );
    let mut state = Datastore::new();
    state
        .insert_path(
            &schema,
            stage,
            StoreValue::Scalar("EGRESS".to_string()),
            true,
        )
        .expect("state entry");
    let path = parse_path(stage).expect("path");
    let read = |read_type| {
        get(
            &schema,
            &config,
            &state,
            std::slice::from_ref(&path),
            read_type,
            0,
        )
        .expect("get")
    };
    let all = read(ReadType::All);
    let update = all
        .first()
        .and_then(|notification| notification.updates.first())
        .expect("ALL update");
    assert_eq!(
        update.values.first().map(|value| value.display()),
        Some("EGRESS".to_string()),
        "a default must lose to the state overlay on an ALL read"
    );
    assert!(!update.defaulted, "the overlay value is not a default");

    let config_read = read(ReadType::Config);
    let update = config_read
        .first()
        .and_then(|notification| notification.updates.first())
        .expect("CONFIG update");
    assert_eq!(
        update.values.first().map(|value| value.display()),
        Some("INGRESS".to_string()),
        "CONFIG still reports the schema default"
    );
    assert!(update.defaulted);

    let state_read = read(ReadType::State);
    let update = state_read
        .first()
        .and_then(|notification| notification.updates.first())
        .expect("STATE update");
    assert_eq!(
        update.values.first().map(|value| value.display()),
        Some("EGRESS".to_string()),
        "STATE reports the overlay"
    );
}

#[test]
fn defaults_are_not_materialised_under_an_absent_list_entry() {
    let schema = sonic_schema();
    let store = store();
    let leaf_path =
        parse_path("sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=NOPE]/stage")
            .expect("path");
    let notifications = get(
        &schema,
        &store,
        &Datastore::new(),
        &[leaf_path],
        ReadType::Config,
        0,
    )
    .expect("get");
    assert!(
        notifications
            .first()
            .is_some_and(|notification| notification.updates.is_empty()),
        "an absent list entry must not carry a default"
    );

    let wildcard =
        parse_path("sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=NOPE]/*")
            .expect("path");
    let notifications = get(
        &schema,
        &store,
        &Datastore::new(),
        &[wildcard],
        ReadType::Config,
        0,
    )
    .expect("get");
    assert!(
        notifications
            .first()
            .is_some_and(|notification| notification.updates.is_empty()),
        "a wildcard under an absent list entry must not fabricate defaults"
    );
}

#[test]
fn an_unambiguous_bare_path_addresses_the_imported_entry() {
    let schema = sonic_schema();
    let before = store();
    let path = "/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
    let qualified = format!("sonic-port:{path}");
    let bare = parse_path(path).expect("bare path");
    let read = |store: &Datastore| {
        get(
            &schema,
            store,
            &Datastore::new(),
            &[bare.clone(), parse_path(&qualified).expect("qualified")],
            ReadType::All,
            0,
        )
        .expect("get")
    };
    let notifications = read(&before);
    assert_eq!(notifications[0], notifications[1]);
    let (written, _) = apply(
        &schema,
        &before,
        &SetRequest {
            update: vec![SetUpdate {
                path: bare.clone(),
                value: SetValue::String("9000".into()),
            }],
            ..SetRequest::default()
        },
    )
    .expect("update");
    assert_eq!(
        written.get(&qualified).expect("mtu").value.scalar(),
        Some("9000")
    );
    let (deleted, outcome) = apply(
        &schema,
        &written,
        &SetRequest {
            delete: vec![bare.clone()],
            ..SetRequest::default()
        },
    )
    .expect("delete");
    assert_eq!(outcome.changes.len(), 1);
    assert!(deleted.get(&qualified).is_none());
    let defaults = read(&deleted);
    assert_eq!(defaults[0], defaults[1]);
}
