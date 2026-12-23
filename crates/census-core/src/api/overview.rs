// SPDX-License-Identifier: AGPL-3.0-only
//! Read-only views (ADR-011): the overview figures and the review queue. Nothing here writes; the
//! review queue fills from the observation intake (ADR-017).
//!
//! - `GET /overview` counts by kind, open review items, sources, and how many device CIs have both
//!   an owner and a service (the Suite strategy's coverage figure).
//! - `GET /review-items?status=open|resolved`

use axum::{
    extract::{rejection::QueryRejection, Query, State},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::error::ErrorBody;
use super::{ApiError, AppState};
use crate::domain::Kind;

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(overview, review_items))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/overview", get(overview))
        .route("/review-items", get(review_items))
}

/// The kinds the coverage figure counts: things that run, so that need an owner and a service.
const DEVICE_KINDS: [Kind; 4] = [
    Kind::NetworkDevice,
    Kind::DeviceStack,
    Kind::Server,
    Kind::Vm,
];

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
struct KindCount {
    kind: String,
    count: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
struct Coverage {
    devices: i64,
    with_owner_and_service: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
struct Overview {
    kinds: Vec<KindCount>,
    review_open: i64,
    sources: i64,
    coverage: Coverage,
}

#[utoipa::path(
    get, path = "/api/v1/overview", tag = "overview",
    summary = "The counts of the Overview screen",
    responses(
        (status = 200, description = "OK", body = Overview),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn overview(State(st): State<AppState>) -> Result<Json<Overview>, ApiError> {
    let kinds: Vec<KindCount> = sqlx::query_as(
        "SELECT kind, count(*) AS count FROM config_items WHERE lifecycle <> 'retired' \
         GROUP BY kind ORDER BY kind",
    )
    .fetch_all(&st.pool)
    .await?;
    let review_open: i64 =
        sqlx::query_scalar("SELECT count(*) FROM review_items WHERE status = 'open'")
            .fetch_one(&st.pool)
            .await?;
    let sources: i64 = sqlx::query_scalar("SELECT count(*) FROM sources")
        .fetch_one(&st.pool)
        .await?;
    let device_kinds: Vec<&str> = DEVICE_KINDS.iter().map(|k| k.as_str()).collect();
    let (devices, with_owner_and_service): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE c.owner_team_id IS NOT NULL \
           AND EXISTS (SELECT 1 FROM service_members m WHERE m.ci_id = c.id)) \
         FROM config_items c WHERE c.lifecycle <> 'retired' AND c.kind = ANY($1)",
    )
    .bind(&device_kinds)
    .fetch_one(&st.pool)
    .await?;
    Ok(Json(Overview {
        kinds,
        review_open,
        sources,
        coverage: Coverage {
            devices,
            with_owner_and_service,
        },
    }))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct ReviewQuery {
    status: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
struct ReviewItem {
    id: Uuid,
    kind: String,
    ci_id: Option<Uuid>,
    ci_name: Option<String>,
    field: Option<String>,
    status: String,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

#[utoipa::path(
    get, path = "/api/v1/review-items", tag = "overview",
    summary = "What waits for a person to decide",
    params(ReviewQuery),
    responses(
        (status = 200, description = "OK", body = Vec<ReviewItem>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn review_items(
    State(st): State<AppState>,
    q: Result<Query<ReviewQuery>, QueryRejection>,
) -> Result<Json<Vec<ReviewItem>>, ApiError> {
    let Query(q) = q.map_err(|_| ApiError::invalid("invalid_query"))?;
    let status = q.status.as_deref().unwrap_or("open");
    if !["open", "resolved"].contains(&status) {
        return Err(ApiError::invalid_field("invalid_value", "status"));
    }
    let rows: Vec<ReviewItem> = sqlx::query_as(
        "SELECT r.id, r.kind, r.ci_id, c.name AS ci_name, r.field, r.status, r.created_at \
         FROM review_items r LEFT JOIN config_items c ON c.id = r.ci_id \
         WHERE r.status = $1 ORDER BY r.created_at DESC",
    )
    .bind(status)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}
