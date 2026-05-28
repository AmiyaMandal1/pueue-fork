pub mod client;
pub mod error;
pub mod routes;

use std::path::PathBuf;

use axum::{Router, routing::{delete, get, post}};
use tower_http::{services::ServeDir, trace::TraceLayer};
use tracing::info;

pub use client::AppState;

pub fn build_router(state: AppState) -> Router {
    let static_dir: PathBuf = std::env::var("PUEUE_REST_STATIC")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("static")
        });
    info!(?static_dir, "static dir");

    Router::new()
        .route("/tasks", get(routes::list_tasks).post(routes::add_task))
        .route("/tasks/{id}", delete(routes::remove_task))
        .route("/tasks/{id}/start", post(routes::start_task))
        .route("/tasks/{id}/kill", post(routes::kill_task))
        .route("/tasks/{id}/restart", post(routes::restart_task))
        .route("/tasks/{id}/log", get(routes::task_log))
        .fallback_service(ServeDir::new(static_dir))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
