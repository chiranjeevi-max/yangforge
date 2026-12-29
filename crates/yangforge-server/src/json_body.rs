//! A JSON body extractor with a custom envelope and an 8 MiB cap.

use crate::error::ApiError;
use axum::body::{Bytes, to_bytes};
use axum::extract::{FromRequest, Request};
use axum::http::header;
use serde_json::Value;

/// The request body cap from `ARCHITECTURE.md` section 9.1.
pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

/// A parsed JSON body. An empty body becomes `Value::Null`, which each handler
/// checks when it needs fields.
pub struct JsonBody(pub Value);

/// Bounded request bytes for handlers that need the original JSON member spans.
pub struct JsonBytes(pub Bytes);

impl<S> FromRequest<S> for JsonBytes
where
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, _state: &S) -> Result<Self, Self::Rejection> {
        let declared_json = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value
                    .split(';')
                    .next()
                    .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
            });
        let body = request.into_body();
        let bytes = to_bytes(body, MAX_BODY_BYTES)
            .await
            .map_err(|_| ApiError::limit(format!("request body exceeds {MAX_BODY_BYTES} bytes")))?;
        if !bytes.is_empty() && !declared_json {
            return Err(ApiError::media_type(
                "a body-bearing request must be application/json",
            ));
        }
        Ok(Self(bytes))
    }
}

impl<S: Send + Sync> FromRequest<S> for JsonBody {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let JsonBytes(bytes) = JsonBytes::from_request(request, state).await?;
        if bytes.is_empty() {
            return Ok(Self(Value::Null));
        }
        serde_json::from_slice(&bytes)
            .map(Self)
            .map_err(|error| ApiError::invalid(format!("body is not JSON: {error}")))
    }
}

/// Reads a boolean field with a default.
pub fn boolean(value: &Value, name: &str, default: bool) -> Result<bool, ApiError> {
    match value.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(ApiError::invalid(format!("`{name}` must be a boolean"))),
    }
}

/// Reads a `snapshot` reference: a path or inline text.
pub enum SnapshotValue {
    /// A file below the fixtures root or an allowed path.
    Path(String),
    /// Inline document text.
    Inline(String),
}

/// Reads `{snapshot: path | {path} | {inline}}`, a bare string, or `{inline}`.
pub fn snapshot(value: &Value) -> Result<SnapshotValue, ApiError> {
    let reference = value.get("snapshot").unwrap_or(value);
    match reference {
        Value::String(text) => {
            if text.trim_start().starts_with('{') {
                Ok(SnapshotValue::Inline(text.clone()))
            } else {
                Ok(SnapshotValue::Path(text.clone()))
            }
        }
        Value::Object(map) => {
            if let Some(path) = map.get("path").and_then(Value::as_str) {
                return Ok(SnapshotValue::Path(path.to_string()));
            }
            if let Some(inline) = map.get("inline").and_then(Value::as_str) {
                return Ok(SnapshotValue::Inline(inline.to_string()));
            }
            Err(ApiError::invalid(
                "`snapshot` must name a `path` or inline text",
            ))
        }
        _ => Err(ApiError::invalid(
            "`snapshot` must be a path or an object with `path` or `inline`",
        )),
    }
}
