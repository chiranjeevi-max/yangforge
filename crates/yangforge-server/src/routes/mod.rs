//! Route assembly. Every endpoint of `ARCHITECTURE.md` section 9.2 is here.

pub mod config;
pub mod diff;
pub mod export;
pub mod gnmi;
pub mod schema;
pub mod static_files;
pub mod stream;

use crate::error::ApiError;
use crate::security;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router, middleware};
use serde_json::json;

/// Builds the router with all routes and the request policy.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/schema", get(schema::summary))
        .route("/api/schema/compile", post(schema::compile))
        .route("/api/schema/tree", get(schema::tree))
        .route("/api/schema/node", get(schema::node))
        .route("/api/schema/search", get(schema::search))
        .route("/api/config/validate", post(config::validate))
        .route("/api/config/runs/{id}/findings", get(config::findings))
        .route("/api/config/import", post(config::import))
        .route("/api/config/export", post(config::export))
        .route("/api/diff", post(diff::create))
        .route("/api/diff/{id}", get(diff::show))
        .route("/api/gnmi/get", post(gnmi::get))
        .route("/api/gnmi/set", post(gnmi::set))
        .route("/api/gnmi/subscribe", post(stream::subscribe))
        .route("/api/gnmi/subscribe/{id}/events", get(stream::events))
        .route("/api/gnmi/subscribe/{id}", delete(stream::cancel))
        .route("/api/gnmi/clock", post(gnmi::clock))
        .route("/api/export", get(export::export))
        .route("/", get(static_files::index))
        .route("/assets/{*path}", get(static_files::asset))
        .fallback(security::fallback)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security::policy,
        ))
        .with_state(state)
}

/// `GET /api/health`.
pub async fn health(State(state): State<AppState>) -> Response {
    let Ok(snapshot) = state.snapshot() else {
        return ApiError::busy("a schema generation is being installed").into_response();
    };
    let (config, _) = yangforge_core::gnmi::store::counts(&snapshot.datastore);
    let (_, state_count) = yangforge_core::gnmi::store::counts(&snapshot.state_store);
    let clock = match state.inner.clock.lock() {
        Ok(clock) => clock.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_s": state.uptime_s(),
            "schema_id": snapshot.generation.id,
            "schema_digest": format!("{:016x}", snapshot.generation.digest),
            "datastore": {"config": config, "state": state_count},
            "clock": {
                "now_ns": clock.now_ns(),
                "tick": clock.tick(),
                "manual": state.inner.config.clock_manual,
            },
            "transport": "sse-sim",
        })),
    )
        .into_response()
}
