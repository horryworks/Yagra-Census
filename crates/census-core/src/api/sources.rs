// SPDX-License-Identifier: AGPL-3.0-only
//! Sources (ADR-005, ADR-017): who feeds Census observations, and the pull sources Census reads.
//!
//! - `GET /sources`: every source with its counts, its schedule and its last run. A token is
//!   never returned; `has_token` says one is set. `ca_cert` (a PEM paste) is returned: a
//!   certificate is public.
//! - `POST /sources`: a pull source (`adapter` one of `intake::adapters::SPECS`, `name`, `url`,
//!   `token`, `options` as that adapter takes them, `interval_hours` or null for "by hand only").
//!   Creating one is the opt-in for its outbound connection.
//! - `PATCH /sources/{id}`: any of those but the adapter, and `enabled`. A blank token keeps the
//!   one stored, except with a new URL: the stored token is never sent anywhere else.
//! - `POST /sources/{id}/runs`: read it now (202 with the run; 422 `already_running`).
//! - `GET /sources/{id}/runs`: its last 20 runs.
//! - `GET /cis/{id}/observations`: what the sources see of one CI, through its links.

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit, body_object, clean_name, present, typed};
use super::{ApiError, AppState};
use crate::intake::adapters::{self, Spec};
use crate::intake::{self, StartError};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(list, create, update, run_now, runs, observations))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/sources", get(list).post(create))
        .route("/sources/:id", axum::routing::patch(update))
        .route("/sources/:id/runs", post(run_now).get(runs))
        .route("/cis/:id/observations", get(observations))
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = SourceRun)]
struct Run {
    id: Uuid,
    trigger: String,
    status: String,
    error: Option<String>,
    error_status: Option<i32>,
    #[serde(with = "time::serde::rfc3339")]
    started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    finished_at: Option<OffsetDateTime>,
    seen: i32,
    new_objects: i32,
    gone: i32,
    linked: i32,
    created_cis: i32,
    candidates: i32,
    sites: i32,
    prefixes: i32,
    addresses: i32,
    skipped: i32,
    contracts: i32,
    people: i32,
}

const RUN_COLUMNS: &str = "id, trigger, status, error, error_status, started_at, finished_at, \
    seen, new_objects, gone, linked, created_cis, candidates, sites, prefixes, addresses, skipped, \
    contracts, people";

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
struct Source {
    id: Uuid,
    delivery: String,
    adapter: Option<String>,
    tool_label: Option<String>,
    name: String,
    precedence: i32,
    enabled: bool,
    url: Option<String>,
    has_token: bool,
    ca_cert: Option<String>,
    /// The adapter's settings that are not secret (ADR-024).
    options: Value,
    interval_hours: Option<i32>,
    #[serde(with = "time::serde::rfc3339::option")]
    next_run_at: Option<OffsetDateTime>,
    objects: i64,
    linked: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    last_seen: Option<OffsetDateTime>,
    #[sqlx(skip)]
    last_run: Option<Run>,
}

const SOURCE_SELECT: &str = "SELECT s.id, s.delivery, s.adapter, s.tool_label, s.name, \
       s.precedence, s.enabled, s.url, s.token IS NOT NULL AS has_token, s.ca_cert, s.options, s.interval_hours, \
       s.next_run_at, \
       (SELECT count(*) FROM observed_objects o WHERE o.source_id = s.id AND o.gone_at IS NULL) \
         AS objects, \
       (SELECT count(DISTINCT l.observed_object_id) FROM ci_links l \
          JOIN observed_objects o ON o.id = l.observed_object_id \
          WHERE o.source_id = s.id AND o.gone_at IS NULL) AS linked, \
       (SELECT max(o.last_seen) FROM observed_objects o WHERE o.source_id = s.id) AS last_seen \
     FROM sources s";

async fn with_last_run(pool: &sqlx::PgPool, mut s: Source) -> Result<Source, ApiError> {
    s.last_run = sqlx::query_as(&format!(
        "SELECT {RUN_COLUMNS} FROM source_runs WHERE source_id = $1 \
         ORDER BY started_at DESC LIMIT 1"
    ))
    .bind(s.id)
    .fetch_optional(pool)
    .await?;
    Ok(s)
}

#[utoipa::path(
    get, path = "/api/v1/sources", tag = "sources",
    summary = "Sources and their last run",
    responses(
        (status = 200, description = "OK", body = Vec<Source>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn list(State(st): State<AppState>) -> Result<Json<Vec<Source>>, ApiError> {
    let rows: Vec<Source> = sqlx::query_as(&format!(
        "{SOURCE_SELECT} ORDER BY s.precedence DESC, s.name"
    ))
    .fetch_all(&st.pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for s in rows {
        out.push(with_last_run(&st.pool, s).await?);
    }
    Ok(Json(out))
}

async fn one(pool: &sqlx::PgPool, id: Uuid) -> Result<Source, ApiError> {
    let s: Source = sqlx::query_as(&format!("{SOURCE_SELECT} WHERE s.id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(ApiError::NotFound)?;
    with_last_run(pool, s).await
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct SourceBody {
    #[serde(default)]
    adapter: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default, deserialize_with = "present")]
    interval_hours: Option<Option<i64>>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    ca_cert: Option<Option<String>>,
    #[serde(default)]
    options: Option<Value>,
}

/// An http or https URL with a host, without a query, a fragment or a user and password (a
/// password in a URL ends up in logs; the token has its own field). Kept without a trailing `/`.
fn clean_url(raw: &str) -> Result<String, ApiError> {
    let bad = || ApiError::invalid_field("invalid_value", "url");
    let url = Url::parse(raw.trim()).map_err(|_| bad())?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|h| !h.is_empty())
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    if !plain || raw.trim().chars().count() > 500 {
        return Err(bad());
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// The secret, in the shape its adapter takes.
fn clean_token(spec: &Spec, raw: &str) -> Result<String, ApiError> {
    adapters::clean_secret(spec, raw)
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "token"))
}

/// Refuses a secret that names another server than the source's URL (an `.edgerc` section).
fn fits_url(spec: &Spec, secret: &str, url: Option<&str>) -> Result<(), ApiError> {
    if adapters::secret_fits(spec, secret, url) {
        Ok(())
    } else {
        Err(ApiError::invalid_field("wrong_host", "token"))
    }
}

/// The options, as the adapter takes them. A refused one names its key as `options.<key>`.
fn clean_options(spec: &Spec, raw: &Value) -> Result<Value, ApiError> {
    adapters::clean_options(spec, raw).map_err(|e| {
        let field = if e.key == "options" {
            "options".to_owned()
        } else {
            format!("options.{}", e.key)
        };
        ApiError::invalid_field(e.code, &field)
    })
}

/// The URL of an adapter that has one; none for one that does not (Redfish), which may not send
/// one.
fn source_url(spec: &Spec, raw: Option<&str>) -> Result<Option<String>, ApiError> {
    match (spec.url, raw.map(str::trim).filter(|u| !u.is_empty())) {
        (true, Some(u)) => clean_url(u).map(Some),
        (true, None) => Err(ApiError::invalid_field("required", "url")),
        (false, None) => Ok(None),
        (false, Some(_)) => Err(ApiError::invalid_field("unknown_field", "url")),
    }
}

/// Certificates to trust for this source, as PEM: blank is none; anything else must parse.
fn clean_ca(raw: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(text) = raw.as_deref().map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if text.len() > 65_536 || intake::tls::parse_pem(text).is_none() {
        return Err(ApiError::invalid_field("invalid_value", "ca_cert"));
    }
    Ok(Some(format!("{text}\n")))
}

/// Hours between runs: 1 to 168 (a week), or none for "by hand only".
fn clean_interval(v: Option<i64>) -> Result<Option<i32>, ApiError> {
    match v {
        None => Ok(None),
        Some(h) if (1..=168).contains(&h) => Ok(Some(h as i32)),
        Some(_) => Err(ApiError::invalid_field("invalid_value", "interval_hours")),
    }
}

/// What the audit log keeps of a source: everything but the token.
#[derive(Debug, Serialize, PartialEq)]
struct Audited {
    name: String,
    adapter: Option<String>,
    url: Option<String>,
    interval_hours: Option<i32>,
    enabled: bool,
    ca_cert: Option<String>,
    options: Value,
    token_changed: bool,
}

const KEYS: &[&str] = &[
    "options",
    "adapter",
    "name",
    "url",
    "token",
    "interval_hours",
    "enabled",
    "ca_cert",
];

#[utoipa::path(
    post, path = "/api/v1/sources", tag = "sources",
    summary = "Add a pull source",
    request_body = SourceBody,
    responses(
        (status = 201, description = "OK", body = Source),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn create(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Source>), ApiError> {
    let f: SourceBody = typed(body_object(body)?, KEYS)?;
    let adapter = f
        .adapter
        .ok_or_else(|| ApiError::invalid_field("required", "adapter"))?;
    let spec = adapters::spec(&adapter)
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "adapter"))?;
    let name = clean_name(
        f.name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?,
        "name",
    )?;
    let url = source_url(spec, f.url.as_deref())?;
    let token = clean_token(
        spec,
        f.token
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "token"))?,
    )?;
    fits_url(spec, &token, url.as_deref())?;
    let options = clean_options(spec, f.options.as_ref().unwrap_or(&Value::Null))?;
    let interval = clean_interval(f.interval_hours.flatten())?;
    let enabled = f.enabled.unwrap_or(true);
    let ca_cert = clean_ca(f.ca_cert.flatten())?;

    let id = Uuid::now_v7();
    let mut tx = st.pool.begin().await?;
    // A schedule starts now: the first run comes within a minute.
    sqlx::query(
        "INSERT INTO sources (id, delivery, adapter, name, url, token, interval_hours, enabled, \
           ca_cert, options, next_run_at) \
         VALUES ($1, 'pull', $2, $3, $4, $5, $6, $7, $8, $9, \
           CASE WHEN $6 IS NULL THEN NULL ELSE now() END)",
    )
    .bind(id)
    .bind(&adapter)
    .bind(&name)
    .bind(&url)
    .bind(&token)
    .bind(interval)
    .bind(enabled)
    .bind(&ca_cert)
    .bind(&options)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    let after = Audited {
        name,
        adapter: Some(adapter),
        url,
        interval_hours: interval,
        enabled,
        ca_cert,
        options,
        token_changed: true,
    };
    audit(&mut tx, "source", id, "create", None::<&()>, &after).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(one(&st.pool, id).await?)))
}

#[derive(Debug, sqlx::FromRow)]
struct Stored {
    delivery: String,
    adapter: Option<String>,
    name: String,
    url: Option<String>,
    interval_hours: Option<i32>,
    enabled: bool,
    ca_cert: Option<String>,
    options: Value,
}

#[utoipa::path(
    patch, path = "/api/v1/sources/{id}", tag = "sources",
    summary = "Change a source",
    params(("id" = Uuid, Path)),
    request_body = SourceBody,
    responses(
        (status = 200, description = "OK", body = Source),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Source>, ApiError> {
    let f: SourceBody = typed(body_object(body)?, KEYS)?;
    if f.adapter.is_some() {
        // A source's adapter is what its observations mean; a different tool is a new source.
        return Err(ApiError::invalid_field("unknown_field", "adapter"));
    }
    let mut tx = st.pool.begin().await?;
    let before: Stored = sqlx::query_as(
        "SELECT delivery, adapter, name, url, interval_hours, enabled, ca_cert, options \
         FROM sources \
         WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    if before.delivery != "pull" {
        // Manual entry, push and CSV sources are not read by Census; nothing here applies.
        return Err(ApiError::invalid("not_a_pull_source"));
    }
    // A pull source's adapter is one Census has; a row outside the list cannot exist.
    let spec = before
        .adapter
        .as_deref()
        .and_then(adapters::spec)
        .ok_or(ApiError::invalid("not_a_pull_source"))?;
    let name = match f.name.as_deref() {
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let url = match f.url.as_deref() {
        Some(u) => source_url(spec, Some(u))?,
        None => before.url.clone(),
    };
    // A blank token keeps the stored one: the screen never has it to send back.
    let token = match f.token.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(_) => Some(clean_token(spec, f.token.as_deref().unwrap_or_default())?),
    };
    if let Some(t) = &token {
        fits_url(spec, t, url.as_deref())?;
    }
    let options = match &f.options {
        Some(v) => clean_options(spec, v)?,
        None => before.options.clone(),
    };
    let ca_cert = match f.ca_cert {
        Some(v) => clean_ca(v)?,
        None => before.ca_cert.clone(),
    };
    // The stored token goes only to the server it was given for: pointing the source elsewhere,
    // or trusting another certificate, takes a token in the same request, or the old one could be
    // read off at the new address (or by whoever holds the new certificate's key).
    let moved = url != before.url
        || ca_cert != before.ca_cert
        || adapters::moves_target(spec, &before.options, &options);
    if moved && token.is_none() {
        return Err(ApiError::invalid_field("required", "token"));
    }
    let interval = match f.interval_hours {
        Some(v) => clean_interval(v)?,
        None => before.interval_hours,
    };
    let enabled = f.enabled.unwrap_or(before.enabled);
    let rescheduled = interval != before.interval_hours || (enabled && !before.enabled);
    sqlx::query(
        "UPDATE sources SET name = $2, url = $3, token = COALESCE($4, token), \
           interval_hours = $5, enabled = $6, ca_cert = $8, options = $9, updated_at = now(), \
           next_run_at = CASE WHEN $5 IS NULL THEN NULL WHEN $7 THEN now() ELSE next_run_at END \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&url)
    .bind(&token)
    .bind(interval)
    .bind(enabled)
    .bind(rescheduled)
    .bind(&ca_cert)
    .bind(&options)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    let before_a = Audited {
        name: before.name.clone(),
        adapter: before.adapter.clone(),
        url: before.url.clone(),
        interval_hours: before.interval_hours,
        enabled: before.enabled,
        ca_cert: before.ca_cert.clone(),
        options: before.options.clone(),
        token_changed: false,
    };
    let after_a = Audited {
        name,
        adapter: before.adapter.clone(),
        url,
        interval_hours: interval,
        enabled,
        ca_cert,
        options,
        token_changed: token.is_some(),
    };
    if after_a != before_a {
        audit(&mut tx, "source", id, "update", Some(&before_a), &after_a).await?;
    }
    tx.commit().await?;
    Ok(Json(one(&st.pool, id).await?))
}

#[utoipa::path(
    post, path = "/api/v1/sources/{id}/runs", tag = "sources",
    summary = "Read a source now",
    params(("id" = Uuid, Path)),
    responses(
        (status = 202, description = "Started", body = Run),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn run_now(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<Run>), ApiError> {
    let run_id = match intake::start_run(&st.pool, id, "manual").await {
        Ok(r) => r,
        Err(StartError::NotFound) => return Err(ApiError::NotFound),
        Err(StartError::Running) => return Err(ApiError::invalid("already_running")),
        Err(StartError::Paused) => return Err(ApiError::invalid("sources_paused")),
        Err(StartError::Database) => {
            return Err(ApiError::Database(sqlx::Error::PoolTimedOut));
        }
    };
    let run: Run = sqlx::query_as(&format!(
        "SELECT {RUN_COLUMNS} FROM source_runs WHERE id = $1"
    ))
    .bind(run_id)
    .fetch_one(&st.pool)
    .await?;
    Ok((StatusCode::ACCEPTED, Json(run)))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{id}/runs", tag = "sources",
    summary = "A source's latest runs",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<Run>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn runs(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Run>>, ApiError> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sources WHERE id = $1)")
        .bind(id)
        .fetch_one(&st.pool)
        .await?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    let rows: Vec<Run> = sqlx::query_as(&format!(
        "SELECT {RUN_COLUMNS} FROM source_runs WHERE source_id = $1 \
         ORDER BY started_at DESC LIMIT 20"
    ))
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Observation)]
struct Seen {
    source_id: Uuid,
    source_name: String,
    external_id: String,
    object_kind: String,
    hostname: Option<String>,
    vendor: Option<String>,
    model: Option<String>,
    serials: Vec<String>,
    os: Option<String>,
    os_version: Option<String>,
    primary_ip: Option<String>,
    place_hint: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    first_seen: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    last_seen: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    gone_at: Option<OffsetDateTime>,
    linked_by: String,
    rule: Option<String>,
    /// What a WAF says of a published host name (ADR-026); null for anything else.
    protection: Option<String>,
    /// `[{"name", "version"}]`.
    configurations: Option<Value>,
    policies: Option<Vec<String>>,
}

#[utoipa::path(
    get, path = "/api/v1/cis/{id}/observations", tag = "sources",
    summary = "What each source sees of an item",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<Seen>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn observations(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Seen>>, ApiError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM config_items WHERE id = $1)")
            .bind(id)
            .fetch_one(&st.pool)
            .await?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    let rows: Vec<Seen> = sqlx::query_as(
        "SELECT o.source_id, s.name AS source_name, o.external_id, o.object_kind, o.hostname, \
           o.vendor, o.model, o.serials, o.os, o.os_version, host(o.primary_ip) AS primary_ip, \
           o.place_hint, o.first_seen, o.last_seen, o.gone_at, l.linked_by, l.rule, \
           h.protection, h.configurations, h.policies \
         FROM ci_links l \
         JOIN observed_objects o ON o.id = l.observed_object_id \
         JOIN sources s ON s.id = o.source_id \
         LEFT JOIN observed_hostnames h ON h.observed_object_id = o.id \
         WHERE l.ci_id = $1 AND l.part = '' \
         ORDER BY s.precedence DESC, o.last_seen DESC",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(r: Result<impl std::fmt::Debug, ApiError>) -> Option<String> {
        match r {
            Err(ApiError::Invalid { field, .. }) => field,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_source_url_is_plain_http_or_https() {
        assert_eq!(
            clean_url(" https://nms.example.com/ ").unwrap(),
            "https://nms.example.com"
        );
        assert_eq!(
            clean_url("http://192.0.2.10:8080/netbox/").unwrap(),
            "http://192.0.2.10:8080/netbox"
        );
        for bad in [
            "nms.example.com",
            "ftp://nms.example.com",
            "https://user:pw@nms.example.com",
            "https://nms.example.com/?x=1",
            "https://nms.example.com/#top",
        ] {
            assert_eq!(field(clean_url(bad)).as_deref(), Some("url"), "{bad}");
        }
    }

    #[test]
    fn a_token_and_an_interval_hold_their_shape() {
        let yagra = adapters::spec("yagra").unwrap();
        assert_eq!(clean_token(yagra, " yat_abc ").unwrap(), "yat_abc");
        assert_eq!(field(clean_token(yagra, "a b")).as_deref(), Some("token"));
        assert_eq!(field(clean_token(yagra, "")).as_deref(), Some("token"));
        let graph = adapters::spec("msgraph").unwrap();
        assert_eq!(
            field(clean_options(graph, &serde_json::json!({"tenant_id": "t"}))).as_deref(),
            Some("options.client_id")
        );
        assert_eq!(clean_interval(None).unwrap(), None);
        assert_eq!(clean_interval(Some(6)).unwrap(), Some(6));
        assert_eq!(
            field(clean_interval(Some(0))).as_deref(),
            Some("interval_hours")
        );
        assert_eq!(
            field(clean_interval(Some(169))).as_deref(),
            Some("interval_hours")
        );
    }
}
