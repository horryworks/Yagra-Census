// SPDX-License-Identifier: AGPL-3.0-only
//! Users and API tokens (ADR-022), for Settings › Access. Every route here needs
//! `manage_access` (the guard's table).
//!
//! - `GET|POST /users`, `PATCH /users/{id}`. Users are never deleted (the audit log names them);
//!   they are disabled. The last enabled Admin cannot be disabled or demoted (`last_admin`).
//!   Disabling, a role change and a password reset sign that user out everywhere.
//! - `GET|POST /api-tokens`, `POST /api-tokens/{id}/revoke`, `DELETE /api-tokens/{id}` (only a
//!   revoked or expired one, Yagra ADR-283). The token itself is in the create answer only.

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{get, patch, post},
    Extension, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::ledger::{audit, body_object, clean_name, present, typed};
use super::session::check_new_password;
use super::{ApiError, AppState};
use crate::auth::{self, Caller, Role, TokenAccess};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/users", get(users).post(add_user))
        .route("/users/:id", patch(update_user))
        .route("/api-tokens", get(tokens).post(add_token))
        .route("/api-tokens/:id/revoke", post(revoke_token))
        .route("/api-tokens/:id", axum::routing::delete(delete_token))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    display_name: String,
    email: Option<String>,
    role: String,
    auth_source: String,
    enabled: bool,
    person_id: Option<Uuid>,
    person_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    last_sign_in_at: Option<OffsetDateTime>,
}

const USER_SELECT: &str = "SELECT u.id, u.username, u.display_name, u.email, u.role, \
    u.auth_source, u.enabled, u.person_id, p.name AS person_name, u.last_sign_in_at \
    FROM users u LEFT JOIN people p ON p.id = u.person_id";

async fn users(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let rows: Vec<UserRow> =
        sqlx::query_as(&format!("{USER_SELECT} ORDER BY lower(u.display_name)"))
            .fetch_all(&st.pool)
            .await?;
    Ok(Json(json!({ "items": rows })))
}

async fn user_by_id(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<UserRow, ApiError> {
    sqlx::query_as(&format!("{USER_SELECT} WHERE u.id = $1"))
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::NotFound)
}

fn role_of(s: &str, field: &'static str) -> Result<Role, ApiError> {
    Role::parse(s).ok_or_else(|| ApiError::invalid_field("invalid_value", field))
}

/// A sign-in name: 1–64 of letters, digits and `. _ - @`.
fn clean_username(s: &str) -> Result<String, ApiError> {
    let s = s.trim();
    let ok = !s.is_empty()
        && s.chars().count() <= 64
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'));
    if ok {
        Ok(s.to_owned())
    } else {
        Err(ApiError::invalid_field("invalid_value", "username"))
    }
}

fn clean_email(e: Option<String>) -> Option<String> {
    e.map(|e| e.trim().to_owned()).filter(|e| !e.is_empty())
}

fn hash(p: &str) -> Result<String, ApiError> {
    auth::hash_password(p).map_err(|e| {
        tracing::error!(error = %e, "hashing a password");
        ApiError::Upstream("hash_failed")
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewUser {
    username: String,
    display_name: String,
    email: Option<String>,
    role: String,
    password: String,
    person_id: Option<Uuid>,
}

async fn add_user(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<UserRow>), ApiError> {
    let b: NewUser = typed(
        body_object(body)?,
        &[
            "username",
            "display_name",
            "email",
            "role",
            "password",
            "person_id",
        ],
    )?;
    let username = clean_username(&b.username)?;
    let display_name = clean_name(&b.display_name, "display_name")?;
    let role = role_of(&b.role, "role")?;
    check_new_password(&b.password, "password")?;
    let id = Uuid::now_v7();
    let mut tx = st.pool.begin().await?;
    sqlx::query(
        "INSERT INTO users (id, username, display_name, email, role, auth_source, password_hash, \
         person_id) VALUES ($1, $2, $3, $4, $5, 'local', $6, $7)",
    )
    .bind(id)
    .bind(&username)
    .bind(&display_name)
    .bind(clean_email(b.email))
    .bind(role.as_str())
    .bind(hash(&b.password)?)
    .bind(b.person_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "username"))?;
    let row = user_by_id(&mut tx, id).await?;
    audit(&mut tx, "user", id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UserPatch {
    display_name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    email: Option<Option<String>>,
    role: Option<String>,
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    person_id: Option<Option<Uuid>>,
    password: Option<String>,
}

async fn update_user(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<UserRow>, ApiError> {
    let b: UserPatch = typed(
        body_object(body)?,
        &[
            "display_name",
            "email",
            "role",
            "enabled",
            "person_id",
            "password",
        ],
    )?;
    let mut tx = st.pool.begin().await?;
    // One change to Admins at a time, so two demotions cannot both pass the last-admin check.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('census.users.admins'))")
        .execute(&mut *tx)
        .await?;
    let before = user_by_id(&mut tx, id).await?;
    let role = b.role.as_deref().map(|r| role_of(r, "role")).transpose()?;
    let enabled = b.enabled.unwrap_or(before.enabled);
    let loses_admin = before.role == Role::Admin.as_str()
        && before.enabled
        && (!enabled || role.is_some_and(|r| r != Role::Admin));
    if loses_admin {
        let others: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE role = 'admin' AND enabled AND id <> $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if others == 0 {
            return Err(ApiError::invalid("last_admin"));
        }
    }
    let password_hash = match &b.password {
        Some(_) if before.auth_source != "local" => {
            return Err(ApiError::invalid_field("field_not_writable", "password"))
        }
        Some(p) => {
            check_new_password(p, "password")?;
            Some(hash(p)?)
        }
        None => None,
    };
    let display_name = b
        .display_name
        .as_deref()
        .map(|n| clean_name(n, "display_name"))
        .transpose()?;
    sqlx::query(
        "UPDATE users SET display_name = COALESCE($2, display_name), \
           email = CASE WHEN $3 THEN $4 ELSE email END, \
           role = COALESCE($5, role), enabled = $6, \
           person_id = CASE WHEN $7 THEN $8 ELSE person_id END, \
           password_hash = COALESCE($9, password_hash) \
         WHERE id = $1",
    )
    .bind(id)
    .bind(display_name)
    .bind(b.email.is_some())
    .bind(clean_email(b.email.flatten()))
    .bind(role.map(Role::as_str))
    .bind(enabled)
    .bind(b.person_id.is_some())
    .bind(b.person_id.flatten())
    .bind(&password_hash)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::from_write)?;
    let signs_out =
        !enabled || role.is_some_and(|r| r.as_str() != before.role) || password_hash.is_some();
    if signs_out {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let after = user_by_id(&mut tx, id).await?;
    let mut logged = serde_json::to_value(&after).unwrap_or(Value::Null);
    if password_hash.is_some() {
        logged["password"] = json!("reset");
    }
    audit(&mut tx, "user", id, "update", Some(&before), &logged).await?;
    tx.commit().await?;
    Ok(Json(after))
}

// --- API tokens ---

#[derive(Debug, Serialize, sqlx::FromRow)]
struct TokenRow {
    id: Uuid,
    name: String,
    access: String,
    owner_user_id: Uuid,
    owner_name: String,
    #[serde(with = "time::serde::rfc3339::option")]
    expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    revoked_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

const TOKEN_SELECT: &str = "SELECT t.id, t.name, t.access, t.owner_user_id, \
    u.display_name AS owner_name, t.expires_at, t.last_used_at, t.revoked_at, t.created_at \
    FROM api_tokens t JOIN users u ON u.id = t.owner_user_id";

async fn tokens(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let rows: Vec<TokenRow> = sqlx::query_as(&format!("{TOKEN_SELECT} ORDER BY t.created_at DESC"))
        .fetch_all(&st.pool)
        .await?;
    Ok(Json(json!({ "items": rows })))
}

async fn token_by_id(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<TokenRow, ApiError> {
    sqlx::query_as(&format!("{TOKEN_SELECT} WHERE t.id = $1"))
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::NotFound)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewToken {
    name: String,
    access: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    expires_at: Option<OffsetDateTime>,
}

async fn add_token(
    State(st): State<AppState>,
    Extension(c): Extension<Caller>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let b: NewToken = typed(body_object(body)?, &["name", "access", "expires_at"])?;
    let name = clean_name(&b.name, "name")?;
    let access = TokenAccess::parse(&b.access)
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "access"))?;
    if b.expires_at.is_some_and(|e| e <= OffsetDateTime::now_utc()) {
        return Err(ApiError::invalid_field("invalid_value", "expires_at"));
    }
    let raw = auth::new_api_token();
    let id = Uuid::now_v7();
    let mut tx = st.pool.begin().await?;
    sqlx::query(
        "INSERT INTO api_tokens (id, name, token_hash, access, owner_user_id, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(&name)
    .bind(auth::token_hash(&raw))
    .bind(access.as_str())
    .bind(c.user_id)
    .bind(b.expires_at)
    .execute(&mut *tx)
    .await?;
    let row = token_by_id(&mut tx, id).await?;
    audit(&mut tx, "api_token", id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    let mut v = serde_json::to_value(&row).unwrap_or(Value::Null);
    v["token"] = json!(raw);
    Ok((StatusCode::CREATED, Json(v)))
}

async fn revoke_token(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<TokenRow>, ApiError> {
    let mut tx = st.pool.begin().await?;
    let before = token_by_id(&mut tx, id).await?;
    if before.revoked_at.is_none() {
        sqlx::query("UPDATE api_tokens SET revoked_at = now() WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let after = token_by_id(&mut tx, id).await?;
    audit(&mut tx, "api_token", id, "revoke", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

async fn delete_token(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let before = token_by_id(&mut tx, id).await?;
    let dead = before.revoked_at.is_some()
        || before
            .expires_at
            .is_some_and(|e| e <= OffsetDateTime::now_utc());
    if !dead {
        return Err(ApiError::invalid("token_still_active"));
    }
    sqlx::query("DELETE FROM api_tokens WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut tx,
        "api_token",
        id,
        "delete",
        Some(&before),
        &json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_username_is_letters_digits_and_a_few_marks() {
        assert_eq!(clean_username(" m.ito ").unwrap(), "m.ito");
        assert!(clean_username("mika ito").is_err());
        assert!(clean_username("").is_err());
        assert!(clean_username("mika@example.com").is_ok());
    }
}
