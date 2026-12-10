//! `set`: an offline atomic Set over a datastore file.

use crate::cmd::{Failure, bindings, load_datastore, load_schema_many, write_datastore};
use crate::output::Table;
use serde_json::Value;
use std::path::{Path, PathBuf};
use yangforge_core::gnmi::apply;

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
    let request = yangforge_server::gnmi_request::parse_set_request(&body)
        .map_err(|error| Failure::input(error.message))?;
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
