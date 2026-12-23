// SPDX-License-Identifier: AGPL-3.0-only
//! IPAM, first slice (ADR-019): prefixes and IP addresses, IPv4 and IPv6. All ledger; every write
//! is audited. People enter them, or a source fills them; a record a source still sends is the
//! source's, and a person neither changes nor deletes it.
//!
//! A prefix's parent and an address's prefix are not stored: they are the prefixes that hold
//! them, worked out on read (the screen draws the tree from `GET /prefixes`).
//!
//! - `GET /prefixes` every prefix, with its site, its source, and how many addresses it holds.
//!   `?status=` keeps one status (`active` for a tool that wants the ranges in use).
//! - `POST /prefixes`, `PATCH|DELETE /prefixes/{id}`.
//! - `GET /ip-addresses?within=<cidr>&vrf=<name>` the addresses a prefix holds; `?ci_id=` the
//!   addresses of one CI; at most `limit` (1000, up to 5000) from `offset`.
//! - `POST /ip-addresses`, `PATCH|DELETE /ip-addresses/{id}`.

use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::StatusCode,
    routing::{get, patch},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::error::ErrorBody;
use super::ledger::{audit, body_object, no_nul, present, typed};
use super::owned::{self, SourceRef};
use super::{ApiError, AppState};
use crate::domain::{AddressStatus, PrefixStatus};
use crate::net::{parse_address, parse_cidr};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(
    prefixes,
    add_prefix,
    update_prefix,
    remove_prefix,
    addresses,
    add_address,
    update_address,
    remove_address
))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/prefixes", get(prefixes).post(add_prefix))
        .route("/prefixes/:id", patch(update_prefix).delete(remove_prefix))
        .route("/ip-addresses", get(addresses).post(add_address))
        .route(
            "/ip-addresses/:id",
            patch(update_address).delete(remove_address),
        )
}

const VRF_MAX_CHARS: usize = 64;
const DESCRIPTION_MAX_CHARS: usize = 500;
const DNS_NAME_MAX_CHARS: usize = 255;

/// One line of text, trimmed; `None` when empty; refused past `max` characters.
fn one_line(
    raw: Option<&str>,
    max: usize,
    field: &'static str,
) -> Result<Option<String>, ApiError> {
    let Some(t) = raw.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if t.chars().count() > max || t.contains(['\n', '\r']) {
        return Err(ApiError::invalid_field("invalid_value", field));
    }
    Ok(Some(t.to_owned()))
}

/// A DNS name: letters, digits, `-`, `_`, `.` and `*`, no spaces.
fn clean_dns_name(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let name = one_line(raw, DNS_NAME_MAX_CHARS, "dns_name")?;
    if let Some(n) = &name {
        if !n
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '*'))
        {
            return Err(ApiError::invalid_field("invalid_value", "dns_name"));
        }
    }
    Ok(name)
}

/// The site a prefix belongs to must be a place of the site level.
async fn check_site(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    site: Option<Uuid>,
) -> Result<(), ApiError> {
    let Some(site) = site else { return Ok(()) };
    let level: Option<String> = sqlx::query_scalar("SELECT level FROM places WHERE id = $1")
        .bind(site)
        .fetch_optional(&mut **tx)
        .await?;
    match level.as_deref() {
        None => Err(ApiError::invalid("unknown_reference")),
        Some("site") => Ok(()),
        Some(_) => Err(ApiError::invalid_field("invalid_value", "site_id")),
    }
}

// ---------------------------------------------------------------------------------------------
// Prefixes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = PrefixRecord)]
struct Prefix {
    id: Uuid,
    /// `192.0.2.0/24`, `2001:db8::/32`.
    cidr: String,
    vrf: Option<String>,
    site_id: Option<Uuid>,
    status: String,
    description: Option<String>,
}

const PREFIX_COLUMNS: &str = "id, cidr::text AS cidr, vrf, site_id, status, description";

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = Prefix)]
struct PrefixRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    prefix: Prefix,
    site_name: Option<String>,
    /// Addresses in the same VRF that the prefix holds, its children's included.
    address_count: i64,
    #[sqlx(skip)]
    source: Option<SourceRef>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct PrefixQuery {
    #[serde(default)]
    status: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v1/prefixes", tag = "ipam",
    summary = "Prefixes",
    params(PrefixQuery),
    responses(
        (status = 200, description = "OK", body = Vec<PrefixRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn prefixes(
    State(st): State<AppState>,
    Query(q): Query<PrefixQuery>,
) -> Result<Json<Vec<PrefixRow>>, ApiError> {
    let status = match q.status.as_deref() {
        None | Some("") => None,
        Some(s) => Some(
            PrefixStatus::parse(s)
                .ok_or_else(|| ApiError::invalid_field("invalid_value", "status"))?
                .as_str(),
        ),
    };
    let mut rows: Vec<PrefixRow> = sqlx::query_as(
        "SELECT p.id, p.cidr::text AS cidr, p.vrf, p.site_id, p.status, p.description, \
                s.name AS site_name, \
                (SELECT count(*) FROM ip_addresses a \
                 WHERE a.address <<= p.cidr AND coalesce(a.vrf, '') = coalesce(p.vrf, '')) \
                  AS address_count \
         FROM prefixes p LEFT JOIN places s ON s.id = p.site_id \
         WHERE $1::text IS NULL OR p.status = $1 \
         ORDER BY coalesce(p.vrf, ''), family(p.cidr), p.cidr",
    )
    .bind(status)
    .fetch_all(&st.pool)
    .await?;
    let mut sources = owned::sources_of(&st.pool, owned::PREFIX).await?;
    for r in &mut rows {
        r.source = sources.remove(&r.prefix.id);
    }
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct NewPrefix {
    cidr: String,
    #[serde(default)]
    vrf: Option<String>,
    #[serde(default)]
    site_id: Option<Uuid>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

const PREFIX_KEYS: [&str; 5] = ["cidr", "vrf", "site_id", "status", "description"];

fn clean_cidr(raw: &str) -> Result<String, ApiError> {
    parse_cidr(raw).ok_or_else(|| ApiError::invalid_field("invalid_value", "cidr"))
}

fn clean_prefix_status(raw: &str) -> Result<String, ApiError> {
    PrefixStatus::parse(raw)
        .map(|s| s.as_str().to_owned())
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "status"))
}

#[utoipa::path(
    post, path = "/api/v1/prefixes", tag = "ipam",
    summary = "Add a prefix",
    request_body = NewPrefix,
    responses(
        (status = 201, description = "OK", body = Prefix),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_prefix(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Prefix>), ApiError> {
    let f: NewPrefix = typed(body_object(body)?, &PREFIX_KEYS)?;
    let cidr = clean_cidr(&f.cidr)?;
    let vrf = one_line(f.vrf.as_deref(), VRF_MAX_CHARS, "vrf")?;
    let status = match f.status.as_deref() {
        Some(raw) => clean_prefix_status(raw)?,
        None => PrefixStatus::Active.as_str().to_owned(),
    };
    let description = one_line(
        f.description.as_deref(),
        DESCRIPTION_MAX_CHARS,
        "description",
    )?;
    let mut tx = st.pool.begin().await?;
    check_site(&mut tx, f.site_id).await?;
    let row: Prefix = sqlx::query_as(&format!(
        "INSERT INTO prefixes (id, cidr, vrf, site_id, status, description) \
         VALUES ($1, $2::cidr, $3, $4, $5, $6) RETURNING {PREFIX_COLUMNS}"
    ))
    .bind(Uuid::now_v7())
    .bind(&cidr)
    .bind(&vrf)
    .bind(f.site_id)
    .bind(&status)
    .bind(&description)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "cidr"))?;
    audit(&mut tx, "prefix", row.id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct PrefixPatch {
    #[serde(default)]
    cidr: Option<String>,
    #[serde(default, deserialize_with = "present")]
    vrf: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    site_id: Option<Option<Uuid>>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default, deserialize_with = "present")]
    description: Option<Option<String>>,
}

#[utoipa::path(
    patch, path = "/api/v1/prefixes/{id}", tag = "ipam",
    summary = "Change a prefix",
    params(("id" = Uuid, Path)),
    request_body = PrefixPatch,
    responses(
        (status = 200, description = "OK", body = Prefix),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update_prefix(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Prefix>, ApiError> {
    let f: PrefixPatch = typed(body_object(body)?, &PREFIX_KEYS)?;
    let mut tx = st.pool.begin().await?;
    let before: Prefix = sqlx::query_as(&format!(
        "SELECT {PREFIX_COLUMNS} FROM prefixes WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    if owned::is_owned(&mut *tx, owned::PREFIX, id).await? {
        return Err(owned::refused("id"));
    }
    let after = Prefix {
        id,
        cidr: match f.cidr.as_deref() {
            Some(raw) => clean_cidr(raw)?,
            None => before.cidr.clone(),
        },
        vrf: match f.vrf {
            Some(raw) => one_line(raw.as_deref(), VRF_MAX_CHARS, "vrf")?,
            None => before.vrf.clone(),
        },
        site_id: f.site_id.unwrap_or(before.site_id),
        status: match f.status.as_deref() {
            Some(raw) => clean_prefix_status(raw)?,
            None => before.status.clone(),
        },
        description: match f.description {
            Some(raw) => one_line(raw.as_deref(), DESCRIPTION_MAX_CHARS, "description")?,
            None => before.description.clone(),
        },
    };
    if after == before {
        return Ok(Json(before));
    }
    check_site(&mut tx, after.site_id).await?;
    let row: Prefix = sqlx::query_as(&format!(
        "UPDATE prefixes SET cidr = $2::cidr, vrf = $3, site_id = $4, status = $5, \
           description = $6, updated_at = now() \
         WHERE id = $1 RETURNING {PREFIX_COLUMNS}"
    ))
    .bind(id)
    .bind(&after.cidr)
    .bind(&after.vrf)
    .bind(after.site_id)
    .bind(&after.status)
    .bind(&after.description)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "cidr"))?;
    audit(&mut tx, "prefix", id, "update", Some(&before), &row).await?;
    tx.commit().await?;
    Ok(Json(row))
}

#[utoipa::path(
    delete, path = "/api/v1/prefixes/{id}", tag = "ipam",
    summary = "Remove a prefix",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn remove_prefix(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    if owned::is_owned(&mut *tx, owned::PREFIX, id).await? {
        return Err(owned::refused("id"));
    }
    // The addresses it holds stay: they belong to no prefix by key, only by range.
    sqlx::query("DELETE FROM record_links WHERE entity = $1 AND entity_id = $2")
        .bind(owned::PREFIX)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let gone: Prefix = sqlx::query_as(&format!(
        "DELETE FROM prefixes WHERE id = $1 RETURNING {PREFIX_COLUMNS}"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    audit(&mut tx, "prefix", id, "delete", Some(&gone), &Value::Null).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// IP addresses
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = IpAddressRecord)]
struct Address {
    id: Uuid,
    /// The host address alone (`192.0.2.10`); `prefix_length` is its mask.
    address: String,
    prefix_length: i16,
    vrf: Option<String>,
    status: String,
    dns_name: Option<String>,
    description: Option<String>,
    ci_id: Option<Uuid>,
}

const ADDRESS_COLUMNS: &str =
    "id, host(address) AS address, prefix_length, vrf, status, dns_name, description, ci_id";

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = IpAddress)]
struct AddressRow {
    #[serde(flatten)]
    #[sqlx(flatten)]
    address: Address,
    ci_name: Option<String>,
    #[sqlx(skip)]
    source: Option<SourceRef>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct AddressQuery {
    #[serde(default)]
    within: Option<String>,
    #[serde(default)]
    vrf: Option<String>,
    #[serde(default)]
    ci_id: Option<Uuid>,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    offset: Option<i64>,
}

const LIMIT_DEFAULT: i64 = 1000;
const LIMIT_MAX: i64 = 5000;

#[utoipa::path(
    get, path = "/api/v1/ip-addresses", tag = "ipam",
    summary = "IP addresses",
    params(AddressQuery),
    responses(
        (status = 200, description = "OK", body = Vec<AddressRow>),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn addresses(
    State(st): State<AppState>,
    Query(q): Query<AddressQuery>,
) -> Result<Json<Vec<AddressRow>>, ApiError> {
    let within = match q.within.as_deref() {
        None | Some("") => None,
        Some(raw) => Some(
            parse_cidr(raw).ok_or_else(|| ApiError::invalid_field("invalid_value", "within"))?,
        ),
    };
    let limit = q.limit.unwrap_or(LIMIT_DEFAULT);
    let offset = q.offset.unwrap_or(0);
    if !(1..=LIMIT_MAX).contains(&limit) {
        return Err(ApiError::invalid_field("invalid_value", "limit"));
    }
    if offset < 0 {
        return Err(ApiError::invalid_field("invalid_value", "offset"));
    }
    no_nul(q.vrf.as_deref(), "vrf")?;
    // With `within`, the VRF is the prefix's: absent or empty is the table without a name.
    let vrf = q.vrf.as_deref().map(str::trim).unwrap_or("");
    let mut rows: Vec<AddressRow> = sqlx::query_as(
        "SELECT a.id, host(a.address) AS address, a.prefix_length, a.vrf, a.status, a.dns_name, \
                a.description, a.ci_id, c.name AS ci_name \
         FROM ip_addresses a LEFT JOIN config_items c ON c.id = a.ci_id \
         WHERE ($1::cidr IS NULL OR (a.address <<= $1::cidr AND coalesce(a.vrf, '') = $2)) \
           AND ($3::uuid IS NULL OR a.ci_id = $3) \
         ORDER BY coalesce(a.vrf, ''), a.address LIMIT $4 OFFSET $5",
    )
    .bind(&within)
    .bind(vrf)
    .bind(q.ci_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&st.pool)
    .await?;
    let mut sources = owned::sources_of(&st.pool, owned::IP_ADDRESS).await?;
    for r in &mut rows {
        r.source = sources.remove(&r.address.id);
    }
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct NewAddress {
    address: String,
    #[serde(default)]
    vrf: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    dns_name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    ci_id: Option<Uuid>,
}

const ADDRESS_KEYS: [&str; 6] = [
    "address",
    "vrf",
    "status",
    "dns_name",
    "description",
    "ci_id",
];

/// `192.0.2.10/24` or `192.0.2.10` as the host and its length.
fn clean_address(raw: &str) -> Result<(String, i16), ApiError> {
    parse_address(raw)
        .map(|(ip, len)| (ip.to_string(), i16::from(len)))
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "address"))
}

fn clean_address_status(raw: &str) -> Result<String, ApiError> {
    AddressStatus::parse(raw)
        .map(|s| s.as_str().to_owned())
        .ok_or_else(|| ApiError::invalid_field("invalid_value", "status"))
}

#[utoipa::path(
    post, path = "/api/v1/ip-addresses", tag = "ipam",
    summary = "Add an address",
    request_body = NewAddress,
    responses(
        (status = 201, description = "OK", body = Address),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn add_address(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<(StatusCode, Json<Address>), ApiError> {
    let f: NewAddress = typed(body_object(body)?, &ADDRESS_KEYS)?;
    let (address, prefix_length) = clean_address(&f.address)?;
    let vrf = one_line(f.vrf.as_deref(), VRF_MAX_CHARS, "vrf")?;
    let status = match f.status.as_deref() {
        Some(raw) => clean_address_status(raw)?,
        None => AddressStatus::Active.as_str().to_owned(),
    };
    let dns_name = clean_dns_name(f.dns_name.as_deref())?;
    let description = one_line(
        f.description.as_deref(),
        DESCRIPTION_MAX_CHARS,
        "description",
    )?;
    let mut tx = st.pool.begin().await?;
    let row: Address = sqlx::query_as(&format!(
        "INSERT INTO ip_addresses (id, address, prefix_length, vrf, status, dns_name, description, ci_id) \
         VALUES ($1, $2::inet, $3, $4, $5, $6, $7, $8) RETURNING {ADDRESS_COLUMNS}"
    ))
    .bind(Uuid::now_v7())
    .bind(&address)
    .bind(prefix_length)
    .bind(&vrf)
    .bind(&status)
    .bind(&dns_name)
    .bind(&description)
    .bind(f.ci_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "address"))?;
    audit(&mut tx, "ip_address", row.id, "create", None::<&()>, &row).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct AddressPatch {
    #[serde(default)]
    address: Option<String>,
    #[serde(default, deserialize_with = "present")]
    vrf: Option<Option<String>>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default, deserialize_with = "present")]
    dns_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    description: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    ci_id: Option<Option<Uuid>>,
}

#[utoipa::path(
    patch, path = "/api/v1/ip-addresses/{id}", tag = "ipam",
    summary = "Change an address",
    params(("id" = Uuid, Path)),
    request_body = AddressPatch,
    responses(
        (status = 200, description = "OK", body = Address),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn update_address(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Address>, ApiError> {
    let f: AddressPatch = typed(body_object(body)?, &ADDRESS_KEYS)?;
    let mut tx = st.pool.begin().await?;
    let before: Address = sqlx::query_as(&format!(
        "SELECT {ADDRESS_COLUMNS} FROM ip_addresses WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    if owned::is_owned(&mut *tx, owned::IP_ADDRESS, id).await? {
        return Err(owned::refused("id"));
    }
    let (address, prefix_length) = match f.address.as_deref() {
        Some(raw) => clean_address(raw)?,
        None => (before.address.clone(), before.prefix_length),
    };
    let after = Address {
        id,
        address,
        prefix_length,
        vrf: match f.vrf {
            Some(raw) => one_line(raw.as_deref(), VRF_MAX_CHARS, "vrf")?,
            None => before.vrf.clone(),
        },
        status: match f.status.as_deref() {
            Some(raw) => clean_address_status(raw)?,
            None => before.status.clone(),
        },
        dns_name: match f.dns_name {
            Some(raw) => clean_dns_name(raw.as_deref())?,
            None => before.dns_name.clone(),
        },
        description: match f.description {
            Some(raw) => one_line(raw.as_deref(), DESCRIPTION_MAX_CHARS, "description")?,
            None => before.description.clone(),
        },
        ci_id: f.ci_id.unwrap_or(before.ci_id),
    };
    if after == before {
        return Ok(Json(before));
    }
    let row: Address = sqlx::query_as(&format!(
        "UPDATE ip_addresses SET address = $2::inet, prefix_length = $3, vrf = $4, status = $5, \
           dns_name = $6, description = $7, ci_id = $8, updated_at = now() \
         WHERE id = $1 RETURNING {ADDRESS_COLUMNS}"
    ))
    .bind(id)
    .bind(&after.address)
    .bind(after.prefix_length)
    .bind(&after.vrf)
    .bind(&after.status)
    .bind(&after.dns_name)
    .bind(&after.description)
    .bind(after.ci_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| ApiError::from_write_unique(e, "address"))?;
    audit(&mut tx, "ip_address", id, "update", Some(&before), &row).await?;
    tx.commit().await?;
    Ok(Json(row))
}

#[utoipa::path(
    delete, path = "/api/v1/ip-addresses/{id}", tag = "ipam",
    summary = "Remove an address",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Done"),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn remove_address(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = st.pool.begin().await?;
    if owned::is_owned(&mut *tx, owned::IP_ADDRESS, id).await? {
        return Err(owned::refused("id"));
    }
    sqlx::query("DELETE FROM record_links WHERE entity = $1 AND entity_id = $2")
        .bind(owned::IP_ADDRESS)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let gone: Address = sqlx::query_as(&format!(
        "DELETE FROM ip_addresses WHERE id = $1 RETURNING {ADDRESS_COLUMNS}"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    audit(
        &mut tx,
        "ip_address",
        id,
        "delete",
        Some(&gone),
        &Value::Null,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_fields_keep_one_line_within_their_limit() {
        assert_eq!(
            one_line(Some("  mgmt "), 64, "vrf").unwrap().as_deref(),
            Some("mgmt")
        );
        assert_eq!(one_line(Some("   "), 64, "vrf").unwrap(), None);
        assert!(one_line(Some("a\nb"), 64, "vrf").is_err());
        assert!(one_line(Some(&"a".repeat(65)), 64, "vrf").is_err());
        assert_eq!(
            clean_dns_name(Some("sw-01.example.com"))
                .unwrap()
                .as_deref(),
            Some("sw-01.example.com")
        );
        assert!(clean_dns_name(Some("sw 01")).is_err());
    }

    #[test]
    fn an_address_is_kept_as_its_host_and_length() {
        assert_eq!(
            clean_address("192.0.2.10/24").unwrap(),
            ("192.0.2.10".to_owned(), 24)
        );
        assert_eq!(
            clean_address("2001:db8::1").unwrap(),
            ("2001:db8::1".to_owned(), 128)
        );
        assert!(clean_address("192.0.2.300").is_err());
    }
}
