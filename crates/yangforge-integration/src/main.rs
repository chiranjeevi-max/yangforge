//! Dependency-free conformance client for the yangforge compose `integration`
//! profile. It speaks HTTP/1.1 over a raw socket, decodes chunked SSE, and
//! checks the endpoint table, the request policy, and the typed error envelope.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::ExitCode;
use std::time::{Duration, Instant};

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

struct Client {
    host: String,
    port: u16,
    authority: String,
}

impl Client {
    fn new(base: &str) -> Result<Self, String> {
        let rest = base
            .strip_prefix("http://")
            .or_else(|| base.strip_prefix("https://"))
            .ok_or_else(|| format!("base `{base}` must start with http://"))?;
        let authority = rest.trim_end_matches('/').to_string();
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (
                host.to_string(),
                port.parse::<u16>()
                    .map_err(|_| format!("port `{port}` is not a number"))?,
            ),
            None => (authority.clone(), 80),
        };
        Ok(Self {
            host,
            port,
            authority,
        })
    }

    fn connect(&self) -> Result<TcpStream, String> {
        let address = format!("{}:{}", self.host, self.port);
        let stream =
            TcpStream::connect(&address).map_err(|error| format!("connect {address}: {error}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        Ok(stream)
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<Response, String> {
        let mut stream = self.connect()?;
        let has_host = headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("host"));
        let has_content_type = headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        let mut request = format!("{method} {path} HTTP/1.1\r\n");
        if !has_host {
            request.push_str(&format!("Host: {}\r\n", self.authority));
        }
        request.push_str("Connection: close\r\n");
        if body.is_some() && !has_content_type {
            request.push_str("Content-Type: application/json\r\n");
        }
        for (name, value) in headers {
            request.push_str(name);
            request.push_str(": ");
            request.push_str(value);
            request.push_str("\r\n");
        }
        if let Some(body) = body {
            request.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        request.push_str("\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("write {method} {path}: {error}"))?;
        if let Some(body) = body {
            stream
                .write_all(body)
                .map_err(|error| format!("write body {method} {path}: {error}"))?;
        }
        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|error| format!("status line: {error}"))?;
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| format!("bad status line `{status_line}`"))?;
        let mut headers = BTreeMap::new();
        loop {
            let mut line = String::new();
            reader
                .read_line(&mut line)
                .map_err(|error| format!("header line: {error}"))?;
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some((name, value)) = trimmed.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
        let chunked = headers
            .get("transfer-encoding")
            .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
        let mut body_bytes = Vec::new();
        if chunked {
            read_chunked_body(&mut reader, &mut body_bytes)?;
        } else if let Some(length) = headers
            .get("content-length")
            .and_then(|value| value.parse::<usize>().ok())
        {
            body_bytes.resize(length, 0);
            reader
                .read_exact(&mut body_bytes)
                .map_err(|error| format!("read body: {error}"))?;
        } else {
            reader
                .read_to_end(&mut body_bytes)
                .map_err(|error| format!("read body: {error}"))?;
        }
        let json = Json::parse(&body_bytes).ok();
        Ok(Response {
            status,
            headers,
            body: body_bytes,
            json,
        })
    }

    fn stream(
        &self,
        path: &str,
        last_event_id: Option<u64>,
        wanted: usize,
    ) -> Result<Vec<Json>, String> {
        let mut stream = self.connect()?;
        let mut request = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nAccept: text/event-stream\r\n",
            self.authority
        );
        if let Some(last) = last_event_id {
            request.push_str(&format!("Last-Event-ID: {last}\r\n"));
        }
        request.push_str("\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("write stream: {error}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|error| format!("stream status: {error}"))?;
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| format!("bad stream status `{status_line}`"))?;
        if status != 200 {
            return Err(format!("stream answered {status}"));
        }
        loop {
            let mut line = String::new();
            reader
                .read_line(&mut line)
                .map_err(|error| format!("stream header: {error}"))?;
            if line.trim().is_empty() {
                break;
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buffer = Vec::new();
        let mut events = Vec::new();
        while Instant::now() < deadline && events.len() < wanted {
            let mut size_line = String::new();
            if reader.read_line(&mut size_line).is_err() || size_line.trim().is_empty() {
                break;
            }
            let size_text = size_line.trim().split(';').next().unwrap_or("");
            let Ok(size) = usize::from_str_radix(size_text, 16) else {
                break;
            };
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size];
            if reader.read_exact(&mut chunk).is_err() {
                break;
            }
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
            buffer.extend_from_slice(&chunk);
            let text = String::from_utf8_lossy(&buffer);
            for block in text.split("\n\n") {
                if !block.contains("data: ") {
                    continue;
                }
                let mut data = String::new();
                for line in block.lines() {
                    if let Some(value) = line.strip_prefix("data: ") {
                        data.push_str(value);
                    }
                }
                if data.is_empty() {
                    continue;
                }
                if let Ok(json) = Json::parse(data.as_bytes()) {
                    events.push(json);
                }
            }
            // Drop already-parsed complete blocks from the buffer.
            if let Some(position) = buffer.windows(2).rposition(|window| window == b"\n\n") {
                buffer.drain(..position.saturating_add(2));
            }
        }
        if events.len() < wanted {
            return Err(format!(
                "stream produced {} of {wanted} events before the deadline",
                events.len()
            ));
        }
        Ok(events)
    }
}

fn first_hashed_asset(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(index) = rest.find("/assets/") {
        let candidate = rest.get(index..)?;
        let end = candidate
            .find('"')
            .or_else(|| candidate.find('\''))
            .unwrap_or(candidate.len());
        let path = candidate.get(..end)?;
        if path.ends_with(".js") || path.ends_with(".css") {
            return Some(path.to_string());
        }
        rest = rest.get(index.saturating_add("/assets/".len())..)?;
    }
    None
}

fn read_chunked_body<R: BufRead>(reader: &mut R, out: &mut Vec<u8>) -> Result<(), String> {
    loop {
        let mut size_line = String::new();
        reader
            .read_line(&mut size_line)
            .map_err(|error| format!("chunk size: {error}"))?;
        let size_text = size_line.trim().split(';').next().unwrap_or("");
        let Ok(size) = usize::from_str_radix(size_text, 16) else {
            return Err(format!("bad chunk size `{size_text}`"));
        };
        if size == 0 {
            return Ok(());
        }
        let mut chunk = vec![0u8; size];
        reader
            .read_exact(&mut chunk)
            .map_err(|error| format!("chunk body: {error}"))?;
        out.extend_from_slice(&chunk);
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|error| format!("chunk terminator: {error}"))?;
    }
}

struct Response {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
    json: Option<Json>,
}

impl Response {
    fn value(&self) -> Option<&Json> {
        self.json.as_ref()
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

/// A minimal JSON reader for the fields this client checks.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "JSON is not UTF-8".to_string())?;
        let chars: Vec<char> = text.chars().collect();
        let mut parser = Parser {
            chars: &chars,
            index: 0,
        };
        parser.skip();
        let value = parser.value()?;
        Ok(value)
    }

    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Obj(map) => map.get(key),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text.as_str()),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Num(text) => text.parse().ok(),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Arr(items) => Some(items.as_slice()),
            _ => None,
        }
    }
}

struct Parser<'a> {
    chars: &'a [char],
    index: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let value = self.peek()?;
        self.index = self.index.saturating_add(1);
        Some(value)
    }

    fn skip(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() {
                self.index = self.index.saturating_add(1);
            } else {
                break;
            }
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip();
        match self.peek() {
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => self.string().map(Json::Str),
            Some('t') => self.literal("true", Json::Bool(true)),
            Some('f') => self.literal("false", Json::Bool(false)),
            Some('n') => self.literal("null", Json::Null),
            Some(ch) if ch == '-' || ch.is_ascii_digit() => self.number(),
            other => Err(format!("unexpected JSON start {other:?}")),
        }
    }

    fn literal(&mut self, text: &str, value: Json) -> Result<Json, String> {
        for expected in text.chars() {
            if self.bump() != Some(expected) {
                return Err(format!("expected `{text}`"));
            }
        }
        Ok(value)
    }

    fn object(&mut self) -> Result<Json, String> {
        let _ = self.bump();
        self.skip();
        let mut map = BTreeMap::new();
        if self.peek() == Some('}') {
            let _ = self.bump();
            return Ok(Json::Obj(map));
        }
        loop {
            self.skip();
            let key = self.string()?;
            self.skip();
            if self.bump() != Some(':') {
                return Err("expected `:`".to_string());
            }
            let value = self.value()?;
            map.insert(key, value);
            self.skip();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(Json::Obj(map)),
                other => return Err(format!("expected `,` or `}}`, found {other:?}")),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        let _ = self.bump();
        self.skip();
        let mut items = Vec::new();
        if self.peek() == Some(']') {
            let _ = self.bump();
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.skip();
            match self.bump() {
                Some(',') => continue,
                Some(']') => return Ok(Json::Arr(items)),
                other => return Err(format!("expected `,` or `]`, found {other:?}")),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.bump() != Some('"') {
            return Err("expected a string".to_string());
        }
        let mut out = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(out),
                Some('\\') => match self.bump() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('b') => out.push('\u{0008}'),
                    Some('f') => out.push('\u{000c}'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        let mut hex = String::new();
                        for _ in 0..4 {
                            if let Some(ch) = self.bump() {
                                hex.push(ch);
                            }
                        }
                        if let Ok(code) = u32::from_str_radix(&hex, 16)
                            && let Some(ch) = char::from_u32(code)
                        {
                            out.push(ch);
                        }
                    }
                    other => return Err(format!("bad escape {other:?}")),
                },
                Some(ch) => out.push(ch),
                None => return Err("unterminated string".to_string()),
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() || matches!(ch, '-' | '+' | '.' | 'e' | 'E') {
                out.push(ch);
                self.index = self.index.saturating_add(1);
            } else {
                break;
            }
        }
        if out.is_empty() {
            return Err("empty number".to_string());
        }
        Ok(Json::Num(out))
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
