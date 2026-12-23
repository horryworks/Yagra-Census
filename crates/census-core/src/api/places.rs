// SPDX-License-Identifier: AGPL-3.0-only
//! Places, shown as Sites (ADR-005 §6, ADR-011, ADR-013): the tree Region → Country → State →
//! Site → Building → Room, the other names a place goes by, and the racks in it. All ledger;
//! every write is audited. A country or state is chosen by its ISO 3166 code from the bundled
//! list; its name comes from that list and a person does not change it.
//!
//! - `GET /places` the whole tree, flat, with how many CIs sit directly in each place.
//! - `POST /places`, `PATCH /places/{id}` name, parent, a local name, and a site's site code
//!   (ADR-014) and location: time zone, position, postal code, address (ADR-015). Cloud regions and zones come from
//!   observations, so a person may not create those levels.
//! - `DELETE /places/{id}` removes an empty place: nothing under it, and no rack, CI or prefix in it.
//!   Its aliases go with it. An observed cloud place is not removed by a person.
//! - `GET|POST /places/{id}/aliases`, `DELETE /place-aliases/{id}`.
//! - `GET /racks`, `POST /racks`, `DELETE /racks/{id}` for a rack with nothing in it.
//! - `GET /geo/countries`, `GET /geo/countries/{code}/states`, `GET /geo/time-zones`: the lists
//!   to choose from.

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{delete, get},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit, body_object, clean_name, lock_tree, present, typed};
use super::owned::{self, SourceRef};
use super::{ApiError, AppState};
use crate::domain::PlaceStatus;
use crate::geo::{country_of_state, geo, Entry};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(
    list,
    create,
    update,
    remove_place,
    aliases,
    add_alias,
    remove_alias,
    racks,
    add_rack,
    remove_rack,
    countries,
    states,
    time_zones
))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/places", get(list).post(create))
        .route(
            "/places/:id",
            axum::routing::patch(update).delete(remove_place),
        )
        .route("/places/:id/aliases", get(aliases).post(add_alias))
        .route("/place-aliases/:id", delete(remove_alias))
        .route("/racks", get(racks).post(add_rack))
        .route("/racks/:id", delete(remove_rack))
        .route("/geo/countries", get(countries))
        .route("/geo/countries/:code/states", get(states))
        .route("/geo/time-zones", get(time_zones))
}

#[utoipa::path(
    get, path = "/api/v1/geo/countries", tag = "places",
    summary = "Countries to choose from (ISO 3166-1)",
    responses(
        (status = 200, description = "OK", body = Vec<Entry>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn countries() -> Json<&'static [Entry]> {
    Json(&geo().countries)
}

#[utoipa::path(
    get, path = "/api/v1/geo/time-zones", tag = "places",
    summary = "Time zones to choose from (IANA)",
    responses(
        (status = 200, description = "OK", body = Vec<crate::geo::TimeZone>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn time_zones() -> Json<&'static [crate::geo::TimeZone]> {
    Json(&geo().time_zones)
}

#[utoipa::path(
    get, path = "/api/v1/geo/countries/{code}/states", tag = "places",
    summary = "The states of a country (ISO 3166-2)",
    params(("code" = String, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<Entry>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn states(Path(code): Path<String>) -> Result<Json<&'static [Entry]>, ApiError> {
    if geo().country(&code).is_none() {
        return Err(ApiError::NotFound);
    }
    Ok(Json(geo().states_of(&code)))
}

/// The levels a person may create, and which level each may sit under (`None` = top level).
/// Cloud levels are observed (ADR-002) and are not listed. A state may be skipped: a site sits
/// under its state or straight under its country (ADR-013).
const LEVELS: [(&str, &[Option<&str>]); 6] = [
    ("region", &[None]),
    ("country", &[Some("region")]),
    ("state", &[Some("country")]),
    ("site", &[Some("country"), Some("state")]),
    ("building", &[Some("site")]),
    ("room", &[Some("building"), Some("site")]),
];

/// Whether people enter places of this level (as opposed to observing them).
fn is_entered(level: &str) -> bool {
    LEVELS.iter().any(|(l, _)| *l == level)
}

/// The levels whose place is chosen by code from the bundled list.
fn is_coded(level: &str) -> bool {
    matches!(level, "country" | "state")
}

fn parent_allowed(level: &str, parent_level: Option<&str>) -> Option<bool> {
    LEVELS
        .iter()
        .find(|(l, _)| *l == level)
        .map(|(_, parents)| parents.contains(&parent_level))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = PlaceRecord)]
struct Place {
    id: Uuid,
    parent_id: Option<Uuid>,
    level: String,
    name: String,
    /// ISO 3166 code of a country or state place; absent for every other level.
    code: Option<String>,
    /// The code a person gives a site, unique among sites whatever its case (ADR-014); absent
    /// for every other level.
    site_code: Option<String>,
    /// Whether the place is in use (ADR-019).
    status: String,
    #[serde(flatten)]
    #[sqlx(flatten)]
    details: Details,
}

/// What a person adds to a place beyond its name (ADR-015): a name in the local language (sites,
/// buildings, rooms), and where a site is. Every field is optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = PlaceDetails)]
struct Details {
    name_local: Option<String>,
    /// An IANA zone from the bundled list (`Asia/Tokyo`).
    time_zone: Option<String>,
    /// Degrees; both coordinates or neither.
    latitude: Option<f64>,
    longitude: Option<f64>,
    postal_code: Option<String>,
    /// Free text over several lines, in English and in the local language.
    address: Option<String>,
    address_local: Option<String>,
}

const PLACE_COLUMNS: &str = "id, parent_id, level, name, code, site_code, status, name_local, \
     time_zone, latitude, longitude, postal_code, address, address_local";

/// The detail keys a body may carry, for `typed`.
const DETAIL_KEYS: [&str; 7] = [
    "name_local",
    "time_zone",
    "latitude",
    "longitude",
    "postal_code",
    "address",
    "address_local",
];

/// A change to the details: each key absent (keep), `null` or empty (clear), or a value.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[schema(as = PlaceDetailsPatch)]
struct DetailsPatch {
    #[serde(default, deserialize_with = "present")]
    name_local: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    time_zone: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    latitude: Option<Option<f64>>,
    #[serde(default, deserialize_with = "present")]
    longitude: Option<Option<f64>>,
    #[serde(default, deserialize_with = "present")]
    postal_code: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    address: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    address_local: Option<Option<String>>,
}

const POSTAL_CODE_MAX_CHARS: usize = 20;
const ADDRESS_MAX_CHARS: usize = 500;

/// Text trimmed at both ends, `None` when empty; refused past `max` characters, or across lines
/// where only one line belongs.
fn clean_text(
    raw: &Option<String>,
    max: usize,
    lines: bool,
    field: &'static str,
) -> Result<Option<String>, ApiError> {
    let Some(text) = raw.as_deref().map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > max || (!lines && text.contains(['\n', '\r'])) {
        return Err(ApiError::invalid_field("invalid_value", field));
    }
    Ok(Some(text.to_owned()))
}

/// The levels that carry a local name: the ones people name themselves below the country.
fn takes_local_name(level: &str) -> bool {
    matches!(level, "site" | "building" | "room")
}

/// `before` with `patch` applied, checked for a place of `level`. A field that does not belong to
/// the level is refused only when it would hold a value.
fn apply_details(before: &Details, level: &str, patch: DetailsPatch) -> Result<Details, ApiError> {
    let site = level == "site";
    let text = |cur: &Option<String>,
                new: Option<Option<String>>,
                allowed: bool,
                max: usize,
                lines: bool,
                field: &'static str|
     -> Result<Option<String>, ApiError> {
        match new {
            None => Ok(cur.clone()),
            Some(raw) => {
                let v = clean_text(&raw, max, lines, field)?;
                if v.is_some() && !allowed {
                    return Err(ApiError::invalid_field("unknown_field", field));
                }
                Ok(v)
            }
        }
    };
    let name_local = text(
        &before.name_local,
        patch.name_local,
        takes_local_name(level),
        super::ledger::NAME_MAX_CHARS,
        false,
        "name_local",
    )?;
    let time_zone = text(
        &before.time_zone,
        patch.time_zone,
        site,
        64,
        false,
        "time_zone",
    )?;
    if let Some(z) = time_zone.as_deref() {
        if !geo().time_zone_known(z) {
            return Err(ApiError::invalid_field("invalid_value", "time_zone"));
        }
    }
    let postal_code = text(
        &before.postal_code,
        patch.postal_code,
        site,
        POSTAL_CODE_MAX_CHARS,
        false,
        "postal_code",
    )?;
    let address = text(
        &before.address,
        patch.address,
        site,
        ADDRESS_MAX_CHARS,
        true,
        "address",
    )?;
    let address_local = text(
        &before.address_local,
        patch.address_local,
        site,
        ADDRESS_MAX_CHARS,
        true,
        "address_local",
    )?;
    let coord = |cur: Option<f64>, new: Option<Option<f64>>, limit: f64, field: &'static str| {
        let v = new.unwrap_or(cur);
        match v {
            Some(x) if !x.is_finite() || x.abs() > limit => {
                Err(ApiError::invalid_field("invalid_value", field))
            }
            Some(_) if !site => Err(ApiError::invalid_field("unknown_field", field)),
            _ => Ok(v),
        }
    };
    let latitude = coord(before.latitude, patch.latitude, 90.0, "latitude")?;
    let longitude = coord(before.longitude, patch.longitude, 180.0, "longitude")?;
    // A position is both coordinates; the one missing is named.
    match (latitude, longitude) {
        (Some(_), None) => return Err(ApiError::invalid_field("required", "longitude")),
        (None, Some(_)) => return Err(ApiError::invalid_field("required", "latitude")),
        _ => {}
    }
    Ok(Details {
        name_local,
        time_zone,
        latitude,
        longitude,
        postal_code,
        address,
        address_local,
    })
}

const SITE_CODE_MAX_CHARS: usize = 32;

/// A trimmed site code of letters, digits, `-`, `_` and `.`; `None` for an empty one (no code).
pub(crate) fn clean_site_code(raw: &str) -> Result<Option<String>, ApiError> {
    let code = raw.trim();
    if code.is_empty() {
        return Ok(None);
    }
    let fits = code.chars().count() <= SITE_CODE_MAX_CHARS
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !fits {
        return Err(ApiError::invalid_field("invalid_value", "site_code"));
    }
    Ok(Some(code.to_owned()))
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Place)]
struct PlaceRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    place: Place,
    ci_count: i64,
    /// The source that fills the place, if one does (ADR-019).
    #[sqlx(skip)]
    source: Option<SourceRef>,
    /// A coded place's name in other languages, from the bundled list (`{"ja": "東京都"}`).
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    names: Option<std::collections::BTreeMap<&'static str, String>>,
}

#[utoipa::path(
    get, path = "/api/v1/places", tag = "places",
    summary = "The whole tree of places, flat",
    responses(
        (status = 200, description = "OK", body = Vec<PlaceRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn list(State(st): State<AppState>) -> Result<Json<Vec<PlaceRow>>, ApiError> {
    let rows: Vec<PlaceRow> = sqlx::query_as(&format!(
        "SELECT {PLACE_COLUMNS}, \
               (SELECT count(*) FROM config_items c WHERE c.place_id = p.id) AS ci_count \
             FROM places p ORDER BY p.name"
    ))
    .fetch_all(&st.pool)
    .await?;
    let mut sources = owned::sources_of(&st.pool, owned::PLACE).await?;
    let rows = rows
        .into_iter()
        .map(|mut r| {
            r.source = sources.remove(&r.place.id);
            r.names = r
                .place
                .code
                .as_deref()
                .and_then(|c| geo().names(c))
                .map(|e| {
                    let mut m = std::collections::BTreeMap::new();
                    if let Some(ja) = &e.ja {
                        m.insert("ja", ja.clone());
                    }
                    m
                });
            r
        })
        .collect();
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct NewPlace {
    level: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    site_code: Option<String>,
    #[serde(default)]
    parent_id: Option<Uuid>,
    #[serde(default)]
    status: Option<String>,
    #[serde(flatten)]
    details: DetailsPatch,
}

/// A status from the list, or `invalid_value` on `status`.
fn clean_status(raw: &str) -> Result<String, ApiError> {
    PlaceStatus::parse(raw)
        .map(|s| s.as_str().to_owned())
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "status"))
}

/// The parent's level and code (`None` at the top level).
type ParentInfo = Option<(String, Option<String>)>;

async fn parent_info(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    parent: Option<Uuid>,
) -> Result<ParentInfo, ApiError> {
    match parent {
        None => Ok(None),
        Some(p) => {
            let row: Option<(String, Option<String>)> =
                sqlx::query_as("SELECT level, code FROM places WHERE id = $1")
                    .bind(p)
                    .fetch_optional(&mut **tx)
                    .await?;
            row.map(Some)
                .ok_or_else(|| ApiError::invalid("unknown_reference"))
        }
    }
}

/// A state belongs under its own country: `JP-13` only under `JP`.
fn state_fits(state_code: &str, parent: &ParentInfo) -> bool {
    matches!(parent, Some((_, Some(cc))) if country_of_state(state_code) == Some(cc.as_str()))
}

#[utoipa::path(
    post, path = "/api/v1/places", tag = "places",
    summary = "Add a place",
    request_body = NewPlace,
    responses(
        (status = 201, description = "OK", body = Place),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn create(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Place>), ApiError> {
    let keys = [
        ["level", "name", "code", "site_code", "parent_id", "status"].as_slice(),
        &DETAIL_KEYS,
    ]
    .concat();
    let f: NewPlace = typed(body_object(body)?, &keys)?;
    let mut tx = st.pool.begin().await?;
    let parent = parent_info(&mut tx, f.parent_id).await?;
    match parent_allowed(&f.level, parent.as_ref().map(|(l, _)| l.as_str())) {
        None => return Err(ApiError::invalid_field("invalid_value", "level")),
        Some(false) => return Err(ApiError::invalid_field("invalid_value", "parent_id")),
        Some(true) => {}
    }
    // A country or state is named by the list; every other place by the person.
    let (name, code) = if is_coded(&f.level) {
        let code = f
            .code
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "code"))?;
        let entry = if f.level == "country" {
            geo().country(code)
        } else {
            geo().state(code).filter(|_| state_fits(code, &parent))
        }
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "code"))?;
        (entry.en.clone(), Some(entry.code.clone()))
    } else {
        if f.code.is_some() {
            return Err(ApiError::invalid_field("unknown_field", "code"));
        }
        let name = f
            .name
            .as_deref()
            .ok_or_else(|| ApiError::invalid_field("required", "name"))?;
        (clean_name(name, "name")?, None)
    };
    // Only a site carries a site code.
    let site_code = match f.site_code.as_deref() {
        Some(_) if f.level != "site" => {
            return Err(ApiError::invalid_field("unknown_field", "site_code"))
        }
        Some(raw) => clean_site_code(raw)?,
        None => None,
    };
    let details = apply_details(&Details::default(), &f.level, f.details)?;
    let status = match f.status.as_deref() {
        Some(raw) => clean_status(raw)?,
        None => PlaceStatus::Active.as_str().to_owned(),
    };
    // The one unique column this write can collide on.
    let unique_field = if code.is_some() { "code" } else { "site_code" };
    let place: Place = sqlx::query_as(&format!(
        "INSERT INTO places (id, parent_id, level, name, code, site_code, name_local, time_zone, \
           latitude, longitude, postal_code, address, address_local, status) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) \
         RETURNING {PLACE_COLUMNS}"
    ))
    .bind(Uuid::now_v7())
    .bind(f.parent_id)
    .bind(&f.level)
    .bind(&name)
    .bind(&code)
    .bind(&site_code)
    .bind(&details.name_local)
    .bind(&details.time_zone)
    .bind(details.latitude)
    .bind(details.longitude)
    .bind(&details.postal_code)
    .bind(&details.address)
    .bind(&details.address_local)
    .bind(&status)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, unique_field))?;
    audit(&mut tx, "place", place.id, "create", None::<&()>, &place).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(place)))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct PlacePatch {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    parent_id: Option<Option<Uuid>>,
    /// A string sets the site code; `null` or an empty string clears it.
    #[serde(default, deserialize_with = "present")]
    site_code: Option<Option<String>>,
    #[serde(default)]
    status: Option<String>,
    #[serde(flatten)]
    details: DetailsPatch,
}

#[utoipa::path(
    patch, path = "/api/v1/places/{id}", tag = "places",
    summary = "Change a place",
    params(("id" = Uuid, Path)),
    request_body = PlacePatch,
    responses(
        (status = 200, description = "OK", body = Place),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Place>, ApiError> {
    let keys = [
        ["name", "parent_id", "site_code", "status"].as_slice(),
        &DETAIL_KEYS,
    ]
    .concat();
    let f: PlacePatch = typed(body_object(body)?, &keys)?;
    let mut tx = st.pool.begin().await?;
    lock_tree(&mut tx, "places").await?;
    let before: Place = sqlx::query_as(&format!(
        "SELECT {PLACE_COLUMNS} FROM places WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    // A cloud region or zone is observed (ADR-002/003): its name and place in the tree come from
    // the source, and a person changes neither.
    if !is_entered(&before.level) {
        return Err(ApiError::invalid_field("place_is_observed", "id"));
    }
    // A country's or state's name is the list's (ADR-013).
    let name = match f.name.as_deref() {
        Some(n) if is_coded(&before.level) && n.trim() != before.name => {
            return Err(ApiError::invalid_field("field_not_writable", "name"))
        }
        Some(n) => clean_name(n, "name")?,
        None => before.name.clone(),
    };
    let site_code = match f.site_code {
        None => before.site_code.clone(),
        Some(raw) => {
            let code = raw.as_deref().map(clean_site_code).transpose()?.flatten();
            if code.is_some() && before.level != "site" {
                return Err(ApiError::invalid_field("unknown_field", "site_code"));
            }
            code
        }
    };
    let details = apply_details(&before.details, &before.level, f.details)?;
    let status = match f.status.as_deref() {
        Some(raw) => clean_status(raw)?,
        None => before.status.clone(),
    };
    // A source that fills the place owns these; the rest stay the ledger's (ADR-019).
    if owned::is_owned(&mut *tx, owned::PLACE, id).await? {
        let changed = [
            ("name", name != before.name),
            ("time_zone", details.time_zone != before.details.time_zone),
            ("latitude", details.latitude != before.details.latitude),
            ("longitude", details.longitude != before.details.longitude),
            ("address", details.address != before.details.address),
            ("status", status != before.status),
        ];
        if let Some((field, _)) = changed.into_iter().find(|(_, c)| *c) {
            return Err(owned::refused(field));
        }
    }
    let parent = f.parent_id.unwrap_or(before.parent_id);
    if parent != before.parent_id {
        if parent == Some(id) {
            return Err(ApiError::invalid_field("invalid_value", "parent_id"));
        }
        // A place may not move under one of its own descendants.
        let loops: bool = sqlx::query_scalar(
            "WITH RECURSIVE down(id) AS (SELECT $1::uuid UNION \
               SELECT p.id FROM places p JOIN down d ON p.parent_id = d.id) \
             SELECT EXISTS (SELECT 1 FROM down WHERE id = $2)",
        )
        .bind(id)
        .bind(parent)
        .fetch_one(&mut *tx)
        .await?;
        let pinfo = parent_info(&mut tx, parent).await?;
        // A state moves only between places of its own country.
        let fits = match (before.level.as_str(), before.code.as_deref()) {
            ("state", Some(code)) => state_fits(code, &pinfo),
            _ => true,
        };
        let allowed = parent_allowed(&before.level, pinfo.as_ref().map(|(l, _)| l.as_str()));
        if loops || !fits || allowed != Some(true) {
            return Err(ApiError::invalid_field("invalid_value", "parent_id"));
        }
    }
    if name == before.name
        && parent == before.parent_id
        && site_code == before.site_code
        && status == before.status
        && details == before.details
    {
        return Ok(Json(before));
    }
    let after: Place = sqlx::query_as(&format!(
        "UPDATE places SET name = $2, parent_id = $3, site_code = $4, name_local = $5, \
           time_zone = $6, latitude = $7, longitude = $8, postal_code = $9, address = $10, \
           address_local = $11, status = $12, updated_at = now() \
         WHERE id = $1 \
         RETURNING {PLACE_COLUMNS}"
    ))
    .bind(id)
    .bind(&name)
    .bind(parent)
    .bind(&site_code)
    .bind(&details.name_local)
    .bind(&details.time_zone)
    .bind(details.latitude)
    .bind(details.longitude)
    .bind(&details.postal_code)
    .bind(&details.address)
    .bind(&details.address_local)
    .bind(&status)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "site_code"))?;
    audit(&mut tx, "place", id, "update", Some(&before), &after).await?;
    tx.commit().await?;
    Ok(Json(after))
}

/// Removes an empty place. What still sits in it is named in `field` (`children`, `racks`,
/// `cis`, `prefixes`), so the screen can say what to move first; nothing is moved or removed for the person.
#[utoipa::path(
    delete, path = "/api/v1/places/{id}", tag = "places",
    summary = "Remove an empty place",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn remove_place(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    lock_tree(&mut tx, "places").await?;
    let before: Place = sqlx::query_as(&format!(
        "SELECT {PLACE_COLUMNS} FROM places WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    if !is_entered(&before.level) {
        return Err(ApiError::invalid_field("place_is_observed", "id"));
    }
    if owned::is_owned(&mut *tx, owned::PLACE, id).await? {
        return Err(owned::refused("id"));
    }
    let (children, racks, cis, prefixes): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM places WHERE parent_id = $1), \
                (SELECT count(*) FROM racks WHERE place_id = $1), \
                (SELECT count(*) FROM config_items WHERE place_id = $1), \
                (SELECT count(*) FROM prefixes WHERE site_id = $1)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    for (count, what) in [
        (children, "children"),
        (racks, "racks"),
        (cis, "cis"),
        (prefixes, "prefixes"),
    ] {
        if count > 0 {
            return Err(ApiError::invalid_field("place_not_empty", what));
        }
    }
    let aliases: Vec<String> =
        sqlx::query_scalar("SELECT alias FROM place_aliases WHERE place_id = $1 ORDER BY alias")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
    // A link its source no longer sends goes with it.
    sqlx::query("DELETE FROM record_links WHERE entity = $1 AND entity_id = $2")
        .bind(owned::PLACE)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    // The aliases go with the place (ON DELETE CASCADE); the audit entry keeps them.
    sqlx::query("DELETE FROM places WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::from_write)?;
    let gone = serde_json::json!({ "place": before, "aliases": aliases });
    audit(&mut tx, "place", id, "delete", Some(&gone), &Value::Null).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The folded form an alias is compared on: case and runs of whitespace do not matter.
pub(crate) fn match_key(alias: &str) -> String {
    alias
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = PlaceAlias)]
struct Alias {
    id: Uuid,
    place_id: Uuid,
    alias: String,
}

#[utoipa::path(
    get, path = "/api/v1/places/{id}/aliases", tag = "places",
    summary = "The other names of a place",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "OK", body = Vec<Alias>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn aliases(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Alias>>, ApiError> {
    let rows: Vec<Alias> = sqlx::query_as(
        "SELECT id, place_id, alias FROM place_aliases WHERE place_id = $1 ORDER BY alias",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[schema(as = NewPlaceAlias)]
struct NewAlias {
    alias: String,
}

#[utoipa::path(
    post, path = "/api/v1/places/{id}/aliases", tag = "places",
    summary = "Add another name",
    params(("id" = Uuid, Path)),
    request_body = NewAlias,
    responses(
        (status = 201, description = "OK", body = Alias),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_alias(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Alias>), ApiError> {
    let f: NewAlias = typed(body_object(body)?, &["alias"])?;
    let alias = clean_name(&f.alias, "alias")?;
    let mut tx = st.pool.begin().await?;
    let row: Alias = sqlx::query_as(
        "INSERT INTO place_aliases (id, place_id, alias, match_key) VALUES ($1, $2, $3, $4) \
         RETURNING id, place_id, alias",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(&alias)
    .bind(match_key(&alias))
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "alias"))?;
    audit(&mut tx, "place_alias", row.id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[utoipa::path(
    delete, path = "/api/v1/place-aliases/{id}", tag = "places",
    summary = "Remove another name",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn remove_alias(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let gone: Alias =
        sqlx::query_as("DELETE FROM place_aliases WHERE id = $1 RETURNING id, place_id, alias")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    audit(
        &mut tx,
        "place_alias",
        id,
        "delete",
        Some(&gone),
        &Value::Null,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
struct Rack {
    id: Uuid,
    place_id: Uuid,
    name: String,
}

#[utoipa::path(
    get, path = "/api/v1/racks", tag = "places",
    summary = "Racks",
    responses(
        (status = 200, description = "OK", body = Vec<Rack>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn racks(State(st): State<AppState>) -> Result<Json<Vec<Rack>>, ApiError> {
    let rows: Vec<Rack> = sqlx::query_as("SELECT id, place_id, name FROM racks ORDER BY name")
        .fetch_all(&st.pool)
        .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct NewRack {
    place_id: Uuid,
    name: String,
}

#[utoipa::path(
    post, path = "/api/v1/racks", tag = "places",
    summary = "Add a rack",
    request_body = NewRack,
    responses(
        (status = 201, description = "OK", body = Rack),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_rack(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Rack>), ApiError> {
    let f: NewRack = typed(body_object(body)?, &["place_id", "name"])?;
    let name = clean_name(&f.name, "name")?;
    let mut tx = st.pool.begin().await?;
    // Racks stand in rooms and buildings people enter, never in an observed cloud zone.
    let level: Option<String> = sqlx::query_scalar("SELECT level FROM places WHERE id = $1")
        .bind(f.place_id)
        .fetch_optional(&mut *tx)
        .await?;
    match level.as_deref() {
        None => return Err(ApiError::invalid("unknown_reference")),
        Some(l) if !is_entered(l) => {
            return Err(ApiError::invalid_field("place_is_observed", "place_id"))
        }
        Some(_) => {}
    }
    let row: Rack = sqlx::query_as(
        "INSERT INTO racks (id, place_id, name) VALUES ($1, $2, $3) RETURNING id, place_id, name",
    )
    .bind(Uuid::now_v7())
    .bind(f.place_id)
    .bind(&name)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "name"))?;
    audit(&mut tx, "rack", row.id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[utoipa::path(
    delete, path = "/api/v1/racks/{id}", tag = "places",
    summary = "Remove an empty rack",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn remove_rack(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    let gone: Rack =
        sqlx::query_as("SELECT id, place_id, name FROM racks WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM network_devices WHERE rack_id = $1) \
             OR EXISTS (SELECT 1 FROM servers WHERE rack_id = $1)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if used {
        return Err(ApiError::invalid_field("rack_not_empty", "cis"));
    }
    sqlx::query("DELETE FROM racks WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::from_write)?;
    audit(&mut tx, "rack", id, "delete", Some(&gone), &Value::Null).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_nest_only_where_the_tree_allows() {
        assert_eq!(parent_allowed("region", None), Some(true));
        assert_eq!(parent_allowed("country", Some("region")), Some(true));
        assert_eq!(parent_allowed("site", Some("state")), Some(true));
        // The state level may be skipped, but a site no longer sits straight under a region.
        assert_eq!(parent_allowed("site", Some("country")), Some(true));
        assert_eq!(parent_allowed("site", Some("region")), Some(false));
        assert_eq!(parent_allowed("building", None), Some(false));
        assert_eq!(parent_allowed("room", Some("building")), Some(true));
        // Cloud levels are observed, never entered.
        assert_eq!(parent_allowed("cloud_region", None), None);
    }

    #[test]
    fn a_site_code_is_short_and_plain() {
        assert_eq!(
            clean_site_code("  TYO-01 ").unwrap(),
            Some("TYO-01".to_owned())
        );
        assert_eq!(clean_site_code("   ").unwrap(), None);
        assert!(clean_site_code("TYO 01").is_err());
        assert!(clean_site_code("東京").is_err());
        assert!(clean_site_code(&"A".repeat(33)).is_err());
        assert!(clean_site_code(&"A".repeat(32)).is_ok());
    }

    #[test]
    fn details_belong_to_their_level_and_hold_their_shape() {
        let patch = |v: serde_json::Value| -> DetailsPatch { serde_json::from_value(v).unwrap() };
        let site = apply_details(
            &Details::default(),
            "site",
            patch(serde_json::json!({
                "name_local": " 東京本社 ", "time_zone": "Asia/Tokyo",
                "latitude": 35.68, "longitude": 139.76,
                "address": "1-2-3 Example\nChiyoda-ku", "postal_code": "100-0001"
            })),
        )
        .unwrap();
        assert_eq!(site.name_local.as_deref(), Some("東京本社"));
        assert_eq!(site.address.as_deref(), Some("1-2-3 Example\nChiyoda-ku"));
        // Absent keeps, null or empty clears.
        let kept = apply_details(&site, "site", patch(serde_json::json!({"address": ""}))).unwrap();
        assert_eq!(kept.address, None);
        assert_eq!(kept.time_zone.as_deref(), Some("Asia/Tokyo"));

        let err = |level: &str, v: serde_json::Value| match apply_details(
            &Details::default(),
            level,
            patch(v),
        ) {
            Err(ApiError::Invalid { field, .. }) => field.unwrap_or_default(),
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert_eq!(
            err("site", serde_json::json!({"time_zone": "Mars/Olympus"})),
            "time_zone"
        );
        assert_eq!(
            err(
                "site",
                serde_json::json!({"latitude": 91.0, "longitude": 0.0})
            ),
            "latitude"
        );
        assert_eq!(
            err("site", serde_json::json!({"latitude": 35.0})),
            "longitude"
        );
        assert_eq!(
            err("site", serde_json::json!({"postal_code": "100\n1"})),
            "postal_code"
        );
        // A building has a local name but no address; a region has neither.
        assert!(apply_details(
            &Details::default(),
            "building",
            patch(serde_json::json!({"name_local": "本館"}))
        )
        .is_ok());
        assert_eq!(
            err("building", serde_json::json!({"address": "x"})),
            "address"
        );
        assert_eq!(
            err("region", serde_json::json!({"name_local": "x"})),
            "name_local"
        );
    }

    #[test]
    fn an_alias_matches_whatever_its_case_and_spacing() {
        assert_eq!(match_key("  Tokyo   HQ "), "tokyo hq");
        assert_eq!(match_key("TOKYO HQ"), match_key("tokyo hq"));
    }
}
