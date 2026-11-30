//! Static SPA serving from `web/dist`; a source checkout without a build
//! answers `503 UI_NOT_BUILT` instead of pretending the API is the UI.

use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path as RoutePath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use std::path::{Component, Path};

/// `GET /`.
pub async fn index(State(state): State<AppState>) -> Response {
    let index = state.inner.config.static_dir.join("index.html");
    match tokio::fs::read(index).await {
        Ok(bytes) => html(bytes),
        Err(_) => not_built(),
    }
}

/// `GET /assets/{*path}`.
pub async fn asset(State(state): State<AppState>, RoutePath(path): RoutePath<String>) -> Response {
    if !safe_relative(&path) {
        return ApiError::forbidden("static path escapes the build directory").into_response();
    }
    let candidate = state.inner.config.static_dir.join("assets").join(&path);
    match tokio::fs::read(&candidate).await {
        Ok(bytes) => asset_response(&candidate, bytes),
        Err(_) => ApiError::not_found(format!("asset `{path}` does not exist")).into_response(),
    }
}

/// Serves a file or the SPA shell for a non-API path.
pub async fn serve_spa(state: &AppState, path: &str) -> Response {
    let relative = path.trim_start_matches('/');
    if relative.is_empty() {
        return index(State(state.clone())).await;
    }
    if safe_relative(relative) {
        let candidate = state.inner.config.static_dir.join(relative);
        if let Ok(bytes) = tokio::fs::read(&candidate).await {
            return asset_response(&candidate, bytes);
        }
    }
    let index = state.inner.config.static_dir.join("index.html");
    match tokio::fs::read(index).await {
        Ok(bytes) => html(bytes),
        Err(_) => not_built(),
    }
}

fn safe_relative(path: &str) -> bool {
    if path.contains('\0') || path.contains('\\') {
        return false;
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return false;
    }
    candidate
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

fn asset_response(path: &Path, bytes: Vec<u8>) -> Response {
    let content_type = match path.extension().and_then(|extension| extension.to_str()) {
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("map") => "application/json",
        _ => "application/octet-stream",
    };
    let mut response = (StatusCode::OK, bytes).into_response();
    if let Ok(value) = HeaderValue::from_str(content_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    // A content-hashed asset is immutable; the shell and unknown paths are not.
    response
}

fn html(bytes: Vec<u8>) -> Response {
    let mut response = (StatusCode::OK, bytes).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
}

fn not_built() -> Response {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "UI_NOT_BUILT",
        "web/dist is absent; run `npm --prefix web run build`",
    )
    .with_details(serde_json::json!({
        "command": "npm --prefix web run build",
        "static_dir": "web/dist",
    }))
    .into_response()
}
