//! Request policy: Host allowlist, loopback Origin, `Sec-Fetch-Site`, no CORS,
//! and a JSON envelope for framework 404/405/413 responses.

use crate::error::{ApiError, error_envelope};
use crate::state::AppState;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Rejects a foreign Host or Origin before any handler runs.
pub async fn policy(State(state): State<AppState>, request: Request<Body>, next: Next) -> Response {
    let path = request.uri().path().to_string();
    if let Err(error) = check_request(&state, request.headers()) {
        let mut response = error.into_response();
        decorate(&mut response, &path);
        return response;
    }
    let mut response = next.run(request).await;
    if response.status() == StatusCode::METHOD_NOT_ALLOWED {
        let allow = response.headers().get(header::ALLOW).cloned();
        let body = error_envelope(
            "INVALID_REQUEST",
            "the method is not allowed on this route",
            &serde_json::Value::Null,
        );
        let mut replacement = (StatusCode::METHOD_NOT_ALLOWED, axum::Json(body)).into_response();
        if let Some(allow) = allow
            && let Ok(value) = HeaderValue::from_bytes(allow.as_bytes())
        {
            replacement.headers_mut().insert(header::ALLOW, value);
        }
        response = replacement;
    }
    decorate(&mut response, &path);
    response
}

fn decorate(response: &mut Response, path: &str) {
    if path.starts_with("/api/") && !response.headers().contains_key(header::CACHE_CONTROL) {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    if response
        .headers()
        .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    {
        response
            .headers_mut()
            .remove(header::ACCESS_CONTROL_ALLOW_ORIGIN);
    }
}

fn check_request(state: &AppState, headers: &axum::http::HeaderMap) -> Result<(), ApiError> {
    let authority = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| ApiError::forbidden("the request has no Host header"))?;
    if !state
        .inner
        .config
        .allowed_authorities()
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(authority))
    {
        return Err(ApiError::forbidden(format!(
            "Host `{authority}` is not in the allowlist"
        )));
    }
    if let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    {
        let authority = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .unwrap_or(origin);
        let allowed = state
            .inner
            .config
            .allowed_authorities()
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(authority))
            || crate::config::Config::is_loopback_authority(authority);
        if !allowed {
            return Err(ApiError::forbidden(format!(
                "Origin `{origin}` is not a loopback or allowed origin"
            )));
        }
    }
    if headers
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("cross-site"))
    {
        return Err(ApiError::forbidden(
            "Sec-Fetch-Site: cross-site is refused before a handler runs",
        ));
    }
    Ok(())
}

/// A fallback for unknown paths below `/api` and for static misses.
pub async fn fallback(State(state): State<AppState>, request: Request<Body>) -> Response {
    let path = request.uri().path().to_string();
    if path.starts_with("/api/") || path == "/api" {
        return ApiError::not_found(format!("no route for `{path}`")).into_response();
    }
    crate::routes::static_files::serve_spa(&state, &path).await
}
