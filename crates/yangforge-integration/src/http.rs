//! Dependency-free HTTP/1.1 client for the conformance checks.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use crate::json::Json;

pub(crate) struct Client {
    host: String,
    port: u16,
    authority: String,
}

impl Client {
    pub(crate) fn new(base: &str) -> Result<Self, String> {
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

    pub(crate) fn request(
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

    pub(crate) fn stream(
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

pub(crate) fn first_hashed_asset(html: &str) -> Option<String> {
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

pub(crate) struct Response {
    pub(crate) status: u16,
    pub(crate) headers: BTreeMap<String, String>,
    pub(crate) body: Vec<u8>,
    pub(crate) json: Option<Json>,
}

impl Response {
    pub(crate) fn value(&self) -> Option<&Json> {
        self.json.as_ref()
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

