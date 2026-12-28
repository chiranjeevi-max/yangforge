// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! CLI exit codes 0-4 and non-stub command output.

use std::path::PathBuf;
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_yangforge"))
}

fn run(args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
        .current_dir(root())
        .output()
        .expect("run")
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yangforge-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp");
    dir.join(name)
}

#[test]
fn parse_exits_0_1_and_4() {
    let output = run(&["parse", "fixtures/yang/corpus/valid/minimal.yang"]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let output = run(&[
        "parse",
        "fixtures/yang/corpus/invalid/unterminated-double.yang",
    ]);
    assert_eq!(code(&output), 1, "{}", text(&output));
    let output = run(&[
        "--max-bytes",
        "5",
        "parse",
        "fixtures/yang/corpus/valid/minimal.yang",
    ]);
    assert_eq!(code(&output), 4, "{}", text(&output));
    let output = run(&["parse", "fixtures/yang/corpus/valid/missing.yang"]);
    assert_eq!(code(&output), 1);
}

#[test]
fn compile_writes_a_manifest_tree_can_read() {
    let out = temp("schema.json");
    let output = run(&[
        "compile",
        "fixtures/yang/real",
        "fixtures/yang/sonic",
        "--out",
        out.to_str().expect("path"),
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out).expect("file")).expect("manifest");
    assert_eq!(saved["format"], "yangforge.schema.v1");
    let output = run(&["tree", out.to_str().expect("path"), "--depth", "2"]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    assert!(text(&output).contains("PORT"), "{}", text(&output));
}

#[test]
fn schema_manifests_preserve_feature_selection() {
    let file = temp("features.json");
    let path = file.to_str().expect("path");
    let output = run(&[
        "compile",
        "fixtures/yang/corpus/valid/features.yang",
        "--feature",
        "features:fast-path",
        "--out",
        path,
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));

    let tree_size = || {
        let output = run(&["tree", path, "--json"]);
        assert_eq!(code(&output), 0, "{}", text(&output));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("tree")["total"].clone()
    };
    assert_eq!(tree_size(), 2);

    let store = temp("feature-store.json");
    std::fs::write(
        &store,
        r#"{"format":"yangforge.datastore.v1","entries":{"features:/c/x":"enabled"}}"#,
    )
    .expect("store");
    let output = run(&[
        "get",
        "--schema",
        path,
        "--schema",
        "fixtures/yang/corpus/valid/minimal.yang",
        "--datastore",
        store.to_str().expect("path"),
        "--path",
        "features:/c/x",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    assert!(text(&output).contains("enabled"));

    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).expect("file")).expect("manifest");
    assert_eq!(manifest["format"], "yangforge.schema.v2");
    manifest.as_object_mut().expect("object").remove("features");
    std::fs::write(&file, manifest.to_string()).expect("incomplete v2 manifest");
    assert_eq!(code(&run(&["tree", path])), 1);
    manifest["format"] = serde_json::json!("yangforge.schema.v1");
    std::fs::write(&file, manifest.to_string()).expect("legacy manifest");
    assert_eq!(tree_size(), 0);
    manifest["features"] = serde_json::json!([42]);
    std::fs::write(&file, manifest.to_string()).expect("bad manifest");
    assert_eq!(code(&run(&["tree", path])), 1);
}

#[test]
fn compile_json_emits_a_json_failure_envelope() {
    let dir = temp("compile-json-bad");
    std::fs::create_dir_all(&dir).expect("module directory");
    std::fs::write(
        dir.join("bad.yang"),
        "module bad { yang-version 1.1; namespace \"urn:bad\"; prefix b; bogus0; }\n",
    )
    .expect("bad module");
    let output = run(&["compile", dir.to_str().expect("path"), "--json"]);
    assert_eq!(code(&output), 1, "{}", text(&output));
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("compile --json writes JSON on failure");
    assert_eq!(value["ok"], false);
    let diagnostics = value["diagnostics"]
        .as_array()
        .expect("the failure carries a diagnostic array");
    assert!(!diagnostics.is_empty(), "{value}");
    assert_eq!(
        value["diagnostics_total"].as_u64(),
        Some(diagnostics.len() as u64)
    );
    assert_eq!(value["diagnostics_truncated"], false);
    assert_eq!(diagnostics[0]["code"], "unknown_keyword");
    assert!(
        output.stderr.is_empty(),
        "a JSON failure must not also print diagnostic text: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn validate_exits_2_on_findings_and_strict_promotion() {
    let output = run(&[
        "validate",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--config",
        "fixtures/config_db/clean.json",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let output = run(&[
        "validate",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--config",
        "fixtures/config_db/faults.json",
        "--format",
        "json",
    ]);
    assert_eq!(code(&output), 2, "{}", text(&output));
    assert!(text(&output).contains("\"error\":22"), "{}", text(&output));
    let output = run(&[
        "validate",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--config",
        "fixtures/config_db/faults.json",
        "--strict",
    ]);
    assert_eq!(code(&output), 2);
    let output = run(&[
        "validate",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--config",
        "fixtures/config_db/faults.json",
        "--fail-on",
        "warning",
    ]);
    assert_eq!(code(&output), 2);
}

#[test]
fn diff_orders_dependencies_and_blocks_a_forced_delete() {
    let output = run(&[
        "diff",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--before",
        "fixtures/diff/create-target-before.json",
        "--after",
        "fixtures/diff/create-target-after.json",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let rendered = text(&output);
    let vlan = rendered.find("VLAN ").expect("vlan");
    let member = rendered.find("VLAN_MEMBER").expect("member");
    assert!(vlan < member, "{rendered}");
    let output = run(&[
        "diff",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--before",
        "fixtures/diff/blocked-delete-before.json",
        "--after",
        "fixtures/diff/blocked-delete-after.json",
    ]);
    assert_eq!(code(&output), 2, "{}", text(&output));
    assert!(text(&output).contains("delete_while_referenced"));
}

#[test]
fn get_and_set_use_the_documented_exit_codes() {
    let output = run(&[
        "get",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--datastore",
        "fixtures/config_db/clean.json",
        "--path",
        "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    assert!(text(&output).contains("9100"));

    let bad = temp("bad.json");
    std::fs::write(
        &bad,
        r#"{"update":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","value":99999}]}"#,
    )
    .expect("write");
    let output = run(&[
        "set",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--datastore",
        "fixtures/config_db/clean.json",
        "--ops",
        bad.to_str().expect("path"),
    ]);
    assert_eq!(code(&output), 2, "{}", text(&output));

    let key = temp("key.json");
    std::fs::write(
        &key,
        r#"{"delete":["sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/name"]}"#,
    )
    .expect("write");
    let output = run(&[
        "set",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--datastore",
        "fixtures/config_db/clean.json",
        "--ops",
        key.to_str().expect("path"),
    ]);
    assert_eq!(code(&output), 3, "{}", text(&output));

    let good = temp("good.json");
    std::fs::write(
        &good,
        r#"{"update":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","value":9000}]}"#,
    )
    .expect("write");
    let store = temp("store.json");
    let output = run(&[
        "set",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--datastore",
        "fixtures/config_db/clean.json",
        "--ops",
        good.to_str().expect("path"),
        "--out",
        store.to_str().expect("path"),
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let output = run(&[
        "get",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--datastore",
        store.to_str().expect("path"),
        "--path",
        "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    assert!(text(&output).contains("9000"));

    let mtu = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
    let ports = "sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=DATAACL]/ports";
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&store).expect("file")).expect("store");
    assert_eq!(saved["entries"][mtu], "9000");
    assert_eq!(saved["entries"][ports], serde_json::json!(["Ethernet0"]));
    let repeat = || {
        run(&[
            "set",
            "--schema",
            "fixtures/yang/real",
            "--schema",
            "fixtures/yang/sonic",
            "--datastore",
            store.to_str().expect("path"),
            "--ops",
            good.to_str().expect("path"),
            "--json",
        ])
    };
    for value in [serde_json::json!("9000"), serde_json::json!(["9000"])] {
        saved["entries"][mtu] = value;
        std::fs::write(&store, saved.to_string()).expect("store");
        let output = repeat();
        assert_eq!(code(&output), 0, "{}", text(&output));
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("set");
        assert_eq!(result["noop"], true, "{result}");
    }
    saved["entries"][ports] = serde_json::json!(["Ethernet0", 4]);
    std::fs::write(&store, saved.to_string()).expect("store");
    assert_eq!(code(&repeat()), 1);
}

#[test]
fn stream_and_set_classify_failures_the_same_way() {
    let file = temp("stream-failure.json");
    let port = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]";
    for (ops, expected) in [
        (serde_json::json!({"delete":[format!("{port}/name")]}), 3),
        (
            serde_json::json!({"update":[{"path":format!("{port}/mtu"),"value":99999}]}),
            2,
        ),
        (serde_json::json!({"delete":[format!("{port}/unknown")]}), 1),
    ] {
        std::fs::write(&file, ops.to_string()).expect("operations");
        for cmd in ["set", "stream"] {
            let mut args = vec![
                cmd,
                "--schema",
                "fixtures/yang/real",
                "--schema",
                "fixtures/yang/sonic",
                "--datastore",
                "fixtures/config_db/clean.json",
                "--ops",
                file.to_str().expect("path"),
            ];
            if cmd == "stream" {
                args.extend(["--mode", "on_change", "--path", port, "--events", "1"]);
            }
            let output = run(&args);
            assert_eq!(code(&output), expected, "{cmd}: {}", text(&output));
        }
    }
}

#[test]
fn stream_reports_only_changes_under_the_requested_path() {
    let ops = temp("change.json");
    let admin = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status";
    let mtu = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
    std::fs::write(
        &ops,
        serde_json::json!({"update":[{"path":admin,"value":"down"},{"path":mtu,"value":9000}]})
            .to_string(),
    )
    .expect("ops");
    let mut args = vec![
        "stream",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--datastore",
        "fixtures/config_db/clean.json",
        "--path",
        mtu,
        "--mode",
        "on_change",
        "--ops",
        ops.to_str().expect("path"),
        "--json",
    ];
    let output = run(&args);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let rows: Vec<serde_json::Value> = text(&output)
        .lines()
        .map(|line| serde_json::from_str(line).expect("row"))
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[1]["path"], mtu);
    assert_eq!(rows[1]["value"], 9000);

    args.extend(["--events", "1"]);
    let limited = run(&args);
    assert_eq!(code(&limited), 0, "{}", text(&limited));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&limited.stdout).expect("one event"),
        rows[0]
    );
}

#[test]
fn stream_emits_the_requested_events() {
    let output = run(&[
        "stream",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--datastore",
        "fixtures/config_db/clean.json",
        "--path",
        "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
        "--mode",
        "sample",
        "--interval",
        "500ms",
        "--events",
        "3",
        "--json",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let rendered = text(&output);
    let lines: Vec<&str> = rendered
        .lines()
        .filter(|line| line.starts_with('{'))
        .collect();
    assert_eq!(lines.len(), 3, "{rendered}");
    assert!(text(&output).contains("\"reason\":\"sample\""));
}

#[test]
fn global_json_limit_and_max_bytes_apply_to_every_command() {
    let output = run(&[
        "validate",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--config",
        "fixtures/config_db/faults.json",
        "--json",
    ]);
    assert_eq!(code(&output), 2, "{}", text(&output));
    let rendered = text(&output);
    assert!(rendered.trim_start().starts_with('{'), "{rendered}");
    assert!(rendered.contains("\"summary\""), "{rendered}");

    let output = run(&[
        "diff",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--before",
        "fixtures/diff/create-target-before.json",
        "--after",
        "fixtures/diff/create-target-after.json",
        "--json",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    let rendered = text(&output);
    assert!(rendered.trim_start().starts_with('{'), "{rendered}");
    assert!(rendered.contains("\"counts\""), "{rendered}");

    let output = run(&[
        "validate",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--config",
        "fixtures/config_db/faults.json",
        "--limit",
        "1",
    ]);
    assert_eq!(code(&output), 2, "{}", text(&output));
    assert!(text(&output).contains("more findings"), "{}", text(&output));

    let output = run(&[
        "--max-bytes",
        "5",
        "validate",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--config",
        "fixtures/config_db/clean.json",
    ]);
    assert_eq!(code(&output), 4, "{}", text(&output));

    let output = run(&[
        "--max-bytes",
        "5",
        "diff",
        "--schema",
        "fixtures/yang/real",
        "--schema",
        "fixtures/yang/sonic",
        "--before",
        "fixtures/diff/create-target-before.json",
        "--after",
        "fixtures/diff/create-target-after.json",
    ]);
    assert_eq!(code(&output), 4, "{}", text(&output));
}

#[test]
fn usage_errors_exit_1() {
    let output = run(&["definitely-not-a-command"]);
    assert_eq!(code(&output), 1);
    let output = run(&["validate"]);
    assert_eq!(code(&output), 1);
}

#[test]
fn a_schema_manifest_is_accepted_by_get() {
    let out = temp("schema2.json");
    let output = run(&[
        "compile",
        "fixtures/yang/real",
        "fixtures/yang/sonic",
        "--out",
        out.to_str().expect("path"),
    ]);
    assert_eq!(code(&output), 0);
    let output = run(&[
        "get",
        "--schema",
        out.to_str().expect("path"),
        "--datastore",
        "fixtures/config_db/clean.json",
        "--path",
        "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
    ]);
    assert_eq!(code(&output), 0, "{}", text(&output));
}
