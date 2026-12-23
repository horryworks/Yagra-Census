// SPDX-License-Identifier: AGPL-3.0-only
//! Signing in and out, and the signed-in user's own things (ADR-022).
//!
//! - `GET /session/options`: which ways of signing in this deployment offers (public).
//! - `POST /session`: a local password; `DELETE /session`: sign out (public: a bad token just
//!   signs nothing out).
//! - `POST /session/oidc/begin` → the IdP's URL; `POST /session/oidc/callback` with `code` and
//!   `state` → a session (both public).
//! - `GET /session`: who I am, my privileges and preferences.
//! - `PATCH /session/preferences`, `PUT /session/password`: mine, from a browser session only.
//!
//! Every refusal of a sign-in is the same 401 `invalid_credentials`; why is in the log.

use std::net::{IpAddr, SocketAddr};
use std::time::Instant;

use axum::{
    extract::{rejection::JsonRejection, ConnectInfo, State},
    http::{header, HeaderMap, StatusCode},
    routing::{get, patch, post, put},
    Extension, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit_as, body_object, typed};
use super::{ApiError, AppState};
use crate::auth::{self, Caller, Privilege, Role};
use crate::net::TrustedProxies;
use crate::settings::{self, AuthSettings};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(
    me,
    sign_in,
    sign_out,
    options,
    set_preferences,
    change_password,
    oidc_begin,
    oidc_callback,
    roles
))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/session", get(me).post(sign_in).delete(sign_out))
        .route("/session/options", get(options))
        .route("/session/preferences", patch(set_preferences))
        .route("/session/password", put(change_password))
        .route("/session/oidc/begin", post(oidc_begin))
        .route("/session/oidc/callback", post(oidc_callback))
        .route("/roles", get(roles))
}

/// The answer to a good sign-in, as the document describes it.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct SessionToken {
    /// The bearer of the new session.
    token: String,
}

/// A refused sign-in is a 401, not a 422: the WebUI shows it on the sign-in form.
fn refused() -> axum::response::Response {
    use axum::response::IntoResponse;
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "invalid_credentials" })),
    )
        .into_response()
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(as = SignInOptions)]
struct Options {
    local: bool,
    sso: bool,
}

#[utoipa::path(
    get, path = "/api/v1/session/options", tag = "session",
    summary = "The ways to sign in",
    responses(
        (status = 200, description = "OK", body = Options),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
    security(()),
)]
async fn options(State(st): State<AppState>) -> Result<Json<Options>, ApiError> {
    let a: AuthSettings = settings::load(&st.pool).await?;
    Ok(Json(Options {
        local: true,
        sso: a.oidc.usable(),
    }))
}

/// Opens a session for `user_id` and records the sign-in. Returns the token, shown once.
async fn open_session(
    st: &AppState,
    user_id: Uuid,
    username: &str,
    method: &str,
) -> Result<String, ApiError> {
    let token = auth::new_session_token();
    let mut tx = st.pool.begin().await?;
    sqlx::query("INSERT INTO sessions (token_hash, user_id) VALUES ($1, $2)")
        .bind(auth::token_hash(&token))
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE users SET last_sign_in_at = now() WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    audit_as(
        &mut tx,
        username,
        "webui",
        "user",
        user_id,
        "sign_in",
        None::<&()>,
        &json!({ "method": method }),
    )
    .await?;
    tx.commit().await?;
    Ok(token)
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SignIn {
    username: String,
    password: String,
}

#[derive(sqlx::FromRow)]
struct LocalUser {
    id: Uuid,
    username: String,
    role: String,
    enabled: bool,
    auth_source: String,
    password_hash: Option<String>,
}

/// The answer when every password check is taken: try again in a few seconds.
const BUSY: ApiError = ApiError::TooMany(5);

/// Where a sign-in came from, for the throttle (ADR-030): the address nginx was reached from, and
/// behind a reverse proxy the host has named (`CENSUS_TRUSTED_PROXIES`), the one that proxy gives.
fn client_address(
    headers: &HeaderMap,
    peer: Option<ConnectInfo<SocketAddr>>,
    proxies: &TrustedProxies,
) -> String {
    let Some(reached_from) = reached_from(headers, peer) else {
        return "unknown".to_owned();
    };
    // Each proxy adds the address it was reached from on the right, nginx last. Only what a named
    // proxy added is believed: everything further left may be the client's own invention.
    let hops: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .collect();
    let mut at = reached_from;
    for hop in hops.iter().rev() {
        if !proxies.contains(at) {
            break;
        }
        let Some(ip) = hop_address(hop) else { break };
        at = ip;
    }
    // Two hops or more: something in front of nginx added one (or a client wrote its own).
    if hops.len() > 1 && !proxies.contains(reached_from) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                address = %reached_from,
                "a sign-in came through a proxy; if this address is your reverse proxy, name it \
                 in CENSUS_TRUSTED_PROXIES, or everyone behind it shares one sign-in limit"
            );
        });
    }
    at.to_string()
}

/// One entry of `X-Forwarded-For`; some proxies write the port too.
fn hop_address(s: &str) -> Option<IpAddr> {
    s.parse::<IpAddr>()
        .or_else(|_| s.parse::<SocketAddr>().map(|a| a.ip()))
        .ok()
        .map(|ip| ip.to_canonical())
}

/// The address the deployment's own nginx was reached from. The WebUI's nginx sets `X-Real-IP` to the
/// address it was reached from (overwriting any the client sent). The header is believed only
/// from a peer on this host or a private network (nginx beside census-core); a peer anywhere else
/// is taken as the client itself. Without the header (`cargo run`), or with one that is not an
/// address, the TCP peer is used. census-core's port is never published beyond the host and the
/// Compose network, so a private peer is nginx or a process on the box, not a LAN client.
fn reached_from(headers: &HeaderMap, peer: Option<ConnectInfo<SocketAddr>>) -> Option<IpAddr> {
    let peer = peer.map(|ConnectInfo(a)| a.ip());
    let trusted = peer.is_none_or(|ip| match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local(),
    });
    headers
        .get("x-real-ip")
        .filter(|_| trusted)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<IpAddr>().ok())
        .or(peer)
        .map(|ip| ip.to_canonical())
}

#[utoipa::path(
    post, path = "/api/v1/session", tag = "session",
    summary = "Sign in with a local password",
    request_body = SignIn,
    responses(
        (status = 200, description = "OK", body = SessionToken),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
    security(()),
)]
async fn sign_in(
    State(st): State<AppState>,
    headers: HeaderMap,
    peer: Option<ConnectInfo<SocketAddr>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let b: SignIn = typed(body_object(body)?, &["username", "password"])?;
    let name = b.username.trim().to_owned();
    // No account has a longer name, so there is nothing to check, and nothing to remember.
    if name.chars().count() > auth::USERNAME_MAX_CHARS {
        return Ok(refused());
    }
    let client = client_address(&headers, peer, &st.trusted_proxies);
    if let Some(secs) = st.throttle.waiting(&name, &client, Instant::now()) {
        return Err(ApiError::TooMany(secs));
    }
    // Before the account is read: a password changed or an account disabled while this waited
    // must count.
    let turn = auth::check_turn(&client).await.ok_or(BUSY)?;
    if let Err(secs) = st.throttle.attempt(&name, &client, Instant::now()) {
        return Err(ApiError::TooMany(secs));
    }
    let a: AuthSettings = settings::load(&st.pool).await?;
    let user: Option<LocalUser> = sqlx::query_as(
        "SELECT id, username, role, enabled, auth_source, password_hash FROM users \
         WHERE lower(username) = lower($1)",
    )
    .bind(&name)
    .fetch_optional(&st.pool)
    .await?;
    // The hash runs whatever the account, so how long the answer takes says nothing.
    let phc = user
        .as_ref()
        .filter(|u| u.auth_source == "local")
        .and_then(|u| u.password_hash.clone());
    let matched = turn.verify(b.password, phc).await;
    let Some(u) = user.filter(|_| matched) else {
        return Ok(refused());
    };
    // With local passwords switched off, an Admin can still sign in: the way back in when the
    // IdP is down.
    let allowed = u.enabled && (a.local_enabled || u.role == Role::Admin.as_str());
    if !allowed {
        tracing::info!(user = %u.username, "sign-in refused: account disabled or local sign-in off");
        return Ok(refused());
    }
    st.throttle.succeeded(&name, &client);
    let token = open_session(&st, u.id, &u.username, "password").await?;
    Ok((StatusCode::OK, Json(json!({ "token": token }))).into_response())
}

#[utoipa::path(
    delete, path = "/api/v1/session", tag = "session",
    summary = "Sign out",
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
    security(()),
)]
async fn sign_out(State(st): State<AppState>, headers: HeaderMap) -> Result<StatusCode, ApiError> {
    let t = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    if let Some(t) = t.filter(|t| !t.starts_with(auth::API_TOKEN_PREFIX)) {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(auth::token_hash(t))
            .execute(&st.pool)
            .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = SignedInUser)]
struct MeRow {
    id: Uuid,
    username: String,
    display_name: String,
    email: Option<String>,
    role: String,
    auth_source: String,
    preferences: Value,
}

#[derive(Serialize, utoipa::ToSchema)]
struct Me {
    #[serde(flatten)]
    user: MeRow,
    privileges: Vec<Privilege>,
    /// Signed in with an API token rather than in a browser.
    token: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v1/session", tag = "session",
    summary = "Who is signed in, and what they may do",
    responses(
        (status = 200, description = "OK", body = Me),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn me(
    State(st): State<AppState>,
    Extension(c): Extension<Caller>,
) -> Result<Json<Me>, ApiError> {
    let user: MeRow = sqlx::query_as(
        "SELECT id, username, display_name, email, role, auth_source, preferences \
         FROM users WHERE id = $1",
    )
    .bind(c.user_id)
    .fetch_optional(&st.pool)
    .await?
    .ok_or(ApiError::Unauthenticated)?;
    let privileges = Privilege::ALL.into_iter().filter(|p| c.can(*p)).collect();
    Ok(Json(Me {
        user,
        privileges,
        token: c.token.map(|t| t.name),
    }))
}

/// The preferences a person sets for themselves, and the values each takes.
const PREFERENCES: [(&str, &[&str]); 3] = [
    ("language", &["en", "ja"]),
    ("theme", &["system", "light", "dark"]),
    ("place_names", &["english", "local"]),
];

#[utoipa::path(
    patch, path = "/api/v1/session/preferences", tag = "session",
    summary = "Change your own display preferences",
    request_body = Object,
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn set_preferences(
    State(st): State<AppState>,
    Extension(c): Extension<Caller>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let b = body_object(body)?;
    let mut clean = Map::new();
    for (k, v) in b {
        let Some((_, allowed)) = PREFERENCES.iter().find(|(name, _)| *name == k) else {
            return Err(ApiError::invalid_field("unknown_field", k));
        };
        match v.as_str() {
            Some(s) if allowed.contains(&s) => {
                clean.insert(k, v);
            }
            _ => return Err(ApiError::invalid_field("invalid_value", k)),
        }
    }
    let prefs: Value = sqlx::query_scalar(
        "UPDATE users SET preferences = preferences || $2 WHERE id = $1 RETURNING preferences",
    )
    .bind(c.user_id)
    .bind(Value::Object(clean))
    .fetch_one(&st.pool)
    .await?;
    Ok(Json(prefs))
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct PasswordChange {
    current: String,
    new: String,
}

/// Checks a new password's length; the only rule (Yagra's).
pub(crate) fn check_new_password(p: &str, field: &'static str) -> Result<(), ApiError> {
    let n = p.chars().count();
    if !(auth::PASSWORD_MIN_CHARS..=auth::PASSWORD_MAX_CHARS).contains(&n) {
        return Err(ApiError::invalid_field("password_too_short", field));
    }
    Ok(())
}

#[utoipa::path(
    put, path = "/api/v1/session/password", tag = "session",
    summary = "Change your own password",
    request_body = PasswordChange,
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn change_password(
    State(st): State<AppState>,
    Extension(c): Extension<Caller>,
    headers: HeaderMap,
    peer: Option<ConnectInfo<SocketAddr>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let b: PasswordChange = typed(body_object(body)?, &["current", "new"])?;
    let client = client_address(&headers, peer, &st.trusted_proxies);
    if let Some(secs) = st.throttle.waiting(&c.username, &client, Instant::now()) {
        return Err(ApiError::TooMany(secs));
    }
    let turn = auth::check_turn(&client).await.ok_or(BUSY)?;
    if let Err(secs) = st.throttle.attempt(&c.username, &client, Instant::now()) {
        return Err(ApiError::TooMany(secs));
    }
    let phc: Option<String> = sqlx::query_scalar(
        "SELECT password_hash FROM users WHERE id = $1 AND auth_source = 'local'",
    )
    .bind(c.user_id)
    .fetch_optional(&st.pool)
    .await?
    .flatten();
    if !turn.verify(b.current, phc).await {
        return Err(ApiError::invalid_field("wrong_password", "current"));
    }
    st.throttle.succeeded(&c.username, &client);
    check_new_password(&b.new, "new")?;
    let hash = auth::hash_password(&b.new).map_err(|e| {
        tracing::error!(error = %e, "hashing a password");
        ApiError::Upstream("hash_failed")
    })?;
    let mine = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| auth::token_hash(t.trim()))
        .unwrap_or_default();
    let mut tx = st.pool.begin().await?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(c.user_id)
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    // Every other browser signed in as me is signed out.
    sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2")
        .bind(c.user_id)
        .bind(mine)
        .execute(&mut *tx)
        .await?;
    super::ledger::audit(
        &mut tx,
        "user",
        c.user_id,
        "update",
        None::<&()>,
        &json!({ "password": "changed" }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/session/oidc/begin", tag = "session",
    summary = "Start signing in with the identity provider",
    responses(
        (status = 200, description = "OK", body = Object),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
    security(()),
)]
async fn oidc_begin(
    State(st): State<AppState>,
    headers: HeaderMap,
    peer: Option<ConnectInfo<SocketAddr>>,
) -> Result<Json<Value>, ApiError> {
    let a: AuthSettings = settings::load(&st.pool).await?;
    if !a.oidc.usable() {
        return Err(ApiError::invalid("sso_not_configured"));
    }
    let url = auth::oidc::begin(
        &a.oidc.provider(settings::load(&st.pool).await?),
        &st.flights,
        &client_address(&headers, peer, &st.trusted_proxies),
    )
    .await
    .map_err(|e| {
        tracing::warn!(error = %e, "oidc: could not begin a sign-in");
        ApiError::Upstream("idp_unreachable")
    })?;
    Ok(Json(json!({ "url": url })))
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(as = OidcCallback)]
#[serde(deny_unknown_fields)]
struct Callback {
    code: String,
    state: String,
}

#[utoipa::path(
    post, path = "/api/v1/session/oidc/callback", tag = "session",
    summary = "Finish signing in with the identity provider",
    request_body = Callback,
    responses(
        (status = 200, description = "OK", body = SessionToken),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
    security(()),
)]
async fn oidc_callback(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let b: Callback = typed(body_object(body)?, &["code", "state"])?;
    let a: AuthSettings = settings::load(&st.pool).await?;
    if !a.oidc.usable() {
        return Ok(refused());
    }
    let id = match auth::oidc::complete(
        &a.oidc.provider(settings::load(&st.pool).await?),
        &st.flights,
        &b.code,
        &b.state,
    )
    .await
    {
        Ok(id) => id,
        Err(e) => {
            tracing::info!(error = %e, "oidc: sign-in refused");
            return Ok(refused());
        }
    };
    let mut tx = st.pool.begin().await?;
    let Some(user_id) = user_of(&mut tx, &id).await? else {
        return Ok(refused());
    };
    tx.commit().await?;
    let token = open_session(&st, user_id, &id.username, "oidc").await?;
    Ok((StatusCode::OK, Json(json!({ "token": token }))).into_response())
}

/// The user an identity provider signed in, made at the first sign-in; `None` when they may not.
async fn user_of(
    tx: &mut Transaction<'_, Postgres>,
    id: &auth::oidc::Identity,
) -> Result<Option<Uuid>, ApiError> {
    // The IdP's subject is matched through `user_identities`; a first sign-in makes the user.
    let existing: Option<(Uuid, bool, String)> = sqlx::query_as(
        "SELECT u.id, u.enabled, u.role FROM user_identities i JOIN users u ON u.id = i.user_id \
         WHERE i.issuer = $1 AND i.subject = $2",
    )
    .bind(&id.issuer)
    .bind(&id.subject)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(Some(match existing {
        Some((_, false, _)) => {
            tracing::info!(user = %id.username, "oidc: sign-in refused, account disabled");
            return Ok(None);
        }
        Some((uid, true, role)) => {
            // The IdP decides the role and the name of someone it signs in, every time.
            sqlx::query("UPDATE users SET role = $2, display_name = $3, email = $4 WHERE id = $1")
                .bind(uid)
                .bind(id.role.as_str())
                .bind(&id.display_name)
                .bind(&id.email)
                .execute(&mut **tx)
                .await?;
            if role != id.role.as_str() {
                audit_as(
                    tx,
                    &id.username,
                    "webui",
                    "user",
                    uid,
                    "update",
                    Some(&json!({ "username": id.username, "role": role })),
                    &json!({ "username": id.username, "role": id.role, "auth_source": "oidc" }),
                )
                .await?;
            }
            uid
        }
        None => {
            let uid = Uuid::now_v7();
            let made = sqlx::query(
                "INSERT INTO users (id, username, display_name, email, role, auth_source) \
                 VALUES ($1, $2, $3, $4, $5, 'oidc')",
            )
            .bind(uid)
            .bind(&id.username)
            .bind(&id.display_name)
            .bind(&id.email)
            .bind(id.role.as_str())
            .execute(&mut **tx)
            .await;
            if let Err(e) = made {
                // A local account already has this name: not someone to merge silently.
                tracing::info!(user = %id.username, error = %e, "oidc: sign-in refused, name taken");
                return Ok(None);
            }
            sqlx::query(
                "INSERT INTO user_identities (user_id, issuer, subject) VALUES ($1, $2, $3)",
            )
            .bind(uid)
            .bind(&id.issuer)
            .bind(&id.subject)
            .execute(&mut **tx)
            .await?;
            audit_as(
                tx,
                &id.username,
                "webui",
                "user",
                uid,
                "create",
                None::<&()>,
                &json!({ "username": id.username, "role": id.role, "auth_source": "oidc" }),
            )
            .await?;
            uid
        }
    }))
}

#[derive(Serialize, utoipa::ToSchema)]
struct RoleRow {
    role: Role,
    privileges: Vec<Privilege>,
}

#[derive(Serialize, utoipa::ToSchema)]
struct RoleTable {
    privileges: Vec<Privilege>,
    roles: Vec<RoleRow>,
}

/// The role × privilege table, so the WebUI keeps no copy of it.
#[utoipa::path(
    get, path = "/api/v1/roles", tag = "session",
    summary = "What each role may do",
    responses(
        (status = 200, description = "OK", body = RoleTable),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn roles() -> Json<RoleTable> {
    let rows: Vec<RoleRow> = Role::ALL
        .into_iter()
        .map(|r| RoleRow {
            role: r,
            privileges: Privilege::ALL
                .into_iter()
                .filter(|p| r.grants(*p))
                .collect(),
        })
        .collect();
    Json(RoleTable {
        privileges: Privilege::ALL.to_vec(),
        roles: rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_behind_a_named_proxy_is_told_apart_and_cannot_choose_its_address() {
        let from = |real: &str, forwarded: &[&str], proxies: &str| {
            let mut h = HeaderMap::new();
            h.insert("x-real-ip", real.parse().unwrap());
            for f in forwarded {
                h.append("x-forwarded-for", f.parse().unwrap());
            }
            let peer = ConnectInfo("172.18.0.4:5000".parse().unwrap());
            client_address(&h, Some(peer), &TrustedProxies::parse(proxies).unwrap())
        };
        let (proxy, client) = ("10.0.0.5", "192.0.2.7");
        // No proxy named: the header is not believed, whoever wrote it.
        assert_eq!(from(proxy, &["192.0.2.7, 10.0.0.5"], ""), proxy);
        assert_eq!(from(client, &["203.0.113.9, 192.0.2.7"], proxy), client);
        // Named: the address it added, not the one the client made up further left.
        let forged = "203.0.113.9, 192.0.2.7, 10.0.0.5";
        assert_eq!(from(proxy, &[forged], proxy), client);
        assert_eq!(
            from(proxy, &["203.0.113.9", "192.0.2.7, 10.0.0.5"], proxy),
            client
        );
        // Two proxies in a row, a port, and an IPv4 address written as IPv6.
        let two = "192.0.2.7:4711, 10.0.0.6, ::ffff:10.0.0.5";
        assert_eq!(from("::ffff:10.0.0.5", &[two], "10.0.0.0/24"), client);
        // Nothing usable from the proxy: its own address.
        assert_eq!(from(proxy, &["unknown, 10.0.0.5"], proxy), proxy);
        assert_eq!(from(proxy, &[], proxy), proxy);
    }

    #[test]
    fn a_new_password_needs_twelve_characters() {
        assert!(check_new_password("short", "new").is_err());
        assert!(check_new_password("twelve-chars", "new").is_ok());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn a_role_the_idp_changes_is_in_the_audit_log(pool: sqlx::PgPool) {
        let mut id = auth::oidc::Identity {
            issuer: "https://accounts.example.com".into(),
            subject: "s1".into(),
            username: "pat".into(),
            display_name: "Pat".into(),
            email: None,
            role: Role::Viewer,
        };
        for role in [Role::Viewer, Role::Admin, Role::Admin] {
            id.role = role;
            let mut tx = pool.begin().await.unwrap();
            assert!(user_of(&mut tx, &id).await.unwrap().is_some());
            tx.commit().await.unwrap();
        }
        let logged: Vec<(String, Option<String>, String)> = sqlx::query_as(
            "SELECT action, before->>'role', after->>'role' FROM audit_log \
             WHERE entity = 'user' ORDER BY at, id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            logged,
            [
                ("create".to_owned(), None, "viewer".to_owned()),
                (
                    "update".to_owned(),
                    Some("viewer".to_owned()),
                    "admin".to_owned()
                ),
            ]
        );
    }
}
