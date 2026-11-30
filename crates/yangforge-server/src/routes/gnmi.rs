//! gNMI-shaped Get, Set, and clock endpoints.

use crate::error::ApiError;
use crate::json_body::JsonBody;
use crate::state::AppState;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use yangforge_core::gnmi::{
    Datastore, Encoding, GnmiPath, ReadType, Rendered, SetError, SetRequest, SetUpdate, SetValue,
    StoreValue, apply as gnmi_apply, get as gnmi_get, parse_path,
};

/// `POST /api/gnmi/get`.
pub async fn get(State(state): State<AppState>, body: JsonBody) -> Response {
    match get_inner(state, body.0).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn get_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    let paths = parse_paths(body.get("path"), "path")?;
    let read_type = match body.get("type").and_then(Value::as_str) {
        None => ReadType::All,
        Some(text) => ReadType::parse(text)
            .ok_or_else(|| ApiError::invalid(format!("unknown Get type `{text}`")))?,
    };
    let encoding = match body.get("encoding").and_then(Value::as_str) {
        None => Encoding::Json,
        Some(text) => Encoding::parse(text)
            .ok_or_else(|| ApiError::invalid(format!("unknown encoding `{text}`")))?,
    };
    let snapshot = state.snapshot()?;
    let now = state.now_ns();
    let notifications = gnmi_get(
        &snapshot.generation.compiled.schema,
        &snapshot.datastore,
        &snapshot.state_store,
        &paths,
        read_type,
        now,
    )
    .map_err(get_error)?;
    let rendered: Vec<Value> = notifications
        .iter()
        .map(|notification| {
            json!({
                "path": notification.path,
                "timestamp_ns": notification.timestamp_ns,
                "update": notification.updates.iter().map(|update| json!({
                    "path": update.path,
                    "value": update_value(update),
                    "defaulted": update.defaulted,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "transport": "sse-sim",
        "schema_id": snapshot.generation.id,
        "type": read_type.as_str(),
        "encoding": encoding.as_str(),
        "notification": rendered,
    }))
}

fn update_value(update: &yangforge_core::gnmi::Update) -> Value {
    if update.is_list {
        return Value::Array(update.values.iter().map(rendered_json).collect());
    }
    match update.values.as_slice() {
        [] => Value::Null,
        [one] => rendered_json(one),
        many => Value::Array(many.iter().map(rendered_json).collect()),
    }
}

fn rendered_json(value: &Rendered) -> Value {
    match value {
        Rendered::String(text) => json!(text),
        Rendered::Number(number) => json!(number),
        Rendered::Boolean(flag) => json!(flag),
        Rendered::Empty => json!([null]),
    }
}

fn get_error(error: yangforge_core::gnmi::GetError) -> ApiError {
    let status = if error.class == "ambiguous_node" {
        StatusCode::CONFLICT
    } else {
        StatusCode::BAD_REQUEST
    };
    let code = if error.class == "ambiguous_node" {
        "AMBIGUOUS_NODE"
    } else {
        "INVALID_REQUEST"
    };
    ApiError::new(status, code, error.message).with_details(json!({
        "class": error.class,
        "pointer": error.pointer,
    }))
}

/// `POST /api/gnmi/set`.
pub async fn set(State(state): State<AppState>, body: JsonBody) -> Response {
    match set_inner(state, body.0).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn set_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    let request = SetRequest {
        delete: parse_paths(body.get("delete"), "delete")?,
        replace: parse_updates(body.get("replace"), "replace")?,
        update: parse_updates(body.get("update"), "update")?,
    };
    if request.delete.is_empty() && request.replace.is_empty() && request.update.is_empty() {
        return Err(ApiError::invalid("Set has no delete, replace, or update"));
    }
    let guard = state
        .inner
        .set_lock
        .try_lock()
        .map_err(|_| AppState::set_busy())?;
    let snapshot = state.snapshot()?;
    let (candidate, outcome) = gnmi_apply(
        &snapshot.generation.compiled.schema,
        &snapshot.datastore,
        &request,
    )
    .map_err(set_error)?;
    match state.inner.datastore.write() {
        Ok(mut store) => *store = Arc::new(candidate),
        Err(poisoned) => *poisoned.into_inner() = Arc::new(candidate),
    }
    crate::routes::stream::notify_change(&state, &outcome.changes);
    drop(guard);
    Ok(json!({
        "transport": "sse-sim",
        "schema_id": snapshot.generation.id,
        "applied": true,
        "noop": outcome.noop,
        "changes": outcome.changes.iter().map(|change| json!({
            "op": change.op,
            "path": change.path,
            "previous": change.previous.as_ref().map(store_value_json),
            "value": change.value.as_ref().map(store_value_json),
        })).collect::<Vec<_>>(),
        "unverifiable": outcome.unverifiable,
        "checks": {
            "types": outcome.types_checked,
            "keys": outcome.keys_checked,
            "mandatory": outcome.mandatory_checked,
            "references": outcome.references_checked,
            "must_when": outcome.constraints_checked,
        },
        "timestamp_ns": state.now_ns(),
    }))
}

fn store_value_json(value: &StoreValue) -> Value {
    match value {
        StoreValue::Scalar(text) => json!(text),
        StoreValue::List(values) => json!(values),
    }
}

fn set_error(error: SetError) -> ApiError {
    let (status, code) = match error.class {
        "ambiguous_node" => (StatusCode::CONFLICT, "AMBIGUOUS_NODE"),
        "read_only" | "key_delete" | "key_conflict" => (StatusCode::FORBIDDEN, "FORBIDDEN"),
        "path_not_found" | "path_unknown_key" | "path_key_required" | "path_not_data"
        | "path_wildcard" => (StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
        "range_violation"
        | "pattern_mismatch"
        | "invalid_type"
        | "length_violation"
        | "pattern_unsupported" => (StatusCode::UNPROCESSABLE_ENTITY, "VALIDATION_FAILED"),
        _ => (StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
    };
    ApiError::new(status, code, error.message).with_details(json!({
        "class": error.class,
        "path": error.path,
        "pointer": error.pointer,
    }))
}

fn parse_paths(value: Option<&Value>, field: &str) -> Result<Vec<GnmiPath>, ApiError> {
    let mut out = Vec::new();
    match value {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => out.push(parse_one_at(text, &format!("/{field}"))?),
        Some(Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                let Some(text) = item.as_str() else {
                    return Err(ApiError::invalid("a path array must contain strings"));
                };
                out.push(parse_one_at(text, &format!("/{field}/{index}"))?);
            }
        }
        Some(_) => return Err(ApiError::invalid("`path` must be a string or array")),
    }
    Ok(out)
}

fn parse_one(text: &str) -> Result<GnmiPath, ApiError> {
    parse_path(text).map_err(|error| {
        ApiError::invalid(error.to_string()).with_details(json!({
            "class": error.class,
            "offset": error.offset,
        }))
    })
}

fn parse_one_at(text: &str, pointer: &str) -> Result<GnmiPath, ApiError> {
    parse_path(text).map_err(|error| {
        ApiError::invalid(error.to_string()).with_details(json!({
            "class": error.class,
            "offset": error.offset,
            "pointer": pointer,
        }))
    })
}

fn parse_updates(value: Option<&Value>, field: &str) -> Result<Vec<SetUpdate>, ApiError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array() else {
        return Err(ApiError::invalid("`replace` and `update` must be arrays"));
    };
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            return Err(ApiError::invalid(format!(
                "operand {index} needs a string `path`"
            )));
        };
        let Some(value) = item.get("value") else {
            return Err(ApiError::invalid(format!(
                "operand {index} needs a `value`"
            )));
        };
        out.push(SetUpdate {
            path: parse_one_at(path, &format!("/{field}/{index}/path"))?,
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

/// `POST /api/gnmi/clock`.
pub async fn clock(State(state): State<AppState>, body: JsonBody) -> Response {
    match clock_inner(state, body.0).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn clock_inner(state: AppState, body: Value) -> Result<Value, ApiError> {
    if !state.inner.config.clock_manual {
        return Err(ApiError::forbidden(
            "the clock is automatic; restart the server with --clock-manual",
        ));
    }
    let advance_ms = body
        .get("advance_ms")
        .and_then(Value::as_u64)
        .ok_or_else(|| ApiError::invalid("`advance_ms` must be a non-negative integer"))?;
    if advance_ms > 86_400_000 {
        return Err(ApiError::limit(
            "one clock advance is capped at 86,400,000 ms",
        ));
    }
    let now = state.advance_clock(advance_ms);
    crate::routes::stream::on_clock_advance(&state, now);
    Ok(json!({
        "transport": "sse-sim",
        "advanced_ms": advance_ms,
        "now_ns": now,
        "tick": state.tick(),
        "manual": true,
    }))
}

/// Parses a datastore path, used by tests and the state loader.
pub fn datastore_path(text: &str) -> Result<GnmiPath, ApiError> {
    parse_one(text)
}

/// Counts entries by state flag.
pub fn datastore_counts(store: &Datastore) -> BTreeMap<&'static str, usize> {
    let (config, state) = yangforge_core::gnmi::store::counts(store);
    BTreeMap::from([("config", config), ("state", state)])
}
