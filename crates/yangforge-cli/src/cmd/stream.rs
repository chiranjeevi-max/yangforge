//! `stream`: a deterministic offline stream.

use crate::cmd::{Failure, bindings, load_datastore, load_schema_many};
use crate::output::{Table, duration_ms};
use std::path::{Path, PathBuf};
use yangforge_core::gnmi::{
    Clock, Datastore, ReadType, SetRequest, SetUpdate, SetValue, apply, get, parse_path,
};

/// The offline mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    OnChange,
    Sample,
}

impl Mode {
    /// Parses the CLI spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "on_change" => Some(Self::OnChange),
            "sample" => Some(Self::Sample),
            _ => None,
        }
    }
}

/// Runs `stream`.
// The nine parameters are the documented stream flags; they have no other caller shape.
#[allow(clippy::too_many_arguments)]
pub fn run(
    schema_paths: &[PathBuf],
    datastore_path: &Path,
    path: &str,
    mode: Mode,
    interval: &str,
    events: usize,
    clock_step: &str,
    ops: Option<&Path>,
    json_output: bool,
) -> Result<(), Failure> {
    if schema_paths.is_empty() {
        return Err(Failure::input("stream needs --schema"));
    }
    let schema = load_schema_many(schema_paths)?;
    let bindings = bindings();
    let store = load_datastore(&schema, &bindings, datastore_path)?;
    let parsed = parse_path(path).map_err(|error| Failure::input(error.to_string()))?;
    let interval_ms = duration_ms(interval)
        .ok_or_else(|| Failure::input(format!("`{interval}` is not a duration")))?;
    let clock_ms = duration_ms(clock_step)
        .ok_or_else(|| Failure::input(format!("`{clock_step}` is not a duration")))?;
    if mode == Mode::Sample && !(100..=3_600_000).contains(&interval_ms) {
        return Err(Failure::input("sample interval must be 100 ms..3,600 s"));
    }
    let mut clock = Clock::new();
    let mut seq = 0u64;
    let mut rows = Vec::new();
    let mode_text = if mode == Mode::Sample {
        "SAMPLE"
    } else {
        "ON_CHANGE"
    };
    match mode {
        Mode::Sample => {
            for _ in 0..events {
                clock.advance_ms(interval_ms);
                let notifications = get(
                    &schema,
                    &store,
                    &Datastore::new(),
                    std::slice::from_ref(&parsed),
                    ReadType::All,
                    clock.now_ns(),
                )
                .map_err(|error| Failure::input(error.to_string()))?;
                for notification in notifications {
                    for update in notification.updates {
                        let value = update
                            .values
                            .iter()
                            .map(|value| value.display())
                            .collect::<Vec<_>>()
                            .join(",");
                        if !push_row(
                            &mut rows,
                            &mut seq,
                            events,
                            mode_text,
                            update.path,
                            "update",
                            Some(value),
                            clock.now_ns(),
                            "sample",
                        ) {
                            break;
                        }
                    }
                }
                if rows.len() >= events {
                    break;
                }
            }
        }
        Mode::OnChange => {
            let notifications = get(
                &schema,
                &store,
                &Datastore::new(),
                std::slice::from_ref(&parsed),
                ReadType::All,
                clock.now_ns(),
            )
            .map_err(|error| Failure::input(error.to_string()))?;
            for notification in notifications {
                for update in notification.updates {
                    let value = update
                        .values
                        .iter()
                        .map(|value| value.display())
                        .collect::<Vec<_>>()
                        .join(",");
                    if !push_row(
                        &mut rows,
                        &mut seq,
                        events,
                        mode_text,
                        update.path,
                        "sync",
                        Some(value),
                        clock.now_ns(),
                        "sync",
                    ) {
                        break;
                    }
                }
            }
            if let Some(ops_path) = ops
                && rows.len() < events
            {
                let text = std::fs::read_to_string(ops_path)
                    .map_err(|error| Failure::input(format!("{}: {error}", ops_path.display())))?;
                let body: serde_json::Value = serde_json::from_str(&text)
                    .map_err(|error| Failure::input(format!("{}: {error}", ops_path.display())))?;
                let request = SetRequest {
                    delete: Vec::new(),
                    replace: Vec::new(),
                    update: parse_updates(&body)?,
                };
                clock.advance_ms(clock_ms);
                let (_candidate, outcome) = apply(&schema, &store, &request)
                    .map_err(|error| Failure::findings(error.to_string()))?;
                for change in outcome.changes {
                    let value = change.value.as_ref().map(|value| match value {
                        yangforge_core::gnmi::StoreValue::Scalar(text) => text.clone(),
                        yangforge_core::gnmi::StoreValue::List(values) => values.join(","),
                    });
                    if !push_row(
                        &mut rows,
                        &mut seq,
                        events,
                        mode_text,
                        change.path,
                        "update",
                        value,
                        clock.now_ns(),
                        "change",
                    ) {
                        break;
                    }
                }
            }
        }
    }
    if json_output {
        for row in &rows {
            println!("{row}");
        }
    } else {
        let mut table = Table::new(&["seq", "op", "path", "value"], &[true, false, false, true]);
        for row in &rows {
            table.push(vec![
                row.get("seq").map(ToString::to_string).unwrap_or_default(),
                row.get("op")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
                row.get("path")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
                row.get("value")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
            ]);
        }
        print!("{}", table.render());
    }
    Ok(())
}

fn parse_updates(body: &serde_json::Value) -> Result<Vec<SetUpdate>, Failure> {
    let Some(items) = body.get("update").and_then(|value| value.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let Some(path) = item.get("path").and_then(|value| value.as_str()) else {
            return Err(Failure::input(format!("update {index} has no path")));
        };
        let Some(value) = item.get("value") else {
            return Err(Failure::input(format!("update {index} has no value")));
        };
        out.push(SetUpdate {
            path: parse_path(path).map_err(|error| Failure::input(error.to_string()))?,
            value: set_value(value),
        });
    }
    Ok(out)
}

fn set_value(value: &serde_json::Value) -> SetValue {
    match value {
        serde_json::Value::Null => SetValue::Null,
        serde_json::Value::Bool(flag) => SetValue::Boolean(*flag),
        serde_json::Value::Number(number) => SetValue::Number(number.to_string()),
        serde_json::Value::String(text) => SetValue::String(text.clone()),
        serde_json::Value::Array(items) => SetValue::Array(items.iter().map(set_value).collect()),
        serde_json::Value::Object(map) => SetValue::Object(
            map.iter()
                .map(|(name, value)| (name.clone(), set_value(value)))
                .collect(),
        ),
    }
}

// One event row plus the sequence and limit cursor; every field is caller-owned.
#[allow(clippy::too_many_arguments)]
fn push_row(
    rows: &mut Vec<serde_json::Value>,
    seq: &mut u64,
    events: usize,
    mode: &str,
    path: String,
    op: &str,
    value: Option<String>,
    ts_ns: u64,
    reason: &str,
) -> bool {
    *seq = seq.saturating_add(1);
    rows.push(serde_json::json!({
        "seq": *seq,
        "path": path,
        "op": op,
        "value": value,
        "ts_ns": ts_ns,
        "mode": mode,
        "reason": reason,
    }));
    rows.len() < events
}
