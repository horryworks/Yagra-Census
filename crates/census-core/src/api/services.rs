// SPDX-License-Identifier: AGPL-3.0-only
//! The service catalogue in three tiers (ADR-012). All ledger; every write is audited.
//!
//! - Business services are supported by applications; applications by platforms (`technical`).
//!   That is the only link between services, always one tier down, so the links can never loop.
//! - `GET|POST /services`, `PATCH /services/{id}`: name, criticality (1 = critical … 5 =
//!   minimal) and owner team. The tier is set when the service is created and never changes.
//! - `PUT|DELETE /services/{id}/dependencies/{other}`: `other` (one tier down) supports `id`.
//! - `GET /services/{id}/members`, `PUT|DELETE /services/{id}/members/{ci_id}`: the CIs an
//!   application or a platform runs on. A business service has none (it reaches its CIs through
//!   what supports it). Any kind may be a member: a PC joins a platform such as "Employee PCs"
//!   (ADR-023, which reversed ADR-002's "a PC belongs to a person, not to a service").

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{get, patch, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit, body_object, clean_name, present, typed};
use super::{ApiError, AppState};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(
    list,
    create,
    update,
    add_dependency,
    remove_dependency,
    members,
    add_member,
    remove_member
))]
pub(crate) struct Doc;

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

/// The tiers, top down. Each is supported only by the one below it.
const TIERS: [&str; 3] = ["business", "application", "technical"];

/// The tier that supports `tier`, or `None` for the bottom one.
fn tier_below(tier: &str) -> Option<&'static str> {
    let i = TIERS.iter().position(|t| *t == tier)?;
    TIERS.get(i + 1).copied()
}

/// Whether CIs are attached directly to services of this tier.
fn takes_members(tier: &str) -> bool {
    tier != "business"
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = ServiceRecord)]
struct Service {
    id: Uuid,
    tier: String,
    name: String,
    criticality: i16,
    owner_team_id: Option<Uuid>,
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Service)]
struct ServiceRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    service: Service,
    owner_team_name: Option<String>,
    member_count: i64,
    /// The services one tier down that support this one.
    supported_by: Vec<Uuid>,
    /// The services one tier up that this one supports.
    supports: Vec<Uuid>,
}

const SERVICE_COLUMNS: &str = "s.id, s.tier, s.name, s.criticality, s.owner_team_id";

#[utoipa::path(
    get, path = "/api/v1/services", tag = "services",
    summary = "Services of every tier",
    responses(
        (status = 200, description = "OK", body = Vec<ServiceRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn list(State(st): State<AppState>) -> Result<Json<Vec<ServiceRow>>, ApiError> {
    let rows: Vec<ServiceRow> = sqlx::query_as(&format!(
        "SELECT {SERVICE_COLUMNS}, t.name AS owner_team_name, \
           (SELECT count(*) FROM service_members m WHERE m.service_id = s.id) AS member_count, \
           ARRAY(SELECT r.to_service_id FROM service_relations r \
                 WHERE r.from_service_id = s.id AND r.relation = 'depends_on' \
                 ORDER BY r.to_service_id) AS supported_by, \
           ARRAY(SELECT r.from_service_id FROM service_relations r \
                 WHERE r.to_service_id = s.id AND r.relation = 'depends_on' \
                 ORDER BY r.from_service_id) AS supports \
         FROM services s LEFT JOIN teams t ON t.id = s.owner_team_id \
         ORDER BY s.criticality, s.name"
    ))
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

async fn one<'e, E>(db: E, id: Uuid, lock: bool) -> Result<Service, ApiError>
where
    E: sqlx::PgExecutor<'e>,
{
    let lock = if lock { " FOR UPDATE" } else { "" };
    sqlx::query_as(&format!(
        "SELECT {SERVICE_COLUMNS} FROM services s WHERE s.id = $1{lock}"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct NewService {
    tier: Option<String>,
    name: Option<String>,
    #[serde(default)]
    criticality: Option<i16>,
    #[serde(default)]
    owner_team_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct ServicePatch {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    criticality: Option<i16>,
    #[serde(default, deserialize_with = "present")]
    owner_team_id: Option<Option<Uuid>>,
}

fn check_criticality(c: i16) -> Result<(), ApiError> {
    if (1..=5).contains(&c) {
        Ok(())
    } else {
        Err(ApiError::invalid_field("invalid_value", "criticality"))
    }
}

#[utoipa::path(
    post, path = "/api/v1/services", tag = "services",
    summary = "Add a service",
    request_body = NewService,
    responses(
        (status = 201, description = "OK", body = Service),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn create(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Service>), ApiError> {
    let f: NewService = typed(
        body_object(body)?,
        &["tier", "name", "criticality", "owner_team_id"],
    )?;
    let tier = f
        .tier
        .ok_or_else(|| ApiError::invalid_field("required", "tier"))?;
    if !TIERS.contains(&tier.as_str()) {
        return Err(ApiError::invalid_field("invalid_value", "tier"));
    }
    let name = clean_name(
        f.name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?,
        "name",
    )?;
    let criticality = f.criticality.unwrap_or(3);
    check_criticality(criticality)?;
    let mut tx = st.pool.begin().await?;
    let svc: Service = sqlx::query_as(
        "INSERT INTO services (id, tier, name, criticality, owner_team_id) \
         VALUES ($1, $2, $3, $4, $5) RETURNING id, tier, name, criticality, owner_team_id",
    )
    .bind(Uuid::now_v7())
    .bind(&tier)
    .bind(&name)
    .bind(criticality)
    .bind(f.owner_team_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "service", svc.id, "create", None::<&()>, &svc).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(svc)))
}

#[utoipa::path(
    patch, path = "/api/v1/services/{id}", tag = "services",
    summary = "Change a service",
    params(("id" = Uuid, Path)),
    request_body = ServicePatch,
    responses(
        (status = 200, description = "OK", body = Service),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Service>, ApiError> {
    let body = body_object(body)?;
    // A service's tier is what it is; moving it would break every link it has (ADR-012).
    if body.contains_key("tier") {
        return Err(ApiError::invalid_field("field_not_writable", "tier"));
    }
    let f: ServicePatch = typed(body, &["name", "criticality", "owner_team_id"])?;
    let mut tx = st.pool.begin().await?;
    let before = one(&mut *tx, id, true).await?;
    let name = match f.name.as_deref() {
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let criticality = f.criticality.unwrap_or(before.criticality);
    check_criticality(criticality)?;
    let owner = f.owner_team_id.unwrap_or(before.owner_team_id);
    if name == before.name && criticality == before.criticality && owner == before.owner_team_id {
        return Ok(Json(before));
    }
    let after: Service = sqlx::query_as(
        "UPDATE services SET name = $2, criticality = $3, owner_team_id = $4, \
           updated_at = now() WHERE id = $1 \
         RETURNING id, tier, name, criticality, owner_team_id",
    )
    .bind(id)
    .bind(&name)
    .bind(criticality)
    .bind(owner)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "service", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

/// `other` comes to support `id`. Only the tier directly below may support a service.
#[utoipa::path(
    put, path = "/api/v1/services/{id}/dependencies/{other}", tag = "services",
    summary = "`other`, one tier down, comes to support `id`",
    params(("id" = Uuid, Path), ("other" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_dependency(
    State(st): State<AppState>,
    Path((id, other)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let upper = one(&mut *tx, id, false).await?;
    let lower = one(&mut *tx, other, false)
        .await
        .map_err(|_| ApiError::invalid("unknown_reference"))?;
    if tier_below(&upper.tier) != Some(lower.tier.as_str()) {
        return Err(ApiError::invalid_field("wrong_tier", "other"));
    }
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
        let entry = json!({ "supported_by": other });
        audit(&mut tx, "service", id, "update", None::<&()>, &entry).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete, path = "/api/v1/services/{id}/dependencies/{other}", tag = "services",
    summary = "`other` no longer supports `id`",
    params(("id" = Uuid, Path), ("other" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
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
        let entry = json!({ "supported_by": other });
        audit(&mut tx, "service", id, "update", Some(&entry), &Value::Null).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = ServiceMember)]
struct Member {
    id: Uuid,
    kind: String,
    name: String,
    lifecycle: String,
    place_name: Option<String>,
    place_name_local: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v1/services/{id}/members", tag = "services",
    summary = "The items a service runs on",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<Member>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn members(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Member>>, ApiError> {
    one(&st.pool, id, false).await?;
    let rows: Vec<Member> = sqlx::query_as(
        "SELECT c.id, c.kind, c.name, c.lifecycle, p.name AS place_name, \
           p.name_local AS place_name_local \
         FROM service_members m JOIN config_items c ON c.id = m.ci_id \
         LEFT JOIN places p ON p.id = c.place_id \
         WHERE m.service_id = $1 ORDER BY c.name",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[utoipa::path(
    put, path = "/api/v1/services/{id}/members/{ci_id}", tag = "services",
    summary = "Put an item in a service",
    params(("id" = Uuid, Path), ("ci_id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_member(
    State(st): State<AppState>,
    Path((id, ci_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let svc = one(&mut *tx, id, false).await?;
    if !takes_members(&svc.tier) {
        return Err(ApiError::invalid_field("tier_takes_no_members", "id"));
    }
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM config_items WHERE id = $1")
        .bind(ci_id)
        .fetch_optional(&mut *tx)
        .await?;
    if kind.is_none() {
        return Err(ApiError::invalid("unknown_reference"));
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

#[utoipa::path(
    delete, path = "/api/v1/services/{id}/members/{ci_id}", tag = "services",
    summary = "Take an item out of a service",
    params(("id" = Uuid, Path), ("ci_id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tier_is_supported_only_by_the_one_below() {
        assert_eq!(tier_below("business"), Some("application"));
        assert_eq!(tier_below("application"), Some("technical"));
        assert_eq!(tier_below("technical"), None);
        assert_eq!(tier_below("galaxy"), None);
        assert!(!takes_members("business"));
        assert!(takes_members("application") && takes_members("technical"));
    }
}
