// SPDX-License-Identifier: AGPL-3.0-only
//! Read-only views (ADR-011): the overview figures, the review queue and the sources. Nothing
//! here writes; the review queue and the sources fill once the observation intake exists.
//!
//! - `GET /overview` counts by kind, open review items, sources, and how many device CIs have both
//!   an owner and a service (the Suite strategy's coverage figure).
//! - `GET /review-items?status=open|resolved`
//! - `GET /sources`

use axum::{
    extract::{rejection::QueryRejection, Query, State},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{ApiError, AppState};
use crate::domain::Kind;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/overview", get(overview))
        .route("/review-items", get(review_items))
        .route("/sources", get(sources))
}

/// The kinds the coverage figure counts: things that run, so that need an owner and a service.
const DEVICE_KINDS: [Kind; 4] = [
    Kind::NetworkDevice,
    Kind::DeviceStack,
    Kind::Server,
    Kind::Vm,
];

#[derive(Debug, Serialize, sqlx::FromRow)]
struct KindCount {
    kind: String,
    count: i64,
}

#[derive(Debug, Serialize)]
struct Coverage {
    devices: i64,
    with_owner_and_service: i64,
}

#[derive(Debug, Serialize)]
struct Overview {
    kinds: Vec<KindCount>,
    review_open: i64,
    sources: i64,
    coverage: Coverage,
}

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

#[derive(Debug, Deserialize)]
struct ReviewQuery {
    status: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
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
         WHERE r.status = $1 ORDER BY r.created_at DESC LIMIT 500",
    )
    .bind(status)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct Source {
    id: Uuid,
    delivery: String,
    adapter: Option<String>,
    tool_label: Option<String>,
    name: String,
    precedence: i32,
    enabled: bool,
    objects: i64,
    linked: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    last_seen: Option<OffsetDateTime>,
}

async fn sources(State(st): State<AppState>) -> Result<Json<Vec<Source>>, ApiError> {
    let rows: Vec<Source> = sqlx::query_as(
        "SELECT s.id, s.delivery, s.adapter, s.tool_label, s.name, s.precedence, s.enabled, \
           (SELECT count(*) FROM observed_objects o WHERE o.source_id = s.id) AS objects, \
           (SELECT count(DISTINCT l.observed_object_id) FROM ci_links l \
              JOIN observed_objects o ON o.id = l.observed_object_id \
              WHERE o.source_id = s.id) AS linked, \
           (SELECT max(o.last_seen) FROM observed_objects o WHERE o.source_id = s.id) AS last_seen \
         FROM sources s ORDER BY s.precedence DESC, s.name",
    )
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}
