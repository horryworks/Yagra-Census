// SPDX-License-Identifier: AGPL-3.0-only
//! Cloud (ADR-023, ADR-024): what the cloud sources see, per provider. Read only: every field here
//! is the cloud's (scope.md).
//!
//! - `GET /cloud/{provider}/resources`: each resource a source still sees, with its CI and the
//!   services that CI is in.
//! - `GET /cloud/{provider}/accounts`: each owning unit (project, account, subscription), with how
//!   many resources it holds.

use axum::{
    extract::{Path, State},
    routing::get,
    Json, Router,
};
use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use super::error::ErrorBody;
use super::{ApiError, AppState};
use crate::domain::CloudProvider;

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(resources, accounts))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/cloud/:provider/resources", get(resources))
        .route("/cloud/:provider/accounts", get(accounts))
}

fn provider(p: &str) -> Result<CloudProvider, ApiError> {
    CloudProvider::parse(p).ok_or(ApiError::NotFound)
}

#[derive(Debug, Serialize, serde::Deserialize, utoipa::ToSchema)]
struct ServiceRef {
    id: Uuid,
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = CloudResource)]
struct Resource {
    /// The observed object's id; a resource is listed before anyone has linked it.
    id: Uuid,
    ci_id: Option<Uuid>,
    name: Option<String>,
    resource_type: Option<String>,
    account: Option<String>,
    account_name: Option<String>,
    region: Option<String>,
    zone: Option<String>,
    tags: Value,
    source_name: String,
    #[serde(with = "time::serde::rfc3339")]
    last_seen: OffsetDateTime,
    #[sqlx(json)]
    services: Vec<ServiceRef>,
}

#[utoipa::path(
    get, path = "/api/v1/cloud/{provider}/resources", tag = "cloud",
    summary = "A provider's resources as its sources see them",
    params(("provider" = String, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<Resource>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn resources(
    State(st): State<AppState>,
    Path(p): Path<String>,
) -> Result<Json<Vec<Resource>>, ApiError> {
    let p = provider(&p)?;
    let rows: Vec<Resource> = sqlx::query_as(
        "SELECT o.id, l.ci_id, o.hostname AS name, o.resource_type, o.cloud_account AS account, \
           o.cloud_account_name AS account_name, o.region, o.zone, o.tags, \
           s.name AS source_name, o.last_seen, \
           COALESCE((SELECT json_agg(json_build_object('id', v.id, 'name', v.name) ORDER BY v.name) \
                     FROM service_members m JOIN services v ON v.id = m.service_id \
                     WHERE m.ci_id = l.ci_id), '[]'::json) AS services \
         FROM observed_objects o \
         JOIN sources s ON s.id = o.source_id \
         LEFT JOIN ci_links l ON l.observed_object_id = o.id AND l.part = '' \
         WHERE o.cloud_provider = $1 AND o.gone_at IS NULL \
         ORDER BY o.cloud_account, o.hostname, o.id",
    )
    .bind(p.as_str())
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = CloudAccount)]
struct Account {
    account: String,
    name: Option<String>,
    resources: i64,
    #[serde(with = "time::serde::rfc3339")]
    last_seen: OffsetDateTime,
}

#[utoipa::path(
    get, path = "/api/v1/cloud/{provider}/accounts", tag = "cloud",
    summary = "A provider's accounts, projects or subscriptions",
    params(("provider" = String, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<Account>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn accounts(
    State(st): State<AppState>,
    Path(p): Path<String>,
) -> Result<Json<Vec<Account>>, ApiError> {
    let p = provider(&p)?;
    let rows: Vec<Account> = sqlx::query_as(
        "SELECT o.cloud_account AS account, max(o.cloud_account_name) AS name, \
           count(*) AS resources, max(o.last_seen) AS last_seen \
         FROM observed_objects o \
         WHERE o.cloud_provider = $1 AND o.gone_at IS NULL \
         GROUP BY o.cloud_account ORDER BY o.cloud_account",
    )
    .bind(p.as_str())
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}
