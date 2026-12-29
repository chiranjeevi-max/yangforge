//! `tree`: print a schema subtree with types.

use crate::cmd::{Failure, load_schema_many};
use serde_json::json;
use std::path::Path;
use yangforge_core::Schema;
use yangforge_core::schema::node::NodeKind;
use yangforge_core::schema::node::flags;

/// Runs `tree`.
pub fn run(
    schema_path: &Path,
    path: Option<&str>,
    depth: usize,
    json_output: bool,
    quiet: bool,
    limit: usize,
) -> Result<(), Failure> {
    let schema = load_schema_many(&[schema_path])?;
    let roots: Vec<u32> = match path {
        Some(path) => vec![
            schema
                .find_display(path)
                .map_err(|error| Failure::input(format!("path `{path}`: {error:?}")))?,
        ],
        None => schema.roots.clone(),
    };
    let mut rows = Vec::new();
    for (index, root) in roots.iter().enumerate() {
        let last = index.saturating_add(1) == roots.len();
        walk(
            &schema,
            *root,
            0,
            depth,
            "",
            if last { "`- " } else { "|- " },
            &mut rows,
        );
    }
    let total = rows.len();
    let retained = limit.max(1).min(total);
    if json_output {
        let nodes: Vec<serde_json::Value> = rows
            .iter()
            .take(retained)
            .map(|(_, _, value)| value.clone())
            .collect();
        println!(
            "{}",
            json!({
                "roots": roots.iter().map(|root| schema.display_path(*root)).collect::<Vec<_>>(),
                "nodes": nodes,
                "total": total,
                "truncated": retained < total,
                "transport": "sse-sim",
            })
        );
        return Ok(());
    }
    if quiet {
        return Ok(());
    }
    for (_, line, _) in rows.iter().take(retained) {
        println!("{line}");
    }
    if retained < total {
        println!(
            "{} more nodes; use --limit to raise the cap",
            total.saturating_sub(retained)
        );
    }
    Ok(())
}

type Row = (usize, String, serde_json::Value);

fn walk(
    schema: &Schema,
    id: u32,
    level: usize,
    depth: usize,
    prefix: &str,
    connector: &str,
    rows: &mut Vec<Row>,
) {
    let Some(node) = schema.node(id) else {
        return;
    };
    let kind = node.kind().map(NodeKind::as_str).unwrap_or("?");
    let name = schema.name(id).unwrap_or("");
    let type_name = schema
        .type_of(id)
        .map(|type_def| type_def.name.as_str())
        .unwrap_or("");
    let config = if node.has(flags::CONFIG) {
        "config"
    } else {
        "state"
    };
    let keys: Vec<String> = schema
        .key_ids(id)
        .into_iter()
        .filter_map(|key| schema.name(key).map(str::to_string))
        .collect();
    let keys_text = if keys.is_empty() {
        String::new()
    } else {
        format!(" [{}]", keys.join(","))
    };
    let suffix = if type_name.is_empty() {
        format!("{kind}  {config}{keys_text}")
    } else {
        format!("{kind}  {type_name}  {config}{keys_text}")
    };
    rows.push((
        level,
        format!("{prefix}{connector}{name}  {suffix}"),
        json!({
            "depth": level,
            "path": schema.display_path(id),
            "name": name,
            "kind": kind,
            "type": if type_name.is_empty() { None } else { Some(type_name) },
            "config": node.has(flags::CONFIG),
            "keys": keys,
        }),
    ));
    if level >= depth {
        return;
    }
    let children: Vec<u32> = schema.children(id).collect();
    for (index, child) in children.iter().enumerate() {
        let last = index.saturating_add(1) == children.len();
        let child_prefix = format!(
            "{prefix}{}",
            if connector.is_empty() {
                ""
            } else if connector.starts_with('`') {
                "   "
            } else {
                "|  "
            }
        );
        walk(
            schema,
            *child,
            level.saturating_add(1),
            depth,
            &child_prefix,
            if last { "`- " } else { "|- " },
            rows,
        );
    }
}
