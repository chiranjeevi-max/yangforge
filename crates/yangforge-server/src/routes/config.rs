//! config_db validation, paged findings, import, and export.

use crate::error::ApiError;
use crate::json_body::{JsonBody, boolean, snapshot};
use crate::state::{AppState, ValidationRun};
use axum::Json;
use axum::extract::{Path as RoutePath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use yangforge_core::configdb::{export, project};
use yangforge_core::instance::{FieldValue, Instance, Row, Table};
use yangforge_core::validate::{Finding, validate as run_validate};
use yangforge_core::{Schema, ValidationReport};

/// `POST /api/config/validate`.
pub async fn validate_route(state: AppState, body: Value) -> Result<Value, ApiError> {
    let snapshot_value = snapshot(&body)?;
    let strict = boolean(&body, "strict", false)?;
    let text = state.read_snapshot(snapshot_value).await?;
    if text.len() > 32 * 1024 * 1024 {
        return Err(ApiError::limit("snapshot exceeds 32 MiB"));
    }
    let permit = state.acquire_work()?;
    let generation = state.generation();
    let schema_id = generation.id;
    let bindings = Arc::clone(&state.inner.bindings);
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        validate_text(&generation.compiled.schema, &bindings, &text, strict)
    });
    let report = match tokio::time::timeout(Duration::from_secs(10), task).await {
        Ok(Ok(Ok(report))) => report,
        Ok(Ok(Err(error))) => return Err(error),
        Ok(Err(error)) => {
            return Err(ApiError::internal(format!(
                "validation task failed: {error}"
            )));
        }
        Err(_) => {
            return Err(ApiError::busy(
                "validation exceeded its 10 s budget; the task still holds its permit",
            ));
        }
    };
    let sequence = state
        .inner
        .validation_seq
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("V-{sequence}");
    let run = Arc::new(ValidationRun {
        id: id.clone(),
        report: report.clone(),
        strict,
        generation: schema_id,
    });
    match state.inner.validations.lock() {
        Ok(mut store) => store.insert(id.clone(), run),
        Err(poisoned) => poisoned.into_inner().insert(id.clone(), run),
    }
    Ok(json!({
        "run_id": id,
        "summary": {
            "error": report.summary.error,
            "warning": report.summary.warning,
            "info": report.summary.info,
            "unverifiable": report.summary.unverifiable,
        },
        "findings_total": report.findings_total,
        "truncated": report.truncated,
        "strict": report.strict,
        "coverage": coverage_json(&report),
        "by_class": report.by_class,
        "findings": report.findings.iter().take(100).map(finding_json).collect::<Vec<_>>(),
        "findings_page": {
            "offset": 0,
            "limit": 100,
            "returned": report.findings.len().min(100),
            "total": report.findings.len(),
        },
        "schema_id": schema_id,
        "transport": "sse-sim",
    }))
}

fn validate_text(
    schema: &Schema,
    bindings: &yangforge_core::BindingSet,
    text: &str,
    strict: bool,
) -> Result<ValidationReport, ApiError> {
    let projected =
        project("config_db.json", text.as_bytes(), bindings).map_err(project_api_error)?;
    Ok(run_validate(schema, bindings, &projected, strict))
}

fn project_api_error(error: yangforge_core::SnapshotError) -> ApiError {
    let details = json!({
        "class": error.class,
        "pointer": error.pointer,
        "line": error.span.line,
        "column": error.span.column,
    });
    let message = format!("{}: {} at `{}`", error.class, error.message, error.pointer);
    if error.class == "limit_exceeded" {
        return ApiError::limit(message).with_details(details);
    }
    ApiError::validation(message).with_details(details)
}

fn coverage_json(report: &ValidationReport) -> Value {
    json!({
        "tables_total": report.coverage.tables_total,
        "tables_mapped": report.coverage.tables_mapped,
        "rows": report.coverage.rows,
        "rows_validated": report.coverage.rows_validated,
        "rows_skipped": report.coverage.rows_skipped,
        "fields_unmapped": report.coverage.fields_unmapped,
    })
}

fn finding_json(finding: &Finding) -> Value {
    json!({
        "id": finding.id,
        "class": finding.class.as_str(),
        "severity": finding.severity.as_str(),
        "pointer": finding.pointer,
        "table": finding.table,
        "key": finding.key,
        "field": finding.field,
        "value": finding.value,
        "schema_path": finding.schema_path,
        "module": finding.module,
        "line": finding.line,
        "column": finding.column,
        "excerpt": finding.excerpt,
        "message": finding.message,
        "source": finding.source.as_str(),
        "missing": finding.missing,
    })
}

/// `POST /api/config/validate` body is read outside the handler above so the
/// extractor's rejection is a JSON envelope.
pub async fn validate(State(state): State<AppState>, body: JsonBody) -> Response {
    match validate_route(state, body.0).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

/// `GET /api/config/runs/{id}/findings`.
pub async fn findings(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    match findings_inner(state, &id, query) {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

fn findings_inner(
    state: AppState,
    id: &str,
    query: BTreeMap<String, String>,
) -> Result<Value, ApiError> {
    let run = {
        let store = match state.inner.validations.lock() {
            Ok(store) => store,
            Err(poisoned) => poisoned.into_inner(),
        };
        store
            .get(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("validation run `{id}` is not retained")))?
    };
    let class = query.get("class").cloned();
    let severity = query.get("severity").cloned();
    let table = query.get("table").cloned();
    let offset = query_usize(&query, "offset", 0)?;
    let limit = query_usize(&query, "limit", 100)?.min(500);
    let filtered: Vec<&Finding> = run
        .report
        .findings
        .iter()
        .filter(|finding| {
            class
                .as_ref()
                .is_none_or(|value| finding.class.as_str() == value)
                && severity.as_ref().is_none_or(|value| {
                    let effective = if finding.class.is_unverifiable() {
                        "unverifiable"
                    } else {
                        finding.severity.as_str()
                    };
                    effective == value
                })
                && table.as_ref().is_none_or(|value| finding.table == *value)
        })
        .collect();
    let retained_total = filtered.len();
    let unverifiable_hidden = run
        .report
        .findings
        .iter()
        .filter(|finding| finding.class.is_unverifiable())
        .count()
        - filtered
            .iter()
            .filter(|finding| finding.class.is_unverifiable())
            .count();
    let exact_total = if table.is_some() {
        None
    } else {
        match (class.as_deref(), severity.as_deref()) {
            (Some(class), None) => run.report.by_class.get(class).copied(),
            (None, Some("error")) => Some(run.report.summary.error),
            (None, Some("warning")) => Some(run.report.summary.warning),
            (None, Some("info")) => Some(run.report.summary.info),
            (None, Some("unverifiable")) => Some(run.report.summary.unverifiable),
            _ => u64::try_from(retained_total).ok(),
        }
    };
    let total = exact_total.unwrap_or(u64::try_from(retained_total).unwrap_or(u64::MAX));
    let page: Vec<Value> = filtered
        .iter()
        .skip(offset)
        .take(limit)
        .map(|finding| finding_json(finding))
        .collect();
    Ok(json!({
        "run_id": run.id,
        "strict": run.strict,
        "schema_id": run.generation,
        "findings_total": run.report.findings_total,
        "summary": {
            "error": run.report.summary.error,
            "warning": run.report.summary.warning,
            "info": run.report.summary.info,
            "unverifiable": run.report.summary.unverifiable,
        },
        "cap": run.report.cap(),
        "truncated": run.report.truncated,
        "coverage": coverage_json(&run.report),
        "total": total,
        "total_exact": exact_total.is_some(),
        "retained_matching": retained_total,
        "unverifiable_hidden": unverifiable_hidden,
        "by_class": run.report.by_class,
        "offset": offset,
        "limit": limit,
        "returned": page.len(),
        "findings": page,
        "transport": "sse-sim",
    }))
}

/// `POST /api/config/import`.
pub async fn import(State(state): State<AppState>, body: JsonBody) -> Response {
    match import_inner(state, body.0).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn import_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    let text = state.read_snapshot(snapshot(&body)?).await?;
    let bindings = Arc::clone(&state.inner.bindings);
    let permit = state.acquire_work()?;
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let projected =
            project("config_db.json", text.as_bytes(), &bindings).map_err(project_api_error)?;
        Ok::<Value, ApiError>(json!({
            "format": "yangforge.instance.v1",
            "tables": instance_tables(&projected.instance),
            "coverage": {
                "tables_total": projected.coverage.tables_total,
                "tables_mapped": projected.coverage.tables_mapped,
                "rows": projected.coverage.rows,
                "rows_validated": projected.coverage.rows_validated,
                "rows_skipped": projected.coverage.rows_skipped,
                "fields_unmapped": projected.coverage.fields_unmapped,
            },
            "issues": projected.issues.iter().map(|issue| json!({
                "kind": issue.kind.as_str(),
                "table": issue.table,
                "key": issue.key,
                "field": issue.field,
                "pointer": issue.pointer,
                "line": issue.span.line,
                "column": issue.span.column,
                "message": issue.message,
            })).collect::<Vec<_>>(),
            "transport": "sse-sim",
        }))
    });
    match tokio::time::timeout(Duration::from_secs(10), task).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => Err(ApiError::internal(format!("import task failed: {error}"))),
        Err(_) => Err(ApiError::busy("import exceeded its 10 s budget")),
    }
}

fn instance_tables(instance: &Instance) -> Value {
    let mut tables = serde_json::Map::new();
    for (table_name, table) in &instance.tables {
        let mut rows = serde_json::Map::new();
        for (key, row) in &table.rows {
            let mut fields = serde_json::Map::new();
            for (field, value) in &row.fields {
                fields.insert(
                    field.clone(),
                    match value {
                        FieldValue::Scalar(text) => json!({"scalar": text}),
                        FieldValue::Array(values) => json!({"array": values}),
                    },
                );
            }
            rows.insert(
                key.clone(),
                json!({
                    "key_text": row.key_text,
                    "normalized": row.normalized,
                    "pointer": row.pointer,
                    "span": {
                        "offset": row.span.offset,
                        "end_offset": row.span.end_offset,
                        "line": row.span.line,
                        "column": row.span.column,
                    },
                    "fields": fields,
                    "field_spans": row.field_spans.iter().map(|(name, span)| {
                        (name.clone(), json!({
                            "offset": span.offset,
                            "end_offset": span.end_offset,
                            "line": span.line,
                            "column": span.column,
                        }))
                    }).collect::<serde_json::Map<String, Value>>(),
                }),
            );
        }
        tables.insert(table_name.clone(), json!({"rows": rows}));
    }
    Value::Object(tables)
}

/// `POST /api/config/export`.
pub async fn export(State(state): State<AppState>, body: JsonBody) -> Response {
    match export_inner(state, body.0) {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

fn export_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    let instance = if let Some(tables) = body.get("tables") {
        instance_from_json(tables)?
    } else {
        let projected = project(
            "config_db.json",
            body.to_string().as_bytes(),
            &state.inner.bindings,
        )
        .map_err(project_api_error)?;
        projected.instance
    };
    let text = export::to_json(&instance);
    Ok(json!({
        "format": "config_db",
        "content": text,
        "tables": instance.tables.len(),
        "rows": instance.tables.values().map(|table| table.rows.len()).sum::<usize>(),
        "transport": "sse-sim",
    }))
}

fn instance_from_json(tables: &Value) -> Result<Instance, ApiError> {
    let Some(tables) = tables.as_object() else {
        return Err(ApiError::invalid("`tables` must be an object"));
    };
    let mut instance = Instance::new();
    for (table_name, table_value) in tables {
        let Some(rows) = table_value.get("rows").and_then(Value::as_object) else {
            return Err(ApiError::invalid(format!(
                "table `{table_name}` needs a `rows` object"
            )));
        };
        let mut table = Table {
            name: table_name.clone(),
            rows: BTreeMap::new(),
        };
        for (key, row_value) in rows {
            let map = row_value
                .as_object()
                .ok_or_else(|| ApiError::invalid(format!("row `{key}` must be an object")))?;
            let mut fields = BTreeMap::new();
            if let Some(field_values) = map.get("fields").and_then(Value::as_object) {
                for (field, value) in field_values {
                    let parsed = if let Some(text) = value.as_str() {
                        FieldValue::Scalar(text.to_string())
                    } else if let Some(array) = value.as_array() {
                        FieldValue::Array(
                            array
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect(),
                        )
                    } else if let Some(text) = value.get("scalar").and_then(Value::as_str) {
                        FieldValue::Scalar(text.to_string())
                    } else if let Some(array) = value.get("array").and_then(Value::as_array) {
                        FieldValue::Array(
                            array
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect(),
                        )
                    } else {
                        return Err(ApiError::invalid(format!(
                            "field `{field}` must be a string, array, or scalar/array object"
                        )));
                    };
                    fields.insert(field.clone(), parsed);
                }
            }
            let normalized = map
                .get("normalized")
                .and_then(Value::as_object)
                .map(|object| {
                    object
                        .iter()
                        .filter_map(|(name, value)| {
                            value.as_str().map(|text| (name.clone(), text.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            table.rows.insert(
                key.clone(),
                Row {
                    key_text: map
                        .get("key_text")
                        .and_then(Value::as_str)
                        .unwrap_or(key)
                        .to_string(),
                    normalized,
                    pointer: map
                        .get("pointer")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    fields,
                    field_spans: BTreeMap::new(),
                    span: yangforge_core::Span::new(0, 0, 1, 1),
                },
            );
        }
        instance.tables.insert(table_name.clone(), table);
    }
    Ok(instance)
}

fn query_usize(
    query: &BTreeMap<String, String>,
    name: &str,
    default: usize,
) -> Result<usize, ApiError> {
    match query.get(name) {
        None => Ok(default),
        Some(text) => text
            .parse::<usize>()
            .map_err(|_| ApiError::invalid(format!("`{name}` must be a non-negative integer"))),
    }
}

#[cfg(test)]
mod tests {
    use super::finding_json;
    use serde_json::Value;
    use yangforge_core::validate::ValidationReport;
    use yangforge_core::validate::findings::FindingClass;

    #[test]
    fn the_server_finding_shape_matches_the_core_report() {
        let report = ValidationReport::failed(
            FindingClass::InvalidType,
            "/PORT/Ethernet0/mtu",
            2,
            5,
            "expected a number",
        );
        let core: Value = serde_json::from_str(&report.to_json()).expect("core report JSON");
        let expected = core
            .get("findings")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .expect("one core finding");
        assert_eq!(finding_json(&report.findings[0]), *expected);
    }
}
