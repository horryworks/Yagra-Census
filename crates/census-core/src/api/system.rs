// SPDX-License-Identifier: AGPL-3.0-only
//! Settings › System (ADR-022): how Census itself is doing, and the deployment's settings.
//!
//! - `GET /health`: database, scheduler, sources, background jobs, storage. Read only.
//! - `GET|PUT /settings/intake`: retire-candidate days per kind, the stale threshold.
//! - `GET|PUT /settings/outbound` and `GET /outbound`: the proxy, the sources' pause switch, and
//!   every place Census connects to (built from where each is configured, never typed here).
//! - `GET|PUT /settings/authentication`: sign-in (`manage_access`); the client secret is
//!   write-only (`has_client_secret`).
//! - `GET /export/ledger`: the ledger as one JSON document, without secrets.
//! - `GET /about/build`: version, commit and schema, for About.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use axum::{
    extract::{rejection::JsonRejection, State},
    http::header,
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde::Serialize;
use serde_json::{json, Map, Value};
use time::OffsetDateTime;

use super::error::ErrorBody;
use super::ledger::{audit, body_object};
use super::{ApiError, AppState};
use crate::auth::oidc::RoleMapping;
use crate::domain::Kind;
use crate::settings::{
    self, AuthSettings, Group, IntakeSettings, OutboundSettings, OBSERVED_KINDS,
};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(
    health,
    get_intake,
    put_intake,
    get_outbound,
    put_outbound,
    outbound,
    get_auth,
    put_auth,
    export_ledger,
    build
))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/settings/intake", get(get_intake).put(put_intake))
        .route("/settings/outbound", get(get_outbound).put(put_outbound))
        .route("/outbound", get(outbound))
        .route("/settings/authentication", get(get_auth).put(put_auth))
        .route("/export/ledger", get(export_ledger))
        .route("/about/build", get(build))
}

fn unix(t: i64) -> Option<String> {
    if t == 0 {
        return None;
    }
    OffsetDateTime::from_unix_timestamp(t).ok().and_then(|t| {
        t.format(&time::format_description::well_known::Rfc3339)
            .ok()
    })
}

pub(super) fn rfc3339(t: OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// The tables the Storage card lists, with the name the WebUI translates.
const STORAGE: [(&str, &str); 8] = [
    ("config_items", "config_items"),
    ("observed_objects", "observations"),
    ("places", "places"),
    ("prefixes", "prefixes"),
    ("ip_addresses", "ip_addresses"),
    ("contracts", "contracts"),
    ("audit_log", "audit_log"),
    ("source_runs", "source_runs"),
];

#[utoipa::path(
    get, path = "/api/v1/health", tag = "system",
    summary = "The database, the jobs and the storage",
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn health(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let pool = &st.pool;
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(pool)
        .await?;
    let db_bytes: i64 = sqlx::query_scalar("SELECT pg_database_size(current_database())")
        .fetch_one(pool)
        .await?;
    let (active, failing): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE s.enabled), \
                count(*) FILTER (WHERE s.enabled AND r.status = 'failed') \
         FROM sources s LEFT JOIN LATERAL ( \
             SELECT status FROM source_runs WHERE source_id = s.id \
             ORDER BY started_at DESC LIMIT 1) r ON true \
         WHERE s.delivery = 'pull'",
    )
    .fetch_one(pool)
    .await?;
    let review: i64 = sqlx::query_scalar("SELECT count(*) FROM review_items WHERE status = 'open'")
        .fetch_one(pool)
        .await?;
    let mut storage = Vec::new();
    for (table, key) in STORAGE {
        // The statistics' live-row count: kept current as rows are written, and no scan of the
        // audit log (an exact count would read it whole).
        let (rows, bytes): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(s.n_live_tup, 0), pg_total_relation_size(c.oid) \
             FROM pg_class c LEFT JOIN pg_stat_user_tables s ON s.relid = c.oid \
             WHERE c.oid = to_regclass($1)",
        )
        .bind(table)
        .fetch_optional(pool)
        .await?
        .unwrap_or((0, 0));
        storage.push(json!({ "key": key, "rows": rows, "bytes": bytes }));
    }
    let tick = crate::intake::LAST_TICK.load(Ordering::Relaxed);
    let sweep = crate::intake::LAST_SWEEP.load(Ordering::Relaxed);
    let swept = crate::intake::LAST_SWEEP_FOUND.load(Ordering::Relaxed);
    let last_run: Option<(OffsetDateTime, String)> = sqlx::query_as(
        "SELECT started_at, status FROM source_runs ORDER BY started_at DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    Ok(Json(json!({
        "database": { "version": version, "bytes": db_bytes },
        "scheduler": { "last_tick": unix(tick) },
        "sources": { "active": active, "failing": failing },
        "review_open": review,
        "started_at": rfc3339(st.started_at),
        "jobs": [
            { "key": "intake", "last_run": last_run.as_ref().map(|r| rfc3339(r.0)),
              "result": last_run.map(|r| r.1) },
            { "key": "retire_sweep", "last_run": unix(sweep), "found": swept },
        ],
        "storage": storage,
    })))
}

/// A settings body laid over the stored group, so a body may send only what it changes.
/// The first field the group does not have is named.
pub(super) fn parse_group<G: Group>(base: &G, body: Map<String, Value>) -> Result<G, ApiError> {
    let known = serde_json::to_value(base).unwrap_or(Value::Null);
    if let Some(k) = body.keys().find(|k| known.get(k.as_str()).is_none()) {
        return Err(ApiError::invalid_field("unknown_field", k.as_str()));
    }
    let mut merged = known;
    for (k, v) in body {
        // An object (the days per kind) is merged one level down too: sending `{"vm": 5}`
        // changes the VM's days and keeps the others.
        match (merged.get_mut(&k), v) {
            (Some(Value::Object(old)), Value::Object(new)) => old.extend(new),
            (_, v) => merged[&k] = v,
        }
    }
    serde_json::from_value(merged).map_err(|_| ApiError::invalid("invalid_body"))
}

pub(super) async fn save_group<G: Group>(
    st: &AppState,
    value: &G,
    before: &G,
) -> Result<(), ApiError> {
    let mut tx = st.pool.begin().await?;
    let id = settings::save(&mut tx, value).await?;
    audit(&mut tx, "setting", id, "update", Some(before), value).await?;
    tx.commit().await?;
    Ok(())
}

// --- Intake defaults ---

#[utoipa::path(
    get, path = "/api/v1/settings/intake", tag = "system",
    summary = "Intake defaults",
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn get_intake(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let s: IntakeSettings = settings::load(&st.pool).await?;
    // The candidates now, per kind, beside each setting.
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT c.kind, count(*) FROM review_items r JOIN config_items c ON c.id = r.ci_id \
         WHERE r.kind = 'retire_candidate' AND r.status = 'open' GROUP BY c.kind",
    )
    .fetch_all(&st.pool)
    .await?;
    let candidates: BTreeMap<String, i64> = rows.into_iter().collect();
    let kinds: Vec<Value> = OBSERVED_KINDS
        .iter()
        .map(|k| {
            json!({
                "kind": k.as_str(),
                "days": s.retire_days_for(*k),
                "candidates": candidates.get(k.as_str()).copied().unwrap_or(0),
            })
        })
        .collect();
    Ok(Json(json!({ "retire": kinds, "stale_days": s.stale_days })))
}

#[utoipa::path(
    put, path = "/api/v1/settings/intake", tag = "system",
    summary = "Change the intake defaults",
    request_body = Object,
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn put_intake(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let before: IntakeSettings = settings::load(&st.pool).await?;
    let s: IntakeSettings = parse_group(&before, body_object(body)?)?;
    for (k, d) in &s.retire_days {
        let observed = Kind::parse(k).is_some_and(|k| OBSERVED_KINDS.contains(&k));
        if !observed {
            return Err(ApiError::invalid_field(
                "unknown_kind",
                format!("retire_days.{k}"),
            ));
        }
        if !(1..=3650).contains(d) {
            return Err(ApiError::invalid_field(
                "invalid_value",
                format!("retire_days.{k}"),
            ));
        }
    }
    if !(1..=365).contains(&s.stale_days) {
        return Err(ApiError::invalid_field("invalid_value", "stale_days"));
    }
    save_group(&st, &s, &before).await?;
    get_intake(State(st)).await
}

// --- Outbound connections ---

/// The proxy without its password: a proxy URL may carry `user:password@`, and the password is
/// write-only like the OIDC client secret (never returned, never in the audit log).
fn without_password(proxy: &str) -> (String, bool) {
    match reqwest::Url::parse(proxy) {
        Ok(mut u) if u.password().is_some() => {
            let _ = u.set_password(None);
            (u.to_string(), true)
        }
        _ => (proxy.to_owned(), false),
    }
}

/// The outbound settings as a client sees them.
fn outbound_view(o: &OutboundSettings) -> Value {
    let (proxy, has_password) = without_password(&o.proxy);
    json!({
        "sources_paused": o.sources_paused,
        "proxy": proxy,
        "no_proxy": o.no_proxy,
        "has_proxy_password": has_password,
    })
}

#[utoipa::path(
    get, path = "/api/v1/settings/outbound", tag = "system",
    summary = "Outbound settings, without the proxy password",
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn get_outbound(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let o: OutboundSettings = settings::load(&st.pool).await?;
    Ok(Json(outbound_view(&o)))
}

/// A proxy URL: http or https, with a host.
fn check_proxy(p: &str) -> Result<(), ApiError> {
    if p.is_empty() {
        return Ok(());
    }
    let ok = reqwest::Url::parse(p)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
    if ok {
        Ok(())
    } else {
        Err(ApiError::invalid_field("invalid_url", "proxy"))
    }
}

#[utoipa::path(
    put, path = "/api/v1/settings/outbound", tag = "system",
    summary = "Change the outbound settings",
    request_body = Object,
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn put_outbound(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let before: OutboundSettings = settings::load(&st.pool).await?;
    let mut s: OutboundSettings = parse_group(&before, body_object(body)?)?;
    s.proxy = keep_proxy_password(s.proxy.trim(), &before.proxy);
    s.no_proxy = s.no_proxy.trim().to_owned();
    check_proxy(&s.proxy)?;
    let mut tx = st.pool.begin().await?;
    let id = settings::save(&mut tx, &s).await?;
    audit(
        &mut tx,
        "setting",
        id,
        "update",
        Some(&outbound_view(&before)),
        &outbound_view(&s),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(outbound_view(&s)))
}

/// A proxy sent back as the client saw it (same scheme, host, port and user, no password) keeps
/// the stored password. Any other proxy is taken as sent.
fn keep_proxy_password(new: &str, stored: &str) -> String {
    let (Ok(mut n), Ok(old)) = (reqwest::Url::parse(new), reqwest::Url::parse(stored)) else {
        return new.to_owned();
    };
    let same = n.password().is_none()
        && old.password().is_some()
        && n.scheme() == old.scheme()
        && n.host_str() == old.host_str()
        && n.port_or_known_default() == old.port_or_known_default()
        && n.username() == old.username();
    if same {
        let _ = n.set_password(old.password());
        n.to_string()
    } else {
        new.to_owned()
    }
}

/// `host:port` of a URL, for the Destinations list (never the path or the query).
fn destination(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    Some(format!("{}:{}", u.host_str()?, u.port_or_known_default()?))
}

/// Whether `host` is reached without the proxy, by the HTTP client's own rules: an address
/// matches an address or a range, a name matches itself, a name it is under, or `*`.
fn bypasses(no_proxy: &str, host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return no_proxy
            .split(',')
            .any(|e| match crate::net::parse_address(e) {
                Some((net, len)) => crate::net::same_network(net, ip, len),
                None => false,
            });
    }
    let host = host.to_ascii_lowercase();
    no_proxy
        .split(',')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .any(|e| {
            e == "*"
                || host == e.trim_start_matches('.')
                || host.ends_with(&format!(".{}", e.trim_start_matches('.')))
        })
}

#[utoipa::path(
    get, path = "/api/v1/outbound", tag = "system",
    summary = "Every destination Census connects to",
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn outbound(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let out: OutboundSettings = settings::load(&st.pool).await?;
    let env_proxy = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .unwrap_or_default();
    let env_no = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    let (proxy, no_proxy) = if out.proxy.is_empty() {
        (env_proxy, env_no)
    } else {
        (out.proxy.clone(), out.no_proxy.clone())
    };
    let route = |host: &str| {
        if proxy.is_empty() || bypasses(&no_proxy, host) {
            "direct"
        } else {
            "proxy"
        }
    };
    let rows: Vec<SourceDest> = sqlx::query_as(
        "SELECT s.id, s.name, s.adapter, s.url, s.options, s.enabled, r.finished_at, r.status \
             FROM sources s LEFT JOIN LATERAL ( \
                 SELECT finished_at, status FROM source_runs WHERE source_id = s.id \
                   AND finished_at IS NOT NULL ORDER BY started_at DESC LIMIT 1) r ON true \
             WHERE s.delivery = 'pull' ORDER BY s.name",
    )
    .fetch_all(&st.pool)
    .await?;
    // A source may reach several hosts (a sign-in host, one per BMC): each is a destination.
    let mut items: Vec<Value> = rows
        .into_iter()
        .flat_map(|(id, name, adapter, url, options, enabled, at, status)| {
            crate::intake::adapters::destinations(
                adapter.as_deref().unwrap_or_default(),
                url.as_deref(),
                &options,
            )
            .into_iter()
            .map(move |u| (id, name.clone(), u, enabled, at, status.clone()))
        })
        .filter_map(|(id, name, url, enabled, at, status)| {
            let dest = destination(&url)?;
            let host = dest
                .rsplit_once(':')
                .map(|(h, _)| h.to_owned())
                .unwrap_or_default();
            Some(json!({
                "destination": dest,
                "used_by": { "kind": "source", "id": id, "name": name },
                "enabled": enabled && !out.sources_paused,
                "route": route(&host),
                "last": at.map(rfc3339),
                "last_ok": status.map(|s| s == "ok"),
            }))
        })
        .collect();
    let a: AuthSettings = settings::load(&st.pool).await?;
    if a.oidc.enabled {
        if let Some(dest) = destination(&a.oidc.issuer) {
            let host = dest
                .rsplit_once(':')
                .map(|(h, _)| h.to_owned())
                .unwrap_or_default();
            items.push(json!({
                "destination": dest,
                "used_by": { "kind": "sign_in" },
                "enabled": true,
                "route": route(&host),
                "last": Value::Null,
                "last_ok": Value::Null,
            }));
        }
    }
    if st.upgrade.installed() {
        if let Some(dest) = destination(&st.upgrade.registry_url().0) {
            let host = dest
                .rsplit_once(':')
                .map(|(h, _)| h.to_owned())
                .unwrap_or_default();
            let up = settings::load_upgrade(&st.pool).await?;
            let last = crate::upgrade::last_check(&st.pool, st.upgrade.registry()).await?;
            items.push(json!({
                "destination": dest,
                "used_by": { "kind": "upgrade" },
                "enabled": up.enabled && !out.sources_paused,
                "route": route(&host),
                "last": last.checked_at.map(rfc3339),
                "last_ok": last.checked_at.map(|_| last.error.is_none()),
            }));
        }
    }
    Ok(Json(json!({
        "items": items,
        "proxy_from": if out.proxy.is_empty() { "environment" } else { "settings" },
    })))
}

/// A pull source as the Destinations list needs it: id, name, adapter, URL, options, enabled,
/// last finished run.
type SourceDest = (
    uuid::Uuid,
    String,
    Option<String>,
    Option<String>,
    Value,
    bool,
    Option<OffsetDateTime>,
    Option<String>,
);

// --- Authentication ---

/// The settings as a client sees them: the secret replaced by whether there is one.
fn auth_view(a: &AuthSettings) -> Value {
    let mut v = serde_json::to_value(a).unwrap_or(Value::Null);
    if let Some(o) = v.get_mut("oidc").and_then(Value::as_object_mut) {
        o.remove("client_secret");
        o.insert(
            "has_client_secret".into(),
            json!(!a.oidc.client_secret.is_empty()),
        );
    }
    v
}

#[utoipa::path(
    get, path = "/api/v1/settings/authentication", tag = "system",
    summary = "Sign-in settings, without the client secret",
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn get_auth(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let a: AuthSettings = settings::load(&st.pool).await?;
    Ok(Json(auth_view(&a)))
}

fn check_https_url(u: &str, field: &'static str) -> Result<(), ApiError> {
    let ok = reqwest::Url::parse(u).is_ok_and(|u| {
        u.host_str().is_some()
            && (u.scheme() == "https"
                // A development IdP on this machine may speak plain HTTP.
                || (u.scheme() == "http"
                    && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
    });
    if ok {
        Ok(())
    } else {
        Err(ApiError::invalid_field("invalid_url", field))
    }
}

#[utoipa::path(
    put, path = "/api/v1/settings/authentication", tag = "system",
    summary = "Change the sign-in settings",
    request_body = Object,
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn put_auth(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let before: AuthSettings = settings::load(&st.pool).await?;
    let mut body = body_object(body)?;
    // The secret is write-only: absent or empty keeps the stored one.
    let mut new_secret = None;
    if let Some(Value::Object(o)) = body.get_mut("oidc") {
        if let Some(sec) = o.remove("client_secret") {
            match sec {
                Value::String(s) if !s.is_empty() => new_secret = Some(s),
                Value::String(_) | Value::Null => {}
                _ => {
                    return Err(ApiError::invalid_field(
                        "invalid_value",
                        "oidc.client_secret",
                    ))
                }
            }
        }
        // Merge the OIDC part over the stored one, like the top level.
        let mut merged = serde_json::to_value(&before.oidc).unwrap_or(Value::Null);
        for (k, v) in o.iter() {
            if merged.get(k.as_str()).is_none() {
                return Err(ApiError::invalid_field(
                    "unknown_field",
                    format!("oidc.{k}"),
                ));
            }
            merged[k] = v.clone();
        }
        *o = merged.as_object().cloned().unwrap_or_default();
    }
    let mut a: AuthSettings = parse_group(&before, body)?;
    let secret_given = new_secret.is_some();
    a.oidc.client_secret = new_secret.unwrap_or_else(|| before.oidc.client_secret.clone());
    let o = &mut a.oidc;
    o.issuer = o.issuer.trim().trim_end_matches('/').to_owned();
    o.client_id = o.client_id.trim().to_owned();
    o.redirect_uri = o.redirect_uri.trim().to_owned();
    o.groups_claim = o.groups_claim.trim().to_owned();
    if !o.issuer.is_empty() {
        check_https_url(&o.issuer, "oidc.issuer")?;
        // The stored secret belongs to the issuer it was entered for: it is never sent to another
        // one, as a source's token is not.
        if o.issuer != before.oidc.issuer && !o.client_secret.is_empty() && !secret_given {
            return Err(ApiError::invalid_field("required", "oidc.client_secret"));
        }
    }
    if !o.redirect_uri.is_empty() {
        check_https_url(&o.redirect_uri, "oidc.redirect_uri")?;
    }
    if o.enabled {
        for (f, v) in [
            ("oidc.issuer", &o.issuer),
            ("oidc.client_id", &o.client_id),
            ("oidc.redirect_uri", &o.redirect_uri),
            ("oidc.groups_claim", &o.groups_claim),
        ] {
            if v.is_empty() {
                return Err(ApiError::invalid_field("required", f));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    for (i, RoleMapping { group, .. }) in o.role_map.iter_mut().enumerate() {
        *group = group.trim().to_owned();
        if group.is_empty() || !seen.insert(group.clone()) {
            return Err(ApiError::invalid_field(
                "invalid_value",
                format!("oidc.role_map.{i}"),
            ));
        }
    }
    if !(1..=24).contains(&a.idle_hours) {
        return Err(ApiError::invalid_field("invalid_value", "idle_hours"));
    }
    // Neither side of the audit entry carries the secret.
    let mut tx = st.pool.begin().await?;
    let id = settings::save(&mut tx, &a).await?;
    audit(
        &mut tx,
        "setting",
        id,
        "update",
        Some(&auth_view(&before)),
        &auth_view(&a),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(auth_view(&a)))
}

// --- Export ---

/// The ledger tables the export carries, in an order that loads (parents first). Observations
/// stay out (their source has them); so do secrets: source tokens, passwords, sessions, the
/// OIDC client secret.
const EXPORT_TABLES: &[(&str, &str)] = &[
    ("places", "SELECT * FROM places ORDER BY id"),
    ("place_aliases", "SELECT * FROM place_aliases ORDER BY id"),
    ("racks", "SELECT * FROM racks ORDER BY id"),
    ("teams", "SELECT * FROM teams ORDER BY id"),
    ("people", "SELECT * FROM people ORDER BY id"),
    ("team_members", "SELECT * FROM team_members"),
    ("parties", "SELECT * FROM parties ORDER BY id"),
    ("custom_fields", "SELECT * FROM custom_fields ORDER BY id"),
    ("config_items", "SELECT * FROM config_items ORDER BY id"),
    (
        "network_devices",
        "SELECT * FROM network_devices ORDER BY ci_id",
    ),
    (
        "device_stacks",
        "SELECT * FROM device_stacks ORDER BY ci_id",
    ),
    ("servers", "SELECT * FROM servers ORDER BY ci_id"),
    ("circuits", "SELECT * FROM circuits ORDER BY ci_id"),
    ("certificates", "SELECT * FROM certificates ORDER BY ci_id"),
    ("domains", "SELECT * FROM domains ORDER BY ci_id"),
    ("services", "SELECT * FROM services ORDER BY id"),
    ("service_relations", "SELECT * FROM service_relations"),
    ("service_members", "SELECT * FROM service_members"),
    ("prefixes", "SELECT * FROM prefixes ORDER BY id"),
    ("ip_addresses", "SELECT * FROM ip_addresses ORDER BY id"),
    ("contracts", "SELECT * FROM contracts ORDER BY id"),
    ("entitlements", "SELECT * FROM entitlements ORDER BY id"),
];

#[utoipa::path(
    get, path = "/api/v1/export/ledger", tag = "system",
    summary = "The whole ledger as one JSON file, without secrets",
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn export_ledger(State(st): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let mut tables = Map::new();
    for &(name, query) in EXPORT_TABLES {
        // A table this release does not have yet is left out rather than failing the export.
        let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
            .bind(name)
            .fetch_one(&st.pool)
            .await?;
        if !exists {
            continue;
        }
        let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(t) FROM ({query}) t"))
            .fetch_all(&st.pool)
            .await?;
        tables.insert(name.to_owned(), Value::Array(rows));
    }
    let schema: Option<i64> =
        sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
            .fetch_one(&st.pool)
            .await?;
    let now = OffsetDateTime::now_utc();
    let doc = json!({
        "format": "census-ledger/1",
        "exported_at": rfc3339(now),
        "version": env!("CARGO_PKG_VERSION"),
        "schema": schema,
        "tables": tables,
    });
    let name = format!(
        "census-ledger-{:04}{:02}{:02}.json",
        now.year(),
        u8::from(now.month()),
        now.day()
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        Json(doc),
    ))
}

// --- About ---

#[derive(Serialize, utoipa::ToSchema)]
struct Build {
    version: &'static str,
    commit: String,
    schema: Option<i64>,
}

#[utoipa::path(
    get, path = "/api/v1/about/build", tag = "system",
    summary = "Version, commit and schema",
    responses(
        (status = 200, description = "OK", body = Build),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn build(State(st): State<AppState>) -> Result<Json<Build>, ApiError> {
    let schema: Option<i64> =
        sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
            .fetch_one(&st.pool)
            .await?;
    Ok(Json(Build {
        version: env!("CARGO_PKG_VERSION"),
        commit: super::upgrade::source_ref(),
        schema,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_is_host_and_port_only() {
        assert_eq!(
            destination("https://netbox.example.com/api/?x=1").as_deref(),
            Some("netbox.example.com:443")
        );
        assert_eq!(
            destination("http://192.0.2.10:8080/").as_deref(),
            Some("192.0.2.10:8080")
        );
        assert_eq!(destination("not a url"), None);
    }

    #[test]
    fn no_proxy_matches_suffixes_and_exact_hosts() {
        assert!(bypasses(
            ".example.internal, 10.0.0.1",
            "nb.example.internal"
        ));
        assert!(bypasses("example.internal", "example.internal"));
        assert!(bypasses("10.0.0.1", "10.0.0.1"));
        assert!(!bypasses("example.internal", "badexample.internal"));
        assert!(bypasses("*", "anything"));
    }

    #[test]
    fn no_proxy_matches_address_ranges_as_the_client_does() {
        assert!(bypasses("10.0.0.0/8", "10.0.0.1"));
        assert!(bypasses("example.internal, 10.0.0.9/8", "10.1.2.3"));
        assert!(!bypasses("10.0.0.0/8", "192.0.2.1"));
        assert!(bypasses("2001:db8::/32", "[2001:db8::1]"));
        assert!(!bypasses("2001:db8::/32", "[2001:db9::1]"));
        assert!(!bypasses("0.0.0.0/0", "[2001:db8::1]"));
        // The client reads `*` as a name, so an address still goes through the proxy.
        assert!(!bypasses("*", "10.0.0.1"));
        assert!(bypasses("Example.Internal", "nb.example.internal"));
    }

    #[test]
    fn an_unknown_settings_field_is_named() {
        let mut m = Map::new();
        m.insert("stale_dayz".into(), json!(3));
        let e = parse_group(&IntakeSettings::default(), m).unwrap_err();
        assert!(matches!(
            e,
            ApiError::Invalid {
                code: "unknown_field",
                ..
            }
        ));
    }

    #[test]
    fn a_proxy_password_is_never_shown_and_is_kept_when_sent_back_without_it() {
        let stored = "http://svc:pa55@proxy.example.com:3128/";
        let o = OutboundSettings {
            proxy: stored.into(),
            ..OutboundSettings::default()
        };
        let v = outbound_view(&o);
        assert!(!v.to_string().contains("pa55"));
        assert_eq!(v["has_proxy_password"], json!(true));
        let shown = v["proxy"].as_str().unwrap();
        assert_eq!(keep_proxy_password(shown, stored), stored);
        // Another host, or another user, does not inherit it.
        assert_eq!(
            keep_proxy_password("http://svc@other.example.com:3128/", stored),
            "http://svc@other.example.com:3128/"
        );
        assert_eq!(keep_proxy_password("", stored), "");
    }

    #[test]
    fn the_client_secret_never_leaves() {
        let mut a = AuthSettings::default();
        a.oidc.client_secret = "s3cret".into();
        let v = auth_view(&a);
        assert!(!v.to_string().contains("s3cret"));
        assert_eq!(v["oidc"]["has_client_secret"], json!(true));
    }
}
