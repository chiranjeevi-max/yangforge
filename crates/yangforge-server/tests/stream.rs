// Test bodies use expect() and panic!() to fail with a useful message; the
// production panic-free rule is enforced by scripts/check-no-panics.sh.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

//! SSE semantics: sync, SAMPLE, ON_CHANGE, Last-Event-ID, and typed closes.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tower::ServiceExt;
use yangforge_server::{AppState, Config, router};

struct TestApp {
    state: AppState,
    app: axum::Router,
}

fn test_app() -> TestApp {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixtures = manifest.join("../../fixtures");
    let config = Config {
        port: 4400,
        static_dir: manifest.join("../../web/dist"),
        fixtures_root: fixtures.clone(),
        schema_dirs: vec![fixtures.join("yang/real"), fixtures.join("yang/sonic")],
        datastore: Some(fixtures.join("config_db/clean.json")),
        clock_manual: true,
        ..Config::default()
    };
    let state = AppState::load(config).expect("state");
    let app = router(state.clone());
    TestApp { state, app }
}

async fn post(app: &axum::Router, uri: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:4400")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn subscribe(app: &axum::Router, body: Value) -> (StatusCode, Value) {
    post(app, "/api/gnmi/subscribe", body).await
}

async fn events_request(
    app: &axum::Router,
    id: &str,
    last: Option<u64>,
) -> axum::response::Response {
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/gnmi/subscribe/{id}/events"))
        .header(header::HOST, "127.0.0.1:4400");
    if let Some(last) = last {
        builder = builder.header("last-event-id", last.to_string());
    }
    let request = builder.body(Body::empty()).expect("request");
    app.clone().oneshot(request).await.expect("response")
}

async fn collect_events(response: axum::response::Response, wanted: usize) -> String {
    let mut body = response.into_body();
    let mut out = String::new();
    let mut seen = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline && seen < wanted {
        let frame = tokio::time::timeout(Duration::from_millis(800), body.frame()).await;
        let Ok(Some(Ok(frame))) = frame else {
            break;
        };
        if let Ok(data) = frame.into_data()
            && let Ok(text) = String::from_utf8(data.to_vec())
        {
            seen = seen.saturating_add(text.matches("event: ").count());
            out.push_str(&text);
        }
    }
    out
}

#[test]
fn sse_sample_is_reproducible_and_seq_is_monotonic() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                "mode": "SAMPLE",
                "sample_interval": "100ms"
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let (status, _) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 500})).await;
        assert_eq!(status, StatusCode::OK);
        let response = events_request(&test.app, &id, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/event-stream")
        );
        let text = collect_events(response, 3).await;
        assert!(text.contains("event: sync"), "{text}");
        assert!(text.contains("event: update"), "{text}");
        assert!(text.contains("\"reason\":\"sample\""), "{text}");
        let mut last = 0u64;
        for line in text.lines().filter(|line| line.starts_with("id: ")) {
            let seq: u64 = line.trim_start_matches("id: ").parse().expect("seq");
            assert!(seq > last, "{text}");
            last = seq;
        }
        assert!(last >= 3, "{text}");
    });
}

async fn read_events(app: &axum::Router, id: &str, wanted: usize) -> Vec<Value> {
    collect_events(events_request(app, id, None).await, wanted)
        .await
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .map(|line| serde_json::from_str(line).expect("event"))
        .collect()
}

const ALIAS: &str = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/alias";
const ADMIN: &str = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status";

async fn advance(app: &axum::Router, ms: u64) {
    let (status, body) = post(app, "/api/gnmi/clock", json!({"advance_ms":ms})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn samples_start_at_subscription_time_and_keep_separate_intervals() {
    let test = test_app();
    advance(&test.app, 5000).await;
    let (status, body) = subscribe(
        &test.app,
        json!({"subscription":[
            {"path":ALIAS,"mode":"SAMPLE","sample_interval":"1s","updates_only":true},
            {"path":ALIAS,"mode":"SAMPLE","sample_interval":"2s","updates_only":true}
        ]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body["subscription"].as_str().expect("id");
    advance(&test.app, 1000).await;
    let events = read_events(&test.app, id, 2).await;
    assert_eq!(events.len(), 2);
    for event in events {
        assert_eq!(
            event["ts_ns"],
            yangforge_core::gnmi::START_NS + 6_000_000_000,
            "{event}"
        );
    }
}

#[tokio::test]
async fn simultaneous_heartbeats_deliver_an_overlapping_delete_once() {
    check_heartbeat_delete("1s", "1s").await;
}

#[tokio::test]
async fn staggered_heartbeats_deliver_an_overlapping_delete_once() {
    check_heartbeat_delete("1s", "2s").await;
    check_heartbeat_delete("2s", "1s").await;
}

async fn check_heartbeat_delete(subtree_interval: &str, leaf_interval: &str) {
    let test = test_app();
    let port = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]";
    let (status, body) = subscribe(
        &test.app,
        json!({"subscription":[
            {"path":port,"mode":"ON_CHANGE","updates_only":true,"heartbeat_interval":subtree_interval},
            {"path":ALIAS,"mode":"ON_CHANGE","updates_only":true,"heartbeat_interval":leaf_interval},
            {"path":ADMIN,"mode":"ON_CHANGE","updates_only":true,"heartbeat_interval":"2s"},
            {"path":ALIAS,"mode":"SAMPLE","updates_only":true,"sample_interval":"2s"}
        ]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body["subscription"].as_str().expect("id");

    // Hold back the change notification until the heartbeat has read the new store.
    let subscriptions = &test.state.inner.subscriptions;
    let sub = subscriptions
        .lock()
        .expect("subscriptions")
        .remove(id)
        .expect("watch");
    let remaining_bytes = {
        let sub = sub.lock().expect("subscription");
        sub.paths[0].history_bytes() - sub.paths[1].history_bytes()
    };
    let (status, result) = post(&test.app, "/api/gnmi/set", json!({"delete":[ALIAS]})).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    subscriptions
        .lock()
        .expect("subscriptions")
        .insert(id.to_owned(), sub.clone());
    advance(&test.app, 1000).await;
    let count = {
        let sub = sub.lock().expect("subscription");
        let next_tick = test.state.now_ns() + 1_000_000_000;
        let [subtree, leaf, admin, sample] = sub.paths.as_slice() else {
            panic!("expected all four watches");
        };
        assert_eq!(subtree.heartbeat_due(next_tick), subtree_interval == "1s");
        assert_eq!(leaf.heartbeat_due(next_tick), leaf_interval == "1s");
        assert!(admin.heartbeat_due(next_tick));
        assert_eq!(leaf.history_bytes(), 0);
        assert_eq!(subtree.history_bytes(), remaining_bytes);
        assert!(sample.history_bytes() > 0);
        sub.ring.len()
    };
    yangforge_server::routes::stream::notify_change(
        &test.state,
        &[yangforge_core::gnmi::Change {
            op: "delete",
            path: ALIAS.to_owned(),
            previous: Some(yangforge_core::gnmi::StoreValue::Scalar("e0".into())),
            value: None,
        }],
    );

    assert_eq!(sub.lock().expect("subscription").ring.len(), count);
    let events = read_events(&test.app, id, count).await;
    assert_eq!(
        events
            .iter()
            .any(|event| event["path"] == ADMIN && event["reason"] == "heartbeat"),
        subtree_interval == "1s"
    );
    let alias: Vec<_> = events
        .iter()
        .filter(|event| event["path"] == ALIAS)
        .collect();
    assert_eq!(alias.len(), 1, "{alias:?}");
    assert_eq!(alias[0]["reason"], "heartbeat");
    assert_eq!(alias[0]["op"], "delete");
    assert_eq!(alias[0]["previous"], "e0");
    assert!(alias[0]["value"].is_null());
}

#[tokio::test]
async fn updates_only_seeds_the_baseline_without_emitting_sync() {
    let test = test_app();
    let (status, body) = subscribe(&test.app, json!({"subscription":[
        {"path":ALIAS,"mode":"ON_CHANGE","updates_only":true,"heartbeat_interval":"1s"},
        {"path":ADMIN,"mode":"ON_CHANGE","heartbeat_interval":"1s"},
        {"path":ALIAS,"mode":"SAMPLE","sample_interval":"1s","updates_only":true,"suppress_redundant":true}
    ]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body["subscription"].as_str().expect("id");
    assert_eq!(body["first_seq"], 1);
    advance(&test.app, 500).await;
    let (status, _) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update":[{"path":ADMIN,"value":"down"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    advance(&test.app, 500).await;
    advance(&test.app, 500).await;
    let events = read_events(&test.app, id, 4).await;
    let seen: Vec<_> = events
        .iter()
        .map(|event| {
            (
                event["path"].as_str().expect("path"),
                event["reason"].as_str().expect("reason"),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (ADMIN, "sync"),
            (ADMIN, "change"),
            (ALIAS, "heartbeat"),
            (ADMIN, "heartbeat")
        ]
    );
}

#[tokio::test]
async fn overlapping_watches_share_set_events_but_keep_their_heartbeat_deadlines() {
    let test = test_app();
    let port = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]";
    let watch = json!({"path":port, "mode":"ON_CHANGE", "updates_only":true});
    let mut paths = vec![watch; 255];
    paths.push(json!({
        "path":ALIAS, "mode":"ON_CHANGE", "updates_only":true, "heartbeat_interval":"1s"
    }));
    let (status, body) = subscribe(&test.app, json!({"subscription":paths})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body["subscription"].as_str().expect("id");
    advance(&test.app, 500).await;
    let updates = json!([
        {"path":ALIAS,"value":"uplink"},
        {"path":ADMIN,"value":"down"},
        {"path":format!("{port}/mtu"),"value":9000},
        {"path":format!("{port}/speed"),"value":40000},
        {"path":format!("{port}/fec"),"value":"none"}
    ]);
    let (status, body) = post(&test.app, "/api/gnmi/set", json!({"update":updates})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    advance(&test.app, 500).await;
    advance(&test.app, 500).await;
    let (status, body) = post(&test.app, "/api/gnmi/set", json!({"delete":[ALIAS]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    {
        let subscriptions = test
            .state
            .inner
            .subscriptions
            .lock()
            .expect("subscriptions");
        let sub = subscriptions
            .get(id)
            .expect("watch")
            .lock()
            .expect("subscription");
        assert!(sub.closed.is_none(), "{:?}", sub.closed);
        assert_eq!(sub.seq, 7);
        let alias = sub.paths.last().expect("alias watch");
        assert_eq!(alias.history_bytes(), 0);
    }
    let events = read_events(&test.app, id, 7).await;
    assert_eq!(events.len(), 7);
    for update in updates.as_array().expect("updates") {
        assert!(
            events[..5]
                .iter()
                .any(|event| event["path"] == update["path"] && event["value"] == update["value"]),
            "{update}"
        );
    }
    assert_eq!(events[5]["path"], ALIAS);
    assert_eq!(events[5]["reason"], "heartbeat");
    assert_eq!(
        events[5]["ts_ns"],
        yangforge_core::gnmi::START_NS + 1_500_000_000
    );
    assert_eq!(events[6]["op"], "delete");
    assert_eq!(events[6]["path"], ALIAS);
    assert_eq!(events[6]["previous"], "uplink");
}

#[tokio::test]
async fn updates_only_does_not_emit_an_unrelated_set() {
    let test = test_app();
    let (_, body) = subscribe(
        &test.app,
        json!({"subscription":[
            {"path":ALIAS,"mode":"ON_CHANGE","updates_only":true}
        ]}),
    )
    .await;
    let id = body["subscription"].as_str().expect("id");
    for (path, value) in [(ADMIN, json!("down")), (ALIAS, json!("uplink"))] {
        let (status, _) = post(
            &test.app,
            "/api/gnmi/set",
            json!({"update":[{"path":path,"value":value}]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let events = read_events(&test.app, id, 1).await;
    assert_eq!(events[0]["value"], "uplink");
    assert_eq!(events[0]["previous"], "e0");
}

#[tokio::test]
async fn sse_preserves_single_element_leaf_lists() {
    let test = test_app();
    let path = "sonic-acl:/sonic-acl/ACL_TABLE/ACL_TABLE_LIST[ACL_TABLE_NAME=DATAACL]/ports";
    let (status, body) = subscribe(
        &test.app,
        json!({"subscription":[{"path":path, "mode":"SAMPLE","sample_interval":"1s"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body["subscription"].as_str().expect("id");
    post(&test.app, "/api/gnmi/clock", json!({"advance_ms":1000})).await;
    let events = read_events(&test.app, id, 2).await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["value"], json!(["Ethernet0"]));
    assert_eq!(events[1]["previous"], json!(["Ethernet0"]));
}

#[test]
fn sse_on_change_reports_previous_and_value() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let path = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status";
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{"path": path, "mode": "ON_CHANGE"}]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let response = events_request(&test.app, &id, None).await;
        let sync = collect_events(response, 1).await;
        assert!(sync.contains("event: sync"), "{sync}");

        let (status, body) = post(
            &test.app,
            "/api/gnmi/set",
            json!({"update": [{"path": path, "value": "down"}]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");

        let response = events_request(&test.app, &id, Some(1)).await;
        let change = collect_events(response, 1).await;
        assert!(change.contains("event: update"), "{change}");
        assert!(change.contains("\"previous\":\"up\""), "{change}");
        assert!(change.contains("\"value\":\"down\""), "{change}");
        assert!(change.contains("\"reason\":\"change\""), "{change}");
    });
}

#[test]
fn a_second_reader_is_refused_and_cancel_is_idempotent() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                "mode": "SAMPLE",
                "sample_interval": 100
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let first = events_request(&test.app, &id, None).await;
        assert_eq!(first.status(), StatusCode::OK);
        let second = events_request(&test.app, &id, None).await;
        assert_eq!(second.status(), StatusCode::CONFLICT);
        drop(first);

        let request = Request::builder()
            .method(Method::DELETE)
            .uri(format!("/api/gnmi/subscribe/{id}"))
            .header(header::HOST, "127.0.0.1:4400")
            .body(Body::empty())
            .expect("request");
        let response = test.app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let request = Request::builder()
            .method(Method::DELETE)
            .uri(format!("/api/gnmi/subscribe/{id}"))
            .header(header::HOST, "127.0.0.1:4400")
            .body(Body::empty())
            .expect("request");
        let response = test.app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let value: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(value["cancelled"], json!(false));
    });
}

#[test]
fn a_counter_refuses_on_change() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/speed",
                "mode": "ON_CHANGE"
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(
            body["error"]["details"]["class"],
            json!("on_change_unsupported")
        );
    });
}

#[test]
fn the_process_holds_at_most_64_subscriptions() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        for _ in 0..64 {
            let (status, body) = subscribe(
                &test.app,
                json!({"subscription": [{
                    "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
                    "mode": "ON_CHANGE"
                }]}),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
                "mode": "ON_CHANGE"
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
        assert_eq!(
            body["error"]["details"]["class"],
            json!("subscription_limit")
        );
    });
}

#[test]
fn a_counter_samples_from_the_clock_start_not_the_epoch() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/speed",
                "mode": "SAMPLE",
                "sample_interval": "100ms"
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let (status, _) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 300})).await;
        assert_eq!(status, StatusCode::OK);
        let response = events_request(&test.app, &id, None).await;
        let text = collect_events(response, 4).await;
        let mut sync = None;
        let mut samples = Vec::new();
        for line in text.lines().filter_map(|line| line.strip_prefix("data: ")) {
            let event: Value = serde_json::from_str(line).expect("event json");
            let value = event["value"].as_u64();
            match event["reason"].as_str() {
                Some("sync") => sync = value,
                Some("sample") => {
                    if let Some(value) = value {
                        samples.push(value);
                    }
                }
                _ => {}
            }
        }
        assert_eq!(
            sync,
            Some(100_000),
            "the counter starts at its base: {text}"
        );
        assert_eq!(
            samples,
            vec![110_000, 120_000, 130_000],
            "one sample per 100 ms of clock time: {text}"
        );
    });
}

#[test]
fn a_closed_subscription_frees_its_slot() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        for _ in 0..64 {
            let (status, body) = subscribe(
                &test.app,
                json!({"subscription": [{
                    "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                    "mode": "SAMPLE",
                    "sample_interval": 100
                }]}),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let id = body["subscription"].as_str().expect("id").to_string();
            let subscription = {
                let map = test
                    .state
                    .inner
                    .subscriptions
                    .lock()
                    .expect("subscription map");
                map.get(&id).cloned().expect("subscription")
            };
            subscription.lock().expect("subscription").total_events = 1_000_000;
        }
        let (status, body) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 100})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        {
            let map = test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map");
            assert_eq!(map.len(), 64);
            for subscription in map.values() {
                let sub = subscription.lock().expect("subscription");
                assert_eq!(
                    sub.closed.as_ref().map(|close| close.code),
                    Some("stream_event_limit")
                );
            }
        }
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
                "mode": "ON_CHANGE"
            }]}),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "a closed subscription must release its slot: {body}"
        );
        assert_eq!(
            test.state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map")
                .len(),
            1
        );
    });
}

#[test]
fn an_expired_subscription_is_closed_and_reaped() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
                "mode": "ON_CHANGE"
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let expiry = body["expiry_tick"].as_u64().expect("expiry tick");
        assert_eq!(expiry, test.state.tick().saturating_add(3_600_000));
        let subscription = {
            let map = test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map");
            map.get(&id).cloned().expect("subscription")
        };
        subscription.lock().expect("subscription").expiry_tick = test.state.tick();
        let (status, body) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 10})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            subscription
                .lock()
                .expect("subscription")
                .closed
                .as_ref()
                .map(|close| close.code),
            Some("stream_expired")
        );
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
                "mode": "ON_CHANGE"
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(
            !test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map")
                .contains_key(&id),
            "the expired subscription is gone"
        );
    });
}

#[test]
fn a_disconnected_reader_keeps_the_subscription_for_reconnect() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
                "mode": "ON_CHANGE"
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let response = events_request(&test.app, &id, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        drop(response);
        let map = test
            .state
            .inner
            .subscriptions
            .lock()
            .expect("subscription map");
        let subscription = map.get(&id).expect("the ring stays for a reconnect");
        assert!(
            !subscription
                .lock()
                .expect("subscription")
                .reader
                .load(Ordering::Acquire)
        );
    });
}

#[test]
fn ending_the_reader_of_a_closed_subscription_releases_the_slot() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                "mode": "SAMPLE",
                "sample_interval": 100
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let subscription = {
            let map = test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map");
            map.get(&id).cloned().expect("subscription")
        };
        subscription.lock().expect("subscription").total_events = 1_000_000;
        let (status, body) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 100})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            subscription
                .lock()
                .expect("subscription")
                .closed
                .as_ref()
                .map(|close| close.code),
            Some("stream_event_limit")
        );
        let response = events_request(&test.app, &id, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        drop(response);
        assert!(
            !test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map")
                .contains_key(&id),
            "ending a closed stream must release the slot"
        );
    });
}

#[test]
fn the_sample_budget_is_process_wide() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let mut ids = Vec::new();
        for _ in 0..3 {
            let (status, body) = subscribe(
                &test.app,
                json!({"subscription": [{
                    "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                    "mode": "SAMPLE",
                    "sample_interval": 100
                }]}),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            ids.push(body["subscription"].as_str().expect("id").to_string());
        }
        let subscriptions: Vec<_> = {
            let map = test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map");
            ids.iter()
                .map(|id| map.get(id).cloned().expect("subscription"))
                .collect()
        };
        let (status, body) =
            post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 100_000})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        {
            let heaviest = subscriptions.first().expect("first subscription");
            let heaviest = heaviest.lock().expect("subscription");
            let close = heaviest.closed.as_ref().expect("the heaviest is closed");
            assert_eq!(close.code, "stream_rate_limit", "{close:?}");
            assert_eq!(close.detail["pending"], json!(1_000), "{close:?}");
        }
        {
            for subscription in subscriptions.iter().skip(1) {
                let sub = subscription.lock().expect("subscription");
                assert!(sub.closed.is_none(), "{:?}", sub.closed);
                assert_eq!(
                    sub.total_events, 1_001,
                    "the shared budget leaves one 1,000-sample stream per side"
                );
            }
        }

        let response = events_request(&test.app, &ids[0], None).await;
        let text = collect_events(response, 2).await;
        assert!(text.contains("event: stream_rate_limit"), "{text}");
        assert!(text.contains("\"pending\":1000"), "{text}");
    });
}

#[test]
fn a_full_channel_closes_with_stream_overflow() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                "mode": "SAMPLE",
                "sample_interval": 100
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let (status, body) =
            post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 110_000})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let subscription = {
            let map = test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map");
            map.get(&id).cloned().expect("subscription")
        };
        {
            let sub = subscription.lock().expect("subscription");
            let close = sub.closed.as_ref().expect("the stream is closed");
            assert_eq!(close.code, "stream_overflow", "{close:?}");
            assert_eq!(close.detail["dropped"], json!(1), "{close:?}");
        }
        // The ring kept the event that the channel refused, so a reconnect
        // after the last delivered sequence reads it and then the close.
        let response = events_request(&test.app, &id, Some(1_024)).await;
        let text = collect_events(response, 2).await;
        assert!(text.contains("event: stream_overflow"), "{text}");
        assert!(text.contains("\"dropped\":1"), "{text}");
    });
}

#[test]
fn an_event_limit_reached_mid_advance_closes_with_stream_event_limit() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                "mode": "SAMPLE",
                "sample_interval": 100
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let subscription = {
            let map = test
                .state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map");
            map.get(&id).cloned().expect("subscription")
        };
        subscription.lock().expect("subscription").total_events = 999_999;
        let (status, body) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 200})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        {
            let sub = subscription.lock().expect("subscription");
            let close = sub.closed.as_ref().expect("the stream is closed");
            assert_eq!(close.code, "stream_event_limit", "{close:?}");
            assert_eq!(close.detail["events"], json!(1_000_000), "{close:?}");
            assert_eq!(sub.total_events, 1_000_000);
        }
        let response = events_request(&test.app, &id, None).await;
        let text = collect_events(response, 3).await;
        assert!(text.contains("event: stream_event_limit"), "{text}");
        assert!(text.contains("\"events\":1000000"), "{text}");
    });
}

#[test]
fn a_reconnect_older_than_the_ring_closes_with_stream_gap() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let (status, body) = subscribe(
            &test.app,
            json!({"subscription": [{
                "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
                "mode": "SAMPLE",
                "sample_interval": 100
            }]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body["subscription"].as_str().expect("id").to_string();
        let (status, body) =
            post(&test.app, "/api/gnmi/clock", json!({"advance_ms": 110_000})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let response = events_request(&test.app, &id, Some(0)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let text = collect_events(response, 1).await;
        assert!(text.contains("event: stream_gap"), "{text}");
        assert!(text.contains("\"missing_from\":1"), "{text}");
        assert!(text.contains("\"missing_to\":1"), "{text}");
    });
}

#[test]
fn a_concurrent_subscribe_burst_holds_the_cap() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let mut handles = Vec::new();
        for _ in 0..80 {
            let app = test.app.clone();
            handles.push(tokio::spawn(async move {
                let body = json!({"subscription": [{
                    "path": "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
                    "mode": "ON_CHANGE"
                }]})
                .to_string();
                let request = Request::builder()
                    .method(Method::POST)
                    .uri("/api/gnmi/subscribe")
                    .header(header::HOST, "127.0.0.1:4400")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body))
                    .expect("request");
                let response = app.oneshot(request).await.expect("response");
                response.status()
            }));
        }
        let mut accepted = 0usize;
        let mut limited = 0usize;
        for handle in handles {
            match handle.await.expect("task") {
                StatusCode::OK => accepted = accepted.saturating_add(1),
                StatusCode::PAYLOAD_TOO_LARGE => limited = limited.saturating_add(1),
                other => panic!("unexpected subscribe status {other}"),
            }
        }
        assert_eq!(accepted, 64, "the cap holds under a concurrent burst");
        assert_eq!(limited, 16);
        assert_eq!(
            test.state
                .inner
                .subscriptions
                .lock()
                .expect("subscription map")
                .len(),
            64
        );
    });
}

#[test]
fn a_missing_subscription_answers_404() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let test = test_app();
        let response = events_request(&test.app, "S-999", None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    });
}

fn probe_schema(fields: &str) -> Value {
    json!({"discard_unresolved":true,"modules":[{"name":"probe.yang","source":format!(
        r#"module probe {{ yang-version 1.1; namespace "urn:probe"; prefix p; container ports {{ {fields} }} }}"#
    )}]})
}

#[tokio::test]
async fn replacing_a_leaf_list_with_a_leaf_preserves_the_original_generation_on_failure() {
    let test = test_app();
    let path = "probe:/ports/labels";
    let (status, original) = post(
        &test.app,
        "/api/schema/compile",
        probe_schema("leaf-list labels { type string; }"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{original}");
    let (status, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update":[{"path":path,"value":["a","b"]}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, error) = post(
        &test.app,
        "/api/schema/compile",
        probe_schema("leaf labels { type string; }"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "COMPILE_ERROR");
    assert_eq!(error["error"]["details"]["path"], path);
    let (_, read) = post(&test.app, "/api/gnmi/get", json!({"path":path})).await;
    assert_eq!(read["schema_id"], original["schema_id"]);
    assert_eq!(
        read["notification"][0]["update"][0]["value"],
        json!(["a", "b"])
    );
    let (_, sub) = subscribe(
        &test.app,
        json!({"subscription":[{"path":path,"mode":"ON_CHANGE"}]}),
    )
    .await;
    let events = read_events(&test.app, sub["subscription"].as_str().expect("id"), 1).await;
    assert_eq!(events[0]["value"], json!(["a", "b"]));
}

#[tokio::test]
async fn pinned_leaf_stream_closes_when_a_new_list_cannot_be_rendered_as_a_scalar() {
    let test = test_app();
    let path = "probe:/ports/labels";
    let (status, body) = post(
        &test.app,
        "/api/schema/compile",
        probe_schema("leaf labels { type string; }"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, live) = subscribe(
        &test.app,
        json!({"subscription":[{"path":path, "mode":"ON_CHANGE", "updates_only":true}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{live}");
    let (status, body) = post(
        &test.app,
        "/api/schema/compile",
        probe_schema("leaf-list labels { type string; }"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update":[{"path":path,"value":["a","b"]}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = live["subscription"].as_str().expect("id");
    let text = collect_events(events_request(&test.app, id, None).await, 1).await;
    assert!(
        text.starts_with("event: incompatible_value_shape"),
        "{text}"
    );
    assert!(text.contains(path), "{text}");
}

#[tokio::test]
async fn updates_only_history_is_bounded_before_sync_and_after_set() {
    let test = test_app();
    let path = "probe:/ports/labels";
    let (status, body) = post(
        &test.app,
        "/api/schema/compile",
        probe_schema("leaf-list labels { type string; }"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let watch = json!({"path":path, "mode":"ON_CHANGE", "updates_only":true});
    let request = json!({"subscription":vec![watch.clone();256]});
    let (status, live) = subscribe(&test.app, request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{live}");
    let values: Vec<_> = (0..400).map(|i| i.to_string()).collect();
    let (status, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({"update":[{"path":path,"value":values}]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, rejected) = subscribe(&test.app, request).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        rejected["error"]["details"]["class"],
        "subscription_too_large"
    );
    let id = live["subscription"].as_str().expect("id");
    let text = collect_events(events_request(&test.app, id, None).await, 257).await;
    assert!(text.contains("event: subscription_too_large"));
    let (status, _) = subscribe(&test.app, json!({"subscription":[watch]})).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn samples_use_the_pinned_schema_after_nodes_are_renumbered() {
    let test = test_app();
    let path = "probe:/ports/mtu";
    let mut ids = Vec::new();
    for (fields, value) in [
        ("leaf mtu { type uint32; }", "9100"),
        (
            "leaf alias { type string; } leaf mtu { type string; }",
            "9000",
        ),
    ] {
        let (status, body) = post(&test.app, "/api/schema/compile", probe_schema(fields)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = post(
            &test.app,
            "/api/gnmi/set",
            json!({"update":[{"path":path,"value":value}]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let paths = if ids.is_empty() {
            vec![path, "probe:/ports"]
        } else {
            vec![path]
        };
        for watched in paths {
            let (status, body) = subscribe(
                &test.app,
                json!({"subscription": [{
                    "path": watched, "mode": "SAMPLE", "sample_interval": "100ms"
                }]}),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            ids.push(body["subscription"].as_str().expect("id").to_owned());
        }
    }
    let (status, body) = post(
        &test.app,
        "/api/gnmi/set",
        json!({
            "update": [{"path":"probe:/ports/alias", "value":"uplink"}]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = post(&test.app, "/api/gnmi/clock", json!({"advance_ms":100})).await;
    assert_eq!(status, StatusCode::OK);
    for (id, expected) in ids.iter().zip([json!(9000), json!(9000), json!("9000")]) {
        let events = collect_events(events_request(&test.app, id, None).await, 2).await;
        let data = events
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .nth(1)
            .expect("sample");
        let event: Value = serde_json::from_str(data).expect("event");
        assert_eq!(event["path"], path, "{events}");
        assert_eq!(event["value"], expected, "{events}");
    }
}
