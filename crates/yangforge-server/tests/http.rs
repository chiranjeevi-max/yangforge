// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! Route tests for every endpoint and the request policy.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::path::PathBuf;
use tower::ServiceExt;
use yangforge_server::{AppState, Config, router};

struct TestApp {
    state: AppState,
    app: axum::Router,
}

fn test_app() -> TestApp {
    test_app_with_config(test_config())
}

fn test_config() -> Config {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixtures = manifest.join("../../fixtures");
    Config {
        bind: "127.0.0.1".parse().expect("bind"),
        port: 4400,
        static_dir: manifest.join("../../web/dist"),
        fixtures_root: fixtures.clone(),
        allow_paths: Vec::new(),
        schema_dirs: vec![fixtures.join("yang/real"), fixtures.join("yang/sonic")],
        datastore: Some(fixtures.join("config_db/clean.json")),
        allowed_hosts: Vec::new(),
        clock_manual: true,
        clock_rate: 1.0,
        max_retained_runs: None,
    }
}

fn test_app_with_config(config: Config) -> TestApp {
    let state = AppState::load(config).expect("state");
    let app = router(state.clone());
    TestApp { state, app }
}

async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(header::HeaderName, &str)],
    body: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let mut has_host = false;
    for (name, value) in headers {
        if *name == header::HOST {
            has_host = true;
        }
        builder = builder.header(name, *value);
    }
    if !has_host {
        builder = builder.header(header::HOST, "127.0.0.1:4400");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"text": String::from_utf8_lossy(&bytes)}))
    };
    (status, headers, value)
}

async fn get(app: &axum::Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    call(app, Method::GET, uri, &[], None).await
}

async fn post(
    app: &axum::Router,
    uri: &str,
    body: Value,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    call(app, Method::POST, uri, &[], Some(body)).await
}

#[tokio::test]
async fn health_and_schema_carry_an_etag_and_answer_304() {
    let test = test_app();
    let (status, _, body) = get(&test.app, "/api/health").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.get("status"), Some(&json!("ok")));
    assert!(body.get("schema_id").is_some());
    assert_eq!(body["datastore"]["state"], json!(2));

    let (status, headers, body) = get(&test.app, "/api/schema").await;
    assert_eq!(status, StatusCode::OK);
    let etag = headers
        .get(header::ETAG)
        .and_then(|value| value.to_str().ok())
        .expect("etag")
        .to_string();
    assert!(body.get("node_count").and_then(Value::as_u64).unwrap_or(0) > 400);
    let modules = body["modules"].as_array().expect("modules");
    let sonic = modules
        .iter()
        .find(|module| module["name"] == json!("sonic-port"))
        .expect("sonic-port");
    assert_eq!(sonic["provenance"]["vendor"], json!("SONiC"));
    assert_eq!(sonic["provenance"]["license"], json!("Apache-2.0"));
    let ietf = modules
        .iter()
        .find(|module| module["name"] == json!("ietf-yang-types"))
        .expect("ietf-yang-types");
    assert_eq!(ietf["provenance"]["vendor"], json!("IETF"));
    let (status, _, body) = call(
        &test.app,
        Method::GET,
        "/api/schema",
        &[(header::IF_NONE_MATCH, etag.as_str())],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert_eq!(body, Value::Null);
}

#[tokio::test]
async fn schema_tree_node_and_search_page_deterministically() {
    let test = test_app();
    let (status, _, body) = get(&test.app, "/api/schema/tree?offset=0&limit=3").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.get("limit"), Some(&json!(3)));
    assert_eq!(
        body.get("nodes").and_then(Value::as_array).map(Vec::len),
        Some(3)
    );
    let (status, _, body) = get(
        &test.app,
        "/api/schema/node?path=/sonic-port:sonic-port/PORT/PORT_LIST",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.get("kind"), Some(&json!("list")));
    assert!(body.get("keys").and_then(Value::as_array).is_some());

    let (status, _, body) = get(&test.app, "/api/schema/search?q=PORT_LIST&limit=5").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.get("items")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    );
}

#[tokio::test]
async fn compile_rebuilds_the_active_generation_and_keeps_the_previous_on_failure() {
    let test = test_app();
    let before = test.state.generation().id;
    let (status, _, body) = post(
        &test.app,
        "/api/schema/compile",
        json!({"modules": [], "features": []}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("schema_id").and_then(Value::as_u64).unwrap_or(0) > before);
    let generation = test.state.generation().id;
    let snapshot = test.state.snapshot();
    assert_eq!(snapshot.generation.id, generation);
    assert!(!snapshot.datastore.entries.is_empty());
    let (status, _, body) = post(
        &test.app,
        "/api/schema/compile",
        json!({"modules": [{"name": "bad.yang", "source": "module bad {"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], json!("COMPILE_ERROR"));
    assert_eq!(test.state.generation().id, generation);
}

#[tokio::test]
async fn schema_replacement_protects_config_and_state_paths_by_default() {
    for state_only in [false, true] {
        let mut config = test_config();
        if state_only {
            config.datastore = None;
        }
        let test = test_app_with_config(config);
        let previous = test.state.snapshot();
        let protected = if state_only {
            &previous.state_store
        } else {
            &previous.datastore
        };
        assert!(!protected.entries.is_empty());
        let mut request = json!({"modules":[{
            "name":"probe.yang",
            "source":r#"module probe { namespace "urn:probe"; prefix p; leaf name { type string; } }"#
        }]});
        let (status, _, _) = post(&test.app, "/api/schema/compile", request.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        request["discard_unresolved"] = json!(false);
        let (status, _, body) = post(&test.app, "/api/schema/replace", request.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let detail = &body["error"]["details"];
        assert_eq!(detail["class"], "unresolved_stored_path");
        assert!(
            protected
                .entries
                .contains_key(detail["path"].as_str().expect("path"))
        );
        let active = test.state.snapshot();
        assert_eq!(active.generation.id, previous.generation.id);
        assert_eq!(active.datastore, previous.datastore);
        assert_eq!(active.state_store, previous.state_store);

        request["discard_unresolved"] = json!(true);
        let (status, _, body) = post(&test.app, "/api/schema/replace", request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let active = test.state.snapshot();
        assert!(active.datastore.entries.is_empty());
        assert!(active.state_store.entries.is_empty());
    }
}

#[tokio::test]
async fn every_listed_feature_is_accepted_by_compile() {
    let test = test_app();
    let (status, _, summary) = get(&test.app, "/api/schema").await;
    assert_eq!(status, StatusCode::OK);
    let features = summary["features"].as_array().cloned().unwrap_or_default();
    assert!(!features.is_empty(), "the test schema declares features");
    let (status, _, body) = post(
        &test.app,
        "/api/schema/compile",
        json!({"modules": [], "features": features}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn validation_reports_exact_counts_and_pages_findings() {
    let test = test_app();
    let (status, _, body) = post(
        &test.app,
        "/api/config/validate",
        json!({"snapshot": {"path": "config_db/clean.json"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["summary"]["error"], json!(0));
    assert_eq!(body["summary"]["unverifiable"], json!(4));
    assert_eq!(body["findings_total"], json!(4));

    let (status, _, body) = post(
        &test.app,
        "/api/config/validate",
        json!({"snapshot": {"path": "config_db/faults.json"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["summary"]["error"], json!(22));
    assert_eq!(body["summary"]["warning"], json!(2));
    assert_eq!(body["summary"]["unverifiable"], json!(17));
    assert_eq!(body["findings_total"], json!(41));
    assert_eq!(body["coverage"]["tables_mapped"], json!(7));
    assert_eq!(body["coverage"]["rows_skipped"], json!(2));
    let run = body["run_id"].as_str().expect("run id").to_string();

    let (status, _, body) = get(
        &test.app,
        &format!("/api/config/runs/{run}/findings?severity=error&limit=5"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], json!(22));
    assert_eq!(body["findings"].as_array().map(Vec::len), Some(5));
    assert_eq!(body["findings_total"], json!(41));
    assert_eq!(body["unverifiable_hidden"], json!(17));

    let (status, _, body) = get(
        &test.app,
        &format!("/api/config/runs/{run}/findings?severity=unverifiable&offset=15&limit=5"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], json!(17));
    assert_eq!(body["retained_matching"], json!(17));
    assert_eq!(body["unverifiable_hidden"], json!(0));
    let page = body["findings"].as_array().expect("findings");
    assert_eq!(page.len(), 2);
    assert!(
        page.iter()
            .all(|finding| finding["severity"] == json!("info"))
    );

    let (status, _, body) = get(
        &test.app,
        &format!("/api/config/runs/{run}/findings?severity=info"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], json!(0));
    assert_eq!(body["returned"], json!(0));

    let (status, _, body) = get(
        &test.app,
        &format!("/api/config/runs/{run}/findings?table=NO_SUCH_TABLE"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["unverifiable_hidden"], json!(17));

    let (status, _, body) = post(
        &test.app,
        "/api/config/validate",
        json!({"snapshot": {"path": "config_db/faults.json"}, "strict": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["summary"]["error"], json!(24));
    assert_eq!(body["summary"]["warning"], json!(0));
}

#[tokio::test]
async fn import_and_export_round_trip_through_the_canonical_instance() {
    let test = test_app();
    let (status, _, body) = post(
        &test.app,
        "/api/config/import",
        json!({"snapshot": {"path": "config_db/clean.json"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["format"], json!("yangforge.instance.v1"));
    assert!(body["tables"]["PORT"]["rows"]["Ethernet0"]["pointer"].is_string());
    let instance = body.clone();
    let (status, _, body) = post(
        &test.app,
        "/api/config/export",
        json!({"tables": instance["tables"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let content = body["content"].as_str().expect("content");
    assert!(content.contains("\"PORT\""));
    assert!(content.contains("Ethernet0"));
}

#[tokio::test]
async fn export_refuses_skipped_fields_and_invalid_members() {
    let test = test_app();
    let raw = json!({"ACL_TABLE":{"a/b":{"ports":["Ethernet0", 1]}}});
    let (_, _, imported) = post(
        &test.app,
        "/api/config/import",
        json!({
            "snapshot":{"inline": raw.to_string()}
        }),
    )
    .await;
    let path = "/ACL_TABLE/a~1b/ports/1";
    assert_eq!(imported["issues"][0]["pointer"], path);
    for input in [raw, imported] {
        let (status, _, body) = post(&test.app, "/api/config/export", input).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"]["details"]["pointer"], path);
    }
    for ports in [
        json!(["Ethernet0", 1]),
        json!({"array":["Ethernet0", 1]}),
        json!({"array":["Ethernet0"],"scalar":"Ethernet0"}),
        json!({"scalar":["Ethernet0"]}),
        json!({"array":"Ethernet0"}),
    ] {
        let (status, _, body) = post(
            &test.app,
            "/api/config/export",
            json!({
                "tables":{"ACL_TABLE":{"rows":{"a/b":{"fields":{"ports":ports}}}}}
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
}

#[tokio::test]
async fn export_checks_row_keys_even_without_import_diagnostics() {
    let test = test_app();
    for (raw, class, pointer) in [
        (
            json!({"PORT":{"Eth/0~a|extra":{"alias":"bad"}}}),
            "key_shape",
            "/PORT/Eth~10~0a|extra",
        ),
        (
            json!({"VLAN_MEMBER":{"Ethernet0":{"tagging_mode":"tagged"}}}),
            "missing_key",
            "/VLAN_MEMBER/Ethernet0",
        ),
        (
            json!({"BGP_NEIGHBOR":{"10.0.0.1":{}, "default|10.0.0.1":{}}}),
            "duplicate_key",
            "/BGP_NEIGHBOR/default|10.0.0.1",
        ),
    ] {
        let snapshot = json!({"snapshot":{"inline":raw.to_string()}});
        let (status, _, imported) = post(&test.app, "/api/config/import", snapshot.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(imported["issues"][0]["kind"], class);
        let (status, _, report) = post(&test.app, "/api/config/validate", snapshot).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            report["findings"]
                .as_array()
                .expect("findings")
                .iter()
                .any(|f| f["class"] == class && f["pointer"] == pointer),
            "{report}"
        );
        let mut tables = json!({"tables":imported["tables"]});
        if class == "duplicate_key" {
            // Diagnostic import only retains one row at a colliding key.
            tables["tables"]["BGP_NEIGHBOR"]["rows"]["10.0.0.1"] = json!({});
        }
        for input in [tables, raw, imported] {
            let (status, _, body) = post(&test.app, "/api/config/export", input).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
            assert_eq!(body["error"]["details"]["pointer"], pointer);
            assert_eq!(body["error"]["details"]["class"], class);
        }
    }
}

#[tokio::test]
async fn export_rejects_repeated_json_names_before_decoding_the_tree() {
    let test = test_app();
    for (body, pointer) in [
        (r#"{"PORT":{"Eth/0":{},"Eth/0":{}}}"#, "/PORT/Eth~10"),
        (
            r#"{"PORT":{"Ethernet0":{"mtu":"1500","mtu":"9100"}}}"#,
            "/PORT/Ethernet0/mtu",
        ),
        (
            r#"{"tables":{"PORT":{"rows":{"Eth/0~x":{},"Eth/0~x":{}}}}}"#,
            "/tables/PORT/rows/Eth~10~0x",
        ),
        (
            r#"{"tables":{"PORT":{"rows":{"Ethernet0":{"fields":{"mtu":"1500","mtu":"9100"}}}}}}"#,
            "/tables/PORT/rows/Ethernet0/fields/mtu",
        ),
    ] {
        let request = Request::post("/api/config/export")
            .header(header::HOST, "127.0.0.1:4400")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .expect("request");
        let response = test.app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let error: Value = serde_json::from_slice(&bytes).expect("error");
        assert_eq!(error["error"]["details"]["class"], "duplicate_json_key");
        assert_eq!(error["error"]["details"]["pointer"], pointer);
    }
}

#[tokio::test]
async fn raw_and_wrapped_exports_apply_defaults_and_preserve_unknown_data() {
    let test = test_app();
    let raw = json!({
        "BGP_NEIGHBOR":{"10.0.0.1":{"asn":"600","other":"1"}},
        "CUSTOM":{"a/b~c":{"ports":["a","b"]}}
    });
    let wrapped = json!({"tables":{
        "BGP_NEIGHBOR":{"rows":{"10.0.0.1":{"fields":{"asn":{"scalar":"600"},"other":"1"}}}},
        "CUSTOM":{"rows":{"a/b~c":{"fields":{"ports":{"array":["a","b"]}}}}}
    }});
    let (_, _, imported) = post(
        &test.app,
        "/api/config/import",
        json!({"snapshot":{"inline":raw.to_string()}}),
    )
    .await;
    for input in [raw, wrapped, imported] {
        let (status, _, body) = post(&test.app, "/api/config/export", input).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let snapshot: Value =
            serde_json::from_str(body["content"].as_str().expect("content")).expect("snapshot");
        assert_eq!(
            snapshot,
            json!({
                "BGP_NEIGHBOR":{"default|10.0.0.1":{"asn":"600","other":"1"}},
                "CUSTOM":{"a/b~c":{"ports":["a","b"]}}
            })
        );
    }
}

#[tokio::test]
async fn export_preserves_raw_tables_named_like_import_metadata() {
    let test = test_app();
    for raw in [
        json!({"PORT":{"Ethernet0":{"mtu":"1500"}}, "tables":{}}),
        json!({"tables":{"row":{"rows":"raw column", "fields":["a"]}}}),
        json!({"tables":{"PORT":{}}, "format":{}, "issues":{}}),
    ] {
        let (status, _, imported) = post(
            &test.app,
            "/api/config/import",
            json!({"snapshot":{"inline":raw.to_string()}}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{imported}");
        for input in [raw.clone(), json!({"tables":imported["tables"]}), imported] {
            let (status, _, result) = post(&test.app, "/api/config/export", input).await;
            assert_eq!(status, StatusCode::OK, "{result}");
            let output: Value = serde_json::from_str(result["content"].as_str().expect("content"))
                .expect("snapshot");
            assert_eq!(output, raw);
        }
    }
}

#[tokio::test]
async fn export_distinguishes_an_empty_instance_from_one_empty_table() {
    let test = test_app();
    for (input, expected) in [
        (json!({"tables":{}}), json!({})),
        (
            json!({"format":"yangforge.instance.v1","tables":{}}),
            json!({}),
        ),
        (
            json!({"tables":{"tables":{"rows":{}}}}),
            json!({"tables":{}}),
        ),
    ] {
        let (status, _, result) = post(&test.app, "/api/config/export", input).await;
        assert_eq!(status, StatusCode::OK, "{result}");
        let output: Value =
            serde_json::from_str(result["content"].as_str().expect("content")).expect("snapshot");
        assert_eq!(output, expected);
    }
}

#[tokio::test]
async fn export_rejects_unwrapped_data_next_to_an_import() {
    let test = test_app();
    for input in [
        json!({"tables":{"PORT":{"rows":{}}}, "VLAN":{"Vlan2":{"vlanid":"2"}}}),
        json!({"tables":{"PORT":{"rows":{}}}, "coverage":{"row":{"field":"lost"}}}),
        json!({"tables":{"PORT":{"rows":{}, "Ethernet0":{"alias":"lost"}}}}),
        json!({"tables":{"PORT":{"rows":{"Ethernet0":{"fields":{}, "alias":"lost"}}}}}),
        json!({"tables":{}, "format":"yangforge.instance.v2"}),
    ] {
        let (status, _, result) = post(&test.app, "/api/config/export", input).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{result}");
    }
}

#[tokio::test]
async fn config_export_keeps_json_member_names_intact() {
    let test = test_app();
    let (status, _, body) = post(
        &test.app,
        "/api/config/export",
        json!({"tables": {
            "PORT": {
                "rows": {
                    "Eth/0": {"fields": {"speed": "1000", "alias": "e/0"}},
                    "Eth\"0": {"fields": {"speed": "1001"}}
                }
            }
        }}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let content = body["content"].as_str().expect("content");
    let parsed: Value = serde_json::from_str(content)
        .unwrap_or_else(|error| panic!("export is not valid JSON ({error}): {content}"));
    assert_eq!(parsed["PORT"]["Eth/0"]["speed"], json!("1000"));
    assert_eq!(parsed["PORT"]["Eth/0"]["alias"], json!("e/0"));
    assert_eq!(parsed["PORT"]["Eth\"0"]["speed"], json!("1001"));
    assert!(
        !content.contains("Eth~10"),
        "a slash in a member name is not an RFC 6901 token: {content}"
    );
}

#[tokio::test]
async fn diff_orders_dependencies_and_blocks_a_delete_while_referenced() {
    let test = test_app();
    let (status, _, body) = post(
        &test.app,
        "/api/diff",
        json!({
            "before": {"path": "diff/create-target-before.json"},
            "after": {"path": "diff/create-target-after.json"},
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ops = body["ops"].as_array().expect("ops");
    let position = |table: &str| {
        ops.iter()
            .position(|op| op.get("table").and_then(Value::as_str) == Some(table))
            .unwrap_or(usize::MAX)
    };
    assert!(position("PORT") < position("VLAN_MEMBER"));
    assert!(position("VLAN") < position("VLAN_MEMBER"));
    let plan_id = body["plan_id"].as_str().expect("plan id").to_string();
    let (status, _, body) = get(&test.app, &format!("/api/diff/{plan_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["counts"]["create"], json!(3));

    let (status, _, _) = post(
        &test.app,
        "/api/diff",
        json!({
            "before": {"path": "diff/create-target-after.json"},
            "after": {"path": "diff/create-target-before.json"},
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, body) = get(
        &test.app,
        &format!("/api/export?view=plan&format=json&plan_id={plan_id}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], json!(ops.len()));
    let exported = body["rows"].as_array().expect("rows");
    assert!(exported.iter().all(|row| row["op"] != json!("delete")));
    let (status, _, _) = get(
        &test.app,
        "/api/export?view=plan&format=json&plan_id=missing",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, body) = post(
        &test.app,
        "/api/diff",
        json!({
            "before": {"path": "diff/blocked-delete-before.json"},
            "after": {"path": "diff/blocked-delete-after.json"},
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], json!("PLAN_BLOCKED"));
    assert_eq!(
        body["error"]["details"]["class"],
        json!("delete_while_referenced")
    );
}

#[tokio::test]
async fn gnmi_get_set_and_clock_are_atomic() {
    let test = test_app();
    let path = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/get",
        json!({"path": path, "type": "ALL"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["notification"][0]["update"][0]["value"], json!(9100));

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update": [{"path": path, "value": 99999}]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["details"]["class"], json!("range_violation"));
    let after = test
        .state
        .datastore()
        .get(path)
        .and_then(|entry| entry.value.scalar().map(str::to_string));
    assert_eq!(after.as_deref(), Some("9100"));

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update": [{"path": path, "value": 9000}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["changes"][0]["value"], json!("9000"));

    let (status, _, body) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 100})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["tick"], json!(176722560010u64));
}

#[test]
fn a_canceled_set_holds_the_writer_until_candidate_work_finishes() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (started, running) = tokio::sync::oneshot::channel();
        let (release, blocked) = tokio::sync::oneshot::channel();
        let blocker = tokio::task::spawn_blocking(move || {
            let _ = started.send(());
            let _ = blocked.blocking_recv();
        });
        running.await.expect("blocking worker started");

        let path = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
        let set = || json!({"update": [{"path": path, "value": 9200}]});
        let mut canceled = Box::pin(post(&test.app, "/api/gnmi/set", set()));
        assert!(futures_util::poll!(&mut canceled).is_pending());
        drop(canceled);

        let mut competing = Box::pin(post(&test.app, "/api/gnmi/set", set()));
        let response = futures_util::poll!(&mut competing);
        drop(competing);
        release.send(()).expect("unblock worker");
        blocker.await.expect("blocking worker finished");
        let std::task::Poll::Ready((status, _, body)) = response else {
            panic!("a canceled Set released the writer while its work was pending");
        };
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"]["code"], json!("BUSY"));

        // A job submitted to the single blocking worker after the Set waits
        // for the canceled candidate to finish and release its guard.
        tokio::task::spawn_blocking(|| {})
            .await
            .expect("drain worker");
        let (_, _, body) = post(&test.app, "/api/gnmi/get", json!({"path": path})).await;
        assert_eq!(body["notification"][0]["update"][0]["value"], json!(9100));
        let (status, _, body) = post(&test.app, "/api/gnmi/set", set()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    });
}

#[tokio::test]
async fn a_union_leafref_key_set_is_accepted_and_reported_unverifiable() {
    let test = test_app();
    let entry = "sonic-vlan:/sonic-vlan/VLAN_MEMBER/VLAN_MEMBER_LIST[name=Vlan100][port=Ethernet0]";
    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"replace": [{
            "path": "sonic-vlan:/sonic-vlan/VLAN_MEMBER",
            "value": {"VLAN_MEMBER_LIST": [{
                "name": "Vlan100",
                "port": "Ethernet0",
                "tagging_mode": "untagged"
            }]}
        }]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["applied"], json!(true));
    assert!(
        body["unverifiable"].as_array().is_some_and(|items| items
            .iter()
            .any(|item| item.as_str().is_some_and(|text| text.contains("port")))),
        "{body}"
    );
    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/get",
        json!({"path": entry, "type": "CONFIG"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let updates = body["notification"][0]["update"]
        .as_array()
        .expect("updates");
    let tagging = updates
        .iter()
        .find(|update| {
            update["path"]
                .as_str()
                .is_some_and(|path| path.ends_with("/tagging_mode"))
        })
        .and_then(|update| update.get("value"));
    assert_eq!(tagging, Some(&json!("untagged")), "{body}");
}

#[tokio::test]
async fn a_config_write_to_a_state_overlaid_leaf_is_visible_on_the_default_read() {
    let test = test_app();
    let path = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/index";
    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/get",
        json!({"path": path, "type": "ALL"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["notification"][0]["update"][0]["value"], json!(1));

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update": [{"path": path, "value": 2}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["applied"], json!(true));

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/get",
        json!({"path": path, "type": "ALL"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["notification"][0]["update"][0]["value"],
        json!(2),
        "the default read must show the written configuration value: {body}"
    );

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/get",
        json!({"path": path, "type": "CONFIG"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["notification"][0]["update"][0]["value"], json!(2));

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/get",
        json!({"path": path, "type": "STATE"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["notification"][0]["update"][0]["value"],
        json!(1),
        "the overlay remains the state reading: {body}"
    );
}

#[tokio::test]
async fn a_set_error_pointer_addresses_the_request_operand() {
    let test = test_app();
    let path = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update": [{"path": path, "value": "not-a-number"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        body["error"]["details"]["pointer"],
        json!("/update/0/value"),
        "{body}"
    );

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update": [{
            "path": "sonic-port:/sonic-port/PORT/PORT_LIST[bogus=Ethernet0]/mtu",
            "value": 9000
        }]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        body["error"]["details"]["pointer"],
        json!("/update/0/path"),
        "{body}"
    );

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"replace": [{
            "path": "sonic-vlan:/sonic-vlan/VLAN",
            "value": {"VLAN_LIST": [{"name": "Vlan200", "vlanid": 5000}]}
        }]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        body["error"]["details"]["pointer"],
        json!("/replace/0/value/VLAN_LIST/0/vlanid"),
        "{body}"
    );

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"delete": ["sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/"]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        body["error"]["details"]["pointer"],
        json!("/delete/0"),
        "{body}"
    );
}

#[tokio::test]
async fn request_policy_refuses_foreign_hosts_origins_and_media_types() {
    let test = test_app();
    let (status, _, body) = call(
        &test.app,
        Method::GET,
        "/api/health",
        &[(header::HOST, "evil.example")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], json!("FORBIDDEN"));

    let (status, _, body) = call(
        &test.app,
        Method::GET,
        "/api/health",
        &[(header::ORIGIN, "https://evil.example")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], json!("FORBIDDEN"));

    let (status, _, _body) = call(
        &test.app,
        Method::GET,
        "/api/health",
        &[(
            header::HeaderName::from_static("sec-fetch-site"),
            "cross-site",
        )],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/config/validate")
        .header(header::HOST, "127.0.0.1:4400")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("{}"))
        .expect("request");
    let response = test.app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let value: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(value["error"]["code"], json!("UNSUPPORTED_MEDIA_TYPE"));

    let (status, _, body) = call(&test.app, Method::GET, "/api/nope", &[], None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], json!("NOT_FOUND"));

    let (status, _, body) = call(&test.app, Method::DELETE, "/api/health", &[], None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["error"]["code"], json!("INVALID_REQUEST"));
}

#[tokio::test]
async fn an_oversize_body_answers_413_with_the_envelope() {
    let test = test_app();
    let huge = "x".repeat(9 * 1024 * 1024);
    let body = json!({"snapshot": {"inline": huge}, "pad": ""});
    let (status, _, body) = post(&test.app, "/api/config/validate", body).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], json!("LIMIT_EXCEEDED"));
}

#[tokio::test]
async fn a_load_path_escape_is_refused() {
    let test = test_app();
    let (status, _, body) = post(
        &test.app,
        "/api/config/validate",
        json!({"snapshot": {"path": "../etc/passwd"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], json!("FORBIDDEN"));
}

#[tokio::test]
async fn stale_validation_links_cannot_target_a_restarted_server() {
    let old = test_app();
    let new = test_app();
    let validate = |file: &str| json!({"snapshot":format!("config_db/{file}.json")});
    let (_, _, first) = post(&old.app, "/api/config/validate", validate("faults")).await;
    let (status, _, _) = post(&new.app, "/api/config/validate", validate("clean")).await;
    assert_eq!(status, StatusCode::OK);
    let run = first["run_id"].as_str().expect("old run");
    for uri in [
        format!("/api/config/runs/{run}/findings"),
        format!("/api/config/runs/{run}/export"),
        format!("/api/export?view=findings&run_id={run}"),
        format!("/api/export?view=findings&run_id={run}&format=markdown"),
    ] {
        assert_eq!(get(&new.app, &uri).await.0, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn a_late_stop_cannot_cancel_a_new_servers_subscription() {
    let old = test_app();
    let new = test_app();
    let request = json!({"subscription":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/alias","mode":"ON_CHANGE"}]});
    let (_, _, first) = post(&old.app, "/api/gnmi/subscribe", request.clone()).await;
    let (_, _, second) = post(&new.app, "/api/gnmi/subscribe", request).await;
    for (response, cancelled) in [(first, false), (second, true)] {
        let id = response["subscription"].as_str().expect("subscription");
        let uri = format!("/api/gnmi/subscribe/{id}");
        let (status, _, reply) = call(&new.app, Method::DELETE, &uri, &[], None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(reply["cancelled"], cancelled);
    }
}

#[tokio::test]
async fn findings_exports_use_the_requested_run_in_both_formats() {
    let test = test_app();
    let (status, _, first) = post(
        &test.app,
        "/api/config/validate",
        json!({"snapshot":"config_db/faults.json"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let run = first["run_id"].as_str().expect("id");
    let (status, _, _) = post(
        &test.app,
        "/api/config/validate",
        json!({"snapshot":"config_db/clean.json"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, latest) = get(&test.app, "/api/export?view=findings").await;
    assert_eq!(latest["total"], 4);
    let uri = format!("/api/config/runs/{run}/export");
    let (status, _, body) = get(&test.app, &uri).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 41);
    let (status, _, body) = get(&test.app, &format!("{uri}?format=markdown")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body["text"]
            .as_str()
            .expect("markdown")
            .contains("/PORT/Ethernet1/mtu")
    );
}

#[tokio::test]
async fn export_limits_rows_and_sets_an_attachment() {
    let test = test_app();
    let (status, _, _) = post(
        &test.app,
        "/api/config/validate",
        json!({"snapshot": {"path": "config_db/faults.json"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, body) = get(&test.app, "/api/export?view=findings&format=json").await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers.get(header::CONTENT_DISPOSITION).is_some());
    assert_eq!(body["total"], json!(41));
    assert_eq!(body["exported"], json!(41));
    assert_eq!(body["truncated"], json!(false));
    let (status, headers, _) = get(&test.app, "/api/export?view=findings&format=markdown").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/markdown"))
    );
}

#[tokio::test]
async fn a_built_spa_serves_index_and_hashed_assets() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixtures = manifest.join("../../fixtures");
    let static_dir = std::env::temp_dir().join(format!("yangforge-static-{}", std::process::id()));
    std::fs::create_dir_all(static_dir.join("assets")).expect("static dir");
    std::fs::write(
        static_dir.join("index.html"),
        "<!doctype html><title>x</title>",
    )
    .expect("index");
    std::fs::write(static_dir.join("assets/app.js"), "console.log(1);").expect("asset");
    let config = Config {
        port: 4400,
        static_dir: static_dir.clone(),
        fixtures_root: fixtures.clone(),
        schema_dirs: vec![fixtures.join("yang/real"), fixtures.join("yang/sonic")],
        datastore: Some(fixtures.join("config_db/clean.json")),
        clock_manual: true,
        ..Config::default()
    };
    let state = AppState::load(config).expect("state");
    let app = router(state);
    let (status, headers, _) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/html"))
    );
    let (status, headers, _) = get(&app, "/assets/app.js").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/javascript"))
    );
    let (status, _, _) = get(&app, "/schema").await;
    assert_eq!(status, StatusCode::OK);
    let _ = std::fs::remove_dir_all(static_dir);
}

#[tokio::test]
async fn a_final_wildcard_expands_get_and_subscribe() {
    let test = test_app();
    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/get",
        json!({"path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/*"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let updates = body["notification"][0]["update"]
        .as_array()
        .map(Vec::len)
        .unwrap_or(0);
    assert!(updates >= 5, "{body}");

    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/subscribe",
        json!({"subscription": [{
            "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/*",
            "mode": "SAMPLE",
            "sample_interval": 100
        }]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["first_seq"].as_u64().unwrap_or(0) >= 1);
    assert!(
        body["paths"][0]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("[name=Ethernet0]"))
    );
}

#[tokio::test]
async fn a_mutating_route_enforces_media_type_and_origin() {
    let test = test_app();
    let body = r#"{"update":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","value":9000}]}"#;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/gnmi/set")
        .header(header::HOST, "127.0.0.1:4400")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(body))
        .expect("request");
    let response = test.app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/gnmi/set")
        .header(header::HOST, "127.0.0.1:4400")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::from(body))
        .expect("request");
    let response = test.app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        test.state
            .datastore()
            .get("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu")
            .and_then(|entry| entry.value.scalar()),
        Some("9100")
    );
}

#[tokio::test]
async fn the_spa_answers_503_until_the_build_exists() {
    // web/dist is a build artifact that exists once the web tree has landed.
    // Point this case at a directory that is guaranteed absent so it still
    // exercises the 503 path rather than depending on the checkout state.
    let missing =
        std::env::temp_dir().join(format!("yangforge-missing-static-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&missing);
    let test = test_app_with_config(Config {
        static_dir: missing,
        ..test_config()
    });
    let (status, _, body) = get(&test.app, "/").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], json!("UI_NOT_BUILT"));
}

#[tokio::test]
async fn the_concurrency_pools_are_bounded() {
    let test = test_app();
    let first = test.state.acquire_compile().expect("first compile");
    let second = test.state.acquire_compile().expect("second compile");
    assert!(test.state.acquire_compile().is_err());
    drop(first);
    drop(second);
    assert!(test.state.acquire_compile().is_ok());

    let mut permits = Vec::new();
    for _ in 0..4 {
        permits.push(test.state.acquire_work().expect("work permit"));
    }
    assert!(test.state.acquire_work().is_err());
    for (route, input) in [
        ("/api/config/import", json!({"snapshot":{"inline":"{}"}})),
        ("/api/config/export", json!({})),
    ] {
        let (status, _, body) = post(&test.app, route, input).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"]["code"], "BUSY");
    }
    permits.clear();
    assert!(test.state.acquire_work().is_ok());
}

#[tokio::test]
async fn retained_runs_evict_the_oldest() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixtures = manifest.join("../../fixtures");
    let config = Config {
        max_retained_runs: Some(2),
        schema_dirs: vec![fixtures.join("yang/real"), fixtures.join("yang/sonic")],
        fixtures_root: fixtures.clone(),
        datastore: Some(fixtures.join("config_db/clean.json")),
        clock_manual: true,
        ..Config::default()
    };
    let state = AppState::load(config).expect("state");
    let app = router(state);
    let mut ids = Vec::new();
    for _ in 0..3 {
        let (status, _, body) = post(
            &app,
            "/api/config/validate",
            json!({"snapshot": {"path": "config_db/clean.json"}}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        ids.push(body["run_id"].as_str().expect("id").to_string());
    }
    let (status, _, _) = get(&app, &format!("/api/config/runs/{}/findings", ids[0])).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = get(
        &app,
        &format!("/api/export?view=findings&run_id={}", ids[0]),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = get(&app, &format!("/api/config/runs/{}/findings", ids[2])).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_large_value_is_refused_before_a_subscription_exists() {
    let test = test_app();
    let (status, _, body) = post(
        &test.app,
        "/api/gnmi/subscribe",
        json!({"subscription": [{
            "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
            "mode": "SAMPLE",
            "sample_interval": 0
        }]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        body["error"]["details"]["class"],
        json!("sample_interval_range")
    );
}
