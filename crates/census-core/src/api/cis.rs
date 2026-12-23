// SPDX-License-Identifier: AGPL-3.0-only
//! `/api/v1/cis`: configuration items, their common (base-type) fields only (ADR-009).
//!
//! - `GET  /cis?kind=&q=&place_id=&owner_team_id=&after=&limit=` lists in id order (UUIDv7, so
//!   creation order), pages by "after this id", and carries the place's and team's names.
//! - `POST /cis` creates one, plus its empty kind row, plus an audit entry, in one transaction.
//! - `GET  /cis/{id}` reads one.
//! - `PATCH /cis/{id}` changes the ledger fields a person may write. A CI is never deleted: it is
//!   retired. Which fields are writable comes from the authority table (ADR-003), per kind.
//! - `GET  /cis/{id}/services` lists the services it is a member of; `GET /cis/{id}/history` its
//!   audit entries, newest first.
//! - `GET  /ci-vocabulary` hands the WebUI the kinds, which of them a person may create, which
//!   fields a person may write for each, and the lifecycles - so the screen never keeps a second
//!   copy of the authority table.

use axum::{
    extract::{
        rejection::{JsonRejection, QueryRejection},
        Path, Query, State,
    },
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit, body_object, clean_name, no_nul, present};
use super::{ApiError, AppState};
use crate::domain::authority::{self, Authority};
use crate::domain::{Kind, Lifecycle, Review};

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;

/// The fields `POST` and `PATCH` accept. Each is checked against the authority table for the
/// CI's kind before it is written; `kind` is fixed at creation.
const WRITABLE_FIELDS: [&str; 4] = ["name", "lifecycle", "place_id", "owner_team_id"];

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(list, create, get_one, update, services_of, history, vocabulary))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/cis", get(list).post(create))
        .route("/cis/:id", get(get_one).patch(update))
        .route("/cis/:id/services", get(services_of))
        .route("/cis/:id/history", get(history))
        .route("/ci-vocabulary", get(vocabulary))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
struct KindInfo {
    kind: Kind,
    /// Whether a person may create one (its existence is not device-authoritative).
    creatable: bool,
    /// The fields of `POST` / `PATCH` a person may write for this kind.
    writable: Vec<&'static str>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[schema(as = CiVocabulary)]
struct Vocabulary {
    kinds: Vec<KindInfo>,
    lifecycles: Vec<Lifecycle>,
}

#[utoipa::path(
    get, path = "/api/v1/ci-vocabulary", tag = "cis",
    summary = "Kinds, lifecycles, and what a person may write for each kind",
    responses(
        (status = 200, description = "OK", body = Vocabulary),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn vocabulary() -> Json<Vocabulary> {
    let kinds = Kind::ALL
        .into_iter()
        .map(|kind| KindInfo {
            kind,
            creatable: authority::authority(kind, "existence").is_some_and(Authority::is_writable),
            writable: WRITABLE_FIELDS
                .into_iter()
                .filter(|f| authority::authority(kind, f).is_some_and(Authority::is_writable))
                .collect(),
        })
        .collect();
    Json(Vocabulary {
        kinds,
        lifecycles: Lifecycle::ALL.to_vec(),
    })
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = CiRecord)]
struct Ci {
    id: Uuid,
    kind: String,
    name: String,
    lifecycle: String,
    review: String,
    place_id: Option<Uuid>,
    owner_team_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    retired_at: Option<OffsetDateTime>,
    /// Values of the custom fields (Settings › Fields & tags), by key.
    custom: Value,
}

const CI_COLUMNS: &str = "id, kind, name, lifecycle, review, place_id, owner_team_id, \
                          created_at, updated_at, retired_at, custom";

/// A CI as the API shows it: the stored row plus the names its references point at.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Ci)]
struct CiView {
    #[serde(flatten)]
    #[sqlx(flatten)]
    ci: Ci,
    place_name: Option<String>,
    /// The place's name in the local language, when it has one (ADR-015).
    place_name_local: Option<String>,
    owner_team_name: Option<String>,
    /// What the item's freshest source of highest precedence says (ADR-010: shown as observed,
    /// never as the ledger's). Null when no source sees it, or the source does not report it.
    observed_vendor: Option<String>,
    observed_model: Option<String>,
    observed_os: Option<String>,
    observed_os_version: Option<String>,
    /// Whether a WAF protects it, for a published host name (ADR-026).
    observed_protection: Option<String>,
    observed_policies: Option<Vec<String>>,
}

const VIEW_SELECT: &str = "SELECT c.id, c.kind, c.name, c.lifecycle, c.review, c.place_id, \
     c.owner_team_id, c.created_at, c.updated_at, c.retired_at, c.custom, \
     p.name AS place_name, p.name_local AS place_name_local, t.name AS owner_team_name, \
     obs.vendor AS observed_vendor, obs.model AS observed_model, obs.os AS observed_os, \
     obs.os_version AS observed_os_version, obs.protection AS observed_protection, \
     obs.policies AS observed_policies \
     FROM config_items c \
     LEFT JOIN places p ON p.id = c.place_id \
     LEFT JOIN teams t ON t.id = c.owner_team_id \
     LEFT JOIN LATERAL (SELECT o.vendor, o.model, o.os, o.os_version, h.protection, h.policies \
       FROM ci_links l JOIN observed_objects o ON o.id = l.observed_object_id \
       LEFT JOIN observed_hostnames h ON h.observed_object_id = o.id \
       JOIN sources s ON s.id = o.source_id \
       WHERE l.ci_id = c.id AND l.part = '' AND o.gone_at IS NULL \
       ORDER BY s.precedence DESC, o.last_seen DESC LIMIT 1) obs ON TRUE";

async fn view<'e, E>(db: E, id: Uuid) -> Result<Option<CiView>, ApiError>
where
    E: sqlx::PgExecutor<'e>,
{
    Ok(sqlx::query_as(&format!("{VIEW_SELECT} WHERE c.id = $1"))
        .bind(id)
        .fetch_optional(db)
        .await?)
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[schema(as = CiPage)]
struct Page {
    items: Vec<CiView>,
    /// Pass as `after` to read the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    next_after: Option<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct ListQuery {
    kind: Option<String>,
    /// Part of the name, any case.
    q: Option<String>,
    place_id: Option<Uuid>,
    owner_team_id: Option<Uuid>,
    after: Option<Uuid>,
    limit: Option<i64>,
}

#[utoipa::path(
    get, path = "/api/v1/cis", tag = "cis",
    summary = "Items, in the order they were created",
    params(ListQuery),
    responses(
        (status = 200, description = "OK", body = Page),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn list(
    State(st): State<AppState>,
    q: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Page>, ApiError> {
    let Query(q) = q.map_err(|_| ApiError::invalid("invalid_query"))?;
    let kind = match q.kind.as_deref() {
        None => None,
        Some(s) => {
            Some(Kind::parse(s).ok_or_else(|| ApiError::invalid_field("invalid_value", "kind"))?)
        }
    };
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(ApiError::invalid_field("invalid_value", "limit"));
    }

    no_nul(q.q.as_deref(), "q")?;
    // `q` is matched as a literal substring: LIKE's own wildcards in it are escaped.
    let pattern =
        q.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let escaped = s
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                format!("%{escaped}%")
            });
    let items: Vec<CiView> = sqlx::query_as(&format!(
        "{VIEW_SELECT} \
         WHERE ($1::text IS NULL OR c.kind = $1) AND ($2::uuid IS NULL OR c.id > $2) \
           AND ($4::text IS NULL OR c.name ILIKE $4) \
           AND ($5::uuid IS NULL OR c.place_id = $5) \
           AND ($6::uuid IS NULL OR c.owner_team_id = $6) \
         ORDER BY c.id LIMIT $3"
    ))
    .bind(kind.map(Kind::as_str))
    .bind(q.after)
    .bind(limit)
    .bind(pattern)
    .bind(q.place_id)
    .bind(q.owner_team_id)
    .fetch_all(&st.pool)
    .await?;

    let next_after = if items.len() as i64 == limit {
        items.last().map(|c| c.ci.id)
    } else {
        None
    };
    Ok(Json(Page { items, next_after }))
}

#[utoipa::path(
    get, path = "/api/v1/cis/{id}", tag = "cis",
    summary = "One item",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = CiView),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn get_one(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<CiView>, ApiError> {
    view(&st.pool, id)
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = CiService)]
struct MemberOf {
    id: Uuid,
    name: String,
    tier: String,
    criticality: i16,
    /// `member`: the CI is attached to it. `through`: reached by following what the CI's
    /// services support, up to the business tier (ADR-012).
    relation: String,
}

#[utoipa::path(
    get, path = "/api/v1/cis/{id}/services", tag = "cis",
    summary = "The services an item is in, and those they support",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<MemberOf>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn services_of(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<MemberOf>>, ApiError> {
    if view(&st.pool, id).await?.is_none() {
        return Err(ApiError::NotFound);
    }
    // Links only ever point one tier up, so the walk is at most two steps; UNION ends it anyway.
    let rows: Vec<MemberOf> = sqlx::query_as(
        "WITH RECURSIVE up(service_id, relation) AS ( \
           SELECT m.service_id, 'member' FROM service_members m WHERE m.ci_id = $1 \
           UNION \
           SELECT r.from_service_id, 'through' FROM service_relations r \
             JOIN up u ON r.to_service_id = u.service_id AND r.relation = 'depends_on') \
         SELECT s.id, s.name, s.tier, s.criticality, min(u.relation) AS relation \
         FROM up u JOIN services s ON s.id = u.service_id \
         GROUP BY s.id, s.name, s.tier, s.criticality \
         ORDER BY s.criticality, s.name",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
struct HistoryEntry {
    #[serde(with = "time::serde::rfc3339")]
    at: OffsetDateTime,
    actor: String,
    action: String,
    before: Option<Value>,
    after: Value,
}

#[utoipa::path(
    get, path = "/api/v1/cis/{id}/history", tag = "cis",
    summary = "An item's audit entries, newest first",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<HistoryEntry>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn history(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<HistoryEntry>>, ApiError> {
    if view(&st.pool, id).await?.is_none() {
        return Err(ApiError::NotFound);
    }
    let rows: Vec<HistoryEntry> = sqlx::query_as(
        "SELECT at, actor, action, before, after FROM audit_log \
         WHERE entity = 'config_item' AND entity_id = $1 ORDER BY at DESC, id DESC",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

/// The writable fields of a request body, typed. `None` = not in the body; `Some(None)` = null.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct Fields {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    lifecycle: Option<String>,
    #[serde(default, deserialize_with = "present")]
    place_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "present")]
    owner_team_id: Option<Option<Uuid>>,
}

/// `POST /cis`, as the document describes it. The handler reads the body key by key, so that a
/// field nobody may write is refused by name.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct NewCi {
    kind: Kind,
    name: String,
    lifecycle: Option<Lifecycle>,
    place_id: Option<Uuid>,
    owner_team_id: Option<Uuid>,
    /// Values of the custom fields, by key.
    custom: Option<Value>,
}

/// `PATCH /cis/{id}`, as the document describes it: only what is sent changes.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct CiPatch {
    name: Option<String>,
    lifecycle: Option<Lifecycle>,
    place_id: Option<Uuid>,
    owner_team_id: Option<Uuid>,
    /// Custom values to set, by key; null removes one.
    custom: Option<Value>,
}

/// Splits a JSON body into its keys and checks each one before any is written:
/// a key no person may write anywhere (`serial`) is `field_not_writable`; any other key Census
/// does not accept here is `unknown_field`. Kind-specific checks come later, per CI.
fn writable_keys(body: &Map<String, Value>, also_allowed: &[&str]) -> Result<(), ApiError> {
    for key in body.keys() {
        if WRITABLE_FIELDS.contains(&key.as_str()) || also_allowed.contains(&key.as_str()) {
            continue;
        }
        let code = if authority::is_device_field(key) {
            "field_not_writable"
        } else {
            "unknown_field"
        };
        return Err(ApiError::invalid_field(code, key.as_str()));
    }
    Ok(())
}

/// Refuses a write to a field the kind takes from the device (a PC's name, a VM's place).
fn check_authority(kind: Kind, body: &Map<String, Value>) -> Result<(), ApiError> {
    for key in body
        .keys()
        .filter(|k| WRITABLE_FIELDS.contains(&k.as_str()))
    {
        match authority::authority(kind, key) {
            Some(a) if a.is_writable() => {}
            _ => return Err(ApiError::invalid_field("field_not_writable", key.as_str())),
        }
    }
    Ok(())
}

fn typed_fields(body: Map<String, Value>) -> Result<Fields, ApiError> {
    serde_json::from_value(Value::Object(body)).map_err(|_| ApiError::invalid("invalid_body"))
}

fn parse_lifecycle(s: &str) -> Result<Lifecycle, ApiError> {
    Lifecycle::parse(s).ok_or_else(|| ApiError::invalid_field("invalid_value", "lifecycle"))
}

#[utoipa::path(
    post, path = "/api/v1/cis", tag = "cis",
    summary = "Add an item",
    request_body = NewCi,
    responses(
        (status = 201, description = "OK", body = CiView),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn create(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<CiView>), ApiError> {
    let mut body = body_object(body)?;
    writable_keys(&body, &["kind", "custom"])?;
    let custom_patch = body.remove("custom");

    let kind_text = body.remove("kind");
    let kind = kind_text
        .as_ref()
        .and_then(Value::as_str)
        .and_then(Kind::parse)
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "kind"))?;
    if !authority::authority(kind, "existence").is_some_and(Authority::is_writable) {
        // A PC or a cloud resource exists because a source saw it, never because a person said so.
        return Err(ApiError::invalid_field("kind_is_observed", "kind"));
    }
    check_authority(kind, &body)?;

    let f = typed_fields(body)?;
    let name = clean_name(
        f.name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?,
        "name",
    )?;
    let lifecycle = match f.lifecycle.as_deref() {
        Some(s) => parse_lifecycle(s)?,
        None => Lifecycle::Active,
    };

    let mut tx = st.pool.begin().await?;
    let custom = match &custom_patch {
        Some(p) => super::fields::apply(&mut tx, kind, &Map::new(), p).await?,
        None => Map::new(),
    };
    let ci: Ci = sqlx::query_as(&format!(
        "INSERT INTO config_items \
           (id, kind, name, lifecycle, review, place_id, owner_team_id, retired_at, custom) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, CASE WHEN $4 = 'retired' THEN now() END, $8) \
         RETURNING {CI_COLUMNS}"
    ))
    .bind(Uuid::now_v7())
    .bind(kind.as_str())
    .bind(&name)
    .bind(lifecycle.as_str())
    // A CI a person entered has been looked at by that person.
    .bind(Review::Confirmed.as_str())
    .bind(f.place_id.flatten())
    .bind(f.owner_team_id.flatten())
    .bind(Value::Object(custom))
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::from_write)?;

    if let Some(table) = kind.detail_table() {
        // `table` comes from a closed match in `Kind`, never from the request.
        sqlx::query(&format!("INSERT INTO {table} (ci_id) VALUES ($1)"))
            .bind(ci.id)
            .execute(&mut *tx)
            .await?;
    }
    audit(&mut tx, "config_item", ci.id, "create", None::<&()>, &ci).await?;
    let shown = view(&mut *tx, ci.id).await?.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(shown)))
}

#[utoipa::path(
    patch, path = "/api/v1/cis/{id}", tag = "cis",
    summary = "Change the fields a person may write",
    params(("id" = Uuid, Path)),
    request_body = CiPatch,
    responses(
        (status = 200, description = "OK", body = CiView),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<CiView>, ApiError> {
    let mut body = body_object(body)?;
    writable_keys(&body, &["custom"])?;
    let custom_patch = body.remove("custom");

    let mut tx = st.pool.begin().await?;
    let before: Ci = sqlx::query_as(&format!(
        "SELECT {CI_COLUMNS} FROM config_items WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;

    // The row's kind comes from a CHECKed column, so it always parses.
    let kind = Kind::parse(&before.kind).ok_or(ApiError::NotFound)?;
    check_authority(kind, &body)?;
    let f = typed_fields(body)?;

    let name = match f.name.as_deref() {
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let lifecycle = match f.lifecycle.as_deref() {
        Some(s) => parse_lifecycle(s)?.as_str(),
        None => Lifecycle::parse(&before.lifecycle)
            .ok_or(ApiError::NotFound)?
            .as_str(),
    };
    let place_id = f.place_id.unwrap_or(before.place_id);
    let owner_team_id = f.owner_team_id.unwrap_or(before.owner_team_id);
    let before_custom = before.custom.as_object().cloned().unwrap_or_default();
    let custom = match &custom_patch {
        Some(p) => Value::Object(super::fields::apply(&mut tx, kind, &before_custom, p).await?),
        None => before.custom.clone(),
    };

    let unchanged = custom == before.custom
        && name == before.name
        && lifecycle == before.lifecycle
        && place_id == before.place_id
        && owner_team_id == before.owner_team_id;
    if unchanged {
        let shown = view(&mut *tx, id).await?.ok_or(ApiError::NotFound)?;
        return Ok(Json(shown));
    }

    let after: Ci = sqlx::query_as(&format!(
        "UPDATE config_items SET \
           name = $2, lifecycle = $3, place_id = $4, owner_team_id = $5, custom = $6, \
           updated_at = now(), \
           retired_at = CASE WHEN $3 <> 'retired' THEN NULL ELSE coalesce(retired_at, now()) END \
         WHERE id = $1 RETURNING {CI_COLUMNS}"
    ))
    .bind(id)
    .bind(&name)
    .bind(lifecycle)
    .bind(place_id)
    .bind(owner_team_id)
    .bind(&custom)
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::from_write)?;

    audit(&mut tx, "config_item", id, "update", Some(&before), &after).await?;
    let shown = view(&mut *tx, id).await?.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(shown))
}

#[cfg(test)]
mod tests {
    use super::super::{
        tests::{lazy_state, unguarded},
        AppState,
    };
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::{json, Value};
    use tower::ServiceExt;

    async fn call(
        state: AppState,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = Request::builder().method(method).uri(uri);
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = unguarded(state).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        let v = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, v)
    }

    #[tokio::test]
    async fn the_vocabulary_follows_the_authority_table() {
        let (s, v) = call(lazy_state(), "GET", "/api/v1/ci-vocabulary", None).await;
        assert_eq!(s, StatusCode::OK);
        let kinds = v["kinds"].as_array().unwrap();
        assert_eq!(kinds.len(), 10);
        let pc = kinds.iter().find(|k| k["kind"] == "pc").unwrap();
        assert_eq!(pc["creatable"], false);
        assert_eq!(pc["writable"], json!(["owner_team_id"]));
        let circuit = kinds.iter().find(|k| k["kind"] == "circuit").unwrap();
        assert_eq!(circuit["creatable"], true);
        assert_eq!(
            circuit["writable"],
            json!(["name", "lifecycle", "place_id", "owner_team_id"])
        );
        assert_eq!(
            v["lifecycles"],
            json!(["planned", "active", "spare", "retired"])
        );
    }

    // --- Refused before the database is touched (a lazy pool that never connects) ---

    #[tokio::test]
    async fn a_pc_cannot_be_created_by_hand() {
        let (s, v) = call(
            lazy_state(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "pc", "name": "x"})),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v, json!({"error": "kind_is_observed", "field": "kind"}));
    }

    #[tokio::test]
    async fn a_device_field_is_refused_on_create_and_on_update() {
        let body = json!({"kind": "network_device", "name": "sw-01", "serial": "X"});
        let (s, v) = call(lazy_state(), "POST", "/api/v1/cis", Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v, json!({"error": "field_not_writable", "field": "serial"}));

        let uri = "/api/v1/cis/00000000-0000-7000-8000-000000000099";
        let (s, v) = call(lazy_state(), "PATCH", uri, Some(json!({"os_version": "1"}))).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            v,
            json!({"error": "field_not_writable", "field": "os_version"})
        );
    }

    #[tokio::test]
    async fn unknown_fields_bad_kinds_and_bad_bodies_are_refused() {
        let (_, v) = call(
            lazy_state(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "circuit", "name": "c", "colour": "red"})),
        )
        .await;
        assert_eq!(v, json!({"error": "unknown_field", "field": "colour"}));

        let (_, v) = call(
            lazy_state(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "interface", "name": "x"})),
        )
        .await;
        assert_eq!(v, json!({"error": "invalid_value", "field": "kind"}));

        let (s, v) = call(
            lazy_state(),
            "POST",
            "/api/v1/cis",
            Some(json!(["not", "an", "object"])),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v, json!({"error": "invalid_body"}));

        let (_, v) = call(
            lazy_state(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "circuit", "name": "   "})),
        )
        .await;
        assert_eq!(v, json!({"error": "invalid_value", "field": "name"}));

        let (_, v) = call(
            lazy_state(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "circuit"})),
        )
        .await;
        assert_eq!(v, json!({"error": "required", "field": "name"}));

        let (_, v) = call(lazy_state(), "GET", "/api/v1/cis?kind=router", None).await;
        assert_eq!(v, json!({"error": "invalid_value", "field": "kind"}));

        let (_, v) = call(lazy_state(), "GET", "/api/v1/cis?limit=0", None).await;
        assert_eq!(v, json!({"error": "invalid_value", "field": "limit"}));
    }

    // --- Against a real database: `cargo test -- --include-ignored` ---

    fn state(pool: sqlx::PgPool) -> AppState {
        AppState::new(pool)
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn every_rust_enum_value_passes_the_database_checks(pool: sqlx::PgPool) {
        use crate::domain::{Kind, Lifecycle, Review};
        for k in Kind::ALL {
            for l in Lifecycle::ALL {
                for r in Review::ALL {
                    sqlx::query(
                        "INSERT INTO config_items (id, kind, name, lifecycle, review, retired_at) \
                         VALUES ($1, $2, 'n', $3, $4, CASE WHEN $3 = 'retired' THEN now() END)",
                    )
                    .bind(uuid::Uuid::now_v7())
                    .bind(k.as_str())
                    .bind(l.as_str())
                    .bind(r.as_str())
                    .execute(&pool)
                    .await
                    .unwrap_or_else(|e| {
                        panic!("{} {} {}: {e}", k.as_str(), l.as_str(), r.as_str())
                    });
                }
            }
            if let Some(t) = k.detail_table() {
                let id: uuid::Uuid =
                    sqlx::query_scalar("SELECT id FROM config_items WHERE kind = $1 LIMIT 1")
                        .bind(k.as_str())
                        .fetch_one(&pool)
                        .await
                        .unwrap();
                sqlx::query(&format!("INSERT INTO {t} (ci_id) VALUES ($1)"))
                    .bind(id)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn a_ci_is_created_read_listed_changed_retired_and_audited(pool: sqlx::PgPool) {
        let st = || state(pool.clone());
        let (s, ci) = call(
            st(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "network_device", "name": "  sw-01 "})),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);
        assert_eq!(ci["name"], "sw-01");
        assert_eq!(ci["lifecycle"], "active");
        assert_eq!(ci["review"], "confirmed");
        let id = ci["id"].as_str().unwrap().to_owned();
        let uri = format!("/api/v1/cis/{id}");

        // The kind row came with it.
        let n: i64 =
            sqlx::query_scalar("SELECT count(*) FROM network_devices WHERE ci_id = $1::uuid")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(n, 1);

        let (s, got) = call(st(), "GET", &uri, None).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(got, ci);

        call(
            st(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "circuit", "name": "wan-a"})),
        )
        .await;
        let (_, page) = call(st(), "GET", "/api/v1/cis?kind=circuit", None).await;
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert!(page.get("next_after").is_none());
        let (_, page) = call(st(), "GET", "/api/v1/cis?limit=1", None).await;
        assert_eq!(page["items"][0]["id"], id.as_str());
        let after = page["next_after"].as_str().unwrap().to_owned();
        let (_, page) = call(
            st(),
            "GET",
            &format!("/api/v1/cis?limit=1&after={after}"),
            None,
        )
        .await;
        assert_eq!(page["items"][0]["name"], "wan-a");

        let (s, changed) = call(
            st(),
            "PATCH",
            &uri,
            Some(json!({"name": "sw-01a", "lifecycle": "retired"})),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(changed["name"], "sw-01a");
        assert!(changed["retired_at"].is_string());

        let (_, back) = call(st(), "PATCH", &uri, Some(json!({"lifecycle": "spare"}))).await;
        assert!(back["retired_at"].is_null());

        // An empty change writes nothing.
        call(st(), "PATCH", &uri, Some(json!({}))).await;
        let actions: Vec<String> = sqlx::query_scalar(
            "SELECT action FROM audit_log WHERE entity_id = $1::uuid ORDER BY at, id",
        )
        .bind(&id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(actions, ["create", "update", "update"]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn references_and_kind_rules_are_enforced(pool: sqlx::PgPool) {
        let st = || state(pool.clone());
        let missing = "00000000-0000-7000-8000-0000000000ff";
        let (s, v) = call(
            st(),
            "POST",
            "/api/v1/cis",
            Some(json!({"kind": "circuit", "name": "c", "place_id": missing})),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v, json!({"error": "unknown_reference"}));

        let (s, _) = call(st(), "GET", &format!("/api/v1/cis/{missing}"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND);

        // A PC exists only through an observation; its name is the device's, not the ledger's.
        let pc = uuid::Uuid::now_v7();
        sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'pc', 'pc-01')")
            .bind(pc)
            .execute(&pool)
            .await
            .unwrap();
        let (s, v) = call(
            st(),
            "PATCH",
            &format!("/api/v1/cis/{pc}"),
            Some(json!({"name": "mine"})),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v, json!({"error": "field_not_writable", "field": "name"}));

        // Its owner is meaning a person adds, so that is writable; a place and a team can be cleared.
        let team = uuid::Uuid::now_v7();
        sqlx::query("INSERT INTO teams (id, name) VALUES ($1, 'Network')")
            .bind(team)
            .execute(&pool)
            .await
            .unwrap();
        let (s, v) = call(
            st(),
            "PATCH",
            &format!("/api/v1/cis/{pc}"),
            Some(json!({"owner_team_id": team})),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["owner_team_id"], team.to_string());
        let (_, v) = call(
            st(),
            "PATCH",
            &format!("/api/v1/cis/{pc}"),
            Some(json!({"owner_team_id": null})),
        )
        .await;
        assert!(v["owner_team_id"].is_null());
    }
}
