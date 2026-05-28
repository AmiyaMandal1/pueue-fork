use axum::{Json, http::StatusCode, response::IntoResponse};
use serde_json::json;
use thiserror::Error;
use tracing::{error, warn};

#[derive(Debug, Error)]
pub enum AppError {
    #[error("daemon: {0}")]
    Daemon(String),
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

impl From<pueue_lib::Error> for AppError {
    fn from(e: pueue_lib::Error) -> Self {
        AppError::Daemon(e.to_string())
    }
}

impl From<color_eyre::eyre::Report> for AppError {
    fn from(e: color_eyre::eyre::Report) -> Self {
        AppError::Daemon(e.to_string())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        let status = match &self {
            AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if status.is_server_error() {
            error!(error = %self, "request failed");
        } else {
            warn!(error = %self, "client error");
        }
        (status, Json(json!({"error": self.to_string()}))).into_response()
    }
}

pub type AppResult<T> = Result<T, AppError>;
