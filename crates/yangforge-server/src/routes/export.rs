//! `GET /api/export`: attachment exports with a 2,000-row cap.

use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path as RoutePath, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;
use yangforge_core::diff::Plan;
use yangforge_core::schema::node::NodeKind;
use yangforge_core::validate::Finding;

const EXPORT_LIMIT: usize = 2_000;

/// A run-specific URL fails closed on older servers that ignore `run_id`.
pub async fn findings(
    RoutePath(id): RoutePath<String>,
    state: State<AppState>,
    Query(mut query): Query<BTreeMap<String, String>>,
) -> Response {
    query.insert("view".into(), "findings".into());
    query.insert("run_id".into(), id);
    export(state, Query(query)).await
}

/// `GET /api/export`.
pub async fn export(
    State(state): State<AppState>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    let permit = match state.acquire_work() {
        Ok(permit) => permit,
        Err(error) => return error.into_response(),
    };
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        build(state, query)
    });
    let result = match tokio::time::timeout(Duration::from_secs(10), task).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => {
            return ApiError::internal(format!("export task failed: {error}")).into_response();
        }
        Err(_) => {
            return ApiError::busy("export exceeded its 10 s budget").into_response();
        }
    };
    match result {
        Ok((body, filename, markdown)) => {
            let mut response = if markdown {
                (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
                    body,
                )
                    .into_response()
            } else {
                (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "application/json")],
                    body,
                )
                    .into_response()
            };
            if let Ok(value) =
                HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            {
                response
                    .headers_mut()
                    .insert(header::CONTENT_DISPOSITION, value);
            }
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(error) => error.into_response(),
    }
}

fn build(
    state: AppState,
    query: BTreeMap<String, String>,
) -> Result<(String, String, bool), ApiError> {
    let view = query.get("view").map(String::as_str).unwrap_or("findings");
    let format = query.get("format").map(String::as_str).unwrap_or("json");
    let markdown = match format {
        "json" => false,
        "markdown" => true,
        other => {
            return Err(ApiError::invalid(format!(
                "unknown export format `{other}`"
            )));
        }
    };
    let (rows, total, name) = match view {
        "findings" => {
            let run = state.validation_run(query.get("run_id").map(String::as_str))?;
            let total = run.report.findings_total;
            let rows: Vec<Value> = run
                .report
                .findings
                .iter()
                .take(EXPORT_LIMIT)
                .map(finding_row)
                .collect();
            (rows, total, "findings")
        }
        "plan" => {
            let run = {
                let store = match state.inner.diffs.lock() {
                    Ok(store) => store,
                    Err(poisoned) => poisoned.into_inner(),
                };
                match query.get("plan_id") {
                    Some(id) => store.get(id).cloned().ok_or_else(|| {
                        ApiError::not_found(format!("plan `{id}` is not retained"))
                    })?,
                    None => store.latest().cloned().ok_or_else(|| {
                        ApiError::not_found("no diff plan is retained; run /api/diff")
                    })?,
                }
            };
            let total = u64::try_from(run.plan.ops.len()).unwrap_or(u64::MAX);
            let rows = plan_rows(&run.plan);
            (rows, total, "plan")
        }
        "schema" => {
            let generation = state.generation();
            let schema = &generation.compiled.schema;
            let total = u64::try_from(
                schema
                    .iter()
                    .filter(|(_, node)| node.kind().is_some_and(NodeKind::is_data))
                    .count(),
            )
            .unwrap_or(u64::MAX);
            let rows: Vec<Value> = schema
                .iter()
                .filter(|(_, node)| node.kind().is_some_and(NodeKind::is_data))
                .take(EXPORT_LIMIT)
                .map(|(id, node)| {
                    json!({
                        "path": schema.display_path(id),
                        "kind": node.kind().map(NodeKind::as_str),
                        "module": schema.module(id).map(|module| module.name.clone()),
                        "config": node.has(yangforge_core::schema::node::flags::CONFIG),
                    })
                })
                .collect();
            (rows, total, "schema")
        }
        other => {
            return Err(ApiError::invalid(format!("unknown export view `{other}`")));
        }
    };
    let exported = rows.len();
    let truncated = total > u64::try_from(exported).unwrap_or(u64::MAX);
    let filename = format!("yangforge-{name}.{}", if markdown { "md" } else { "json" });
    let body = if markdown {
        markdown_body(view, total, exported, truncated, &rows)
    } else {
        json!({
            "view": view,
            "total": total,
            "exported": exported,
            "truncated": truncated,
            "rows": rows,
            "transport": "sse-sim",
        })
        .to_string()
    };
    Ok((body, filename, markdown))
}

fn finding_row(finding: &Finding) -> Value {
    json!({
        "id": finding.id,
        "class": finding.class.as_str(),
        "severity": finding.severity.as_str(),
        "pointer": finding.pointer,
        "table": finding.table,
        "key": finding.key,
        "field": finding.field,
        "value": finding.value,
        "line": finding.line,
        "column": finding.column,
        "message": finding.message,
    })
}

fn plan_rows(plan: &Plan) -> Vec<Value> {
    plan.ops
        .iter()
        .take(EXPORT_LIMIT)
        .map(|operation| {
            json!({
                "id": operation.id,
                "op": operation.kind.as_str(),
                "table": operation.table,
                "key": operation.key,
                "reason": operation.reason,
            })
        })
        .collect()
}

fn markdown_body(
    view: &str,
    total: u64,
    exported: usize,
    truncated: bool,
    rows: &[Value],
) -> String {
    let mut out = String::new();
    out.push_str(&format!("# yangforge {view} export\n\n"));
    out.push_str(&format!(
        "total {total}, exported {exported}, truncated {truncated}\n\n"
    ));
    if view == "findings" {
        out.push_str("| class | severity | pointer | message |\n|---|---|---|---|\n");
        for row in rows {
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                cell(row.get("class")),
                cell(row.get("severity")),
                cell(row.get("pointer")),
                cell(row.get("message"))
            ));
        }
    } else if view == "plan" {
        out.push_str("| id | op | table | key | reason |\n|---|---|---|---|---|\n");
        for row in rows {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                cell(row.get("id")),
                cell(row.get("op")),
                cell(row.get("table")),
                cell(row.get("key")),
                cell(row.get("reason"))
            ));
        }
    } else {
        out.push_str("| path | kind | module |\n|---|---|---|\n");
        for row in rows {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                cell(row.get("path")),
                cell(row.get("kind")),
                cell(row.get("module"))
            ));
        }
    }
    out
}

fn cell(value: Option<&Value>) -> String {
    let text = match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    text.replace('|', "\\|").replace('\n', " ")
}
