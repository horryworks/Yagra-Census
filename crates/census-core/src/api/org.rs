// SPDX-License-Identifier: AGPL-3.0-only
//! Teams, people and vendors (parties), kept in the ledger (ADR-005 §7, ADR-011, ADR-016).
//!
//! - `GET|POST /teams`, `PATCH /teams/{id}`: a team owns CIs and services.
//! - `PUT|DELETE /teams/{id}/members/{person_id}`: a person joins or leaves a team. A person may
//!   be in several teams.
//! - `GET|POST /people`, `PATCH /people/{id}`: a person, entered by hand or
//!   followed from an identity source (ADR-024), whose fields nobody edits here.
//! - `GET|POST /parties`, `PATCH /parties/{id}`: carriers, maintenance vendors, resellers and
//!   makers, with a free-text support contact.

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
use super::ledger::{audit, body_object, clean_name, present, typed, NAME_MAX_CHARS};
use super::{ApiError, AppState};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(
    teams,
    add_team,
    rename_team,
    add_team_member,
    remove_team_member,
    people,
    add_person,
    update_person,
    parties,
    add_party,
    update_party
))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/teams", get(teams).post(add_team))
        .route("/teams/:id", patch(rename_team))
        .route(
            "/teams/:id/members/:person_id",
            put(add_team_member).delete(remove_team_member),
        )
        .route("/people", get(people).post(add_person))
        .route("/people/:id", patch(update_person))
        .route("/parties", get(parties).post(add_party))
        .route("/parties/:id", patch(update_party))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = TeamRecord)]
struct Team {
    id: Uuid,
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Team)]
struct TeamRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    team: Team,
    /// CIs and services this team owns.
    ci_count: i64,
    service_count: i64,
    member_count: i64,
}

#[utoipa::path(
    get, path = "/api/v1/teams", tag = "org",
    summary = "Teams",
    responses(
        (status = 200, description = "OK", body = Vec<TeamRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn teams(State(st): State<AppState>) -> Result<Json<Vec<TeamRow>>, ApiError> {
    let rows: Vec<TeamRow> = sqlx::query_as(
        "SELECT t.id, t.name, \
           (SELECT count(*) FROM config_items c WHERE c.owner_team_id = t.id) AS ci_count, \
           (SELECT count(*) FROM services s WHERE s.owner_team_id = t.id) AS service_count, \
           (SELECT count(*) FROM team_members m WHERE m.team_id = t.id) AS member_count \
         FROM teams t ORDER BY t.name",
    )
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct TeamBody {
    name: String,
}

#[utoipa::path(
    post, path = "/api/v1/teams", tag = "org",
    summary = "Add a team",
    request_body = TeamBody,
    responses(
        (status = 201, description = "OK", body = Team),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_team(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Team>), ApiError> {
    let f: TeamBody = typed(body_object(body)?, &["name"])?;
    let name = clean_name(&f.name, "name")?;
    let mut tx = st.pool.begin().await?;
    let team: Team =
        sqlx::query_as("INSERT INTO teams (id, name) VALUES ($1, $2) RETURNING id, name")
            .bind(Uuid::now_v7())
            .bind(&name)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "team", team.id, "create", None::<&()>, &team).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(team)))
}

#[utoipa::path(
    patch, path = "/api/v1/teams/{id}", tag = "org",
    summary = "Rename a team",
    params(("id" = Uuid, Path)),
    request_body = TeamBody,
    responses(
        (status = 200, description = "OK", body = Team),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn rename_team(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Team>, ApiError> {
    let f: TeamBody = typed(body_object(body)?, &["name"])?;
    let name = clean_name(&f.name, "name")?;
    let mut tx = st.pool.begin().await?;
    let before: Team = sqlx::query_as("SELECT id, name FROM teams WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    if before.name == name {
        return Ok(Json(before));
    }
    let after: Team = sqlx::query_as(
        "UPDATE teams SET name = $2, updated_at = now() WHERE id = $1 RETURNING id, name",
    )
    .bind(id)
    .bind(&name)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "team", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
struct Party {
    id: Uuid,
    name: String,
    /// Free text: a phone number, a URL, hours.
    support: Option<String>,
}

const PARTY_SELECT: &str = "SELECT id, name, contact->>'support' AS support FROM parties";

#[utoipa::path(
    get, path = "/api/v1/parties", tag = "org",
    summary = "Vendors, carriers and makers",
    responses(
        (status = 200, description = "OK", body = Vec<Party>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn parties(State(st): State<AppState>) -> Result<Json<Vec<Party>>, ApiError> {
    let rows: Vec<Party> = sqlx::query_as(&format!("{PARTY_SELECT} ORDER BY name"))
        .fetch_all(&st.pool)
        .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct PartyBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    support: Option<Option<String>>,
}

fn clean_support(s: Option<String>) -> Result<Option<String>, ApiError> {
    match s.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(t) if t.chars().count() > 500 => {
            Err(ApiError::invalid_field("invalid_value", "support"))
        }
        Some(t) => Ok(Some(t.to_owned())),
    }
}

#[utoipa::path(
    post, path = "/api/v1/parties", tag = "org",
    summary = "Add a vendor",
    request_body = PartyBody,
    responses(
        (status = 201, description = "OK", body = Party),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_party(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Party>), ApiError> {
    let f: PartyBody = typed(body_object(body)?, &["name", "support"])?;
    let name = clean_name(
        f.name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?,
        "name",
    )?;
    let support = clean_support(f.support.flatten())?;
    let mut tx = st.pool.begin().await?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, contact) \
         VALUES ($1, $2, jsonb_strip_nulls(jsonb_build_object('support', $3::text)))",
    )
    .bind(id)
    .bind(&name)
    .bind(&support)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    let party = Party { id, name, support };
    audit(&mut tx, "party", id, "create", None::<&()>, &party).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(party)))
}

#[utoipa::path(
    patch, path = "/api/v1/parties/{id}", tag = "org",
    summary = "Change a vendor",
    params(("id" = Uuid, Path)),
    request_body = PartyBody,
    responses(
        (status = 200, description = "OK", body = Party),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update_party(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Party>, ApiError> {
    let f: PartyBody = typed(body_object(body)?, &["name", "support"])?;
    let mut tx = st.pool.begin().await?;
    let before: Party = sqlx::query_as(&format!("{PARTY_SELECT} WHERE id = $1 FOR UPDATE"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    let name = match f.name.as_deref() {
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let support = match f.support {
        Some(s) => clean_support(s)?,
        None => before.support.clone(),
    };
    if name == before.name && support == before.support {
        return Ok(Json(before));
    }
    sqlx::query(
        "UPDATE parties SET name = $2, updated_at = now(), \
           contact = CASE WHEN $3::text IS NULL THEN contact - 'support' \
                          ELSE contact || jsonb_build_object('support', $3::text) END \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&support)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    let after = Party { id, name, support };
    audit(&mut tx, "party", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

#[utoipa::path(
    put, path = "/api/v1/teams/{id}/members/{person_id}", tag = "org",
    summary = "Put a person in a team",
    params(("id" = Uuid, Path), ("person_id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_team_member(
    State(st): State<AppState>,
    Path((id, person_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    // A team or person that does not exist is a foreign-key violation: `unknown_reference`.
    let added = sqlx::query(
        "INSERT INTO team_members (team_id, person_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(person_id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::from_write)?
    .rows_affected();
    if added == 1 {
        let entry = json!({ "team_id": id, "person_id": person_id });
        audit(&mut tx, "team_member", id, "create", None::<&()>, &entry).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete, path = "/api/v1/teams/{id}/members/{person_id}", tag = "org",
    summary = "Take a person out of a team",
    params(("id" = Uuid, Path), ("person_id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn remove_team_member(
    State(st): State<AppState>,
    Path((id, person_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let gone = sqlx::query("DELETE FROM team_members WHERE team_id = $1 AND person_id = $2")
        .bind(id)
        .bind(person_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if gone == 1 {
        let entry = json!({ "team_id": id, "person_id": person_id });
        audit(
            &mut tx,
            "team_member",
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

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = PersonRecord)]
struct Person {
    id: Uuid,
    /// In English; `name_local` is the same name in the local language (ADR-015's switch).
    name: String,
    name_local: Option<String>,
    email: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Person)]
struct PersonRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    person: Person,
    /// The teams this person is in.
    team_ids: Vec<Uuid>,
    /// The identity source that fills name and address, if one does (ADR-024).
    #[sqlx(skip)]
    source: Option<super::owned::SourceRef>,
}

const PERSON_SELECT: &str = "SELECT id, name, name_local, email FROM people";

#[utoipa::path(
    get, path = "/api/v1/people", tag = "org",
    summary = "People",
    responses(
        (status = 200, description = "OK", body = Vec<PersonRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn people(State(st): State<AppState>) -> Result<Json<Vec<PersonRow>>, ApiError> {
    let mut rows: Vec<PersonRow> = sqlx::query_as(
        "SELECT p.id, p.name, p.name_local, p.email, \
           COALESCE(array_agg(m.team_id ORDER BY m.team_id) FILTER (WHERE m.team_id IS NOT NULL), \
                    '{}') AS team_ids \
         FROM people p LEFT JOIN team_members m ON m.person_id = p.id \
         GROUP BY p.id ORDER BY p.name, p.id",
    )
    .fetch_all(&st.pool)
    .await?;
    let mut sources = super::owned::sources_of(&st.pool, super::owned::PERSON).await?;
    for r in &mut rows {
        r.source = sources.remove(&r.person.id);
    }
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct PersonBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    name_local: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    email: Option<Option<String>>,
}

const PERSON_KEYS: &[&str] = &["name", "name_local", "email"];

/// A local name: one line of at most `NAME_MAX_CHARS` characters; blank is none.
fn clean_local_name(raw: Option<String>) -> Result<Option<String>, ApiError> {
    match raw.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(t) if t.chars().count() > NAME_MAX_CHARS || t.contains(['\n', '\r']) => {
            Err(ApiError::invalid_field("invalid_value", "name_local"))
        }
        Some(t) => Ok(Some(t.to_owned())),
    }
}

/// An address with one `@`, something on each side, and no white space; blank is none. Its case
/// is kept as given; uniqueness ignores it.
fn clean_email(raw: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(t) = raw.as_deref().map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let shaped = match t.split_once('@') {
        Some((local, domain)) => !local.is_empty() && !domain.is_empty() && !domain.contains('@'),
        None => false,
    };
    if !shaped || t.chars().count() > 254 || t.chars().any(char::is_whitespace) {
        return Err(ApiError::invalid_field("invalid_value", "email"));
    }
    Ok(Some(t.to_owned()))
}

#[utoipa::path(
    post, path = "/api/v1/people", tag = "org",
    summary = "Add a person",
    request_body = PersonBody,
    responses(
        (status = 201, description = "OK", body = Person),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_person(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Person>), ApiError> {
    let f: PersonBody = typed(body_object(body)?, PERSON_KEYS)?;
    let name = clean_name(
        f.name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?,
        "name",
    )?;
    let person = Person {
        id: Uuid::now_v7(),
        name,
        name_local: clean_local_name(f.name_local.flatten())?,
        email: clean_email(f.email.flatten())?,
    };
    let mut tx = st.pool.begin().await?;
    sqlx::query("INSERT INTO people (id, name, name_local, email) VALUES ($1, $2, $3, $4)")
        .bind(person.id)
        .bind(&person.name)
        .bind(&person.name_local)
        .bind(&person.email)
        .execute(&mut *tx)
        .await
        .map_err(|e| ApiError::from_write_unique(e, "email"))?;
    audit(&mut tx, "person", person.id, "create", None::<&()>, &person).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(person)))
}

#[utoipa::path(
    patch, path = "/api/v1/people/{id}", tag = "org",
    summary = "Change a person",
    params(("id" = Uuid, Path)),
    request_body = PersonBody,
    responses(
        (status = 200, description = "OK", body = Person),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update_person(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Person>, ApiError> {
    let f: PersonBody = typed(body_object(body)?, PERSON_KEYS)?;
    let mut tx = st.pool.begin().await?;
    let before: Person = sqlx::query_as(&format!("{PERSON_SELECT} WHERE id = $1 FOR UPDATE"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    let after = Person {
        id,
        name: match f.name.as_deref() {
            Some(n) => clean_name(n, "name")?,
            None => before.name.clone(),
        },
        name_local: match f.name_local {
            Some(v) => clean_local_name(v)?,
            None => before.name_local.clone(),
        },
        email: match f.email {
            Some(v) => clean_email(v)?,
            None => before.email.clone(),
        },
    };
    if after == before {
        return Ok(Json(before));
    }
    // Name and address are the identity source's while it sends this person (ADR-003).
    if super::owned::is_owned(&mut *tx, super::owned::PERSON, id).await? {
        if after.name != before.name {
            return Err(super::owned::refused("name"));
        }
        if after.email != before.email {
            return Err(super::owned::refused("email"));
        }
    }
    sqlx::query(
        "UPDATE people SET name = $2, name_local = $3, email = $4, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&after.name)
    .bind(&after.name_local)
    .bind(&after.email)
    .execute(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "email"))?;
    audit(&mut tx, "person", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(r: Result<Option<String>, ApiError>) -> Option<String> {
        match r {
            Err(ApiError::Invalid { field, .. }) => field,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn an_email_has_one_at_and_no_spaces() {
        assert_eq!(
            clean_email(Some(" Pat@Example.com ".into())).unwrap(),
            Some("Pat@Example.com".into())
        );
        assert_eq!(clean_email(Some("  ".into())).unwrap(), None);
        assert_eq!(clean_email(None).unwrap(), None);
        for bad in [
            "pat",
            "@example.com",
            "pat@",
            "pat@a@b",
            "pat smith@example.com",
        ] {
            assert_eq!(
                field(clean_email(Some(bad.into()))).as_deref(),
                Some("email"),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_local_name_is_one_short_line() {
        assert_eq!(
            clean_local_name(Some(" 山田 ".into())).unwrap(),
            Some("山田".into())
        );
        assert_eq!(
            field(clean_local_name(Some("a\nb".into()))).as_deref(),
            Some("name_local")
        );
        assert!(clean_local_name(Some("x".repeat(201))).is_err());
    }
}
