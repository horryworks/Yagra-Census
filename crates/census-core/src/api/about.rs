// SPDX-License-Identifier: AGPL-3.0-only
//! `GET /api/v1/about`: what this server is, for the WebUI's version display.

use axum::{routing::get, Json, Router};
use serde::Serialize;

use super::error::ErrorBody;
use super::AppState;

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub(crate) struct About {
    product: &'static str,
    version: &'static str,
}

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(about))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/about", get(about))
}

#[utoipa::path(
    get, path = "/api/v1/about", tag = "about",
    summary = "What this server is",
    responses(
        (status = 200, description = "OK", body = About),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
    security(()),
)]
async fn about() -> Json<About> {
    Json(About {
        product: "Yagra Census",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{router, tests::lazy_state};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    #[tokio::test]
    async fn about_names_the_product_and_the_package_version() {
        let res = router(lazy_state())
            .oneshot(Request::get("/api/v1/about").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 1 << 16)
            .await
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["product"], "Yagra Census");
        assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    }
}
