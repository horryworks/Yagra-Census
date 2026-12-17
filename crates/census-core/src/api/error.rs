// SPDX-License-Identifier: AGPL-3.0-only
//! The one error type handlers return. It maps to a status and a JSON body and never puts an
//! internal error's text in front of an API client; the detail goes to the log instead.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ApiError {
    #[error("database unavailable")]
    Database(#[from] sqlx::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            ApiError::Database(e) => {
                tracing::error!(error = %e, "database error");
                (StatusCode::SERVICE_UNAVAILABLE, "database_unavailable")
            }
        };
        (status, Json(json!({ "error": code }))).into_response()
    }
}
