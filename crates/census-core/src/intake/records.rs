// SPDX-License-Identifier: AGPL-3.0-only
//! Sites, prefixes, IP addresses, contracts and people a source sends (ADR-019, 020, 024). Like devices, they come in one
//! common shape and land here whatever tool sent them; nothing below asks which tool it was.
//!
//! A record a source fills is linked to it in `record_links`, under the source's own id. While
//! the source keeps sending it, the fields it owns follow the source. A record it stops sending is
//! marked gone and becomes the ledger's again. Every write is audited as `source:<id>`.
//!
//! The first time a source sends a site, it is matched to a site people entered: by an alias,
//! then by Site ID, then by name. One match is linked; otherwise the site is created with no
//! parent ("Not placed yet") for a person to file under its country. A prefix or an address is
//! matched by its range and VRF.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::{
    AddressObservation, ContractObservation, Kept, PersonObservation, PrefixObservation,
    SiteObservation,
};
use crate::api::{audit_by, clean_site_code, match_key, ApiError, NAME_MAX_CHARS};
use crate::geo::geo;

const PLACE: &str = "place";
const PREFIX: &str = "prefix";
const IP_ADDRESS: &str = "ip_address";
const CONTRACT: &str = "contract";
const ENTITLEMENT: &str = "entitlement";
const PERSON: &str = "person";
const EMAIL_MAX: usize = 254;

const TEXT_MAX: usize = 500;
const DNS_MAX: usize = 255;
const VRF_MAX: usize = 64;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecordCounts {
    pub(super) sites: i32,
    pub(super) prefixes: i32,
    pub(super) addresses: i32,
    pub(super) contracts: i32,
    pub(super) people: i32,
    /// Sent but not taken: Census has the same record from elsewhere, or it came twice.
    pub(super) skipped: i32,
}

/// One line of text, trimmed, at most `max` characters; `None` when nothing is left.
fn line(v: &Option<String>, max: usize) -> Option<String> {
    let first = v.as_deref()?.lines().next()?.trim();
    (!first.is_empty()).then(|| first.chars().take(max).collect())
}

/// Text over several lines, trimmed, at most `max` characters.
fn text(v: &Option<String>, max: usize) -> Option<String> {
    let t = v.as_deref()?.trim();
    (!t.is_empty()).then(|| t.chars().take(max).collect())
}

/// Records the source still sends this one, under its own id.
async fn seen(
    tx: &mut Transaction<'_, Postgres>,
    source_id: Uuid,
    entity: &str,
    external_id: &str,
    entity_id: Uuid,
) -> Result<(), ApiError> {
    // A link another source (or another id of this one) left behind when it stopped sending the
    // record gives way: one link per record.
    sqlx::query(
        "DELETE FROM record_links WHERE entity = $1 AND entity_id = $2 \
           AND NOT (source_id = $3 AND external_id = $4)",
    )
    .bind(entity)
    .bind(entity_id)
    .bind(source_id)
    .bind(external_id)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO record_links (source_id, entity, external_id, entity_id) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (source_id, entity, external_id) DO UPDATE SET \
           entity_id = EXCLUDED.entity_id, last_seen = now(), gone_at = NULL",
    )
    .bind(source_id)
    .bind(entity)
    .bind(external_id)
    .bind(entity_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Every link of this source and kind not refreshed in this transaction is gone, unless it
/// belongs to a part the read could not reach.
async fn mark_gone(
    tx: &mut Transaction<'_, Postgres>,
    source_id: Uuid,
    entity: &str,
    kept: &Kept,
) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE record_links SET gone_at = now() \
         WHERE source_id = $1 AND entity = $2 AND gone_at IS NULL AND last_seen < now() \
           AND external_id <> ALL($3) \
           AND NOT EXISTS (SELECT 1 FROM unnest($4::text[]) k WHERE starts_with(external_id, k))",
    )
    .bind(source_id)
    .bind(entity)
    .bind(&kept.ids)
    .bind(&kept.starts)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// This source's links of one kind: its id → the Census record.
async fn links(
    tx: &mut Transaction<'_, Postgres>,
    source_id: Uuid,
    entity: &str,
) -> Result<HashMap<String, Uuid>, ApiError> {
    let rows: Vec<(String, Uuid)> = sqlx::query_as(
        "SELECT external_id, entity_id FROM record_links WHERE source_id = $1 AND entity = $2",
    )
    .bind(source_id)
    .bind(entity)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().collect())
}

/// The records of one kind some source still fills, with the source and its id for it.
async fn owners(
    tx: &mut Transaction<'_, Postgres>,
    entity: &str,
) -> Result<HashMap<Uuid, (Uuid, String)>, ApiError> {
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT entity_id, source_id, external_id FROM record_links \
         WHERE entity = $1 AND gone_at IS NULL",
    )
    .bind(entity)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().map(|(e, s, x)| (e, (s, x))).collect())
}

// ---------------------------------------------------------------------------------------------
// Sites
// ---------------------------------------------------------------------------------------------

/// What a source owns of a site.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
struct SiteFields {
    name: String,
    status: String,
    time_zone: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    address: Option<String>,
}

/// The observation's fields as Census keeps them; `None` if it has no usable name.
fn site_fields(o: &SiteObservation) -> Option<SiteFields> {
    let name = line(&Some(o.name.clone()), NAME_MAX_CHARS)?;
    // A zone outside the bundled list, or half a position, is dropped rather than refused.
    let time_zone = line(&o.time_zone, 64).filter(|z| geo().time_zone_known(z));
    let (latitude, longitude) = match (o.latitude, o.longitude) {
        (Some(la), Some(lo))
            if la.is_finite() && lo.is_finite() && la.abs() <= 90.0 && lo.abs() <= 180.0 =>
        {
            (Some(la), Some(lo))
        }
        _ => (None, None),
    };
    Some(SiteFields {
        name,
        status: o.status.as_str().to_owned(),
        time_zone,
        latitude,
        longitude,
        address: text(&o.address, TEXT_MAX),
    })
}

pub(super) async fn sites(
    pool: &PgPool,
    source_id: Uuid,
    observations: &[SiteObservation],
    counts: &mut RecordCounts,
) -> Result<(), ApiError> {
    let actor = format!("source:{source_id}");
    let mut tx = pool.begin().await?;
    let known = links(&mut tx, source_id, PLACE).await?;
    let read: Vec<&str> = observations
        .iter()
        .map(|o| o.external_id.as_str())
        .collect();
    let mut done: HashSet<&str> = HashSet::new();
    for o in observations {
        if !done.insert(o.external_id.as_str()) {
            continue;
        }
        let Some(want) = site_fields(o) else {
            counts.skipped += 1;
            continue;
        };
        let linked = match known.get(&o.external_id) {
            Some(id) => Some(*id),
            None => match_site(&mut tx, source_id, &read, o, &want).await?,
        };
        let id = match linked {
            Some(id) => {
                update_site(&mut tx, &actor, id, &want).await?;
                id
            }
            None => create_site(&mut tx, &actor, o, &want).await?,
        };
        seen(&mut tx, source_id, PLACE, &o.external_id, id).await?;
        counts.sites += 1;
    }
    mark_gone(&mut tx, source_id, PLACE, &Kept::default()).await?;
    tx.commit().await?;
    Ok(())
}

/// A site people entered that this observation names, when exactly one fits a rule.
async fn match_site(
    tx: &mut Transaction<'_, Postgres>,
    source_id: Uuid,
    read: &[&str],
    o: &SiteObservation,
    want: &SiteFields,
) -> Result<Option<Uuid>, ApiError> {
    // A site re-created in the source comes under a new id: the one this reading no longer has
    // does not hold its place.
    const FREE: &str = "p.level = 'site' AND NOT EXISTS (SELECT 1 FROM record_links l \
         WHERE l.entity = 'place' AND l.entity_id = p.id AND l.gone_at IS NULL \
           AND NOT (l.source_id = $2 AND l.external_id <> ALL($3)))";
    let codes: Vec<String> = [&o.slug, &o.facility]
        .into_iter()
        .filter_map(|c| line(c, 64))
        .map(|c| c.to_lowercase())
        .collect();
    let rules: [(String, Vec<String>); 3] = [
        (
            format!(
                "SELECT p.id FROM places p JOIN place_aliases a ON a.place_id = p.id \
                 WHERE a.match_key = ANY($1) AND {FREE} LIMIT 2"
            ),
            vec![match_key(&want.name)],
        ),
        (
            format!(
                "SELECT p.id FROM places p WHERE lower(p.site_code) = ANY($1) AND {FREE} LIMIT 2"
            ),
            codes,
        ),
        (
            format!("SELECT p.id FROM places p WHERE lower(p.name) = ANY($1) AND {FREE} LIMIT 2"),
            vec![want.name.to_lowercase()],
        ),
    ];
    for (sql, keys) in rules {
        if keys.is_empty() {
            continue;
        }
        let ids: Vec<Uuid> = sqlx::query_scalar(&sql)
            .bind(&keys)
            .bind(source_id)
            .bind(read)
            .fetch_all(&mut **tx)
            .await?;
        if ids.len() == 1 {
            return Ok(Some(ids[0]));
        }
    }
    Ok(None)
}

async fn update_site(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    id: Uuid,
    want: &SiteFields,
) -> Result<(), ApiError> {
    let before: SiteFields = sqlx::query_as(
        "SELECT name, status, time_zone, latitude, longitude, address FROM places \
         WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    if &before == want {
        return Ok(());
    }
    sqlx::query(
        "UPDATE places SET name = $2, status = $3, time_zone = $4, latitude = $5, \
           longitude = $6, address = $7, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&want.name)
    .bind(&want.status)
    .bind(&want.time_zone)
    .bind(want.latitude)
    .bind(want.longitude)
    .bind(&want.address)
    .execute(&mut **tx)
    .await?;
    audit_by(tx, actor, "place", id, "update", Some(&before), want).await
}

#[derive(Serialize)]
struct NewSite<'a> {
    id: Uuid,
    level: &'a str,
    site_code: Option<String>,
    #[serde(flatten)]
    fields: &'a SiteFields,
}

async fn create_site(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    o: &SiteObservation,
    want: &SiteFields,
) -> Result<Uuid, ApiError> {
    // The source's facility code becomes the Site ID when it is a valid one no site has yet.
    let mut site_code = o
        .facility
        .as_deref()
        .and_then(|c| clean_site_code(c).ok().flatten());
    if let Some(code) = &site_code {
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM places WHERE lower(site_code) = lower($1))",
        )
        .bind(code)
        .fetch_one(&mut **tx)
        .await?;
        if taken {
            site_code = None;
        }
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO places (id, parent_id, level, name, site_code, status, time_zone, latitude, \
           longitude, address) VALUES ($1, NULL, 'site', $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(&want.name)
    .bind(&site_code)
    .bind(&want.status)
    .bind(&want.time_zone)
    .bind(want.latitude)
    .bind(want.longitude)
    .bind(&want.address)
    .execute(&mut **tx)
    .await?;
    let after = NewSite {
        id,
        level: "site",
        site_code,
        fields: want,
    };
    audit_by(tx, actor, "place", id, "create", None::<&()>, &after).await?;
    Ok(id)
}

// ---------------------------------------------------------------------------------------------
// Prefixes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
struct PrefixRow {
    id: Uuid,
    cidr: String,
    vrf: Option<String>,
    site_id: Option<Uuid>,
    status: String,
    description: Option<String>,
}

pub(super) async fn prefixes(
    pool: &PgPool,
    source_id: Uuid,
    observations: &[PrefixObservation],
    counts: &mut RecordCounts,
) -> Result<(), ApiError> {
    let actor = format!("source:{source_id}");
    let mut tx = pool.begin().await?;
    let site_of = links(&mut tx, source_id, PLACE).await?;
    let known = links(&mut tx, source_id, PREFIX).await?;
    let owned = owners(&mut tx, PREFIX).await?;
    let rows: Vec<PrefixRow> = sqlx::query_as(
        "SELECT id, cidr::text AS cidr, vrf, site_id, status, description FROM prefixes",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut by_key: HashMap<(String, String), PrefixRow> = rows
        .into_iter()
        .map(|r| ((r.cidr.clone(), r.vrf.clone().unwrap_or_default()), r))
        .collect();
    let mut keys_of: HashMap<Uuid, (String, String)> =
        by_key.iter().map(|(k, r)| (r.id, k.clone())).collect();
    let mut sent: HashSet<(String, String)> = HashSet::new();
    let mut done: HashSet<&str> = HashSet::new();
    for o in observations {
        if !done.insert(o.external_id.as_str()) {
            continue;
        }
        let vrf = line(&o.vrf, VRF_MAX);
        let key = (o.cidr.clone(), vrf.clone().unwrap_or_default());
        // The same range twice from one source: the first one stands.
        if !sent.insert(key.clone()) {
            counts.skipped += 1;
            continue;
        }
        let mut want = PrefixRow {
            id: Uuid::nil(),
            cidr: o.cidr.clone(),
            vrf,
            site_id: o.site.as_ref().and_then(|s| site_of.get(s).copied()),
            status: o.status.as_str().to_owned(),
            description: line(&o.description, TEXT_MAX),
        };
        let holder = by_key.get(&key).map(|r| r.id);
        let target = match known
            .get(&o.external_id)
            .filter(|id| keys_of.contains_key(id))
        {
            // Its range moved onto one Census holds from elsewhere: keep the old one, skip this.
            Some(id) if holder.is_some_and(|h| h != *id) => {
                counts.skipped += 1;
                continue;
            }
            Some(id) => Some(*id),
            None => match holder {
                Some(h)
                    if owned
                        .get(&h)
                        .is_some_and(|(s, x)| *s != source_id || *x != o.external_id) =>
                {
                    counts.skipped += 1;
                    continue;
                }
                other => other,
            },
        };
        let id = match target {
            Some(id) => {
                want.id = id;
                let old_key = keys_of[&id].clone();
                let before = by_key[&old_key].clone();
                if before != want {
                    sqlx::query(
                        "UPDATE prefixes SET cidr = $2::cidr, vrf = $3, site_id = $4, status = $5, \
                           description = $6, updated_at = now() WHERE id = $1",
                    )
                    .bind(id)
                    .bind(&want.cidr)
                    .bind(&want.vrf)
                    .bind(want.site_id)
                    .bind(&want.status)
                    .bind(&want.description)
                    .execute(&mut *tx)
                    .await?;
                    audit_by(
                        &mut tx,
                        &actor,
                        "prefix",
                        id,
                        "update",
                        Some(&before),
                        &want,
                    )
                    .await?;
                    by_key.remove(&old_key);
                }
                id
            }
            None => {
                want.id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO prefixes (id, cidr, vrf, site_id, status, description) \
                     VALUES ($1, $2::cidr, $3, $4, $5, $6)",
                )
                .bind(want.id)
                .bind(&want.cidr)
                .bind(&want.vrf)
                .bind(want.site_id)
                .bind(&want.status)
                .bind(&want.description)
                .execute(&mut *tx)
                .await?;
                audit_by(
                    &mut tx,
                    &actor,
                    "prefix",
                    want.id,
                    "create",
                    None::<&()>,
                    &want,
                )
                .await?;
                want.id
            }
        };
        keys_of.insert(id, key.clone());
        by_key.insert(key, want);
        seen(&mut tx, source_id, PREFIX, &o.external_id, id).await?;
        counts.prefixes += 1;
    }
    mark_gone(&mut tx, source_id, PREFIX, &Kept::default()).await?;
    tx.commit().await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// IP addresses
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
struct AddressRow {
    id: Uuid,
    address: String,
    prefix_length: i16,
    vrf: Option<String>,
    status: String,
    dns_name: Option<String>,
    description: Option<String>,
    ci_id: Option<Uuid>,
}

/// A DNS name as Census keeps it, or none if it holds anything a name cannot.
fn dns_name(v: &Option<String>) -> Option<String> {
    line(v, DNS_MAX).filter(|n| {
        n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '*'))
    })
}

pub(super) async fn addresses(
    pool: &PgPool,
    source_id: Uuid,
    observations: &[AddressObservation],
    counts: &mut RecordCounts,
) -> Result<(), ApiError> {
    let actor = format!("source:{source_id}");
    let mut tx = pool.begin().await?;
    let known = links(&mut tx, source_id, IP_ADDRESS).await?;
    let owned = owners(&mut tx, IP_ADDRESS).await?;
    // The CI each of this source's devices is linked to, by the source's id for the device.
    let ci_of: HashMap<String, Uuid> = sqlx::query_as::<_, (String, Uuid)>(
        "SELECT o.external_id, l.ci_id FROM observed_objects o \
         JOIN ci_links l ON l.observed_object_id = o.id AND l.part = '' \
         WHERE o.source_id = $1",
    )
    .bind(source_id)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    let rows: Vec<AddressRow> = sqlx::query_as(
        "SELECT id, host(address) AS address, prefix_length, vrf, status, dns_name, description, \
           ci_id FROM ip_addresses",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut by_key: HashMap<(String, String), AddressRow> = rows
        .into_iter()
        .map(|r| ((r.address.clone(), r.vrf.clone().unwrap_or_default()), r))
        .collect();
    let mut keys_of: HashMap<Uuid, (String, String)> =
        by_key.iter().map(|(k, r)| (r.id, k.clone())).collect();
    let mut sent: HashSet<(String, String)> = HashSet::new();
    let mut done: HashSet<&str> = HashSet::new();
    for o in observations {
        if !done.insert(o.external_id.as_str()) {
            continue;
        }
        let vrf = line(&o.vrf, VRF_MAX);
        let address = o.address.to_string();
        let key = (address.clone(), vrf.clone().unwrap_or_default());
        if !sent.insert(key.clone()) {
            counts.skipped += 1;
            continue;
        }
        let mut want = AddressRow {
            id: Uuid::nil(),
            address,
            prefix_length: i16::from(o.prefix_length),
            vrf,
            status: o.status.as_str().to_owned(),
            dns_name: dns_name(&o.dns_name),
            description: line(&o.description, TEXT_MAX),
            ci_id: o.device.as_ref().and_then(|d| ci_of.get(d).copied()),
        };
        let holder = by_key.get(&key).map(|r| r.id);
        let target = match known
            .get(&o.external_id)
            .filter(|id| keys_of.contains_key(id))
        {
            Some(id) if holder.is_some_and(|h| h != *id) => {
                counts.skipped += 1;
                continue;
            }
            Some(id) => Some(*id),
            None => match holder {
                Some(h)
                    if owned
                        .get(&h)
                        .is_some_and(|(s, x)| *s != source_id || *x != o.external_id) =>
                {
                    counts.skipped += 1;
                    continue;
                }
                other => other,
            },
        };
        let id = match target {
            Some(id) => {
                want.id = id;
                let old_key = keys_of[&id].clone();
                let before = by_key[&old_key].clone();
                if before != want {
                    sqlx::query(
                        "UPDATE ip_addresses SET address = $2::inet, prefix_length = $3, vrf = $4, \
                           status = $5, dns_name = $6, description = $7, ci_id = $8, \
                           updated_at = now() WHERE id = $1",
                    )
                    .bind(id)
                    .bind(&want.address)
                    .bind(want.prefix_length)
                    .bind(&want.vrf)
                    .bind(&want.status)
                    .bind(&want.dns_name)
                    .bind(&want.description)
                    .bind(want.ci_id)
                    .execute(&mut *tx)
                    .await?;
                    audit_by(
                        &mut tx,
                        &actor,
                        "ip_address",
                        id,
                        "update",
                        Some(&before),
                        &want,
                    )
                    .await?;
                    by_key.remove(&old_key);
                }
                id
            }
            None => {
                want.id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO ip_addresses (id, address, prefix_length, vrf, status, dns_name, \
                       description, ci_id) VALUES ($1, $2::inet, $3, $4, $5, $6, $7, $8)",
                )
                .bind(want.id)
                .bind(&want.address)
                .bind(want.prefix_length)
                .bind(&want.vrf)
                .bind(&want.status)
                .bind(&want.dns_name)
                .bind(&want.description)
                .bind(want.ci_id)
                .execute(&mut *tx)
                .await?;
                audit_by(
                    &mut tx,
                    &actor,
                    "ip_address",
                    want.id,
                    "create",
                    None::<&()>,
                    &want,
                )
                .await?;
                want.id
            }
        };
        keys_of.insert(id, key.clone());
        by_key.insert(key, want);
        seen(&mut tx, source_id, IP_ADDRESS, &o.external_id, id).await?;
        counts.addresses += 1;
    }
    mark_gone(&mut tx, source_id, IP_ADDRESS, &Kept::default()).await?;
    tx.commit().await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Contracts and entitlements
// ---------------------------------------------------------------------------------------------

/// A date as the audit entry and the API write it.
fn iso(d: Option<time::Date>) -> Option<String> {
    d.map(|d| format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day()))
}

/// What a source owns of a contract.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct ContractFields {
    party_id: Option<Uuid>,
    name: String,
    kind: String,
    reference: Option<String>,
    starts_on: Option<time::Date>,
    ends_on: Option<time::Date>,
    source_status: Option<String>,
}

#[derive(Serialize)]
struct ContractAudit<'a> {
    party_id: Option<Uuid>,
    name: &'a str,
    kind: &'a str,
    reference: Option<&'a str>,
    starts_on: Option<String>,
    ends_on: Option<String>,
    source_status: Option<&'a str>,
}

impl ContractFields {
    fn audit(&self) -> ContractAudit<'_> {
        ContractAudit {
            party_id: self.party_id,
            name: &self.name,
            kind: &self.kind,
            reference: self.reference.as_deref(),
            starts_on: iso(self.starts_on),
            ends_on: iso(self.ends_on),
            source_status: self.source_status.as_deref(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct EntitlementFields {
    contract_id: Uuid,
    product: String,
    binds_to: String,
    metric: String,
    quantity: Option<i32>,
    in_use: Option<i32>,
    ends_on: Option<time::Date>,
    scope: Option<String>,
}

#[derive(Serialize)]
struct EntitlementAudit<'a> {
    contract_id: Uuid,
    product: &'a str,
    binds_to: &'a str,
    metric: &'a str,
    quantity: Option<i32>,
    in_use: Option<i32>,
    ends_on: Option<String>,
    scope: Option<&'a str>,
}

impl EntitlementFields {
    fn audit(&self) -> EntitlementAudit<'_> {
        EntitlementAudit {
            contract_id: self.contract_id,
            product: &self.product,
            binds_to: &self.binds_to,
            metric: &self.metric,
            quantity: self.quantity,
            in_use: self.in_use,
            ends_on: iso(self.ends_on),
            scope: self.scope.as_deref(),
        }
    }
}

fn small(n: Option<i64>) -> Option<i32> {
    n.map(|n| i32::try_from(n.max(0)).unwrap_or(i32::MAX))
}

/// The party of this name, made if none has it (parties are unique by name).
async fn party(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    name: &str,
) -> Result<Option<Uuid>, ApiError> {
    let Some(name) = line(&Some(name.to_owned()), NAME_MAX_CHARS) else {
        return Ok(None);
    };
    let found: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM parties WHERE lower(name) = lower($1)")
            .bind(&name)
            .fetch_optional(&mut **tx)
            .await?;
    if found.is_some() {
        return Ok(found);
    }
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO parties (id, name) VALUES ($1, $2)")
        .bind(id)
        .bind(&name)
        .execute(&mut **tx)
        .await?;
    let after = serde_json::json!({ "id": id, "name": name });
    audit_by(tx, actor, "party", id, "create", None::<&()>, &after).await?;
    Ok(Some(id))
}

pub(super) async fn contracts(
    pool: &PgPool,
    source_id: Uuid,
    observations: &[ContractObservation],
    kept: &Kept,
    counts: &mut RecordCounts,
) -> Result<(), ApiError> {
    let actor = format!("source:{source_id}");
    let mut tx = pool.begin().await?;
    let known = links(&mut tx, source_id, CONTRACT).await?;
    let known_entitlements = links(&mut tx, source_id, ENTITLEMENT).await?;
    let mut done: HashSet<&str> = HashSet::new();
    for o in observations {
        if !done.insert(o.external_id.as_str()) {
            continue;
        }
        let Some(name) = line(&Some(o.name.clone()), NAME_MAX_CHARS) else {
            counts.skipped += 1;
            continue;
        };
        // A start after the end is the source's slip; the end is the date that matters.
        let starts_on = o.starts_on.filter(|s| o.ends_on.is_none_or(|e| *s <= e));
        let want = ContractFields {
            party_id: party(&mut tx, &actor, &o.vendor).await?,
            name,
            kind: o.kind.as_str().to_owned(),
            reference: line(&o.reference, NAME_MAX_CHARS),
            starts_on,
            ends_on: o.ends_on,
            source_status: line(&o.status, 100),
        };
        let before: Option<(Uuid, ContractFields)> = match known.get(&o.external_id) {
            Some(id) => sqlx::query_as::<_, ContractFields>(
                "SELECT party_id, name, kind, reference, starts_on, ends_on, source_status \
                 FROM contracts WHERE id = $1 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .map(|b| (*id, b)),
            None => None,
        };
        let id = match before {
            Some((id, b)) => {
                if b != want {
                    sqlx::query(
                        "UPDATE contracts SET party_id = $2, name = $3, kind = $4, reference = $5, \
                           starts_on = $6, ends_on = $7, source_status = $8, updated_at = now() \
                         WHERE id = $1",
                    )
                    .bind(id)
                    .bind(want.party_id)
                    .bind(&want.name)
                    .bind(&want.kind)
                    .bind(&want.reference)
                    .bind(want.starts_on)
                    .bind(want.ends_on)
                    .bind(&want.source_status)
                    .execute(&mut *tx)
                    .await?;
                    audit_by(
                        &mut tx,
                        &actor,
                        "contract",
                        id,
                        "update",
                        Some(&b.audit()),
                        &want.audit(),
                    )
                    .await?;
                }
                id
            }
            None => {
                let id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO contracts (id, party_id, name, kind, reference, starts_on, ends_on, \
                       source_status) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind(id)
                .bind(want.party_id)
                .bind(&want.name)
                .bind(&want.kind)
                .bind(&want.reference)
                .bind(want.starts_on)
                .bind(want.ends_on)
                .bind(&want.source_status)
                .execute(&mut *tx)
                .await?;
                audit_by(
                    &mut tx,
                    &actor,
                    "contract",
                    id,
                    "create",
                    None::<&()>,
                    &want.audit(),
                )
                .await?;
                id
            }
        };
        seen(&mut tx, source_id, CONTRACT, &o.external_id, id).await?;
        entitlements(&mut tx, &actor, source_id, id, o, &known_entitlements).await?;
        counts.contracts += 1;
    }
    mark_gone(&mut tx, source_id, CONTRACT, kept).await?;
    tx.commit().await?;
    Ok(())
}

/// A contract's entitlements follow the source: each one it sends is kept up to date, and one
/// it no longer sends for this contract is removed (nothing of a person's hangs on it yet).
async fn entitlements(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    source_id: Uuid,
    contract_id: Uuid,
    o: &ContractObservation,
    known: &HashMap<String, Uuid>,
) -> Result<(), ApiError> {
    let mut done: HashSet<&str> = HashSet::new();
    for e in &o.entitlements {
        if !done.insert(e.external_id.as_str()) {
            continue;
        }
        let Some(product) = line(&Some(e.product.clone()), NAME_MAX_CHARS) else {
            continue;
        };
        let want = EntitlementFields {
            contract_id,
            product,
            binds_to: e.binds_to.as_str().to_owned(),
            metric: e.metric.as_str().to_owned(),
            quantity: small(e.quantity),
            in_use: small(e.in_use),
            ends_on: e.ends_on,
            scope: line(&e.scope, NAME_MAX_CHARS),
        };
        let before: Option<(Uuid, EntitlementFields)> = match known.get(&e.external_id) {
            Some(id) => sqlx::query_as::<_, EntitlementFields>(
                "SELECT contract_id, product, binds_to, metric, quantity, in_use, ends_on, scope \
                 FROM entitlements WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?
            .map(|b| (*id, b)),
            None => None,
        };
        let id = match before {
            Some((id, b)) => {
                if b != want {
                    sqlx::query(
                        "UPDATE entitlements SET contract_id = $2, product = $3, binds_to = $4, \
                           metric = $5, quantity = $6, in_use = $7, ends_on = $8, scope = $9, \
                           updated_at = now() WHERE id = $1",
                    )
                    .bind(id)
                    .bind(want.contract_id)
                    .bind(&want.product)
                    .bind(&want.binds_to)
                    .bind(&want.metric)
                    .bind(want.quantity)
                    .bind(want.in_use)
                    .bind(want.ends_on)
                    .bind(&want.scope)
                    .execute(&mut **tx)
                    .await?;
                    audit_by(
                        tx,
                        actor,
                        "entitlement",
                        id,
                        "update",
                        Some(&b.audit()),
                        &want.audit(),
                    )
                    .await?;
                }
                id
            }
            None => {
                let id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO entitlements (id, contract_id, product, binds_to, metric, quantity, \
                       in_use, ends_on, scope) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                )
                .bind(id)
                .bind(want.contract_id)
                .bind(&want.product)
                .bind(&want.binds_to)
                .bind(&want.metric)
                .bind(want.quantity)
                .bind(want.in_use)
                .bind(want.ends_on)
                .bind(&want.scope)
                .execute(&mut **tx)
                .await?;
                audit_by(
                    tx,
                    actor,
                    "entitlement",
                    id,
                    "create",
                    None::<&()>,
                    &want.audit(),
                )
                .await?;
                id
            }
        };
        seen(tx, source_id, ENTITLEMENT, &e.external_id, id).await?;
    }
    // What this source filled under this contract and did not send now.
    let stale: Vec<Uuid> = sqlx::query_scalar(
        "SELECT e.id FROM entitlements e JOIN record_links l \
           ON l.entity = 'entitlement' AND l.entity_id = e.id \
         WHERE e.contract_id = $1 AND l.source_id = $2 AND l.last_seen < now()",
    )
    .bind(contract_id)
    .bind(source_id)
    .fetch_all(&mut **tx)
    .await?;
    for id in stale {
        let before: EntitlementFields = sqlx::query_as(
            "SELECT contract_id, product, binds_to, metric, quantity, in_use, ends_on, scope \
             FROM entitlements WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
        sqlx::query("DELETE FROM record_links WHERE entity = 'entitlement' AND entity_id = $1")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM entitlements WHERE id = $1")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        audit_by(
            tx,
            actor,
            "entitlement",
            id,
            "delete",
            Some(&before.audit()),
            &serde_json::Value::Null,
        )
        .await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// People (ADR-024)
// ---------------------------------------------------------------------------------------------

/// What an identity source owns of a person.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
struct PersonFields {
    name: String,
    email: Option<String>,
}

/// People an identity source sends. The first time, a person is matched by address (whatever its
/// case) to one people entered; else made. Another source's person, or the same one sent twice, is
/// skipped. Name and address then follow the source.
pub(super) async fn people(
    pool: &PgPool,
    source_id: Uuid,
    observations: &[PersonObservation],
    counts: &mut RecordCounts,
) -> Result<(), ApiError> {
    let actor = format!("source:{source_id}");
    let mut tx = pool.begin().await?;
    let known = links(&mut tx, source_id, PERSON).await?;
    let taken = owners(&mut tx, PERSON).await?;
    let mut done: HashSet<Uuid> = HashSet::new();
    for o in observations {
        let name = line(&Some(o.name.clone()), NAME_MAX_CHARS);
        let email = line(&Some(o.email.clone()), EMAIL_MAX)
            .filter(|e| e.contains('@') && !e.chars().any(char::is_whitespace));
        let (Some(name), Some(email)) = (name, email) else {
            counts.skipped += 1;
            continue;
        };
        let linked = match known.get(&o.external_id) {
            Some(id) => Some(*id),
            None => {
                let found: Option<Uuid> =
                    sqlx::query_scalar("SELECT id FROM people WHERE lower(email) = lower($1)")
                        .bind(&email)
                        .fetch_optional(&mut *tx)
                        .await?;
                match found {
                    // Someone else's person: another source still sends it.
                    Some(id)
                        if taken.get(&id).is_some_and(|(s, x)| {
                            (*s, x.as_str()) != (source_id, o.external_id.as_str())
                        }) =>
                    {
                        counts.skipped += 1;
                        continue;
                    }
                    other => other,
                }
            }
        };
        let id = match linked {
            Some(id) => {
                if !done.insert(id) {
                    counts.skipped += 1;
                    continue;
                }
                update_person(&mut tx, &actor, id, name, email).await?;
                id
            }
            None => {
                let clash: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM people WHERE lower(email) = lower($1))",
                )
                .bind(&email)
                .fetch_one(&mut *tx)
                .await?;
                if clash {
                    counts.skipped += 1;
                    continue;
                }
                let id = Uuid::now_v7();
                sqlx::query("INSERT INTO people (id, name, email) VALUES ($1, $2, $3)")
                    .bind(id)
                    .bind(&name)
                    .bind(&email)
                    .execute(&mut *tx)
                    .await?;
                let after = serde_json::json!({ "id": id, "name": name, "email": email });
                audit_by(&mut tx, &actor, "person", id, "create", None::<&()>, &after).await?;
                done.insert(id);
                id
            }
        };
        seen(&mut tx, source_id, PERSON, &o.external_id, id).await?;
        counts.people += 1;
    }
    mark_gone(&mut tx, source_id, PERSON, &Kept::default()).await?;
    tx.commit().await?;
    Ok(())
}

async fn update_person(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    id: Uuid,
    name: String,
    email: String,
) -> Result<(), ApiError> {
    let before: PersonFields =
        sqlx::query_as("SELECT name, email FROM people WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
    // An address another person already has stays where it was: one person per address.
    let clash: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM people WHERE lower(email) = lower($1) AND id <> $2)",
    )
    .bind(&email)
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    let want = PersonFields {
        name,
        email: if clash {
            before.email.clone()
        } else {
            Some(email)
        },
    };
    if want == before {
        return Ok(());
    }
    sqlx::query("UPDATE people SET name = $2, email = $3, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&want.name)
        .bind(&want.email)
        .execute(&mut **tx)
        .await?;
    audit_by(tx, actor, "person", id, "update", Some(&before), &want).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::PlaceStatus;

    fn site(name: &str) -> SiteObservation {
        SiteObservation {
            external_id: "site:1".into(),
            name: name.into(),
            slug: None,
            facility: None,
            status: PlaceStatus::Active,
            time_zone: Some("Mars/Olympus".into()),
            latitude: Some(35.0),
            longitude: None,
            address: Some("  1-2-3 Example\nChiyoda-ku  ".into()),
        }
    }

    #[test]
    fn a_site_keeps_only_values_census_can_hold() {
        let f = site_fields(&site(" site-a\nsecond line")).unwrap();
        assert_eq!(f.name, "site-a");
        // An unknown zone and half a position are dropped; the address keeps its lines.
        assert_eq!((f.time_zone, f.latitude, f.longitude), (None, None, None));
        assert_eq!(f.address.as_deref(), Some("1-2-3 Example\nChiyoda-ku"));
        assert!(site_fields(&site("   ")).is_none());
    }

    #[test]
    fn a_dns_name_with_spaces_is_dropped() {
        assert_eq!(
            dns_name(&Some("sw-01.example.com".into())).as_deref(),
            Some("sw-01.example.com")
        );
        assert_eq!(dns_name(&Some("not a name".into())), None);
    }

    async fn netbox(pool: &PgPool) -> Uuid {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO sources (id, delivery, adapter, name, url, token) \
             VALUES ($1, 'pull', 'netbox', 'NetBox', 'https://nb.example.com', 't')",
        )
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
        id
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn a_site_made_again_in_its_source_stays_the_same_place(pool: PgPool) {
        let source = netbox(&pool).await;
        let named = |id: &str| SiteObservation {
            external_id: id.into(),
            ..site("site-a")
        };
        let ids = || async {
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM places WHERE level = 'site' ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap()
        };
        let mut n = RecordCounts::default();
        sites(&pool, source, &[named("5")], &mut n).await.unwrap();
        let first = ids().await;
        sites(&pool, source, &[named("9")], &mut n).await.unwrap();
        assert_eq!(ids().await, first);
        let link: (String, bool) =
            sqlx::query_as("SELECT external_id, gone_at IS NULL FROM record_links")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(link, ("9".to_owned(), true));
        // Two sites of one name that are both in the reading are two places.
        sites(&pool, source, &[named("9"), named("10")], &mut n)
            .await
            .unwrap();
        assert_eq!(ids().await.len(), 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn a_removed_entitlement_is_audited_with_what_it_was(pool: PgPool) {
        let source = netbox(&pool).await;
        let mut c = ContractObservation {
            external_id: "c1".into(),
            vendor: "Example".into(),
            name: "Office".into(),
            kind: crate::domain::ContractKind::License,
            reference: None,
            starts_on: None,
            ends_on: None,
            status: None,
            entitlements: vec![super::super::EntitlementObservation {
                external_id: "e1".into(),
                product: "Office E3".into(),
                binds_to: crate::domain::BindsTo::Person,
                metric: crate::domain::Metric::Users,
                quantity: Some(500),
                in_use: None,
                ends_on: None,
                scope: None,
            }],
        };
        let mut n = RecordCounts::default();
        contracts(
            &pool,
            source,
            std::slice::from_ref(&c),
            &Kept::default(),
            &mut n,
        )
        .await
        .unwrap();
        c.entitlements.clear();
        contracts(&pool, source, &[c], &Kept::default(), &mut n)
            .await
            .unwrap();
        let before: serde_json::Value = sqlx::query_scalar(
            "SELECT before FROM audit_log WHERE entity = 'entitlement' AND action = 'delete'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            (before["product"].as_str(), before["quantity"].as_i64()),
            (Some("Office E3"), Some(500))
        );
    }
}
