//! `set`: an offline atomic Set over a datastore file.

use crate::cmd::{Failure, bindings, load_datastore, load_schema_many, write_datastore};
use crate::output::Table;
use serde_json::Value;
use std::path::{Path, PathBuf};
use yangforge_core::gnmi::{SetRequest, SetUpdate, SetValue, apply, parse_path};

/// Runs `set`.
pub fn run(
    schema_paths: &[PathBuf],
    datastore_path: &Path,
    ops_path: &Path,
    out: Option<&Path>,
    json_output: bool,
    quiet: bool,
    limit: usize,
) -> Result<(), Failure> {
    if schema_paths.is_empty() {
        return Err(Failure::input("set needs --schema"));
    }
    let schema = load_schema_many(schema_paths)?;
    let bindings = bindings();
    let store = load_datastore(&schema, &bindings, datastore_path)?;
    let text = std::fs::read_to_string(ops_path)
        .map_err(|error| Failure::input(format!("{}: {error}", ops_path.display())))?;
    let body: Value = serde_json::from_str(&text)
        .map_err(|error| Failure::input(format!("{}: {error}", ops_path.display())))?;
    let request = SetRequest {
        delete: parse_paths(body.get("delete"))?,
        replace: parse_updates(body.get("replace"))?,
        update: parse_updates(body.get("update"))?,
    };
    if request.delete.is_empty() && request.replace.is_empty() && request.update.is_empty() {
        return Err(Failure::input("ops file has no delete, replace, or update"));
    }
    let (candidate, outcome) = apply(&schema, &store, &request).map_err(set_failure)?;
    if let Some(path) = out {
        write_datastore(path, &candidate)?;
    }
    if json_output {
        println!(
            "{}",
            serde_json::json!({
                "applied": true,
                "noop": outcome.noop,
                "changes": outcome.changes.iter().map(|change| serde_json::json!({
                    "op": change.op,
                    "path": change.path,
                    "previous": change.previous.as_ref().map(store_json),
                    "value": change.value.as_ref().map(store_json),
                })).collect::<Vec<_>>(),
                "unverifiable": outcome.unverifiable,
                "transport": "sse-sim",
            })
        );
    } else if !quiet {
        if outcome.changes.is_empty() {
            println!("no-op");
        } else {
            let mut table = Table::new(&["op", "path", "value"], &[false, false, false]);
            let retained = limit.max(1);
            for change in outcome.changes.iter().take(retained) {
                table.push(vec![
                    change.op.to_string(),
                    change.path.clone(),
                    change
                        .value
                        .as_ref()
                        .map(|value| match value {
                            yangforge_core::gnmi::StoreValue::Scalar(text) => text.clone(),
                            yangforge_core::gnmi::StoreValue::List(values) => values.join(","),
                        })
                        .unwrap_or_default(),
                ]);
            }
            print!("{}", table.render());
            if outcome.changes.len() > retained {
                println!(
                    "{} more changes; use --limit or --json",
                    outcome.changes.len().saturating_sub(retained)
                );
            }
        }
        for unverifiable in &outcome.unverifiable {
            eprintln!("unverifiable: {unverifiable}");
        }
    }
    Ok(())
}

fn store_json(value: &yangforge_core::gnmi::StoreValue) -> serde_json::Value {
    match value {
        yangforge_core::gnmi::StoreValue::Scalar(text) => serde_json::json!(text),
        yangforge_core::gnmi::StoreValue::List(values) => serde_json::json!(values),
    }
}

fn set_failure(error: yangforge_core::gnmi::SetError) -> Failure {
    match error.class {
        "read_only" | "key_delete" | "key_conflict" | "path_wildcard" => {
            Failure::refused(error.to_string())
        }
        "range_violation" | "pattern_mismatch" | "invalid_type" | "length_violation" => {
            Failure::findings(error.to_string())
        }
        _ => Failure::input(error.to_string()),
    }
}

fn parse_paths(value: Option<&Value>) -> Result<Vec<yangforge_core::gnmi::GnmiPath>, Failure> {
    let mut out = Vec::new();
    match value {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => {
            out.push(parse_path(text).map_err(|error| Failure::input(error.to_string()))?);
        }
        Some(Value::Array(items)) => {
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(Failure::input("a delete entry must be a string"));
                };
                out.push(parse_path(text).map_err(|error| Failure::input(error.to_string()))?);
            }
        }
        Some(_) => return Err(Failure::input("`delete` must be a string or array")),
    }
    Ok(out)
}

fn parse_updates(value: Option<&Value>) -> Result<Vec<SetUpdate>, Failure> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array() else {
        return Err(Failure::input("`replace` and `update` must be arrays"));
    };
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            return Err(Failure::input(format!("operand {index} has no path")));
        };
        let Some(value) = item.get("value") else {
            return Err(Failure::input(format!("operand {index} has no value")));
        };
        out.push(SetUpdate {
            path: parse_path(path).map_err(|error| Failure::input(error.to_string()))?,
            value: set_value(value),
        });
    }
    Ok(out)
}

fn set_value(value: &Value) -> SetValue {
    match value {
        Value::Null => SetValue::Null,
        Value::Bool(flag) => SetValue::Boolean(*flag),
        Value::Number(number) => SetValue::Number(number.to_string()),
        Value::String(text) => SetValue::String(text.clone()),
        Value::Array(items) => SetValue::Array(items.iter().map(set_value).collect()),
        Value::Object(map) => SetValue::Object(
            map.iter()
                .map(|(name, value)| (name.clone(), set_value(value)))
                .collect(),
        ),
    }
}
