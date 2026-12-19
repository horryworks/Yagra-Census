// SPDX-License-Identifier: AGPL-3.0-only
//! Places (ADR-005 §6, ADR-011): the tree of regions, sites, buildings and rooms, the other names
//! a place goes by, and the racks in it. All ledger; every write is audited.
//!
//! - `GET /places` the whole tree, flat, with how many CIs sit directly in each place.
//! - `POST /places`, `PATCH /places/{id}` name and parent. Cloud regions and zones come from
//!   observations, so a person may not create those levels.
//! - `GET|POST /places/{id}/aliases`, `DELETE /place-aliases/{id}`.
//! - `GET /racks`, `POST /racks`.

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{delete, get},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::ledger::{audit, body_object, clean_name, lock_tree, present, typed};
use super::{ApiError, AppState};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/places", get(list).post(create))
        .route("/places/:id", axum::routing::patch(update))
        .route("/places/:id/aliases", get(aliases).post(add_alias))
        .route("/place-aliases/:id", delete(remove_alias))
        .route("/racks", get(racks).post(add_rack))
}

/// The levels a person may create, and which level each may sit under (`None` = top level).
/// Cloud levels are observed (ADR-002) and are not listed.
const LEVELS: [(&str, &[Option<&str>]); 4] = [
    ("region", &[None]),
    ("site", &[None, Some("region")]),
    ("building", &[Some("site")]),
    ("room", &[Some("building"), Some("site")]),
];

/// Whether people enter places of this level (as opposed to observing them).
fn is_entered(level: &str) -> bool {
    LEVELS.iter().any(|(l, _)| *l == level)
}

fn parent_allowed(level: &str, parent_level: Option<&str>) -> Option<bool> {
    LEVELS
        .iter()
        .find(|(l, _)| *l == level)
        .map(|(_, parents)| parents.contains(&parent_level))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
struct Place {
    id: Uuid,
    parent_id: Option<Uuid>,
    level: String,
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct PlaceRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    place: Place,
    ci_count: i64,
}

async fn list(State(st): State<AppState>) -> Result<Json<Vec<PlaceRow>>, ApiError> {
    let rows: Vec<PlaceRow> = sqlx::query_as(
        "SELECT p.id, p.parent_id, p.level, p.name, \
           (SELECT count(*) FROM config_items c WHERE c.place_id = p.id) AS ci_count \
         FROM places p ORDER BY p.name",
    )
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
struct NewPlace {
    level: String,
    name: String,
    #[serde(default)]
    parent_id: Option<Uuid>,
}

async fn parent_level(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    parent: Option<Uuid>,
) -> Result<Option<String>, ApiError> {
    match parent {
        None => Ok(None),
        Some(p) => {
            let level: Option<String> =
                sqlx::query_scalar("SELECT level FROM places WHERE id = $1")
                    .bind(p)
                    .fetch_optional(&mut **tx)
                    .await?;
            level
                .map(Some)
                .ok_or_else(|| ApiError::invalid("unknown_reference"))
        }
    }
}

async fn create(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Place>), ApiError> {
    let f: NewPlace = typed(body_object(body)?, &["level", "name", "parent_id"])?;
    let name = clean_name(&f.name, "name")?;
    let mut tx = st.pool.begin().await?;
    let pl = parent_level(&mut tx, f.parent_id).await?;
    match parent_allowed(&f.level, pl.as_deref()) {
        None => return Err(ApiError::invalid_field("invalid_value", "level")),
        Some(false) => return Err(ApiError::invalid_field("invalid_value", "parent_id")),
        Some(true) => {}
    }
    let place: Place = sqlx::query_as(
        "INSERT INTO places (id, parent_id, level, name) VALUES ($1, $2, $3, $4) \
         RETURNING id, parent_id, level, name",
    )
    .bind(Uuid::now_v7())
    .bind(f.parent_id)
    .bind(&f.level)
    .bind(&name)
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::from_write)?;
    audit(&mut tx, "place", place.id, "create", None::<&()>, &place).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(place)))
}

#[derive(Debug, Deserialize)]
struct PlacePatch {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    parent_id: Option<Option<Uuid>>,
}

async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Place>, ApiError> {
    let f: PlacePatch = typed(body_object(body)?, &["name", "parent_id"])?;
    let mut tx = st.pool.begin().await?;
    lock_tree(&mut tx, "places").await?;
    let before: Place =
        sqlx::query_as("SELECT id, parent_id, level, name FROM places WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    // A cloud region or zone is observed (ADR-002/003): its name and place in the tree come from
    // the source, and a person changes neither.
    if !is_entered(&before.level) {
        return Err(ApiError::invalid_field("place_is_observed", "id"));
    }
    let name = match f.name.as_deref() {
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let parent = f.parent_id.unwrap_or(before.parent_id);
    if parent != before.parent_id {
        if parent == Some(id) {
            return Err(ApiError::invalid_field("invalid_value", "parent_id"));
        }
        // A place may not move under one of its own descendants.
        let loops: bool = sqlx::query_scalar(
            "WITH RECURSIVE down(id) AS (SELECT $1::uuid UNION \
               SELECT p.id FROM places p JOIN down d ON p.parent_id = d.id) \
             SELECT EXISTS (SELECT 1 FROM down WHERE id = $2)",
        )
        .bind(id)
        .bind(parent)
        .fetch_one(&mut *tx)
        .await?;
        let pl = parent_level(&mut tx, parent).await?;
        if loops || parent_allowed(&before.level, pl.as_deref()) != Some(true) {
            return Err(ApiError::invalid_field("invalid_value", "parent_id"));
        }
    }
    if name == before.name && parent == before.parent_id {
        return Ok(Json(before));
    }
    let after: Place = sqlx::query_as(
        "UPDATE places SET name = $2, parent_id = $3, updated_at = now() WHERE id = $1 \
         RETURNING id, parent_id, level, name",
    )
    .bind(id)
    .bind(&name)
    .bind(parent)
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::from_write)?;
    audit(&mut tx, "place", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

/// The folded form an alias is compared on: case and runs of whitespace do not matter.
fn match_key(alias: &str) -> String {
    alias
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct Alias {
    id: Uuid,
    place_id: Uuid,
    alias: String,
}

async fn aliases(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Alias>>, ApiError> {
    let rows: Vec<Alias> = sqlx::query_as(
        "SELECT id, place_id, alias FROM place_aliases WHERE place_id = $1 ORDER BY alias",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
struct NewAlias {
    alias: String,
}

async fn add_alias(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Alias>), ApiError> {
    let f: NewAlias = typed(body_object(body)?, &["alias"])?;
    let alias = clean_name(&f.alias, "alias")?;
    let mut tx = st.pool.begin().await?;
    let row: Alias = sqlx::query_as(
        "INSERT INTO place_aliases (id, place_id, alias, match_key) VALUES ($1, $2, $3, $4) \
         RETURNING id, place_id, alias",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(&alias)
    .bind(match_key(&alias))
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "alias"))?;
    audit(&mut tx, "place_alias", row.id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

async fn remove_alias(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let gone: Alias =
        sqlx::query_as("DELETE FROM place_aliases WHERE id = $1 RETURNING id, place_id, alias")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    audit(
        &mut tx,
        "place_alias",
        id,
        "delete",
        Some(&gone),
        &Value::Null,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct Rack {
    id: Uuid,
    place_id: Uuid,
    name: String,
}

async fn racks(State(st): State<AppState>) -> Result<Json<Vec<Rack>>, ApiError> {
    let rows: Vec<Rack> = sqlx::query_as("SELECT id, place_id, name FROM racks ORDER BY name")
        .fetch_all(&st.pool)
        .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
struct NewRack {
    place_id: Uuid,
    name: String,
}

async fn add_rack(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Rack>), ApiError> {
    let f: NewRack = typed(body_object(body)?, &["place_id", "name"])?;
    let name = clean_name(&f.name, "name")?;
    let mut tx = st.pool.begin().await?;
    // Racks stand in rooms and buildings people enter, never in an observed cloud zone.
    let level: Option<String> = sqlx::query_scalar("SELECT level FROM places WHERE id = $1")
        .bind(f.place_id)
        .fetch_optional(&mut *tx)
        .await?;
    match level.as_deref() {
        None => return Err(ApiError::invalid("unknown_reference")),
        Some(l) if !is_entered(l) => {
            return Err(ApiError::invalid_field("place_is_observed", "place_id"))
        }
        Some(_) => {}
    }
    let row: Rack = sqlx::query_as(
        "INSERT INTO racks (id, place_id, name) VALUES ($1, $2, $3) RETURNING id, place_id, name",
    )
    .bind(Uuid::now_v7())
    .bind(f.place_id)
    .bind(&name)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "rack", row.id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_nest_only_where_the_tree_allows() {
        assert_eq!(parent_allowed("region", None), Some(true));
        assert_eq!(parent_allowed("site", Some("region")), Some(true));
        assert_eq!(parent_allowed("building", None), Some(false));
        assert_eq!(parent_allowed("room", Some("building")), Some(true));
        // Cloud levels are observed, never entered.
        assert_eq!(parent_allowed("cloud_region", None), None);
    }

    #[test]
    fn an_alias_matches_whatever_its_case_and_spacing() {
        assert_eq!(match_key("  Tokyo   HQ "), "tokyo hq");
        assert_eq!(match_key("TOKYO HQ"), match_key("tokyo hq"));
    }
}
