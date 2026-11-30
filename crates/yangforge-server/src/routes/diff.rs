//! Diff endpoints: create a plan and page its operations.

use crate::error::ApiError;
use crate::json_body::{JsonBody, snapshot};
use crate::state::{AppState, DiffRun};
use axum::Json;
use axum::extract::{Path as RoutePath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use yangforge_core::diff::{Edge, Operation, Plan, PlanError, diff};
use yangforge_core::instance::value::FieldValue;

/// `POST /api/diff`.
pub async fn create(State(state): State<AppState>, body: JsonBody) -> Response {
    match create_inner(state, body.0).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn create_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    let before_value = body
        .get("before")
        .ok_or_else(|| ApiError::invalid("`before` is required"))?;
    let after_value = body
        .get("after")
        .ok_or_else(|| ApiError::invalid("`after` is required"))?;
    let before = state
        .read_snapshot(snapshot(&json!({"snapshot": before_value}))?)
        .await?;
    let after = state
        .read_snapshot(snapshot(&json!({"snapshot": after_value}))?)
        .await?;
    let permit = state.acquire_work()?;
    let generation = state.generation();
    let bindings = Arc::clone(&state.inner.bindings);
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        diff(
            before.as_bytes(),
            after.as_bytes(),
            &bindings,
            &generation.compiled.schema,
        )
    });
    let plan = match tokio::time::timeout(Duration::from_secs(10), task).await {
        Ok(Ok(Ok(plan))) => plan,
        Ok(Ok(Err(error))) => return Err(plan_error(error)),
        Ok(Err(error)) => return Err(ApiError::internal(format!("diff task failed: {error}"))),
        Err(_) => {
            return Err(ApiError::busy(
                "diff exceeded its 10 s budget; the task still holds its permit",
            ));
        }
    };
    let sequence = state
        .inner
        .diff_seq
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("D-{sequence}");
    let run = Arc::new(DiffRun {
        id: id.clone(),
        plan: plan.clone(),
    });
    match state.inner.diffs.lock() {
        Ok(mut store) => store.insert(id.clone(), run),
        Err(poisoned) => poisoned.into_inner().insert(id.clone(), run),
    }
    Ok(plan_response(&id, &plan, 0, 200))
}

fn plan_error(error: PlanError) -> ApiError {
    match error {
        PlanError::TooLarge { count } => {
            ApiError::limit(format!("plan_too_large: {count} operations")).with_details(json!({
                "class": "plan_too_large",
                "count": count,
            }))
        }
        PlanError::Cycle { members, edges } => {
            ApiError::plan_blocked("plan_cycle").with_details(json!({
                "class": "plan_cycle",
                "members": members,
                "edges": edges.iter().map(edge_json).collect::<Vec<_>>(),
            }))
        }
        PlanError::DeleteWhileReferenced { target, referrers } => {
            ApiError::plan_blocked("delete_while_referenced").with_details(json!({
                "class": "delete_while_referenced",
                "target": target,
                "referrers": referrers,
            }))
        }
        PlanError::DanglingAfter { source, target } => ApiError::plan_blocked("dangling_after")
            .with_details(json!({
                "class": "dangling_after",
                "source": source,
                "target": target,
            })),
        PlanError::NotConvergent {
            pointer,
            expected,
            actual,
        } => ApiError::plan_blocked("plan_not_convergent").with_details(json!({
            "class": "plan_not_convergent",
            "pointer": pointer,
            "expected": expected,
            "actual": actual,
        })),
        PlanError::Ambiguous { at, message } => ApiError::plan_blocked("plan_ambiguous")
            .with_details(json!({
                "class": "plan_ambiguous",
                "at": at,
                "message": message,
            })),
        PlanError::InvalidInput { pointer, message } => {
            ApiError::invalid(format!("invalid input at `{pointer}`: {message}"))
        }
        PlanError::LimitExceeded { pointer, message } => {
            ApiError::limit(format!("limit_exceeded at `{pointer}`: {message}"))
        }
    }
}

fn plan_response(id: &str, plan: &Plan, offset: usize, limit: usize) -> Value {
    let ops: Vec<Value> = plan
        .ops
        .iter()
        .skip(offset)
        .take(limit)
        .map(operation_json)
        .collect();
    json!({
        "plan_id": id,
        "status": "ok",
        "applicable": plan.applicable,
        "counts": {
            "create": plan.counts.create,
            "update": plan.counts.update,
            "delete": plan.counts.delete,
            "edges": plan.counts.edges,
            "trimmed": plan.counts.trimmed,
            "ops": plan.ops.len(),
        },
        "ops": ops,
        "edges": plan.edges.iter().map(edge_json).collect::<Vec<_>>(),
        "trimmed": plan.trimmed.iter().map(edge_json).collect::<Vec<_>>(),
        "findings": [],
        "offset": offset,
        "limit": limit,
        "truncated": offset.saturating_add(limit) < plan.ops.len(),
        "transport": "sse-sim",
    })
}

fn operation_json(operation: &Operation) -> Value {
    json!({
        "id": operation.id,
        "op": operation.kind.as_str(),
        "phase": operation.phase,
        "table": operation.table,
        "key": operation.key,
        "rank": operation.rank,
        "reason": operation.reason,
        "delta": operation.delta.iter().map(|change| json!({
            "field": change.field,
            "before": change.before.as_ref().map(field_value_json),
            "after": change.after.as_ref().map(field_value_json),
        })).collect::<Vec<_>>(),
        "before": operation.before.as_ref().map(|row| json!({
            "pointer": row.pointer,
            "key_text": row.key_text,
        })),
        "after": operation.after.as_ref().map(|row| json!({
            "pointer": row.pointer,
            "key_text": row.key_text,
        })),
    })
}

fn edge_json(edge: &Edge) -> Value {
    json!({"from": edge.from, "to": edge.to, "reason": edge.reason})
}

fn field_value_json(value: &FieldValue) -> Value {
    match value {
        FieldValue::Scalar(text) => json!(text),
        FieldValue::Array(values) => json!(values),
    }
}

/// `GET /api/diff/{id}`.
pub async fn show(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    match show_inner(state, &id, query) {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

fn show_inner(
    state: AppState,
    id: &str,
    query: BTreeMap<String, String>,
) -> Result<Value, ApiError> {
    let run = {
        let store = match state.inner.diffs.lock() {
            Ok(store) => store,
            Err(poisoned) => poisoned.into_inner(),
        };
        store
            .get(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("plan `{id}` is not retained")))?
    };
    let offset = query_usize(&query, "offset", 0)?;
    let limit = query_usize(&query, "limit", 200)?.min(500);
    Ok(plan_response(&run.id, &run.plan, offset, limit))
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
