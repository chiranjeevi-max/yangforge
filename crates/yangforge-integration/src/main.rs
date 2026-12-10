//! Dependency-free conformance client for the yangforge compose `integration`
//! profile. It speaks HTTP/1.1 over a raw socket, decodes chunked SSE, and
//! checks the endpoint table, the request policy, and the typed error envelope.

use std::process::ExitCode;

mod http;
mod json;

use http::{Client, Response, first_hashed_asset};
use json::Json;

fn main() -> ExitCode {
    let mut base =
        std::env::var("YANGFORGE_BASE").unwrap_or_else(|_| "http://127.0.0.1:4400".to_string());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--base"
            && let Some(value) = args.next()
        {
            base = value;
        }
    }
    let client = match Client::new(&base) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("integration: {error}");
            return ExitCode::FAILURE;
        }
    };
    match run(client) {
        Ok(()) => ExitCode::SUCCESS,
        Err(errors) => {
            for error in &errors {
                eprintln!("FAIL {error}");
            }
            eprintln!("integration: {} check(s) failed", errors.len());
            ExitCode::FAILURE
        }
    }
}

fn run(client: Client) -> Result<(), Vec<String>> {
    let mut runner = Runner {
        client,
        failures: Vec::new(),
        passes: 0,
        proof: String::new(),
    };
    runner.run();
    if runner.failures.is_empty() {
        println!("integration: {} checks passed", runner.passes);
        if !runner.proof.is_empty() {
            println!("SSE proof: {}", runner.proof);
        }
        Ok(())
    } else {
        Err(runner.failures)
    }
}

struct Runner {
    client: Client,
    failures: Vec<String>,
    passes: usize,
    proof: String,
}

impl Runner {
    fn run(&mut self) {
        self.health();
        self.ui();
        self.schema();
        self.compile();
        self.tree();
        self.node();
        self.validate_clean();
        let run_id = self.validate_faults();
        self.findings_page(&run_id);
        self.strict();
        self.diff();
        self.diff_blocked();
        self.gnmi_get();
        self.set_bad_path();
        self.set_success();
        self.sample_stream();
        self.on_change_stream();
        self.error_envelopes();
        self.export();
        self.path_escape();
    }

    fn check(&mut self, name: &str, condition: bool, detail: &str) {
        if condition {
            self.passes = self.passes.saturating_add(1);
            println!("PASS {name}");
        } else {
            self.failures.push(format!("{name}: {detail}"));
        }
    }

    fn request(
        &mut self,
        name: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Option<Response> {
        match self.client.request(method, path, headers, body) {
            Ok(response) => Some(response),
            Err(error) => {
                self.failures.push(format!("{name}: {error}"));
                None
            }
        }
    }

    fn health(&mut self) {
        let Some(response) = self.request("health", "GET", "/api/health", &[], None) else {
            return;
        };
        let status = response
            .value()
            .and_then(|value| value.get("status"))
            .and_then(Json::as_str);
        self.check(
            "health",
            response.status == 200 && status == Some("ok"),
            &response.text(),
        );
    }

    /// The image must serve the built workbench, not `503 UI_NOT_BUILT`.
    fn ui(&mut self) {
        let Some(response) = self.request("ui", "GET", "/", &[("Accept", "text/html")], None)
        else {
            return;
        };
        let content_type = response
            .headers
            .get("content-type")
            .cloned()
            .unwrap_or_default();
        let body = response.text();
        self.check(
            "ui index",
            response.status == 200
                && content_type.starts_with("text/html")
                && body.contains("id=\"app\""),
            &format!(
                "status {} content-type `{content_type}` body {} bytes; the image must ship web/dist",
                response.status,
                response.body.len()
            ),
        );
        let Some(asset) = first_hashed_asset(&body) else {
            self.failures
                .push("ui asset: index.html names no hashed /assets/ file".to_string());
            return;
        };
        let Some(asset_response) = self.request("ui-asset", "GET", &asset, &[], None) else {
            return;
        };
        let asset_type = asset_response
            .headers
            .get("content-type")
            .cloned()
            .unwrap_or_default();
        let hashed = asset.rsplit('/').next().is_some_and(|name| {
            name.contains('-') && (name.ends_with(".js") || name.ends_with(".css"))
        });
        self.check(
            "ui hashed asset",
            asset_response.status == 200
                && !asset_response.body.is_empty()
                && hashed
                && (asset_type.contains("javascript") || asset_type.contains("css")),
            &format!(
                "{asset}: status {} content-type `{asset_type}` body {} bytes hashed {hashed}",
                asset_response.status,
                asset_response.body.len()
            ),
        );
    }

    fn schema(&mut self) -> String {
        let Some(response) = self.request("schema", "GET", "/api/schema", &[], None) else {
            return String::new();
        };
        let etag = response.headers.get("etag").cloned().unwrap_or_default();
        let nodes = response
            .value()
            .and_then(|value| value.get("node_count"))
            .and_then(Json::as_u64);
        self.check(
            "schema",
            response.status == 200 && nodes == Some(499) && !etag.is_empty(),
            &format!("status {} etag {etag} nodes {nodes:?}", response.status),
        );
        if !etag.is_empty()
            && let Some(response) = self.request(
                "schema-304",
                "GET",
                "/api/schema",
                &[("If-None-Match", etag.as_str())],
                None,
            )
        {
            self.check(
                "schema ETag 304",
                response.status == 304,
                &format!("status {}", response.status),
            );
        }
        etag
    }

    fn compile(&mut self) {
        let Some(response) = self.request(
            "compile",
            "POST",
            "/api/schema/compile",
            &[],
            Some(br#"{"modules":[],"features":[]}"#),
        ) else {
            return;
        };
        let id = response
            .value()
            .and_then(|value| value.get("schema_id"))
            .and_then(Json::as_u64);
        self.check(
            "compile vendored set",
            response.status == 200 && id.is_some_and(|id| id >= 2),
            &response.text(),
        );
    }

    fn tree(&mut self) {
        let Some(response) = self.request(
            "tree",
            "GET",
            "/api/schema/tree?offset=0&limit=5",
            &[],
            None,
        ) else {
            return;
        };
        let count = response
            .value()
            .and_then(|value| value.get("nodes"))
            .and_then(Json::as_array)
            .map(<[Json]>::len);
        self.check(
            "paged tree",
            response.status == 200 && count == Some(5),
            &response.text(),
        );
    }

    fn node(&mut self) {
        let Some(response) = self.request(
            "node",
            "GET",
            "/api/schema/node?path=/sonic-port:sonic-port/PORT/PORT_LIST",
            &[],
            None,
        ) else {
            return;
        };
        let kind = response
            .value()
            .and_then(|value| value.get("kind"))
            .and_then(Json::as_str);
        self.check(
            "node details",
            response.status == 200 && kind == Some("list"),
            &response.text(),
        );
    }

    fn validate_clean(&mut self) {
        let body = br#"{"snapshot":{"path":"config_db/clean.json"}}"#;
        let Some(response) = self.request(
            "validate-clean",
            "POST",
            "/api/config/validate",
            &[],
            Some(body),
        ) else {
            return;
        };
        let error = response
            .value()
            .and_then(|value| value.get("summary"))
            .and_then(|value| value.get("error"))
            .and_then(Json::as_u64);
        self.check(
            "validate clean",
            response.status == 200 && error == Some(0),
            &response.text(),
        );
    }

    fn validate_faults(&mut self) -> String {
        let body = br#"{"snapshot":{"path":"config_db/faults.json"}}"#;
        let Some(response) = self.request(
            "validate-faults",
            "POST",
            "/api/config/validate",
            &[],
            Some(body),
        ) else {
            return String::new();
        };
        let value = response.value();
        let summary = value.and_then(|value| value.get("summary"));
        let error = summary
            .and_then(|value| value.get("error"))
            .and_then(Json::as_u64);
        let warning = summary
            .and_then(|value| value.get("warning"))
            .and_then(Json::as_u64);
        let unverifiable = summary
            .and_then(|value| value.get("unverifiable"))
            .and_then(Json::as_u64);
        let total = value
            .and_then(|value| value.get("findings_total"))
            .and_then(Json::as_u64);
        let run_id = value
            .and_then(|value| value.get("run_id"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        self.check(
            "validate faults counts",
            response.status == 200
                && error == Some(22)
                && warning == Some(2)
                && unverifiable == Some(17)
                && total == Some(41)
                && !run_id.is_empty(),
            &format!(
                "status {} error {error:?} warning {warning:?} unverifiable {unverifiable:?} total {total:?}",
                response.status
            ),
        );
        run_id
    }

    fn findings_page(&mut self, run_id: &str) {
        if run_id.is_empty() {
            return;
        }
        let path = format!("/api/config/runs/{run_id}/findings?severity=error&limit=5");
        let Some(response) = self.request("findings", "GET", &path, &[], None) else {
            return;
        };
        let total = response
            .value()
            .and_then(|value| value.get("total"))
            .and_then(Json::as_u64);
        let returned = response
            .value()
            .and_then(|value| value.get("findings"))
            .and_then(Json::as_array)
            .map(<[Json]>::len);
        self.check(
            "findings page exact total",
            response.status == 200 && total == Some(22) && returned == Some(5),
            &response.text(),
        );
    }

    fn strict(&mut self) {
        let body = br#"{"snapshot":{"path":"config_db/faults.json"},"strict":true}"#;
        let Some(response) =
            self.request("strict", "POST", "/api/config/validate", &[], Some(body))
        else {
            return;
        };
        let error = response
            .value()
            .and_then(|value| value.get("summary"))
            .and_then(|value| value.get("error"))
            .and_then(Json::as_u64);
        self.check(
            "strict promotion",
            response.status == 200 && error == Some(24),
            &response.text(),
        );
    }

    fn diff(&mut self) {
        let body = br#"{"before":{"path":"diff/create-target-before.json"},"after":{"path":"diff/create-target-after.json"}}"#;
        let Some(response) = self.request("diff", "POST", "/api/diff", &[], Some(body)) else {
            return;
        };
        let created = response
            .value()
            .and_then(|value| value.get("counts"))
            .and_then(|value| value.get("create"))
            .and_then(Json::as_u64);
        let tables = response
            .value()
            .and_then(|value| value.get("ops"))
            .and_then(Json::as_array)
            .map(|ops| {
                ops.iter()
                    .filter_map(|op| op.get("table").and_then(Json::as_str))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let port = tables.iter().position(|table| *table == "PORT");
        let vlan = tables.iter().position(|table| *table == "VLAN");
        let member = tables.iter().position(|table| *table == "VLAN_MEMBER");
        self.check(
            "diff order",
            response.status == 200
                && created == Some(3)
                && port.is_some_and(|port| member.is_some_and(|member| port < member))
                && vlan.is_some_and(|vlan| member.is_some_and(|member| vlan < member)),
            &response.text(),
        );
    }

    fn diff_blocked(&mut self) {
        let body = br#"{"before":{"path":"diff/blocked-delete-before.json"},"after":{"path":"diff/blocked-delete-after.json"}}"#;
        let Some(response) = self.request("diff-blocked", "POST", "/api/diff", &[], Some(body))
        else {
            return;
        };
        let code = response
            .value()
            .and_then(|value| value.get("error"))
            .and_then(|value| value.get("code"))
            .and_then(Json::as_str);
        let class = response
            .value()
            .and_then(|value| value.get("error"))
            .and_then(|value| value.get("details"))
            .and_then(|value| value.get("class"))
            .and_then(Json::as_str);
        self.check(
            "blocked plan",
            response.status == 409
                && code == Some("PLAN_BLOCKED")
                && class == Some("delete_while_referenced"),
            &response.text(),
        );
    }

    fn gnmi_get(&mut self) {
        let body =
            br#"{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","type":"ALL"}"#;
        let Some(response) = self.request("gnmi-get", "POST", "/api/gnmi/get", &[], Some(body))
        else {
            return;
        };
        let value = response
            .value()
            .and_then(|value| value.get("notification"))
            .and_then(Json::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("update"))
            .and_then(Json::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("value"))
            .and_then(Json::as_u64);
        self.check(
            "gNMI Get",
            response.status == 200 && value == Some(9100),
            &response.text(),
        );
    }

    fn set_bad_path(&mut self) {
        let body = br#"{"update":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[bogus=Ethernet0]/mtu","value":9000}]}"#;
        let Some(response) = self.request("set-bad", "POST", "/api/gnmi/set", &[], Some(body))
        else {
            return;
        };
        let class = response
            .value()
            .and_then(|value| value.get("error"))
            .and_then(|value| value.get("details"))
            .and_then(|value| value.get("class"))
            .and_then(Json::as_str);
        self.check(
            "Set typed path error",
            response.status == 400 && class == Some("path_unknown_key"),
            &response.text(),
        );
    }

    fn set_success(&mut self) {
        let body = br#"{"update":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","value":9000}]}"#;
        let Some(response) = self.request("set", "POST", "/api/gnmi/set", &[], Some(body)) else {
            return;
        };
        let applied = response
            .value()
            .and_then(|value| value.get("applied"))
            .and_then(|value| match value {
                Json::Bool(flag) => Some(*flag),
                _ => None,
            });
        self.check(
            "Set applies",
            response.status == 200 && applied == Some(true),
            &response.text(),
        );
    }

    fn sample_stream(&mut self) {
        let body = br#"{"subscription":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","mode":"SAMPLE","sample_interval":"100ms"}],"encoding":"JSON"}"#;
        let Some(response) =
            self.request("subscribe", "POST", "/api/gnmi/subscribe", &[], Some(body))
        else {
            return;
        };
        let id = response
            .value()
            .and_then(|value| value.get("subscription"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        if response.status != 200 || id.is_empty() {
            self.failures
                .push(format!("subscribe: {}", response.text()));
            return;
        }
        let Some(clock) = self.request(
            "clock",
            "POST",
            "/api/gnmi/clock",
            &[],
            Some(br#"{"advance_ms":500}"#),
        ) else {
            return;
        };
        if clock.status != 200 {
            self.failures.push(format!("clock: {}", clock.text()));
            return;
        }
        let path = format!("/api/gnmi/subscribe/{id}/events");
        let events = match self.client.stream(&path, None, 4) {
            Ok(events) => events,
            Err(error) => {
                self.failures.push(format!("sample stream: {error}"));
                return;
            }
        };
        let samples = events
            .iter()
            .filter(|event| event.get("reason").and_then(Json::as_str) == Some("sample"))
            .count();
        let sync = events
            .iter()
            .filter(|event| event.get("op").and_then(Json::as_str) == Some("sync"))
            .count();
        let mut last = 0u64;
        let mut monotonic = true;
        for event in &events {
            if let Some(seq) = event.get("seq").and_then(Json::as_u64) {
                if seq <= last {
                    monotonic = false;
                }
                last = seq;
            }
        }
        let times: Vec<String> = events
            .iter()
            .filter_map(|event| event.get("ts_ns").and_then(Json::as_u64))
            .map(|value| value.to_string())
            .collect();
        self.proof = format!(
            "seq 1..{last}, {samples} SAMPLE events after one 500 ms advance, timestamps {}",
            times.join(", ")
        );
        self.check(
            "SSE SAMPLE >= 2",
            samples >= 2 && sync == 1 && monotonic,
            &format!("samples {samples} sync {sync} monotonic {monotonic}"),
        );
    }

    fn on_change_stream(&mut self) {
        let body = br#"{"subscription":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status","mode":"ON_CHANGE"}]}"#;
        let Some(response) = self.request(
            "subscribe-change",
            "POST",
            "/api/gnmi/subscribe",
            &[],
            Some(body),
        ) else {
            return;
        };
        let id = response
            .value()
            .and_then(|value| value.get("subscription"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        if response.status != 200 || id.is_empty() {
            self.failures
                .push(format!("subscribe-change: {}", response.text()));
            return;
        }
        let path = format!("/api/gnmi/subscribe/{id}/events");
        if self.client.stream(&path, None, 1).is_err() {
            self.failures
                .push("on_change sync stream failed".to_string());
            return;
        }
        let body = br#"{"update":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status","value":"down"}]}"#;
        let Some(set) = self.request("set-change", "POST", "/api/gnmi/set", &[], Some(body)) else {
            return;
        };
        if set.status != 200 {
            self.failures.push(format!("set-change: {}", set.text()));
            return;
        }
        let events = match self.client.stream(&path, Some(1), 1) {
            Ok(events) => events,
            Err(error) => {
                self.failures.push(format!("on_change stream: {error}"));
                return;
            }
        };
        let event = events.first();
        let previous = event
            .and_then(|event| event.get("previous"))
            .and_then(Json::as_str);
        let value = event
            .and_then(|event| event.get("value"))
            .and_then(Json::as_str);
        self.check(
            "SSE ON_CHANGE",
            previous == Some("up") && value == Some("down"),
            &format!("previous {previous:?} value {value:?}"),
        );
    }

    fn error_envelopes(&mut self) {
        if let Some(response) = self.request("404", "GET", "/api/nope", &[], None) {
            let code = response
                .value()
                .and_then(|value| value.get("error"))
                .and_then(|value| value.get("code"))
                .and_then(Json::as_str);
            self.check(
                "404 envelope",
                response.status == 404 && code == Some("NOT_FOUND"),
                &response.text(),
            );
        }
        if let Some(response) = self.request("405", "DELETE", "/api/health", &[], None) {
            let code = response
                .value()
                .and_then(|value| value.get("error"))
                .and_then(|value| value.get("code"))
                .and_then(Json::as_str);
            self.check(
                "405 envelope",
                response.status == 405 && code == Some("INVALID_REQUEST"),
                &response.text(),
            );
        }
        let mut huge = String::from("{\"snapshot\":{\"inline\":\"");
        huge.push_str(&"x".repeat(9 * 1024 * 1024));
        huge.push_str("\"}}");
        if let Some(response) = self.request(
            "413",
            "POST",
            "/api/config/validate",
            &[],
            Some(huge.as_bytes()),
        ) {
            let code = response
                .value()
                .and_then(|value| value.get("error"))
                .and_then(|value| value.get("code"))
                .and_then(Json::as_str);
            self.check(
                "413 envelope",
                response.status == 413 && code == Some("LIMIT_EXCEEDED"),
                &response.text(),
            );
        }
        if let Some(response) = self.request(
            "415",
            "POST",
            "/api/config/validate",
            &[("Content-Type", "text/plain")],
            Some(b"{}"),
        ) {
            let code = response
                .value()
                .and_then(|value| value.get("error"))
                .and_then(|value| value.get("code"))
                .and_then(Json::as_str);
            self.check(
                "415 envelope",
                response.status == 415 && code == Some("UNSUPPORTED_MEDIA_TYPE"),
                &response.text(),
            );
        }
        if let Some(response) = self.request(
            "host",
            "GET",
            "/api/health",
            &[("Host", "evil.example")],
            None,
        ) {
            let code = response
                .value()
                .and_then(|value| value.get("error"))
                .and_then(|value| value.get("code"))
                .and_then(Json::as_str);
            self.check(
                "Host rejection",
                response.status == 403 && code == Some("FORBIDDEN"),
                &response.text(),
            );
        }
    }

    fn export(&mut self) {
        let Some(response) = self.request(
            "export",
            "GET",
            "/api/export?view=findings&format=json",
            &[],
            None,
        ) else {
            return;
        };
        let total = response
            .value()
            .and_then(|value| value.get("total"))
            .and_then(Json::as_u64);
        let exported = response
            .value()
            .and_then(|value| value.get("exported"))
            .and_then(Json::as_u64);
        let attachment = response.headers.contains_key("content-disposition");
        self.check(
            "export attachment",
            response.status == 200 && total == Some(41) && exported == Some(41) && attachment,
            &format!(
                "status {} total {total:?} exported {exported:?} attachment {attachment}",
                response.status
            ),
        );
    }

    fn path_escape(&mut self) {
        let body = br#"{"snapshot":{"path":"../etc/passwd"}}"#;
        let Some(response) =
            self.request("escape", "POST", "/api/config/validate", &[], Some(body))
        else {
            return;
        };
        self.check(
            "path escape refused",
            response.status == 403,
            &response.text(),
        );
    }
}
