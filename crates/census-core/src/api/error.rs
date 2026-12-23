// SPDX-License-Identifier: AGPL-3.0-only
//! The one error type handlers return. It maps to a status and a JSON body and never puts an
//! internal error's text in front of an API client; the detail goes to the log instead.
//!
//! Body: `{"error": "<code>"}`, plus `"field"` when one field of the request is at fault.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// The body of a refusal, as the OpenAPI document describes it.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(crate) struct ErrorBody {
    /// A code, never prose.
    error: String,
    /// The field at fault, when there is one.
    field: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ApiError {
    #[error("database unavailable")]
    Database(#[from] sqlx::Error),
    #[error("not found")]
    NotFound,
    /// No credential, or one that no longer signs anyone in (401).
    #[error("not signed in")]
    Unauthenticated,
    /// Signed in, but the role (or the token) does not allow this (403).
    #[error("forbidden")]
    Forbidden,
    /// Too many failed sign-ins for this name; try again after this many seconds (429).
    #[error("too many attempts")]
    TooMany(u64),
    /// Something outside Census (the IdP) did not answer as needed (502). The detail is logged.
    #[error("upstream failed: {0}")]
    Upstream(&'static str),
    /// The request is well-formed HTTP but Census will not accept it (422).
    #[error("invalid request: {code}")]
    Invalid {
        code: &'static str,
        field: Option<String>,
    },
}

impl ApiError {
    pub(crate) fn invalid(code: &'static str) -> Self {
        ApiError::Invalid { code, field: None }
    }

    pub(crate) fn invalid_field(code: &'static str, field: impl Into<String>) -> Self {
        ApiError::Invalid {
            code,
            field: Some(field.into()),
        }
    }

    /// As `from_write`, and a unique-constraint violation is `duplicate` on `field`: the same name
    /// twice is the client's mistake too.
    pub(crate) fn from_write_unique(e: sqlx::Error, field: &'static str) -> Self {
        let unique = e
            .as_database_error()
            .and_then(|d| d.code())
            .is_some_and(|c| c == "23505");
        if unique {
            ApiError::invalid_field("duplicate", field)
        } else {
            ApiError::from_write(e)
        }
    }

    /// A write that names a row which does not exist (a foreign-key violation) is the client's
    /// mistake, not an outage. Anything else stays a database error.
    pub(crate) fn from_write(e: sqlx::Error) -> Self {
        let fk = e
            .as_database_error()
            .and_then(|d| d.code())
            .is_some_and(|c| c == "23503");
        if fk {
            ApiError::invalid("unknown_reference")
        } else {
            ApiError::Database(e)
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::Database(e) => {
                tracing::error!(error = %e, "database error");
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({ "error": "database_unavailable" })),
                )
                    .into_response()
            }
            ApiError::NotFound => {
                (StatusCode::NOT_FOUND, Json(json!({ "error": "not_found" }))).into_response()
            }
            ApiError::Unauthenticated => (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "unauthenticated" })),
            )
                .into_response(),
            ApiError::Forbidden => {
                (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden" }))).into_response()
            }
            ApiError::TooMany(secs) => {
                let mut res = (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "error": "too_many_attempts" })),
                )
                    .into_response();
                if let Ok(v) = axum::http::HeaderValue::from_str(&secs.to_string()) {
                    res.headers_mut().insert(axum::http::header::RETRY_AFTER, v);
                }
                res
            }
            ApiError::Upstream(code) => {
                (StatusCode::BAD_GATEWAY, Json(json!({ "error": code }))).into_response()
            }
            ApiError::Invalid { code, field } => {
                let body = match field {
                    Some(f) => json!({ "error": code, "field": f }),
                    None => json!({ "error": code }),
                };
                (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn body_of(res: Response) -> serde_json::Value {
        let body = axum::body::to_bytes(res.into_body(), 1 << 16)
            .await
            .unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    #[tokio::test]
    async fn a_database_error_is_a_503_with_a_code_and_no_internal_text() {
        // A driver error whose text must stay in the log, not in the response.
        let internal = "password authentication failed for user \"census\"";
        let res = ApiError::Database(sqlx::Error::Protocol(internal.to_owned())).into_response();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        let v = body_of(res).await;
        assert!(
            !v.to_string().contains("password"),
            "internal text leaked: {v}"
        );
        assert_eq!(v, json!({ "error": "database_unavailable" }));
    }

    #[tokio::test]
    async fn an_invalid_request_is_a_422_naming_the_field_when_there_is_one() {
        let res = ApiError::invalid_field("field_not_writable", "serial").into_response();
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body_of(res).await,
            json!({ "error": "field_not_writable", "field": "serial" })
        );

        let res = ApiError::invalid("invalid_body").into_response();
        assert_eq!(body_of(res).await, json!({ "error": "invalid_body" }));

        let res = ApiError::NotFound.into_response();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_non_database_write_error_stays_a_database_error() {
        let e = ApiError::from_write(sqlx::Error::PoolTimedOut);
        assert!(matches!(e, ApiError::Database(_)));
    }
}
