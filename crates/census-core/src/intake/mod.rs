// SPDX-License-Identifier: AGPL-3.0-only
//! The observation intake (ADR-005 §7, prototype ADR-017).
//!
//! A pull adapter (`adapters::SPECS` lists them) reads its tool's public API and turns what it finds into
//! `Observation`s, the common format. It does nothing else: `ingest` is shared, and matching never
//! asks which tool an observation came from.
//!
//! A run is started by a person (`POST /sources/{id}/runs`) or by the scheduler, which looks every
//! minute for a source whose `next_run_at` has passed. One run at a time per source: a unique index
//! on the running rows refuses a second.

pub(crate) mod adapters;
mod akamai;
mod aws;
mod gcp;
pub(crate) mod http;
mod huawei;
mod ingest;
mod meraki;
mod msgraph;
mod netbox;
mod proxmox;
mod records;
mod redfish;
mod retire;
mod sign;
pub(crate) mod tls;
mod vcenter;
mod yagra;

use std::net::IpAddr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::domain::{
    AddressStatus, BindsTo, CloudProvider, ContractKind, Kind, Metric, PlaceStatus, PrefixStatus,
    Protection,
};

/// One thing a source sees, in the common format (v1). Only `external_id` and `kind` are needed;
/// a tool sends the facts it has.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Observation {
    /// The id inside the source. Never a Census key (ADR-004).
    pub(crate) external_id: String,
    /// What the source calls it (`device`, `wireless_ap`, `virtual_machine`).
    pub(crate) object_kind: String,
    /// The CI kind to create when nothing in the ledger matches.
    pub(crate) kind: Kind,
    pub(crate) hostname: Option<String>,
    pub(crate) vendor: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) serials: Vec<String>,
    pub(crate) os: Option<String>,
    pub(crate) os_version: Option<String>,
    pub(crate) primary_ip: Option<IpAddr>,
    pub(crate) macs: Vec<String>,
    /// A site-like value (a Yagra folder, a NetBox site), matched to a place by its aliases later.
    pub(crate) place_hint: Option<String>,
    /// Where a cloud resource is and who owns it; `None` for anything not in a public cloud.
    pub(crate) cloud: Option<CloudFacts>,
    /// What a WAF says of a published host name; `None` for anything else.
    pub(crate) published: Option<HostnameFacts>,
    /// The tool's own record, kept as is. Census reads nothing in it but `IDENTITY`.
    pub(crate) raw: Value,
}

/// What a WAF says of a published host name (ADR-026), in no vendor's words.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HostnameFacts {
    pub(crate) protection: Protection,
    /// The WAF configurations that name it.
    pub(crate) configurations: Vec<WafConfiguration>,
    pub(crate) policies: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct WafConfiguration {
    pub(crate) name: String,
    pub(crate) version: Option<i64>,
}

/// What a public cloud says of where a resource is (ADR-024).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CloudFacts {
    pub(crate) provider: CloudProvider,
    /// The owning unit's id: a GCP project, an AWS account, an Azure subscription.
    pub(crate) account: String,
    pub(crate) account_name: Option<String>,
    /// The provider's own name for the type.
    pub(crate) resource_type: String,
    pub(crate) region: Option<String>,
    pub(crate) zone: Option<String>,
    pub(crate) tags: serde_json::Map<String, Value>,
}

/// A person an identity source knows (ADR-024).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PersonObservation {
    pub(crate) external_id: String,
    pub(crate) name: String,
    pub(crate) email: String,
}

/// A site a source knows (ADR-019), in the common format.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SiteObservation {
    /// The source's id for it. Never a Census key (ADR-004).
    pub(crate) external_id: String,
    pub(crate) name: String,
    /// Short codes the source gives it, matched against Site IDs.
    pub(crate) slug: Option<String>,
    pub(crate) facility: Option<String>,
    pub(crate) status: PlaceStatus,
    pub(crate) time_zone: Option<String>,
    pub(crate) latitude: Option<f64>,
    pub(crate) longitude: Option<f64>,
    pub(crate) address: Option<String>,
}

/// A prefix a source knows, in the common format.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PrefixObservation {
    pub(crate) external_id: String,
    /// In the form `net::parse_cidr` gives.
    pub(crate) cidr: String,
    pub(crate) vrf: Option<String>,
    /// The source's id for the site it belongs to (a `SiteObservation::external_id`).
    pub(crate) site: Option<String>,
    pub(crate) status: PrefixStatus,
    pub(crate) description: Option<String>,
}

/// An IP address a source knows, in the common format.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AddressObservation {
    pub(crate) external_id: String,
    pub(crate) address: IpAddr,
    pub(crate) prefix_length: u8,
    pub(crate) vrf: Option<String>,
    pub(crate) status: AddressStatus,
    pub(crate) dns_name: Option<String>,
    pub(crate) description: Option<String>,
    /// The source's id for the device it is on (an `Observation::external_id`).
    pub(crate) device: Option<String>,
}

/// A contract a source knows (ADR-021), with what it entitles.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ContractObservation {
    pub(crate) external_id: String,
    /// The vendor's name; a party of that name is found or made.
    pub(crate) vendor: String,
    pub(crate) name: String,
    pub(crate) kind: ContractKind,
    pub(crate) reference: Option<String>,
    pub(crate) starts_on: Option<time::Date>,
    pub(crate) ends_on: Option<time::Date>,
    /// What the source says of it, as it says it.
    pub(crate) status: Option<String>,
    pub(crate) entitlements: Vec<EntitlementObservation>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EntitlementObservation {
    pub(crate) external_id: String,
    pub(crate) product: String,
    pub(crate) binds_to: BindsTo,
    pub(crate) metric: Metric,
    pub(crate) quantity: Option<i64>,
    pub(crate) in_use: Option<i64>,
    pub(crate) ends_on: Option<time::Date>,
    pub(crate) scope: Option<String>,
}

/// Everything one read of a source found. A kind the adapter does not read is `None`, and
/// nothing of that kind is marked gone.
#[derive(Debug, Default)]
pub(crate) struct Fetched {
    pub(crate) devices: Vec<Observation>,
    pub(crate) sites: Option<Vec<SiteObservation>>,
    pub(crate) prefixes: Option<Vec<PrefixObservation>>,
    pub(crate) addresses: Option<Vec<AddressObservation>>,
    pub(crate) contracts: Option<Vec<ContractObservation>>,
    pub(crate) people: Option<Vec<PersonObservation>>,
    /// Parts of the source it could not read (a Meraki organisation without API access).
    pub(crate) unread: i32,
    /// The objects that stay as they were: a part not read this time must not leave what it
    /// showed before gone (ADR-024).
    pub(crate) kept: Kept,
    /// The same for contracts.
    pub(crate) kept_contracts: Kept,
}

/// The key in `Observation::raw` for what tells two objects apart when their source gives the id of
/// a deleted one to a new one (a VM's own UUID). Another value under the same id is another object.
pub(crate) const IDENTITY: &str = "census_identity";

/// Which external ids a read says nothing about, by whole id or by how they start.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) ids: Vec<String>,
    pub(crate) starts: Vec<String>,
}

/// Why a read failed, as the code the run records. The remote's own text never leaves here: it
/// could carry anything, and the screen shows a translated reason instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchError {
    /// The host name does not resolve.
    Dns,
    /// The host answered, but nothing listens on that port.
    Refused,
    /// No answer in time.
    Timeout,
    /// TLS: the certificate is signed by no one Census trusts (self-signed, a private CA).
    TlsUntrusted,
    /// TLS: the certificate does not name the address in the URL.
    TlsName,
    /// TLS: the certificate has expired or is not valid yet.
    TlsExpired,
    /// TLS failed some other way.
    Tls,
    /// The pasted certificate no longer parses.
    Certificate,
    /// No connection, for a reason the error does not tell.
    Unreachable,
    /// 401 or 403: the token is wrong, expired, or lacks the right to read.
    Auth(u16),
    /// Any other non-2xx answer, a redirect included.
    Http(u16),
    /// A 2xx answer that is not what the API returns.
    BadResponse,
}

impl FetchError {
    pub(crate) fn code(self) -> &'static str {
        match self {
            FetchError::Dns => "dns",
            FetchError::Refused => "refused",
            FetchError::Timeout => "timeout",
            FetchError::TlsUntrusted => "tls_untrusted",
            FetchError::TlsName => "tls_name",
            FetchError::TlsExpired => "tls_expired",
            FetchError::Tls => "tls",
            FetchError::Certificate => "certificate",
            FetchError::Unreachable => "unreachable",
            FetchError::Auth(_) => "auth",
            FetchError::Http(_) => "http",
            FetchError::BadResponse => "bad_response",
        }
    }

    pub(crate) fn status(self) -> Option<i32> {
        match self {
            FetchError::Auth(s) | FetchError::Http(s) => Some(i32::from(s)),
            FetchError::Dns
            | FetchError::Refused
            | FetchError::Timeout
            | FetchError::TlsUntrusted
            | FetchError::TlsName
            | FetchError::TlsExpired
            | FetchError::Tls
            | FetchError::Certificate
            | FetchError::Unreachable
            | FetchError::BadResponse => None,
        }
    }
}

/// What a pull source needs to be read.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct PullTarget {
    pub(crate) id: Uuid,
    pub(crate) adapter: String,
    /// `None` only for an adapter without one (Redfish).
    pub(crate) url: Option<String>,
    pub(crate) token: String,
    pub(crate) ca_cert: Option<String>,
    pub(crate) options: Value,
    /// The proxy settings at the time the run started.
    #[sqlx(skip)]
    pub(crate) outbound: crate::settings::OutboundSettings,
}

async fn fetch(target: &PullTarget) -> Result<Fetched, FetchError> {
    let url = target.url.as_deref().unwrap_or_default();
    let ca = target.ca_cert.as_deref();
    if target.adapter == "redfish" {
        // No URL of its own: each BMC in the list is its own base.
        let bare = http::Client::bare("https://localhost/", ca, &target.outbound)?;
        let user = target.options["username"].as_str().unwrap_or_default();
        return redfish::fetch(&bare, user, &target.token, &target.options).await;
    }
    // The adapters that sign each request, or trade their secret for a token first.
    let bare = http::Client::bare(url, ca, &target.outbound)?;
    let (token, options) = (&target.token, &target.options);
    let opt = |k: &str| options[k].as_str().unwrap_or_default();
    match target.adapter.as_str() {
        "msgraph" => return msgraph::fetch(&bare, url, token, options).await,
        "gcp" => return gcp::fetch(&bare, url, token, options).await,
        "vcenter" => return vcenter::fetch(&bare, url, opt("username"), token).await,
        "proxmox" => return proxmox::fetch(&bare, url, opt("token_id"), token).await,
        "aws" => return aws::fetch(&bare, url, token, options).await,
        "huawei" => return huawei::fetch(&bare, url, token, options).await,
        "akamai" => return akamai::fetch(&bare, url, token).await,
        _ => {}
    }
    let client = http::Client::new(url, &target.token, &target.adapter, ca, &target.outbound)?;
    match target.adapter.as_str() {
        "yagra" => Ok(Fetched {
            devices: yagra::fetch(&client).await?,
            ..Fetched::default()
        }),
        "netbox" => netbox::fetch(&client).await,
        "meraki" => meraki::fetch(&client).await,
        // The CHECK on `sources.adapter` holds the same list; a row outside it cannot exist.
        _ => Err(FetchError::BadResponse),
    }
}

/// Why a run could not start.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StartError {
    /// No pull source with that id.
    NotFound,
    /// The source is being read already.
    Running,
    /// Settings › Outbound connections has the sources paused.
    Paused,
    Database,
}

impl From<sqlx::Error> for StartError {
    fn from(_: sqlx::Error) -> Self {
        StartError::Database
    }
}

/// Records a run and reads the source in the background. Returns the run's id at once.
pub(crate) async fn start_run(
    pool: &PgPool,
    source_id: Uuid,
    trigger: &str,
) -> Result<Uuid, StartError> {
    let target: Option<PullTarget> = sqlx::query_as(
        "SELECT id, adapter, url, token, ca_cert, options FROM sources \
         WHERE id = $1 AND delivery = 'pull'",
    )
    .bind(source_id)
    .fetch_optional(pool)
    .await?;
    let mut target = target.ok_or(StartError::NotFound)?;
    target.outbound = crate::settings::load(pool).await?;
    if target.outbound.sources_paused {
        return Err(StartError::Paused);
    }
    let run_id = Uuid::now_v7();
    // Both writes or neither: a run left `running` with nothing reading it would refuse every
    // later one.
    let mut tx = pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO source_runs (id, source_id, trigger) VALUES ($1, $2, $3) \
         ON CONFLICT (source_id) WHERE status = 'running' DO NOTHING",
    )
    .bind(run_id)
    .bind(source_id)
    .bind(trigger)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(StartError::Running);
    }
    // The next scheduled run counts from this one's start, whoever started it.
    sqlx::query(
        "UPDATE sources SET next_run_at = CASE WHEN interval_hours IS NULL THEN NULL \
           ELSE now() + make_interval(hours => interval_hours) END WHERE id = $1",
    )
    .bind(source_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let pool = pool.clone();
    tokio::spawn(async move { execute(&pool, target, run_id).await });
    Ok(run_id)
}

/// How a read went: what it took in, or the code and status it failed with.
type Outcome = Result<(ingest::Counts, records::RecordCounts), (&'static str, Option<i32>)>;

/// The waits between tries to save a run's end, in seconds.
const SAVE_AGAIN_AFTER: [u64; 5] = [1, 5, 15, 60, 300];

/// Reads the source and records how it went. Every failure ends the run, a panic included.
async fn execute(pool: &PgPool, target: PullTarget, run_id: Uuid) {
    let source_id = target.id;
    let work = {
        let pool = pool.clone();
        async move { read(&pool, &target, run_id).await }
    };
    end(pool, source_id, run_id, guarded(work).await).await;
}

/// Runs the read as a task of its own, so that a panic in it is an answer and not a lost run.
async fn guarded(work: impl std::future::Future<Output = Outcome> + Send + 'static) -> Outcome {
    tokio::spawn(work).await.unwrap_or_else(|e| {
        tracing::error!(error = %e, "intake: the read stopped unexpectedly");
        Err(("interrupted", None))
    })
}

async fn read(pool: &PgPool, target: &PullTarget, run_id: Uuid) -> Outcome {
    match fetch(target).await {
        Ok(found) => take_in(pool, target.id, run_id, &found).await.map_err(|e| {
            tracing::warn!(source = %target.id, error = %e, "intake: ingest failed");
            ("ingest", None)
        }),
        Err(e) => Err((e.code(), e.status())),
    }
}

/// Saves the run's end, and tries again while the database does not take it.
async fn end(pool: &PgPool, source_id: Uuid, run_id: Uuid, outcome: Outcome) {
    if let Err((code, status)) = &outcome {
        tracing::info!(source = %source_id, code, ?status, "intake: run failed");
    }
    let mut waits = SAVE_AGAIN_AFTER.into_iter();
    while let Err(e) = save_end(pool, run_id, &outcome).await {
        tracing::error!(run = %run_id, error = %e, "intake: could not record the run's end");
        let Some(secs) = waits.next() else { return };
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }
}

async fn save_end(pool: &PgPool, run_id: Uuid, outcome: &Outcome) -> Result<(), sqlx::Error> {
    match outcome {
        Ok((c, r)) => {
            sqlx::query(
                "UPDATE source_runs SET status = 'ok', finished_at = now(), seen = $2, \
                   new_objects = $3, gone = $4, linked = $5, created_cis = $6, candidates = $7, \
                   sites = $8, prefixes = $9, addresses = $10, skipped = $11, contracts = $12, \
                   people = $13 \
                 WHERE id = $1",
            )
            .bind(run_id)
            .bind(c.seen)
            .bind(c.new_objects)
            .bind(c.gone)
            .bind(c.linked)
            .bind(c.created_cis)
            .bind(c.candidates)
            .bind(r.sites)
            .bind(r.prefixes)
            .bind(r.addresses)
            .bind(r.skipped)
            .bind(r.contracts)
            .bind(r.people)
            .execute(pool)
            .await?;
        }
        Err((code, status)) => {
            sqlx::query(
                "UPDATE source_runs SET status = 'failed', finished_at = now(), error = $2, \
                   error_status = $3 WHERE id = $1",
            )
            .bind(run_id)
            .bind(code)
            .bind(status)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

/// Takes in one read: sites first (prefixes name them), then prefixes, then devices, then the
/// addresses (which name the devices' CIs).
async fn take_in(
    pool: &PgPool,
    source_id: Uuid,
    run_id: Uuid,
    found: &Fetched,
) -> Result<(ingest::Counts, records::RecordCounts), crate::api::ApiError> {
    let mut r = records::RecordCounts {
        skipped: found.unread,
        ..records::RecordCounts::default()
    };
    if let Some(sites) = &found.sites {
        records::sites(pool, source_id, sites, &mut r).await?;
    }
    if let Some(prefixes) = &found.prefixes {
        records::prefixes(pool, source_id, prefixes, &mut r).await?;
    }
    let c = ingest::ingest(pool, source_id, run_id, &found.devices, &found.kept).await?;
    if let Some(addresses) = &found.addresses {
        records::addresses(pool, source_id, addresses, &mut r).await?;
    }
    if let Some(contracts) = &found.contracts {
        records::contracts(pool, source_id, contracts, &found.kept_contracts, &mut r).await?;
    }
    if let Some(people) = &found.people {
        records::people(pool, source_id, people, &mut r).await?;
    }
    Ok((c, r))
}

/// How often the scheduler looks for a source that is due.
const TICK: Duration = Duration::from_secs(60);
/// How often the retire-candidate sweep runs.
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

/// When the scheduler last looked (Unix seconds; 0 = not yet), for Census health.
pub(crate) static LAST_TICK: AtomicI64 = AtomicI64::new(0);
/// When the retire-candidate sweep last ran, and how many candidates it put up.
pub(crate) static LAST_SWEEP: AtomicI64 = AtomicI64::new(0);
pub(crate) static LAST_SWEEP_FOUND: AtomicI64 = AtomicI64::new(0);

fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Runs for as long as the process: ends the runs a restart cut short, then starts each source
/// whose time has come.
pub(crate) async fn schedule(pool: PgPool) {
    if let Err(e) = sqlx::query(
        "UPDATE source_runs SET status = 'failed', finished_at = now(), error = 'interrupted' \
         WHERE status = 'running'",
    )
    .execute(&pool)
    .await
    {
        tracing::warn!(error = %e, "intake: could not close interrupted runs");
    }
    let mut tick = tokio::time::interval(TICK);
    let mut last_sweep: Option<std::time::Instant> = None;
    loop {
        tick.tick().await;
        LAST_TICK.store(now_unix(), Ordering::Relaxed);
        if last_sweep.is_none_or(|t| t.elapsed() >= SWEEP_EVERY) {
            last_sweep = Some(std::time::Instant::now());
            match retire::sweep(&pool).await {
                Ok(n) => {
                    LAST_SWEEP.store(now_unix(), Ordering::Relaxed);
                    LAST_SWEEP_FOUND.store(n, Ordering::Relaxed);
                }
                Err(e) => tracing::warn!(error = %e, "intake: retire-candidate sweep failed"),
            }
        }
        let due: Result<Vec<Uuid>, _> = sqlx::query_scalar(
            "SELECT id FROM sources WHERE delivery = 'pull' AND enabled \
               AND interval_hours IS NOT NULL AND (next_run_at IS NULL OR next_run_at <= now())",
        )
        .fetch_all(&pool)
        .await;
        match due {
            Ok(ids) => {
                for id in ids {
                    // A source still running from its last turn is simply skipped this minute.
                    if let Err(e) = start_run(&pool, id, "schedule").await {
                        if !matches!(e, StartError::Running | StartError::Paused) {
                            tracing::warn!(source = %id, error = ?e, "intake: scheduled run did not start");
                        }
                    }
                }
            }
            Err(e) => tracing::warn!(error = %e, "intake: could not read the schedule"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_read_that_panics_still_ends_its_run() {
        let out = guarded(async { panic!("a bug in an adapter") }).await;
        assert_eq!(out.unwrap_err(), ("interrupted", None));
    }

    #[test]
    fn a_failure_keeps_only_its_code_and_status() {
        assert_eq!(FetchError::Auth(401).code(), "auth");
        assert_eq!(FetchError::Auth(401).status(), Some(401));
        assert_eq!(FetchError::Http(503).status(), Some(503));
        assert_eq!(FetchError::Unreachable.status(), None);
        assert_eq!(FetchError::BadResponse.code(), "bad_response");
    }
}
