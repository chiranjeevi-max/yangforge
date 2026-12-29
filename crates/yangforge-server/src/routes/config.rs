//! config_db validation, paged findings, import, and export.

use crate::error::ApiError;
use crate::json_body::{JsonBody, JsonBytes, boolean, snapshot};
use crate::state::{AppState, ValidationRun};
use axum::Json;
use axum::extract::{Path as RoutePath, Query, State};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use yangforge_core::configdb::{ProjectionKind, export, project, project_document};
use yangforge_core::instance::{FieldValue, Instance};
use yangforge_core::json::{JsonKind, JsonMember, JsonValue, parse};
use yangforge_core::validate::{Finding, validate as run_validate};
use yangforge_core::{BindingSet, Schema, ValidationReport};

const INSTANCE_FORMAT: &str = "yangforge.instance.v1";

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
    let id = state.resource_id('V');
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
    bindings: &BindingSet,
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
pub async fn validate(
    State(state): State<AppState>,
    body: JsonBody,
) -> Result<Json<Value>, ApiError> {
    validate_route(state, body.0).await.map(Json)
}

/// `GET /api/config/runs/{id}/findings`.
pub async fn findings(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    findings_inner(state, &id, query).map(Json)
}

fn findings_inner(
    state: AppState,
    id: &str,
    query: BTreeMap<String, String>,
) -> Result<Value, ApiError> {
    let run = state.validation_run(Some(id))?;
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

async fn run_projection(
    state: &AppState,
    operation: &'static str,
    work: impl FnOnce(&BindingSet) -> Result<Value, ApiError> + Send + 'static,
) -> Result<Response, ApiError> {
    let permit = state.acquire_work()?;
    let bindings = Arc::clone(&state.inner.bindings);
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work(&bindings).map(|body| Json(body).into_response())
    });
    match tokio::time::timeout(Duration::from_secs(10), task).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => Err(ApiError::internal(format!(
            "{operation} task failed: {error}"
        ))),
        Err(_) => Err(ApiError::busy(format!(
            "{operation} exceeded its 10 s budget"
        ))),
    }
}

/// `POST /api/config/import`.
pub async fn import(State(state): State<AppState>, body: JsonBody) -> Result<Response, ApiError> {
    let text = state.read_snapshot(snapshot(&body.0)?).await?;
    run_projection(&state, "import", move |bindings| {
        let projected =
            project("config_db.json", text.as_bytes(), bindings).map_err(project_api_error)?;
        Ok::<Value, ApiError>(json!({
            "format": INSTANCE_FORMAT,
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
    })
    .await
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
pub async fn export(
    State(state): State<AppState>,
    JsonBytes(bytes): JsonBytes,
) -> Result<Response, ApiError> {
    run_projection(&state, "export", move |bindings| {
        let mut doc = parse("config_db.json", &bytes).map_err(|error| {
            ApiError::invalid(error.to_string()).with_details(json!({
                "class": error.code.as_str(),
                "pointer": error.pointer,
                "line": error.span.line,
                "column": error.span.column,
            }))
        })?;
        drop(bytes);
        unwrap_import(&mut doc.root)?;
        let instance = project_document(doc, bindings)
            .and_then(|projected| projected.into_instance())
            .map_err(project_api_error)?;
        Ok(json!({
            "format": "config_db",
            "content": export::to_json(&instance),
            "tables": instance.tables.len(),
            "rows": instance.tables.values().map(|table| table.rows.len()).sum::<usize>(),
            "transport": "sse-sim",
        }))
    })
    .await
}

// In raw config_db, `tables` is a valid table name and `rows` can be a
// string or a string array. Only a wrapped table has a `rows` object.
fn unwrap_import(root: &mut JsonValue) -> Result<(), ApiError> {
    let JsonKind::Object(members) = &mut root.kind else {
        return Ok(());
    };
    let Some(index) = members.iter().position(|member| member.name == "tables") else {
        return Ok(());
    };
    let tables = &members[index].value;
    let wrapped = match tables.as_object() {
        Some([]) => members.len() == 1,
        Some(items) => items.iter().any(|item| {
            item.value
                .get("rows")
                .and_then(JsonValue::as_object)
                .is_some()
        }),
        None => false,
    };
    if !wrapped
        && members
            .iter()
            .all(|member| member.value.as_object().is_some())
    {
        return Ok(());
    }

    let mut tables = members.swap_remove(index).value;
    for member in members {
        match member.name.as_str() {
            "format" if member.value.as_str() == Some(INSTANCE_FORMAT) => {}
            "transport" if member.value.as_str() == Some("sse-sim") => {}
            "coverage"
                if member.value.as_object().is_some_and(|counts| {
                    counts
                        .iter()
                        .all(|count| matches!(count.value.kind, JsonKind::Number(_)))
                }) => {}
            "issues" => check_import_issues(&member.value)?,
            name => return Err(ApiError::invalid(format!("invalid import member `{name}`"))),
        }
    }
    unwrap_tables(&mut tables)?;
    *root = tables;
    Ok(())
}

fn check_import_issues(issues: &JsonValue) -> Result<(), ApiError> {
    let issues = issues
        .as_array()
        .ok_or_else(|| ApiError::invalid("`issues` must be an array"))?;
    for issue in issues {
        let kind = issue
            .get("kind")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| ApiError::invalid("import issue needs a `kind`"))?;
        if ProjectionKind::LOSSY
            .iter()
            .any(|loss| loss.as_str() == kind)
        {
            return Err(
                ApiError::validation("cannot export an incomplete import").with_details(json!({
                    "class": kind,
                    "pointer": issue.get("pointer").and_then(JsonValue::as_str),
                })),
            );
        }
    }
    Ok(())
}

fn take_member(value: &mut JsonValue, name: &str) -> Option<JsonValue> {
    let JsonKind::Object(members) = &mut value.kind else {
        return None;
    };
    let index = members.iter().position(|member| member.name == name)?;
    Some(members.swap_remove(index).value)
}

fn unwrap_object<'a>(
    member: &'a mut JsonMember,
    key: &str,
    metadata: &[&str],
) -> Result<&'a mut [JsonMember], ApiError> {
    let Some(inner) = take_member(&mut member.value, key) else {
        return Err(ApiError::invalid(format!(
            "`{}` needs a `{key}` object",
            member.name
        )));
    };
    if let Some(extra) = member.value.as_object().and_then(|fields| {
        fields
            .iter()
            .find(|field| !metadata.contains(&field.name.as_str()))
    }) {
        return Err(ApiError::invalid(format!(
            "unexpected `{}` alongside `{key}` in `{}`",
            extra.name, member.name
        )));
    }
    member.value = inner;
    match &mut member.value.kind {
        JsonKind::Object(children) => Ok(children),
        _ => Err(ApiError::invalid(format!("`{key}` must be an object"))),
    }
}

// Keep the original member spans when converting an edited import back to
// config_db. Both input forms then go through the same key normalization.
fn unwrap_tables(value: &mut JsonValue) -> Result<(), ApiError> {
    let JsonKind::Object(tables) = &mut value.kind else {
        return Err(ApiError::invalid("`tables` must be an object"));
    };
    for table in tables {
        for row in unwrap_object(table, "rows", &[])? {
            if matches!(row.value.as_object(), Some([])) {
                continue;
            }
            let metadata = ["key_text", "normalized", "pointer", "span", "field_spans"];
            for field in unwrap_object(row, "fields", &metadata)? {
                unwrap_field(&field.name, &mut field.value)?;
            }
        }
    }
    Ok(())
}

fn unwrap_field(field: &str, value: &mut JsonValue) -> Result<(), ApiError> {
    if let JsonKind::Object(wrapper) = &mut value.kind {
        let Some(item) = wrapper.pop() else {
            return Err(ApiError::invalid(format!(
                "empty field wrapper for `{field}`"
            )));
        };
        if !wrapper.is_empty()
            || !matches!(
                (item.name.as_str(), &item.value.kind),
                ("scalar", JsonKind::String(_)) | ("array", JsonKind::Array(_))
            )
        {
            return Err(ApiError::invalid(format!(
                "invalid field wrapper for `{field}`"
            )));
        }
        *value = item.value;
    }
    if let Some(items) = value.as_array() {
        if let Some(index) = items.iter().position(|item| item.as_str().is_none()) {
            return Err(ApiError::invalid(format!(
                "field `{field}` member {index} must be a string"
            )));
        }
    } else if value.as_str().is_none() {
        return Err(ApiError::invalid(format!(
            "field `{field}` must be a string or array"
        )));
    }
    Ok(())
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
