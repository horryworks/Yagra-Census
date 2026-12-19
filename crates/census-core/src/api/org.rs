// SPDX-License-Identifier: AGPL-3.0-only
//! Teams and vendors (parties), both ledger (ADR-005 §7, ADR-011).
//!
//! - `GET|POST /teams`, `PATCH /teams/{id}`: a team owns CIs and services.
//! - `GET|POST /parties`, `PATCH /parties/{id}`: carriers, maintenance vendors, resellers and
//!   makers, with a free-text support contact.

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{get, patch},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::ledger::{audit, body_object, clean_name, present, typed};
use super::{ApiError, AppState};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/teams", get(teams).post(add_team))
        .route("/teams/:id", patch(rename_team))
        .route("/parties", get(parties).post(add_party))
        .route("/parties/:id", patch(update_party))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
struct Team {
    id: Uuid,
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct TeamRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    team: Team,
    /// CIs and services this team owns.
    ci_count: i64,
    service_count: i64,
}

async fn teams(State(st): State<AppState>) -> Result<Json<Vec<TeamRow>>, ApiError> {
    let rows: Vec<TeamRow> = sqlx::query_as(
        "SELECT t.id, t.name, \
           (SELECT count(*) FROM config_items c WHERE c.owner_team_id = t.id) AS ci_count, \
           (SELECT count(*) FROM services s WHERE s.owner_team_id = t.id) AS service_count \
         FROM teams t ORDER BY t.name",
    )
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
struct TeamBody {
    name: String,
}

async fn add_team(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Team>), ApiError> {
    let f: TeamBody = typed(body_object(body)?, &["name"])?;
    let name = clean_name(&f.name, "name")?;
    let mut tx = st.pool.begin().await?;
    let team: Team =
        sqlx::query_as("INSERT INTO teams (id, name) VALUES ($1, $2) RETURNING id, name")
            .bind(Uuid::now_v7())
            .bind(&name)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "team", team.id, "create", None::<&()>, &team).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(team)))
}

async fn rename_team(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Team>, ApiError> {
    let f: TeamBody = typed(body_object(body)?, &["name"])?;
    let name = clean_name(&f.name, "name")?;
    let mut tx = st.pool.begin().await?;
    let before: Team = sqlx::query_as("SELECT id, name FROM teams WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    if before.name == name {
        return Ok(Json(before));
    }
    let after: Team = sqlx::query_as(
        "UPDATE teams SET name = $2, updated_at = now() WHERE id = $1 RETURNING id, name",
    )
    .bind(id)
    .bind(&name)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "team", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
struct Party {
    id: Uuid,
    name: String,
    /// Free text: a phone number, a URL, hours.
    support: Option<String>,
}

const PARTY_SELECT: &str = "SELECT id, name, contact->>'support' AS support FROM parties";

async fn parties(State(st): State<AppState>) -> Result<Json<Vec<Party>>, ApiError> {
    let rows: Vec<Party> = sqlx::query_as(&format!("{PARTY_SELECT} ORDER BY name"))
        .fetch_all(&st.pool)
        .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
struct PartyBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    support: Option<Option<String>>,
}

fn clean_support(s: Option<String>) -> Result<Option<String>, ApiError> {
    match s.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(t) if t.chars().count() > 500 => {
            Err(ApiError::invalid_field("invalid_value", "support"))
        }
        Some(t) => Ok(Some(t.to_owned())),
    }
}

async fn add_party(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Party>), ApiError> {
    let f: PartyBody = typed(body_object(body)?, &["name", "support"])?;
    let name = clean_name(
        f.name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?,
        "name",
    )?;
    let support = clean_support(f.support.flatten())?;
    let mut tx = st.pool.begin().await?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, contact) \
         VALUES ($1, $2, jsonb_strip_nulls(jsonb_build_object('support', $3::text)))",
    )
    .bind(id)
    .bind(&name)
    .bind(&support)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    let party = Party { id, name, support };
    audit(&mut tx, "party", id, "create", None::<&()>, &party).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(party)))
}

async fn update_party(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Party>, ApiError> {
    let f: PartyBody = typed(body_object(body)?, &["name", "support"])?;
    let mut tx = st.pool.begin().await?;
    let before: Party = sqlx::query_as(&format!("{PARTY_SELECT} WHERE id = $1 FOR UPDATE"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    let name = match f.name.as_deref() {
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let support = match f.support {
        Some(s) => clean_support(s)?,
        None => before.support.clone(),
    };
    if name == before.name && support == before.support {
        return Ok(Json(before));
    }
    sqlx::query(
        "UPDATE parties SET name = $2, updated_at = now(), \
           contact = CASE WHEN $3::text IS NULL THEN contact - 'support' \
                          ELSE contact || jsonb_build_object('support', $3::text) END \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&support)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    let after = Party { id, name, support };
    audit(&mut tx, "party", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}
