// SPDX-License-Identifier: AGPL-3.0-only
//! Contracts and what they entitle (ADR-021). A source fills them (Meraki first); a person adds
//! meaning only: the decision on renewal, the owning team, the notice period, a note. No amounts
//! until Census has sign-in.
//!
//! - `GET /contracts` every contract, with its vendor, its team and how many entitlements it has.
//! - `GET /contracts/{id}` one contract with its entitlements.
//! - `PATCH /contracts/{id}` `decision`, `owner_team_id`, `notice_days`, `notes`. The fields a
//!   source fills are not a person's to write (`owned_by_source`), and a person creates none yet.
//! - `GET /renewals?months=3|6|12` the contracts that end within that many months, and those past
//!   their end that are not cancelled, soonest first.

use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit, body_object, present, typed};
use super::owned::{self, SourceRef};
use super::{ApiError, AppState};
use crate::domain::Decision;

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(list, get_one, update, renewals))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/contracts", get(list))
        .route("/contracts/:id", get(get_one).patch(update))
        .route("/renewals", get(renewals))
}

/// What a person may write on a contract (ADR-021).
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = ContractMeaning)]
struct Meaning {
    decision: String,
    owner_team_id: Option<Uuid>,
    notice_days: Option<i32>,
    notes: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Contract)]
struct ContractRow {
    id: Uuid,
    name: String,
    kind: String,
    party_id: Option<Uuid>,
    party_name: Option<String>,
    reference: Option<String>,
    /// `YYYY-MM-DD`.
    starts_on: Option<String>,
    ends_on: Option<String>,
    source_status: Option<String>,
    #[serde(flatten)]
    #[sqlx(flatten)]
    meaning: Meaning,
    owner_team_name: Option<String>,
    entitlement_count: i64,
    #[sqlx(skip)]
    source: Option<SourceRef>,
}

const SELECT: &str = "SELECT c.id, c.name, c.kind, c.party_id, p.name AS party_name, c.reference, \
       to_char(c.starts_on, 'YYYY-MM-DD') AS starts_on, \
       to_char(c.ends_on, 'YYYY-MM-DD') AS ends_on, c.source_status, \
       c.decision, c.owner_team_id, c.notice_days, c.notes, t.name AS owner_team_name, \
       (SELECT count(*) FROM entitlements e WHERE e.contract_id = c.id) AS entitlement_count \
     FROM contracts c \
     LEFT JOIN parties p ON p.id = c.party_id \
     LEFT JOIN teams t ON t.id = c.owner_team_id";

async fn with_sources(
    st: &AppState,
    mut rows: Vec<ContractRow>,
) -> Result<Vec<ContractRow>, ApiError> {
    let mut sources = owned::sources_of(&st.pool, owned::CONTRACT).await?;
    for r in &mut rows {
        r.source = sources.remove(&r.id);
    }
    Ok(rows)
}

#[utoipa::path(
    get, path = "/api/v1/contracts", tag = "contracts",
    summary = "Every contract",
    responses(
        (status = 200, description = "OK", body = Vec<ContractRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn list(State(st): State<AppState>) -> Result<Json<Vec<ContractRow>>, ApiError> {
    let rows: Vec<ContractRow> =
        sqlx::query_as(&format!("{SELECT} ORDER BY c.ends_on NULLS LAST, c.name"))
            .fetch_all(&st.pool)
            .await?;
    Ok(Json(with_sources(&st, rows).await?))
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
struct Entitlement {
    id: Uuid,
    product: String,
    binds_to: String,
    metric: String,
    quantity: Option<i32>,
    in_use: Option<i32>,
    ends_on: Option<String>,
    scope: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
struct ContractDetail {
    #[serde(flatten)]
    contract: ContractRow,
    entitlements: Vec<Entitlement>,
}

#[utoipa::path(
    get, path = "/api/v1/contracts/{id}", tag = "contracts",
    summary = "One contract with what it entitles",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = ContractDetail),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn get_one(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ContractDetail>, ApiError> {
    let row: ContractRow = sqlx::query_as(&format!("{SELECT} WHERE c.id = $1"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut rows = with_sources(&st, vec![row]).await?;
    let entitlements: Vec<Entitlement> = sqlx::query_as(
        "SELECT id, product, binds_to, metric, quantity, in_use, \
           to_char(ends_on, 'YYYY-MM-DD') AS ends_on, scope \
         FROM entitlements WHERE contract_id = $1 ORDER BY product, ends_on NULLS LAST",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(ContractDetail {
        contract: rows.remove(0),
        entitlements,
    }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[schema(as = ContractPatch)]
struct MeaningPatch {
    #[serde(default)]
    decision: Option<String>,
    #[serde(default, deserialize_with = "present")]
    owner_team_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "present")]
    notice_days: Option<Option<i32>>,
    #[serde(default, deserialize_with = "present")]
    notes: Option<Option<String>>,
}

/// The fields a source fills: a person who sends one is told whose it is.
const SOURCE_FIELDS: [&str; 7] = [
    "name",
    "kind",
    "party_id",
    "reference",
    "starts_on",
    "ends_on",
    "source_status",
];
const NOTES_MAX_CHARS: usize = 2000;

#[utoipa::path(
    patch, path = "/api/v1/contracts/{id}", tag = "contracts",
    summary = "Record the decision, owner, notice period or note",
    params(("id" = Uuid, Path)),
    request_body = MeaningPatch,
    responses(
        (status = 200, description = "OK", body = ContractRow),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<ContractRow>, ApiError> {
    let body = body_object(body)?;
    if let Some(k) = body.keys().find(|k| SOURCE_FIELDS.contains(&k.as_str())) {
        return Err(owned::refused(k.as_str()));
    }
    let f: MeaningPatch = typed(body, &["decision", "owner_team_id", "notice_days", "notes"])?;
    let mut tx = st.pool.begin().await?;
    let before: Meaning = sqlx::query_as(
        "SELECT decision, owner_team_id, notice_days, notes FROM contracts WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let after = Meaning {
        decision: match f.decision.as_deref() {
            Some(raw) => Decision::parse(raw)
                .ok_or_else(|| ApiError::invalid_field("invalid_value", "decision"))?
                .as_str()
                .to_owned(),
            None => before.decision.clone(),
        },
        owner_team_id: f.owner_team_id.unwrap_or(before.owner_team_id),
        notice_days: match f.notice_days {
            Some(Some(d)) if !(0..=730).contains(&d) => {
                return Err(ApiError::invalid_field("invalid_value", "notice_days"))
            }
            Some(v) => v,
            None => before.notice_days,
        },
        notes: match f.notes {
            Some(raw) => {
                let t = raw.as_deref().map(str::trim).filter(|t| !t.is_empty());
                if t.is_some_and(|t| t.chars().count() > NOTES_MAX_CHARS) {
                    return Err(ApiError::invalid_field("invalid_value", "notes"));
                }
                t.map(str::to_owned)
            }
            None => before.notes.clone(),
        },
    };
    if after != before {
        sqlx::query(
            "UPDATE contracts SET decision = $2, owner_team_id = $3, notice_days = $4, notes = $5, \
               updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(&after.decision)
        .bind(after.owner_team_id)
        .bind(after.notice_days)
        .bind(&after.notes)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::from_write)?;
        audit(&mut tx, "contract", id, "update", Some(&before), &after).await?;
    }
    tx.commit().await?;
    let row: ContractRow = sqlx::query_as(&format!("{SELECT} WHERE c.id = $1"))
        .bind(id)
        .fetch_one(&st.pool)
        .await?;
    let mut rows = with_sources(&st, vec![row]).await?;
    Ok(Json(rows.remove(0)))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct RenewalQuery {
    #[serde(default)]
    months: Option<i32>,
}

#[utoipa::path(
    get, path = "/api/v1/renewals", tag = "contracts",
    summary = "Contracts that end soon, or ended without being cancelled",
    params(RenewalQuery),
    responses(
        (status = 200, description = "OK", body = Vec<ContractRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn renewals(
    State(st): State<AppState>,
    Query(q): Query<RenewalQuery>,
) -> Result<Json<Vec<ContractRow>>, ApiError> {
    let months = q.months.unwrap_or(3);
    if ![3, 6, 12].contains(&months) {
        return Err(ApiError::invalid_field("invalid_value", "months"));
    }
    let rows: Vec<ContractRow> = sqlx::query_as(&format!(
        "{SELECT} WHERE c.ends_on IS NOT NULL \
           AND c.ends_on <= current_date + make_interval(months => $1) \
           AND (c.ends_on >= current_date OR c.decision <> 'cancel') \
         ORDER BY c.ends_on, c.name"
    ))
    .bind(months)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(with_sources(&st, rows).await?))
}
