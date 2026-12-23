// SPDX-License-Identifier: AGPL-3.0-only
//! Custom fields (ADR-022, Settings › Fields & tags): fields people add to configuration items.
//! They are ledger fields: people own both the definition and the values.
//!
//! - `GET|POST /custom-fields`, `PATCH|DELETE /custom-fields/{id}`. A field still holding values
//!   cannot be deleted (`field_in_use`); its key and format never change after it is made, so
//!   stored values keep their meaning.
//! - A CI's values travel as `custom` on `POST|PATCH /cis` (`apply` here checks them).

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{get, patch},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit, body_object, clean_name, typed, Items};
use super::{ApiError, AppState};
use crate::domain::Kind;

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(list, create, update, remove))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/custom-fields", get(list).post(create))
        .route("/custom-fields/:id", patch(update).delete(remove))
}

pub(crate) const FORMATS: [&str; 4] = ["text", "number", "date", "list"];
const TEXT_MAX_CHARS: usize = 500;
const CHOICES_MAX: usize = 100;

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = CustomFieldRecord)]
pub(crate) struct Field {
    id: Uuid,
    key: String,
    label: String,
    format: String,
    choices: Vec<String>,
    kinds: Vec<String>,
}

#[derive(Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = CustomField)]
struct Listed {
    #[serde(flatten)]
    #[sqlx(flatten)]
    field: Field,
    in_use: i64,
}

const COLUMNS: &str = "id, key, label, format, choices, kinds";

#[utoipa::path(
    get, path = "/api/v1/custom-fields", tag = "fields",
    summary = "Custom fields",
    responses(
        (status = 200, description = "OK", body = Items<Listed>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn list(State(st): State<AppState>) -> Result<Json<Items<Listed>>, ApiError> {
    let rows: Vec<Listed> = sqlx::query_as(&format!(
        "SELECT {COLUMNS}, (SELECT count(*) FROM config_items c WHERE c.custom ? f.key) AS in_use \
         FROM custom_fields f ORDER BY lower(label)"
    ))
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(Items { items: rows }))
}

fn clean_kinds(kinds: Vec<String>) -> Result<Vec<String>, ApiError> {
    let mut out: Vec<String> = Vec::new();
    for k in kinds {
        let kind =
            Kind::parse(&k).ok_or_else(|| ApiError::invalid_field("invalid_value", "kinds"))?;
        if !out.iter().any(|o| o == kind.as_str()) {
            out.push(kind.as_str().to_owned());
        }
    }
    Ok(out)
}

fn clean_choices(format: &str, choices: Vec<String>) -> Result<Vec<String>, ApiError> {
    let mut out: Vec<String> = Vec::new();
    for c in choices {
        let c = c.trim().to_owned();
        if c.is_empty() || c.chars().count() > 200 {
            return Err(ApiError::invalid_field("invalid_value", "choices"));
        }
        if !out.contains(&c) {
            out.push(c);
        }
    }
    if format == "list" && out.is_empty() {
        return Err(ApiError::invalid_field("required", "choices"));
    }
    if format != "list" && !out.is_empty() {
        return Err(ApiError::invalid_field("field_not_writable", "choices"));
    }
    if out.len() > CHOICES_MAX {
        return Err(ApiError::invalid_field("invalid_value", "choices"));
    }
    Ok(out)
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(as = NewCustomField)]
#[serde(deny_unknown_fields)]
struct NewField {
    key: String,
    label: String,
    format: String,
    #[serde(default)]
    choices: Vec<String>,
    #[serde(default)]
    kinds: Vec<String>,
}

#[utoipa::path(
    post, path = "/api/v1/custom-fields", tag = "fields",
    summary = "Add a custom field",
    request_body = NewField,
    responses(
        (status = 201, description = "OK", body = Field),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn create(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Field>), ApiError> {
    let b: NewField = typed(
        body_object(body)?,
        &["key", "label", "format", "choices", "kinds"],
    )?;
    let key = b.key.trim().to_owned();
    let key_ok = key.len() <= 40
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !key_ok {
        return Err(ApiError::invalid_field("invalid_value", "key"));
    }
    let label = clean_name(&b.label, "label")?;
    if !FORMATS.contains(&b.format.as_str()) {
        return Err(ApiError::invalid_field("invalid_value", "format"));
    }
    let choices = clean_choices(&b.format, b.choices)?;
    let kinds = clean_kinds(b.kinds)?;
    let mut tx = st.pool.begin().await?;
    let f: Field = sqlx::query_as(&format!(
        "INSERT INTO custom_fields (id, key, label, format, choices, kinds) \
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING {COLUMNS}"
    ))
    .bind(Uuid::now_v7())
    .bind(&key)
    .bind(&label)
    .bind(&b.format)
    .bind(&choices)
    .bind(&kinds)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "key"))?;
    audit(&mut tx, "custom_field", f.id, "create", None::<&()>, &f).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(f)))
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(as = CustomFieldPatch)]
#[serde(deny_unknown_fields)]
struct FieldPatch {
    label: Option<String>,
    choices: Option<Vec<String>>,
    kinds: Option<Vec<String>>,
}

async fn one(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<Field, ApiError> {
    sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM custom_fields WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ApiError::NotFound)
}

#[utoipa::path(
    patch, path = "/api/v1/custom-fields/{id}", tag = "fields",
    summary = "Change a custom field",
    params(("id" = Uuid, Path)),
    request_body = FieldPatch,
    responses(
        (status = 200, description = "OK", body = Field),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Field>, ApiError> {
    let body = body_object(body)?;
    if body.contains_key("key") || body.contains_key("format") {
        let k = if body.contains_key("key") {
            "key"
        } else {
            "format"
        };
        return Err(ApiError::invalid_field("field_not_writable", k));
    }
    let b: FieldPatch = typed(body, &["label", "choices", "kinds"])?;
    let mut tx = st.pool.begin().await?;
    let before = one(&mut tx, id).await?;
    let label = match b.label {
        Some(l) => clean_name(&l, "label")?,
        None => before.label.clone(),
    };
    let choices = match b.choices {
        Some(c) => clean_choices(&before.format, c)?,
        None => before.choices.clone(),
    };
    let kinds = match b.kinds {
        Some(k) => clean_kinds(k)?,
        None => before.kinds.clone(),
    };
    let after: Field = sqlx::query_as(&format!(
        "UPDATE custom_fields SET label = $2, choices = $3, kinds = $4 WHERE id = $1 \
         RETURNING {COLUMNS}"
    ))
    .bind(id)
    .bind(&label)
    .bind(&choices)
    .bind(&kinds)
    .fetch_one(&mut *tx)
    .await?;
    audit(&mut tx, "custom_field", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

#[utoipa::path(
    delete, path = "/api/v1/custom-fields/{id}", tag = "fields",
    summary = "Remove a custom field and its values",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn remove(State(st): State<AppState>, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let before = one(&mut tx, id).await?;
    let used: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM config_items WHERE custom ? $1)")
            .bind(&before.key)
            .fetch_one(&mut *tx)
            .await?;
    if used {
        return Err(ApiError::invalid("field_in_use"));
    }
    sqlx::query("DELETE FROM custom_fields WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut tx,
        "custom_field",
        id,
        "delete",
        Some(&before),
        &json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `YYYY-MM-DD`, a real calendar day.
fn is_date(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    if p.len() != 3 || p[0].len() != 4 || p[1].len() != 2 || p[2].len() != 2 {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (p[0].parse::<i32>(), p[1].parse::<u8>(), p[2].parse::<u8>())
    else {
        return false;
    };
    time::Month::try_from(m)
        .ok()
        .and_then(|m| time::Date::from_calendar_date(y, m, d).ok())
        .is_some()
}

/// One value checked against its field. `None` = remove the value.
fn check_value(f: &Field, v: &Value) -> Result<Option<Value>, ApiError> {
    let field = || format!("custom.{}", f.key);
    let bad = || ApiError::invalid_field("invalid_value", field());
    match v {
        Value::Null => return Ok(None),
        Value::String(s) if s.trim().is_empty() => return Ok(None),
        _ => {}
    }
    let ok = match f.format.as_str() {
        "text" => v
            .as_str()
            .map(|s| s.trim().to_owned())
            .filter(|s| s.chars().count() <= TEXT_MAX_CHARS)
            .map(Value::String),
        "number" => v.as_f64().filter(|n| n.is_finite()).map(|_| v.clone()),
        "date" => v
            .as_str()
            .filter(|s| is_date(s))
            .map(|s| Value::String(s.to_owned())),
        "list" => v
            .as_str()
            .filter(|s| f.choices.iter().any(|c| c == s))
            .map(|s| Value::String(s.to_owned())),
        _ => None,
    };
    ok.map(Some).ok_or_else(bad)
}

/// The CI's custom values after `patch` (an object of key → value or null) is laid over
/// `current`. A key with no field, or a new value for a field that does not apply to the kind, is
/// refused; a value left from when it did can always be removed (ADR-028).
pub(crate) async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    kind: Kind,
    current: &Map<String, Value>,
    patch: &Value,
) -> Result<Map<String, Value>, ApiError> {
    let Value::Object(patch) = patch else {
        return Err(ApiError::invalid_field("invalid_value", "custom"));
    };
    let fields: Vec<Field> = sqlx::query_as(&format!("SELECT {COLUMNS} FROM custom_fields"))
        .fetch_all(&mut **tx)
        .await?;
    let mut out = current.clone();
    for (k, v) in patch {
        let f = fields
            .iter()
            .find(|f| &f.key == k)
            .filter(|f| {
                v.is_null() || f.kinds.is_empty() || f.kinds.iter().any(|x| x == kind.as_str())
            })
            .ok_or_else(|| ApiError::invalid_field("unknown_field", format!("custom.{k}")))?;
        match check_value(f, v)? {
            Some(v) => {
                out.insert(k.clone(), v);
            }
            None => {
                out.remove(k);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(format: &str, choices: &[&str]) -> Field {
        Field {
            id: Uuid::nil(),
            key: "f".into(),
            label: "F".into(),
            format: format.into(),
            choices: choices.iter().map(|s| (*s).to_owned()).collect(),
            kinds: vec![],
        }
    }

    #[test]
    fn values_are_checked_against_the_format() {
        assert_eq!(
            check_value(&field("text", &[]), &json!("  A-1 ")).unwrap(),
            Some(json!("A-1"))
        );
        assert_eq!(check_value(&field("text", &[]), &json!("")).unwrap(), None);
        assert!(check_value(&field("number", &[]), &json!("12")).is_err());
        assert_eq!(
            check_value(&field("number", &[]), &json!(12.5)).unwrap(),
            Some(json!(12.5))
        );
        assert!(check_value(&field("date", &[]), &json!("2026-02-30")).is_err());
        assert!(check_value(&field("date", &[]), &json!("2026-12-21")).is_ok());
        assert!(check_value(&field("list", &["a", "b"]), &json!("c")).is_err());
        assert!(check_value(&field("list", &["a", "b"]), &json!("b")).is_ok());
        assert_eq!(
            check_value(&field("list", &["a"]), &Value::Null).unwrap(),
            None
        );
    }

    #[test]
    fn a_list_needs_choices_and_others_take_none() {
        assert!(clean_choices("list", vec![]).is_err());
        assert!(clean_choices("text", vec!["x".into()]).is_err());
        assert_eq!(
            clean_choices("list", vec![" a ".into(), "a".into(), "b".into()]).unwrap(),
            vec!["a", "b"]
        );
    }
}
