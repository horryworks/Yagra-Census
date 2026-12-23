// SPDX-License-Identifier: AGPL-3.0-only
//! The northbound API. Like Yagra, `mod.rs` holds only the router and the probes; each subject
//! gets a domain module of its own as it arrives.

mod about;
mod access;
#[cfg(test)]
mod access_flows_test;
mod audit;
mod cis;
mod cloud;
mod contracts;
mod error;
mod fields;
pub(crate) mod guard;
#[cfg(test)]
mod intake_flows_test;
mod ipam;
mod ledger;
#[cfg(test)]
mod ledger_flows_test;
#[cfg(test)]
mod mcp_flows_test;
mod openapi;
mod org;
mod overview;
mod owned;
mod places;
mod route_table;
mod services;
mod session;
mod sources;
mod system;
mod upgrade;
#[cfg(test)]
mod upgrade_flows_test;

use std::sync::Arc;

use axum::{http::StatusCode, middleware, routing::get, Router};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower_http::trace::TraceLayer;

pub(crate) use error::ApiError;
pub(crate) use ledger::{audit_as, audit_by, NAME_MAX_CHARS};
pub(crate) use places::{clean_site_code, match_key};

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) pool: PgPool,
    /// Failed sign-ins per name (ADR-022).
    pub(crate) throttle: Arc<crate::auth::Throttle>,
    /// OIDC sign-ins between "sent to the IdP" and "came back".
    pub(crate) flights: Arc<crate::auth::oidc::Flights>,
    pub(crate) started_at: OffsetDateTime,
    /// What the host allows of upgrading from the WebUI (ADR-025).
    pub(crate) upgrade: Arc<crate::upgrade::Host>,
    /// The reverse proxies in front of this deployment (ADR-030).
    pub(crate) trusted_proxies: Arc<crate::net::TrustedProxies>,
}

impl AppState {
    pub(crate) fn new(pool: PgPool) -> Self {
        Self {
            pool,
            throttle: Arc::default(),
            flights: Arc::default(),
            started_at: OffsetDateTime::now_utc(),
            upgrade: Arc::default(),
            trusted_proxies: Arc::default(),
        }
    }

    /// The host's part, read from the environment once at start-up. Without it a deployment has
    /// no updater.
    pub(crate) fn with_upgrade(mut self, host: Arc<crate::upgrade::Host>) -> Self {
        self.upgrade = host;
        self
    }

    pub(crate) fn with_trusted_proxies(mut self, proxies: crate::net::TrustedProxies) -> Self {
        self.trusted_proxies = Arc::new(proxies);
        self
    }
}

pub(crate) fn router(state: AppState) -> Router {
    routes(&state)
        .layer(middleware::from_fn_with_state(state.clone(), guard::guard))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// The routes without the sign-in check, for `router` and for the MCP tools (which check first).
pub(crate) fn routes(_: &AppState) -> Router<AppState> {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .nest(
            "/api/v1",
            about::routes()
                .merge(cis::routes())
                .merge(cloud::routes())
                .merge(places::routes())
                .merge(org::routes())
                .merge(services::routes())
                .merge(overview::routes())
                .merge(sources::routes())
                .merge(ipam::routes())
                .merge(contracts::routes())
                .merge(session::routes())
                .merge(access::routes())
                .merge(system::routes())
                .merge(upgrade::routes())
                .merge(fields::routes())
                .merge(audit::routes())
                .merge(openapi::routes()),
        )
}

/// Liveness: the process answers.
#[utoipa::path(
    get, path = "/healthz", tag = "meta",
    summary = "Liveness",
    responses((status = 200, description = "The process answers")),
    security(()),
)]
async fn healthz() -> StatusCode {
    StatusCode::OK
}

/// Readiness: the database answers too.
#[utoipa::path(
    get, path = "/readyz", tag = "meta",
    summary = "Readiness",
    responses((status = 200, description = "The database answers")),
    security(()),
)]
async fn readyz(
    axum::extract::State(st): axum::extract::State<AppState>,
) -> Result<StatusCode, ApiError> {
    sqlx::query("SELECT 1").execute(&st.pool).await?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    /// The router without the sign-in guard, for tests of a handler's own checks that need no
    /// database (the guard looks the bearer up in one).
    pub(crate) fn unguarded(state: AppState) -> Router {
        routes(&state).with_state(state)
    }

    /// A pool that never connects: enough for routes that do not touch the database.
    pub(crate) fn lazy_state() -> AppState {
        AppState::new(
            PgPoolOptions::new()
                .connect_lazy("postgres://unused@127.0.0.1:1/unused")
                .expect("lazy pool"),
        )
    }

    /// A signed-in Admin for tests against a real database: the bearer to send.
    pub(crate) async fn admin_bearer(pool: &sqlx::PgPool) -> String {
        bearer_for(pool, "tester", "admin").await
    }

    /// A signed-in user of `role` (made on first use), and the bearer to send.
    pub(crate) async fn bearer_for(pool: &sqlx::PgPool, username: &str, role: &str) -> String {
        let id: uuid::Uuid = sqlx::query_scalar(
            "INSERT INTO users (id, username, display_name, role, auth_source, password_hash) \
             VALUES ($1, $2, $2, $3, 'local', 'x') \
             ON CONFLICT (lower(username)) DO UPDATE SET role = EXCLUDED.role RETURNING id",
        )
        .bind(uuid::Uuid::now_v7())
        .bind(username)
        .bind(role)
        .fetch_one(pool)
        .await
        .expect("test user");
        let token = crate::auth::new_session_token();
        sqlx::query("INSERT INTO sessions (token_hash, user_id) VALUES ($1, $2)")
            .bind(crate::auth::token_hash(&token))
            .bind(id)
            .execute(pool)
            .await
            .expect("test session");
        format!("Bearer {token}")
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
