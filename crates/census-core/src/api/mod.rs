// SPDX-License-Identifier: AGPL-3.0-only
//! The northbound API. Like Yagra, `mod.rs` holds only the router and the probes; each subject
//! gets a domain module of its own as it arrives.

mod about;
mod cis;
mod contracts;
mod error;
#[cfg(test)]
mod intake_flows_test;
mod ipam;
mod ledger;
#[cfg(test)]
mod ledger_flows_test;
mod org;
mod overview;
mod owned;
mod places;
mod services;
mod sources;

use axum::{http::StatusCode, routing::get, Router};
use sqlx::PgPool;
use tower_http::trace::TraceLayer;

pub(crate) use error::ApiError;
pub(crate) use ledger::audit_by;
pub(crate) use places::{clean_site_code, match_key};

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) pool: PgPool,
}

pub(crate) fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .nest(
            "/api/v1",
            about::routes()
                .merge(cis::routes())
                .merge(places::routes())
                .merge(org::routes())
                .merge(services::routes())
                .merge(overview::routes())
                .merge(sources::routes())
                .merge(ipam::routes())
                .merge(contracts::routes()),
        )
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Liveness: the process answers.
async fn healthz() -> StatusCode {
    StatusCode::OK
}

/// Readiness: the database answers too.
async fn readyz(
    axum::extract::State(st): axum::extract::State<AppState>,
) -> Result<StatusCode, ApiError> {
    sqlx::query("SELECT 1").execute(&st.pool).await?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    /// A pool that never connects: enough for routes that do not touch the database.
    pub(crate) fn lazy_state() -> AppState {
        AppState {
            pool: PgPoolOptions::new()
                .connect_lazy("postgres://unused@127.0.0.1:1/unused")
                .expect("lazy pool"),
        }
    }

    #[tokio::test]
    async fn healthz_answers_ok_without_a_database() {
        let res = router(lazy_state())
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
