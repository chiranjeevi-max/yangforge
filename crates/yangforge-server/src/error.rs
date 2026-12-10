//! The JSON error envelope and its stable codes.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use yangforge_core::gnmi::SetError;

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

/// A fresh request id. It is a process counter, never a random value, so two
/// runs over the same request sequence produce the same ids.
pub fn next_request_id() -> String {
    let value = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("r-{value:08x}")
}

/// The typed HTTP error.
#[derive(Debug, Clone)]
pub struct ApiError {
    /// HTTP status.
    pub status: StatusCode,
    /// Stable envelope code.
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
    /// Structured details.
    pub details: Value,
}

impl ApiError {
    /// Builds any error.
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            details: Value::Null,
        }
    }

    /// Adds structured details.
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    /// 400 `INVALID_REQUEST`.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "INVALID_REQUEST", message)
    }

    /// 403 `FORBIDDEN`.
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "FORBIDDEN", message)
    }

    /// 404 `NOT_FOUND`.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "NOT_FOUND", message)
    }

    /// 409 `AMBIGUOUS_NODE`.
    pub fn ambiguous(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "AMBIGUOUS_NODE", message)
    }

    /// 503 `BUSY`.
    pub fn busy(message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "BUSY", message)
    }

    /// 413 `LIMIT_EXCEEDED`.
    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, "LIMIT_EXCEEDED", message)
    }

    /// 415 `UNSUPPORTED_MEDIA_TYPE`.
    pub fn media_type(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "UNSUPPORTED_MEDIA_TYPE",
            message,
        )
    }

    /// 422 `COMPILE_ERROR`.
    pub fn compile(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, "COMPILE_ERROR", message)
    }

    /// 422 `VALIDATION_FAILED`.
    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_FAILED",
            message,
        )
    }

    /// 409 `PLAN_BLOCKED`.
    pub fn plan_blocked(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "PLAN_BLOCKED", message)
    }

    /// 500 `INTERNAL`.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL", message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = error_envelope(self.code, &self.message, &self.details);
        let mut response = (self.status, Json(body)).into_response();
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}

impl From<std::io::Error> for ApiError {
    fn from(error: std::io::Error) -> Self {
        Self::internal(format!("I/O failure: {error}"))
    }
}

impl From<SetError> for ApiError {
    fn from(error: SetError) -> Self {
        let api = match error.class {
            "ambiguous_node" => Self::ambiguous(error.message),
            "read_only" | "key_delete" | "key_conflict" => Self::forbidden(error.message),
            "range_violation"
            | "pattern_mismatch"
            | "invalid_type"
            | "length_violation"
            | "pattern_unsupported" => Self::validation(error.message),
            _ => Self::invalid(error.message),
        };
        api.with_details(json!({
            "class": error.class,
            "path": error.path,
            "pointer": error.pointer,
        }))
    }
}

/// Renders the envelope with a fresh request id.
pub fn error_envelope(code: &str, message: &str, details: &Value) -> Value {
    json!({
        "error": {
            "code": code,
            "message": message,
            "details": details,
            "request_id": next_request_id(),
        }
    })
}
