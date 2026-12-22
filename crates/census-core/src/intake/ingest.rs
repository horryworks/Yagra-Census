// SPDX-License-Identifier: AGPL-3.0-only
//! The one ingest path (ADR-005 §7): every source's observations land here, and nothing below
//! asks which tool sent them.
//!
//! For each observation, in one transaction:
//! 1. Keep it: insert or refresh its `observed_objects` row (last seen now, not gone).
//! 2. If it is not linked to a CI yet and nothing waits on a person about it, match it, in order
//!    (data-model §3):
//!    - **strong:** a serial (with a compatible maker) that another source's linked object has →
//!      link to that CI. Two CIs claim it → a person decides.
//!    - **weak:** a CI named like its host, not yet seen by this source → a person decides.
//!    - **nothing:** create the CI. Where the kind's existence is the source's to say (a PC, a
//!      cloud resource, a host name) it is confirmed; otherwise it is `unclassified` and queued
//!      for a person to confirm.
//!
//!    A published host name is its own identifier: it links to the CI of exactly that name, and
//!    never waits as a device whose name starts the same (ADR-026).
//!
//! Every run reads everything, so an object of this source that was not in it is marked gone.

use std::collections::HashMap;

use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::Observation;
use crate::api::{audit_by, ApiError};
use crate::domain::authority::{authority, Authority};
use crate::domain::{Kind, Review};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Counts {
    pub(super) seen: i32,
    pub(super) new_objects: i32,
    pub(super) gone: i32,
    pub(super) linked: i32,
    pub(super) created_cis: i32,
    pub(super) candidates: i32,
}

/// The kinds a host name is matched against.
const DEVICE_KINDS: [&str; 4] = ["network_device", "device_stack", "server", "vm"];
/// A CI name is at most this long (`clean_name`'s limit).
const NAME_MAX: usize = 200;

pub(super) async fn ingest(
    pool: &PgPool,
    source_id: Uuid,
    run_id: Uuid,
    observations: &[Observation],
    kept: &[String],
) -> Result<Counts, ApiError> {
    let actor = format!("source:{source_id}");
    // The same id twice in one read: the last one stands.
    let mut by_id: HashMap<&str, &Observation> = HashMap::new();
    for o in observations {
        by_id.insert(o.external_id.as_str(), o);
    }
    let mut counts = Counts {
        seen: i32::try_from(by_id.len()).unwrap_or(i32::MAX),
        ..Counts::default()
    };

    let mut tx = pool.begin().await?;
    for o in by_id.values() {
        let (object_id, inserted) = keep(&mut tx, source_id, o).await?;
        if inserted {
            counts.new_objects += 1;
        }
        let settled: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ci_links WHERE observed_object_id = $1 AND part = '') \
                 OR EXISTS (SELECT 1 FROM review_items \
                            WHERE observed_object_id = $1 AND status = 'open')",
        )
        .bind(object_id)
        .fetch_one(&mut *tx)
        .await?;
        if settled {
            continue;
        }
        match matched(&mut tx, source_id, object_id, o).await? {
            Match::Strong(ci_id, rule) => {
                link(&mut tx, object_id, Some(ci_id), rule).await?;
                counts.linked += 1;
            }
            Match::Ask(ci_ids) => {
                for ci_id in ci_ids {
                    queue(&mut tx, "link_candidate", ci_id, object_id).await?;
                }
                counts.candidates += 1;
            }
            Match::Nothing => {
                let ci_id = create_ci(&mut tx, &actor, o).await?;
                link(&mut tx, object_id, Some(ci_id), "created").await?;
                if review_of_new(o.kind) == Review::Unclassified {
                    queue(&mut tx, "unclassified", Some(ci_id), object_id).await?;
                }
                counts.created_cis += 1;
            }
        }
    }
    // `now()` is the transaction's start: anything of this source seen before it was not in this
    // read, unless it belongs to a part the read could not reach.
    let gone = sqlx::query(
        "UPDATE observed_objects SET gone_at = now() \
         WHERE source_id = $1 AND gone_at IS NULL AND last_seen < now() \
           AND NOT EXISTS (SELECT 1 FROM unnest($2::text[]) k \
                           WHERE starts_with(external_id, k))",
    )
    .bind(source_id)
    .bind(kept)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    counts.gone = i32::try_from(gone).unwrap_or(i32::MAX);
    tx.commit().await?;
    tracing::info!(source = %source_id, run = %run_id, ?counts, "intake: run ingested");
    Ok(counts)
}

/// Inserts or refreshes the observed object; says whether it is new.
async fn keep(
    tx: &mut Transaction<'_, Postgres>,
    source_id: Uuid,
    o: &Observation,
) -> Result<(Uuid, bool), ApiError> {
    let serials: Vec<String> = o.serials.iter().map(|s| normal_serial(s)).collect();
    let macs: Vec<String> = o.macs.iter().filter_map(|m| normal_mac(m)).collect();
    let row: (Uuid, bool) = sqlx::query_as(
        "INSERT INTO observed_objects \
           (id, source_id, external_id, object_kind, hostname, vendor, model, serials, os, \
            os_version, primary_ip, macs, place_hint, raw, cloud_provider, cloud_account, \
            cloud_account_name, resource_type, region, zone, tags) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::inet, $12::macaddr[], $13, $14, \
                 $15, $16, $17, $18, $19, $20, $21) \
         ON CONFLICT (source_id, external_id) DO UPDATE SET \
           object_kind = EXCLUDED.object_kind, hostname = EXCLUDED.hostname, \
           vendor = EXCLUDED.vendor, model = EXCLUDED.model, serials = EXCLUDED.serials, \
           os = EXCLUDED.os, os_version = EXCLUDED.os_version, primary_ip = EXCLUDED.primary_ip, \
           macs = EXCLUDED.macs, place_hint = EXCLUDED.place_hint, raw = EXCLUDED.raw, \
           cloud_provider = EXCLUDED.cloud_provider, cloud_account = EXCLUDED.cloud_account, \
           cloud_account_name = EXCLUDED.cloud_account_name, \
           resource_type = EXCLUDED.resource_type, region = EXCLUDED.region, \
           zone = EXCLUDED.zone, tags = EXCLUDED.tags, \
           last_seen = now(), gone_at = NULL \
         RETURNING id, (xmax = 0) AS inserted",
    )
    .bind(Uuid::now_v7())
    .bind(source_id)
    .bind(&o.external_id)
    .bind(&o.object_kind)
    .bind(trimmed(&o.hostname))
    .bind(trimmed(&o.vendor))
    .bind(trimmed(&o.model))
    .bind(&serials)
    .bind(trimmed(&o.os))
    .bind(trimmed(&o.os_version))
    .bind(o.primary_ip.map(|ip| ip.to_string()))
    .bind(&macs)
    .bind(trimmed(&o.place_hint))
    .bind(&o.raw)
    .bind(o.cloud.as_ref().map(|c| c.provider.as_str()))
    .bind(o.cloud.as_ref().map(|c| c.account.as_str()))
    .bind(o.cloud.as_ref().and_then(|c| c.account_name.as_deref()))
    .bind(o.cloud.as_ref().map(|c| c.resource_type.as_str()))
    .bind(o.cloud.as_ref().and_then(|c| c.region.as_deref()))
    .bind(o.cloud.as_ref().and_then(|c| c.zone.as_deref()))
    .bind(
        o.cloud
            .as_ref()
            .map(|c| serde_json::Value::Object(c.tags.clone()))
            .unwrap_or_else(|| serde_json::json!({})),
    )
    .fetch_one(&mut **tx)
    .await?;
    if let Some(p) = &o.published {
        sqlx::query(
            "INSERT INTO observed_hostnames \
               (observed_object_id, protection, configurations, policies) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (observed_object_id) DO UPDATE SET \
               protection = EXCLUDED.protection, configurations = EXCLUDED.configurations, \
               policies = EXCLUDED.policies",
        )
        .bind(row.0)
        .bind(p.protection.as_str())
        .bind(sqlx::types::Json(&p.configurations))
        .bind(&p.policies)
        .execute(&mut **tx)
        .await?;
    }
    Ok(row)
}

enum Match {
    /// The CI, and the rule that found it.
    Strong(Uuid, &'static str),
    Ask(Vec<Option<Uuid>>),
    Nothing,
}

async fn matched(
    tx: &mut Transaction<'_, Postgres>,
    source_id: Uuid,
    object_id: Uuid,
    o: &Observation,
) -> Result<Match, ApiError> {
    if o.kind == Kind::Hostname {
        let ci_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM config_items \
             WHERE kind = 'hostname' AND lifecycle <> 'retired' AND name = $1 ORDER BY id LIMIT 5",
        )
        .bind(ci_name(o))
        .fetch_all(&mut **tx)
        .await?;
        return Ok(match ci_ids.as_slice() {
            [] => Match::Nothing,
            [one] => Match::Strong(*one, "hostname"),
            _ => Match::Ask(ci_ids.into_iter().map(Some).collect()),
        });
    }
    let serials: Vec<String> = o.serials.iter().map(|s| normal_serial(s)).collect();
    if !serials.is_empty() {
        // A maker both sides name must agree on its first word ("Cisco" and "Cisco Systems").
        let ci_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT DISTINCT l.ci_id FROM observed_objects o \
             JOIN ci_links l ON l.observed_object_id = o.id AND l.part = '' \
             WHERE o.id <> $1 AND o.serials && $2 \
               AND (o.vendor IS NULL OR $3::text IS NULL \
                    OR lower(substring(o.vendor from '[[:alnum:]]+')) \
                       = lower(substring($3::text from '[[:alnum:]]+')))",
        )
        .bind(object_id)
        .bind(&serials)
        .bind(trimmed(&o.vendor))
        .fetch_all(&mut **tx)
        .await?;
        match ci_ids.len() {
            0 => {}
            1 => return Ok(Match::Strong(ci_ids[0], "serial")),
            _ => return Ok(Match::Ask(ci_ids.into_iter().map(Some).collect())),
        }
    }
    if let Some(short) = o.hostname.as_deref().and_then(short_name) {
        let ci_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT c.id FROM config_items c \
             WHERE c.lifecycle <> 'retired' AND c.kind = ANY($1) \
               AND lower(split_part(c.name, '.', 1)) = $2 \
               AND NOT EXISTS (SELECT 1 FROM ci_links l \
                               JOIN observed_objects o ON o.id = l.observed_object_id \
                               WHERE l.ci_id = c.id AND o.source_id = $3) \
             ORDER BY c.id LIMIT 5",
        )
        .bind(&DEVICE_KINDS[..])
        .bind(&short)
        .bind(source_id)
        .fetch_all(&mut **tx)
        .await?;
        if !ci_ids.is_empty() {
            return Ok(Match::Ask(ci_ids.into_iter().map(Some).collect()));
        }
    }
    Ok(Match::Nothing)
}

async fn link(
    tx: &mut Transaction<'_, Postgres>,
    object_id: Uuid,
    ci_id: Option<Uuid>,
    rule: &str,
) -> Result<(), ApiError> {
    let Some(ci_id) = ci_id else { return Ok(()) };
    sqlx::query(
        "INSERT INTO ci_links (observed_object_id, part, ci_id, linked_by, rule) \
         VALUES ($1, '', $2, 'auto', $3) ON CONFLICT DO NOTHING",
    )
    .bind(object_id)
    .bind(ci_id)
    .bind(rule)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn queue(
    tx: &mut Transaction<'_, Postgres>,
    kind: &str,
    ci_id: Option<Uuid>,
    object_id: Uuid,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO review_items (id, kind, ci_id, observed_object_id) VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(kind)
    .bind(ci_id)
    .bind(object_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(serde::Serialize)]
struct Created<'a> {
    id: Uuid,
    kind: &'a str,
    name: &'a str,
    review: &'a str,
}

async fn create_ci(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    o: &Observation,
) -> Result<Uuid, ApiError> {
    let id = Uuid::now_v7();
    let name = ci_name(o);
    let review = review_of_new(o.kind).as_str();
    sqlx::query("INSERT INTO config_items (id, kind, name, review) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(o.kind.as_str())
        .bind(&name)
        .bind(review)
        .execute(&mut **tx)
        .await?;
    if let Some(table) = o.kind.detail_table() {
        // `table` comes from a closed match in `Kind`, never from the source.
        sqlx::query(&format!("INSERT INTO {table} (ci_id) VALUES ($1)"))
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    let after = Created {
        id,
        kind: o.kind.as_str(),
        name: &name,
        review,
    };
    audit_by(tx, actor, "config_item", id, "create", None::<&()>, &after).await?;
    Ok(id)
}

/// Whether a person confirms a CI an observation makes: only where the ledger has a say in
/// whether it exists (data-model §3, ADR-026).
fn review_of_new(kind: Kind) -> Review {
    match authority(kind, "existence") {
        Some(Authority::Device) => Review::Confirmed,
        Some(Authority::Ledger | Authority::Reconciled) | None => Review::Unclassified,
    }
}

/// The new CI's name: the host name, else the source's id for it; one line, within the limit. A
/// published host name is kept in one form, since it is matched by it.
fn ci_name(o: &Observation) -> String {
    let name = line_name(o);
    if o.kind == Kind::Hostname {
        let plain = name.trim_end_matches('.').to_lowercase();
        // A name of dots alone would leave nothing, and one bad record must not fail the read.
        if !plain.is_empty() {
            return plain;
        }
    }
    name
}

fn line_name(o: &Observation) -> String {
    let base = o
        .hostname
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or(&o.external_id);
    let line: String = base.chars().filter(|c| !c.is_control()).collect();
    let line = line.trim();
    if line.is_empty() {
        return format!("{} {}", Kind::as_str(o.kind), o.external_id)
            .chars()
            .take(NAME_MAX)
            .collect();
    }
    line.chars().take(NAME_MAX).collect()
}

fn trimmed(v: &Option<String>) -> Option<String> {
    v.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Serials compare without case or surrounding space.
fn normal_serial(s: &str) -> String {
    s.trim().to_uppercase()
}

/// A MAC as `aa:bb:cc:dd:ee:ff`, from colons, hyphens or dots; anything else is dropped rather
/// than failing the whole read.
fn normal_mac(m: &str) -> Option<String> {
    let hex: String = m.chars().filter(char::is_ascii_hexdigit).collect();
    let separators_only = m
        .chars()
        .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '-' | '.'));
    if hex.len() != 12 || !separators_only {
        return None;
    }
    let lower = hex.to_lowercase();
    Some(
        (0..6)
            .map(|i| &lower[i * 2..i * 2 + 2])
            .collect::<Vec<_>>()
            .join(":"),
    )
}

/// A host name's first label, lower-cased: `SW-01.example.com` → `sw-01`.
fn short_name(h: &str) -> Option<String> {
    let first = h.trim().split('.').next()?.trim().to_lowercase();
    (!first.is_empty()).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs_serials_and_names_are_compared_in_one_form() {
        assert_eq!(
            normal_mac("AA-BB-CC-00-11-22").as_deref(),
            Some("aa:bb:cc:00:11:22")
        );
        assert_eq!(
            normal_mac("aabb.cc00.1122").as_deref(),
            Some("aa:bb:cc:00:11:22")
        );
        assert_eq!(normal_mac("not a mac"), None);
        assert_eq!(normal_mac("aa:bb:cc"), None);
        assert_eq!(normal_serial(" foc0001 "), "FOC0001");
        assert_eq!(short_name("SW-01.example.com").as_deref(), Some("sw-01"));
        assert_eq!(short_name("  "), None);
    }

    #[test]
    fn a_new_ci_is_named_after_its_host() {
        let o = Observation {
            external_id: "device:7".into(),
            object_kind: "device".into(),
            kind: Kind::NetworkDevice,
            hostname: Some(" sw-01\n".into()),
            vendor: None,
            model: None,
            serials: vec![],
            os: None,
            os_version: None,
            primary_ip: None,
            macs: vec![],
            place_hint: None,
            published: None,
            cloud: None,
            raw: serde_json::Value::Null,
        };
        assert_eq!(ci_name(&o), "sw-01");
        let unnamed = Observation {
            hostname: None,
            ..o
        };
        assert_eq!(ci_name(&unnamed), "device:7");
        let published = Observation {
            kind: Kind::Hostname,
            hostname: Some("WWW.Example.com.".into()),
            ..unnamed
        };
        assert_eq!(ci_name(&published), "www.example.com");
        let dots = Observation {
            hostname: Some(".".into()),
            ..published
        };
        assert_eq!(ci_name(&dots), ".");
    }

    fn published(external_id: &str, hostname: &str) -> Observation {
        Observation {
            external_id: external_id.into(),
            object_kind: "hostname".into(),
            kind: Kind::Hostname,
            hostname: Some(hostname.into()),
            vendor: None,
            model: None,
            serials: vec![],
            os: None,
            os_version: None,
            primary_ip: None,
            macs: vec![],
            place_hint: None,
            published: None,
            cloud: None,
            raw: serde_json::json!({}),
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn a_published_host_name_is_matched_by_its_whole_name(pool: PgPool) {
        // A device called `www`: the first label of the host name, and not the same thing.
        sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'server', 'www')")
            .bind(Uuid::now_v7())
            .execute(&pool)
            .await
            .unwrap();
        let mut sources = Vec::new();
        for name in ["A", "B"] {
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO sources (id, delivery, adapter, name, url, token) \
                 VALUES ($1, 'pull', 'yagra', $2, 'https://a.example.com', 't')",
            )
            .bind(id)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
            sources.push(id);
        }

        let first = [
            published("1", "www.example.com"),
            published("2", "www.example.net"),
        ];
        let c = ingest(&pool, sources[0], Uuid::now_v7(), &first, &[])
            .await
            .unwrap();
        assert_eq!((c.created_cis, c.candidates, c.linked), (2, 0, 0));

        // Another source, another spelling, the same name: the same CI.
        let second = [published("x", "WWW.example.com.")];
        let c = ingest(&pool, sources[1], Uuid::now_v7(), &second, &[])
            .await
            .unwrap();
        assert_eq!((c.created_cis, c.candidates, c.linked), (0, 0, 1));

        let rule: String = sqlx::query_scalar("SELECT rule FROM ci_links WHERE rule <> 'created'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(rule, "hostname");
        // The source says which exist, so nobody is asked to confirm them.
        let (unconfirmed, queued): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM config_items WHERE review <> 'confirmed'), \
                    (SELECT count(*) FROM review_items)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((unconfirmed, queued), (0, 0));
    }

    #[test]
    fn only_a_kind_the_ledger_has_a_say_in_waits_for_a_person() {
        for k in [Kind::Pc, Kind::CloudResource, Kind::Hostname] {
            assert_eq!(review_of_new(k), Review::Confirmed, "{}", k.as_str());
        }
        for k in [
            Kind::NetworkDevice,
            Kind::DeviceStack,
            Kind::Server,
            Kind::Vm,
        ] {
            assert_eq!(review_of_new(k), Review::Unclassified, "{}", k.as_str());
        }
    }
}
