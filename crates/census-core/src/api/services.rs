// SPDX-License-Identifier: AGPL-3.0-only
//! The service catalogue (ADR-005 §8, ADR-011). All ledger; every write is audited.
//!
//! - `GET|POST /services`, `PATCH /services/{id}`: tier, name, criticality (1 = critical …
//!   5 = minimal), owner team, and its parent in the tree.
//! - `PUT|DELETE /services/{id}/dependencies/{other}`: "this service depends on that one".
//! - `GET /services/{id}/members`, `PUT|DELETE /services/{id}/members/{ci_id}`: the CIs that make
//!   the service up. A PC is never a member (ADR-002).
//!
//! A CI's criticality is the highest of its services', computed on read and never stored.

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{get, patch, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use super::ledger::{audit, body_object, clean_name, lock_tree, present, typed};
use super::{ApiError, AppState};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/services", get(list).post(create))
        .route("/services/:id", patch(update))
        .route(
            "/services/:id/dependencies/:other",
            put(add_dependency).delete(remove_dependency),
        )
        .route("/services/:id/members", get(members))
        .route(
            "/services/:id/members/:ci_id",
            put(add_member).delete(remove_member),
        )
}

const TIERS: [&str; 3] = ["business", "application", "technical"];

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
struct Service {
    id: Uuid,
    tier: String,
    name: String,
    criticality: i16,
    owner_team_id: Option<Uuid>,
    parent_id: Option<Uuid>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct ServiceRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    service: Service,
    owner_team_name: Option<String>,
    member_count: i64,
    /// The services this one depends on.
    depends_on: Vec<Uuid>,
}

const SERVICE_COLUMNS: &str = "s.id, s.tier, s.name, s.criticality, s.owner_team_id, \
    (SELECT r.from_service_id FROM service_relations r \
      WHERE r.to_service_id = s.id AND r.relation = 'parent_of' LIMIT 1) AS parent_id";

async fn list(State(st): State<AppState>) -> Result<Json<Vec<ServiceRow>>, ApiError> {
    let rows: Vec<ServiceRow> = sqlx::query_as(&format!(
        "SELECT {SERVICE_COLUMNS}, t.name AS owner_team_name, \
           (SELECT count(*) FROM service_members m WHERE m.service_id = s.id) AS member_count, \
           ARRAY(SELECT r.to_service_id FROM service_relations r \
                 WHERE r.from_service_id = s.id AND r.relation = 'depends_on' \
                 ORDER BY r.to_service_id) AS depends_on \
         FROM services s LEFT JOIN teams t ON t.id = s.owner_team_id \
         ORDER BY s.criticality, s.name"
    ))
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

async fn one(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
    lock: bool,
) -> Result<Service, ApiError> {
    let lock = if lock { " FOR UPDATE OF s" } else { "" };
    sqlx::query_as(&format!(
        "SELECT {SERVICE_COLUMNS} FROM services s WHERE s.id = $1{lock}"
    ))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize)]
struct ServiceBody {
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    criticality: Option<i16>,
    #[serde(default, deserialize_with = "present")]
    owner_team_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "present")]
    parent_id: Option<Option<Uuid>>,
}

const SERVICE_FIELDS: [&str; 5] = ["tier", "name", "criticality", "owner_team_id", "parent_id"];

fn check_tier(t: &str) -> Result<(), ApiError> {
    if TIERS.contains(&t) {
        Ok(())
    } else {
        Err(ApiError::invalid_field("invalid_value", "tier"))
    }
}

fn check_criticality(c: i16) -> Result<(), ApiError> {
    if (1..=5).contains(&c) {
        Ok(())
    } else {
        Err(ApiError::invalid_field("invalid_value", "criticality"))
    }
}

/// Replaces the service's parent. A service may not sit under itself or under its own child.
async fn set_parent(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
    parent: Option<Uuid>,
) -> Result<(), ApiError> {
    lock_tree(tx, "services").await?;
    if let Some(p) = parent {
        let loops: bool = sqlx::query_scalar(
            "WITH RECURSIVE down(id) AS (SELECT $1::uuid UNION \
               SELECT r.to_service_id FROM service_relations r JOIN down d \
                 ON r.from_service_id = d.id AND r.relation = 'parent_of') \
             SELECT EXISTS (SELECT 1 FROM down WHERE id = $2)",
        )
        .bind(id)
        .bind(p)
        .fetch_one(&mut **tx)
        .await?;
        if loops {
            return Err(ApiError::invalid_field("invalid_value", "parent_id"));
        }
    }
    sqlx::query(
        "DELETE FROM service_relations WHERE to_service_id = $1 AND relation = 'parent_of'",
    )
    .bind(id)
    .execute(&mut **tx)
    .await?;
    if let Some(p) = parent {
        sqlx::query(
            "INSERT INTO service_relations (from_service_id, to_service_id, relation) \
             VALUES ($1, $2, 'parent_of')",
        )
        .bind(p)
        .bind(id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::from_write)?;
    }
    Ok(())
}

async fn create(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Service>), ApiError> {
    let f: ServiceBody = typed(body_object(body)?, &SERVICE_FIELDS)?;
    let tier = f
        .tier
        .ok_or_else(|| ApiError::invalid_field("required", "tier"))?;
    check_tier(&tier)?;
    let name = clean_name(
        f.name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?,
        "name",
    )?;
    let criticality = f.criticality.unwrap_or(3);
    check_criticality(criticality)?;
    let id = Uuid::now_v7();
    let mut tx = st.pool.begin().await?;
    sqlx::query(
        "INSERT INTO services (id, tier, name, criticality, owner_team_id) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(&tier)
    .bind(&name)
    .bind(criticality)
    .bind(f.owner_team_id.flatten())
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    set_parent(&mut tx, id, f.parent_id.flatten()).await?;
    let svc = one(&mut tx, id, false).await?;
    audit(&mut tx, "service", id, "create", None::<&()>, &svc).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(svc)))
}

async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Service>, ApiError> {
    let f: ServiceBody = typed(body_object(body)?, &SERVICE_FIELDS)?;
    let mut tx = st.pool.begin().await?;
    let before = one(&mut tx, id, true).await?;
    let tier = f.tier.unwrap_or_else(|| before.tier.clone());
    check_tier(&tier)?;
    let name = match f.name.as_deref() {
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let criticality = f.criticality.unwrap_or(before.criticality);
    check_criticality(criticality)?;
    let owner = f.owner_team_id.unwrap_or(before.owner_team_id);
    let parent = f.parent_id.unwrap_or(before.parent_id);
    sqlx::query(
        "UPDATE services SET tier = $2, name = $3, criticality = $4, owner_team_id = $5, \
           updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&tier)
    .bind(&name)
    .bind(criticality)
    .bind(owner)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    if parent != before.parent_id {
        set_parent(&mut tx, id, parent).await?;
    }
    let after = one(&mut tx, id, false).await?;
    if after.tier != before.tier
        || after.name != before.name
        || after.criticality != before.criticality
        || after.owner_team_id != before.owner_team_id
        || after.parent_id != before.parent_id
    {
        audit(&mut tx, "service", id, "update", Some(&before), &after).await?;
    }
    tx.commit().await?;
    Ok(Json(after))
}

async fn add_dependency(
    State(st): State<AppState>,
    Path((id, other)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    if id == other {
        return Err(ApiError::invalid_field("invalid_value", "other"));
    }
    let mut tx = st.pool.begin().await?;
    let added = sqlx::query(
        "INSERT INTO service_relations (from_service_id, to_service_id, relation) \
         VALUES ($1, $2, 'depends_on') ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(other)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::from_write)?
    .rows_affected();
    if added == 1 {
        let entry = json!({ "depends_on": other });
        audit(&mut tx, "service", id, "update", None::<&()>, &entry).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_dependency(
    State(st): State<AppState>,
    Path((id, other)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let gone = sqlx::query(
        "DELETE FROM service_relations \
         WHERE from_service_id = $1 AND to_service_id = $2 AND relation = 'depends_on'",
    )
    .bind(id)
    .bind(other)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if gone == 1 {
        let entry = json!({ "depends_on": other });
        audit(&mut tx, "service", id, "update", Some(&entry), &Value::Null).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct Member {
    id: Uuid,
    kind: String,
    name: String,
    lifecycle: String,
    place_name: Option<String>,
}

async fn members(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Member>>, ApiError> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM services WHERE id = $1)")
        .bind(id)
        .fetch_one(&st.pool)
        .await?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    let rows: Vec<Member> = sqlx::query_as(
        "SELECT c.id, c.kind, c.name, c.lifecycle, p.name AS place_name \
         FROM service_members m JOIN config_items c ON c.id = m.ci_id \
         LEFT JOIN places p ON p.id = c.place_id \
         WHERE m.service_id = $1 ORDER BY c.name",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

async fn add_member(
    State(st): State<AppState>,
    Path((id, ci_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM config_items WHERE id = $1")
        .bind(ci_id)
        .fetch_optional(&mut *tx)
        .await?;
    match kind.as_deref() {
        None => return Err(ApiError::invalid("unknown_reference")),
        // A PC belongs to a person, not to a service (ADR-002).
        Some("pc") => return Err(ApiError::invalid_field("kind_not_allowed", "ci_id")),
        Some(_) => {}
    }
    let added = sqlx::query(
        "INSERT INTO service_members (service_id, ci_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(ci_id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::from_write)?
    .rows_affected();
    if added == 1 {
        let entry = json!({ "service_id": id, "ci_id": ci_id });
        audit(&mut tx, "service_member", id, "create", None::<&()>, &entry).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_member(
    State(st): State<AppState>,
    Path((id, ci_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let gone = sqlx::query("DELETE FROM service_members WHERE service_id = $1 AND ci_id = $2")
        .bind(id)
        .bind(ci_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if gone == 1 {
        let entry = json!({ "service_id": id, "ci_id": ci_id });
        audit(
            &mut tx,
            "service_member",
            id,
            "delete",
            Some(&entry),
            &Value::Null,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
