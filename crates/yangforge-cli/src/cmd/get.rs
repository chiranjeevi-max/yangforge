//! `get`: one deterministic offline gNMI Get.

use crate::cmd::{Failure, bindings, load_datastore, load_schema_many};
use crate::output::Table;
use std::path::{Path, PathBuf};
use yangforge_core::gnmi::{Datastore, ReadType, get, parse_path};

/// Runs `get`.
pub fn run(
    schema_paths: &[PathBuf],
    datastore_path: &Path,
    path: &str,
    read_type: &str,
    json_output: bool,
    quiet: bool,
    limit: usize,
) -> Result<(), Failure> {
    if schema_paths.is_empty() {
        return Err(Failure::input("get needs --schema"));
    }
    let schema = load_schema_many(schema_paths)?;
    let bindings = bindings();
    let store = load_datastore(&schema, &bindings, datastore_path)?;
    let read_type = ReadType::parse(read_type)
        .ok_or_else(|| Failure::input(format!("unknown Get type `{read_type}`")))?;
    let parsed = parse_path(path).map_err(|error| Failure::input(error.to_string()))?;
    let notifications = get(&schema, &store, &Datastore::new(), &[parsed], read_type, 0)
        .map_err(|error| Failure::input(error.to_string()))?;
    if json_output {
        let value = serde_json::json!({
            "type": read_type.as_str(),
            "notification": notifications.iter().map(|notification| serde_json::json!({
                "path": notification.path,
                "timestamp_ns": notification.timestamp_ns,
                "update": notification.updates.iter().map(|update| serde_json::json!({
                    "path": update.path,
                    "value": if update.is_list {
                        serde_json::Value::Array(update.values.iter().map(rendered_json).collect())
                    } else {
                        update.values.first().map(rendered_json).unwrap_or(serde_json::Value::Null)
                    },
                    "defaulted": update.defaulted,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "transport": "sse-sim",
        });
        println!("{value}");
        return Ok(());
    }
    if quiet {
        return Ok(());
    }
    let mut table = Table::new(&["path", "value", "source"], &[false, true, false]);
    let retained = limit.max(1);
    let mut printed = 0usize;
    let mut total = 0usize;
    for notification in &notifications {
        for update in &notification.updates {
            total = total.saturating_add(1);
            if printed >= retained {
                continue;
            }
            printed = printed.saturating_add(1);
            let value = update
                .values
                .iter()
                .map(|value| value.display())
                .collect::<Vec<_>>()
                .join(",");
            table.push(vec![
                update.path.clone(),
                value,
                if update.defaulted {
                    "default".to_string()
                } else {
                    "stored".to_string()
                },
            ]);
        }
    }
    print!("{}", table.render());
    if total > retained {
        println!(
            "{} more updates; use --limit or --json",
            total.saturating_sub(retained)
        );
    }
    Ok(())
}

fn rendered_json(value: &yangforge_core::gnmi::Rendered) -> serde_json::Value {
    match value {
        yangforge_core::gnmi::Rendered::String(text) => serde_json::json!(text),
        yangforge_core::gnmi::Rendered::Number(number) => serde_json::json!(number),
        yangforge_core::gnmi::Rendered::Boolean(flag) => serde_json::json!(flag),
        yangforge_core::gnmi::Rendered::Empty => serde_json::json!([null]),
    }
}
