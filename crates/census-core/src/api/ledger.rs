// SPDX-License-Identifier: AGPL-3.0-only
//! What every ledger handler shares: reading a JSON body, checking a name, telling "absent" from
//! "null", and writing the audit entry that every ledger write leaves (ADR-005 §11).

use axum::{extract::rejection::JsonRejection, Json};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::ApiError;

pub(crate) const NAME_MAX_CHARS: usize = 200;

/// The body as a JSON object, or `invalid_body`.
/// A whole list in an object, for the answers that are `{"items": [...]}`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub(crate) struct Items<T> {
    pub(crate) items: Vec<T>,
}

pub(crate) fn body_object(
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Map<String, Value>, ApiError> {
    match body {
        Ok(Json(Value::Object(m))) => match m.iter().find_map(|(k, v)| nul_in(k, v)) {
            Some(field) => Err(ApiError::invalid_field("invalid_value", field)),
            None => Ok(m),
        },
        _ => Err(ApiError::invalid("invalid_body")),
    }
}

/// Where a NUL character is in a body, as `field.key`. PostgreSQL cannot store one, so it is the
/// sender's mistake and not the database's failure.
fn nul_in(key: &str, v: &Value) -> Option<String> {
    let name = key.replace('\0', "");
    if name != key {
        return Some(name);
    }
    let inner = match v {
        Value::String(s) => return s.contains('\0').then_some(name),
        Value::Array(a) => a
            .iter()
            .enumerate()
            .find_map(|(i, v)| nul_in(&i.to_string(), v)),
        Value::Object(m) => m.iter().find_map(|(k, v)| nul_in(k, v)),
        _ => None,
    };
    inner.map(|i| format!("{name}.{i}"))
}

/// Refuses a query parameter holding a NUL character, for the same reason as in a body.
pub(crate) fn no_nul(value: Option<&str>, name: &'static str) -> Result<(), ApiError> {
    match value {
        Some(v) if v.contains('\0') => Err(ApiError::invalid_field("invalid_value", name)),
        _ => Ok(()),
    }
}

/// The body as a typed struct (which carries `deny_unknown_fields`), naming an unknown key.
pub(crate) fn typed<T: serde::de::DeserializeOwned>(
    body: Map<String, Value>,
    known: &[&str],
) -> Result<T, ApiError> {
    if let Some(k) = body.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(ApiError::invalid_field("unknown_field", k.as_str()));
    }
    serde_json::from_value(Value::Object(body)).map_err(|_| ApiError::invalid("invalid_body"))
}

/// Tells "the key is there and null" from "the key is absent" (which `default` gives as `None`).
pub(crate) fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// A trimmed, non-empty name of at most `NAME_MAX_CHARS` characters, or `invalid_value` on `field`.
pub(crate) fn clean_name(name: &str, field: &'static str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX_CHARS {
        return Err(ApiError::invalid_field("invalid_value", field));
    }
    Ok(name.to_owned())
}

/// Takes the transaction-scoped lock for one tree (`"places"`, `"services"`). Moves within a tree
/// run one at a time: two moves that are each loop-free alone (A under B, B under A) would
/// otherwise both pass their check and commit a loop.
pub(crate) async fn lock_tree(
    tx: &mut Transaction<'_, Postgres>,
    tree: &str,
) -> Result<(), ApiError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('census.tree.' || $1))")
        .bind(tree)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// The audit entry for one ledger write: who, what, and the row before and after.
pub(crate) async fn audit<B: Serialize, A: Serialize>(
    tx: &mut Transaction<'_, Postgres>,
    entity: &str,
    entity_id: Uuid,
    action: &str,
    before: Option<&B>,
    after: &A,
) -> Result<(), ApiError> {
    let (actor, via) = crate::auth::current_actor();
    audit_as(tx, &actor, via, entity, entity_id, action, before, after).await
}

/// As `audit`, written by the intake as `source:<id>` (ADR-017).
pub(crate) async fn audit_by<B: Serialize, A: Serialize>(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    entity: &str,
    entity_id: Uuid,
    action: &str,
    before: Option<&B>,
    after: &A,
) -> Result<(), ApiError> {
    audit_as(
        tx, actor, "intake", entity, entity_id, action, before, after,
    )
    .await
}

/// The audit entry, with who and how said outright (a sign-in, before there is a caller).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn audit_as<B: Serialize, A: Serialize>(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    via: &str,
    entity: &str,
    entity_id: Uuid,
    action: &str,
    before: Option<&B>,
    after: &A,
) -> Result<(), ApiError> {
    // Serializing a row of our own cannot fail; a null keeps the entry rather than losing it.
    let before = before.map(|b| serde_json::to_value(b).unwrap_or(Value::Null));
    let after = serde_json::to_value(after).unwrap_or(Value::Null);
    sqlx::query(
        "INSERT INTO audit_log (id, actor, via, entity, entity_id, action, before, after) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(actor)
    .bind(via)
    .bind(entity)
    .bind(entity_id)
    .bind(action)
    .bind(before)
    .bind(after)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_nul_character_is_refused_and_its_field_named() {
        for (body, field) in [
            (json!({"name": "a\0b"}), "name"),
            (json!({"oidc": {"issuer": "\0"}}), "oidc.issuer"),
            (json!({"choices": ["a", "\0"]}), "choices.1"),
        ] {
            let refused = match body_object(Ok(Json(body))) {
                Err(ApiError::Invalid { field: Some(f), .. }) => f.to_string(),
                _ => String::new(),
            };
            assert_eq!(refused, field);
        }
        assert!(body_object(Ok(Json(json!({"name": "a", "n": 1})))).is_ok());
    }

    #[test]
    fn a_name_is_trimmed_and_bounded() {
        assert_eq!(clean_name("  site-a ", "name").unwrap(), "site-a");
        assert!(clean_name("   ", "name").is_err());
        assert!(clean_name(&"x".repeat(NAME_MAX_CHARS + 1), "name").is_err());
        assert!(clean_name(&"x".repeat(NAME_MAX_CHARS), "name").is_ok());
    }
}
