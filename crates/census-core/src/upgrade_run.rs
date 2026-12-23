// SPDX-License-Identifier: AGPL-3.0-only
//! Moving to another release (ADR-025, step 4): the request core hands to `census-updater`, how
//! the work reports back, and what a plan means for this database.
//!
//! Two directories, one writer each. Core writes `request`; the updater and the container it
//! starts write `status.json` and `plan.json`, on a volume core cannot write. Core is replaced in
//! the middle of the work, so nothing about a run is kept in this process: any core, the new one
//! included, reads the same files.
//!
//! The shell side (`docker/census-upgrade.sh`) fetches, looks and reports. Every judgement a wrong
//! comparison could spoil (versions, migrations, how far back is possible) is made here.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::{audit_as, ApiError};
use crate::migrate::{self, Listing};
use crate::upgrade::{Host, Version};

/// How long a plan stands. The shell side holds the same limit.
const PLAN_LIFE: i64 = 3600;
/// How long the updater gets to take a request (it looks every 2 seconds). Longer than the age at
/// which the updater refuses one, so a request called failed here can never run later.
const TAKE_WITHIN: i64 = 30;
const RECORD_EVERY: Duration = Duration::from_secs(5);

/// The steps of a run, in order.
#[cfg(test)]
pub(crate) const STEPS: [&str; 9] = [
    "start", "check", "pull", "plan", "backup", "wait", "switch", "verify", "return",
];

/// Why a run failed. `no_answer` is core's own; the shell side says the others.
#[cfg(test)]
pub(crate) const ERRORS: [&str; 19] = [
    "backup",
    "compose",
    "directory",
    "disk",
    "image",
    "intake_running",
    "interrupted",
    "no_answer",
    "not_healthy",
    "plan_expired",
    "postgres",
    "postgres_change",
    "postgres_major",
    "pull",
    "rejected",
    "returned",
    "start",
    "switch",
    "unexpected",
];

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[schema(as = UpgradeMode)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    /// Fetch the release and look at it. Nothing that runs is touched.
    Plan,
    /// Move to what a plan found.
    Apply,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Plan => "plan",
            Mode::Apply => "apply",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[schema(as = UpgradeState)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Running,
    Succeeded,
    Failed,
}

/// `status.json`: the latest run, as the updater or its worker last said.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, utoipa::ToSchema)]
#[schema(as = UpgradeRun)]
pub(crate) struct Run {
    pub(crate) id: Uuid,
    pub(crate) mode: Mode,
    pub(crate) tag: String,
    /// The image tag that was running when it began.
    pub(crate) from: Option<String>,
    pub(crate) state: State,
    pub(crate) step: String,
    pub(crate) error: Option<String>,
    /// What Docker or the database said, cut to one line.
    pub(crate) detail: Option<String>,
    /// The backup's directory, beside the composition on the host.
    pub(crate) backup: Option<String>,
    #[serde(serialize_with = "as_rfc3339")]
    pub(crate) started_at: i64,
    #[serde(serialize_with = "as_rfc3339")]
    pub(crate) updated_at: i64,
}

fn as_rfc3339<S: serde::Serializer>(at: &i64, s: S) -> Result<S::Ok, S::Error> {
    let at = OffsetDateTime::from_unix_timestamp(*at).unwrap_or(OffsetDateTime::UNIX_EPOCH);
    time::serde::rfc3339::serialize(&at, s)
}

/// What core asked for last. It is the file the updater reads, one `key=value` a line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    id: Uuid,
    at: i64,
    mode: Mode,
    tag: String,
    plan: Option<Uuid>,
    postgres_ok: bool,
    /// Whether the worker may put this version back by itself when the new one does not start.
    return_ok: bool,
}

impl Asked {
    fn render(&self) -> String {
        format!(
            "id={}\nat={}\nmode={}\ntag={}\nplan={}\npostgres_ok={}\nreturn_ok={}\n",
            self.id,
            self.at,
            self.mode.as_str(),
            self.tag,
            self.plan.map(|p| p.to_string()).unwrap_or_default(),
            u8::from(self.postgres_ok),
            u8::from(self.return_ok),
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let field = |k: &str| {
            text.lines()
                .find_map(|l| l.split_once('=').filter(|(n, _)| *n == k).map(|(_, v)| v))
        };
        Some(Self {
            id: field("id")?.parse().ok()?,
            at: field("at")?.parse().ok()?,
            mode: match field("mode")? {
                "plan" => Mode::Plan,
                "apply" => Mode::Apply,
                _ => return None,
            },
            tag: field("tag")?.to_owned(),
            plan: field("plan").and_then(|p| p.parse().ok()),
            postgres_ok: field("postgres_ok") == Some("1"),
            return_ok: field("return_ok") == Some("1"),
        })
    }
}

/// The latest run, seen from both sides: a request the updater has not taken yet is already
/// running, and one it never took has failed.
fn latest(asked: Option<Asked>, said: Option<Run>, now: i64) -> Option<Run> {
    let Some(a) = asked else { return said };
    if said.as_ref().is_some_and(|r| r.id == a.id) {
        return said;
    }
    let waiting = now - a.at <= TAKE_WITHIN;
    Some(Run {
        id: a.id,
        mode: a.mode,
        tag: a.tag,
        from: None,
        state: if waiting {
            State::Running
        } else {
            State::Failed
        },
        step: "start".to_owned(),
        error: (!waiting).then(|| "no_answer".to_owned()),
        detail: None,
        backup: None,
        started_at: a.at,
        updated_at: a.at,
    })
}

/// `plan.json`: what the worker found in the release it fetched.
#[derive(Deserialize, Debug, Clone)]
pub(crate) struct PlanFile {
    id: Uuid,
    pub(crate) tag: String,
    made_at: i64,
    pub(crate) commit: String,
    pub(crate) core_image: String,
    pub(crate) web_image: String,
    postgres_from: String,
    postgres_to: String,
    /// What the release's own `census-core migrations` printed.
    listing: Listing,
}

#[derive(Serialize, Debug, PartialEq, Eq, utoipa::ToSchema)]
pub(crate) struct NewMigration {
    version: i64,
    description: String,
}

#[derive(Serialize, Debug, PartialEq, Eq, utoipa::ToSchema)]
pub(crate) struct PostgresChange {
    from: String,
    to: String,
}

/// Why a release that was fetched cannot run here.
#[derive(Serialize, Debug, PartialEq, Eq, Clone, Copy, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Blocker {
    /// The image is not the version its tag says.
    VersionMismatch,
    /// Older than what this database can still run.
    BelowFloor,
    /// This database carries migrations that release does not know, and not only newer ones.
    SchemaUnknown,
}

impl Blocker {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Blocker::VersionMismatch => "version_mismatch",
            Blocker::BelowFloor => "below_floor",
            Blocker::SchemaUnknown => "schema_unknown",
        }
    }
}

/// What moving would do, for a person to read before they say yes.
#[derive(Serialize, Debug, PartialEq, Eq, utoipa::ToSchema)]
#[schema(as = UpgradePlan)]
pub(crate) struct Plan {
    pub(crate) id: Uuid,
    pub(crate) tag: String,
    /// What the release would add to the database.
    migrations: Vec<NewMigration>,
    /// Set when the PostgreSQL image changes too; that needs a yes of its own.
    pub(crate) postgres: Option<PostgresChange>,
    /// Whether the running version can still use the database afterwards.
    can_return: bool,
    pub(crate) blocker: Option<Blocker>,
}

fn judge(p: &PlanFile, running: &str, applied: &[i64], floor: Option<&str>) -> Plan {
    let have: BTreeSet<i64> = applied.iter().copied().collect();
    let embedded: Vec<i64> = p.listing.migrations.iter().map(|m| m.version).collect();
    let new: Vec<_> = p
        .listing
        .migrations
        .iter()
        .filter(|m| !have.contains(&m.version))
        .collect();
    let target = Version::parse(&p.tag);
    let floor = floor.and_then(migrate::parse_version);
    let blocker = if target.is_none() || target != Version::parse(&p.listing.core_version) {
        Some(Blocker::VersionMismatch)
    } else if target.as_ref().zip(floor).is_some_and(|(t, f)| t.base < f) {
        Some(Blocker::BelowFloor)
    } else if !migrate::ahead(&embedded, applied).is_empty()
        && !migrate::relax_ignore_missing(&embedded, applied)
    {
        Some(Blocker::SchemaUnknown)
    } else {
        None
    };
    let running = migrate::parse_version(running);
    let can_return = new
        .iter()
        .filter_map(|m| m.min_core.as_deref().and_then(migrate::parse_version))
        .all(|min| running.is_some_and(|r| r >= min));
    Plan {
        id: p.id,
        tag: p.tag.clone(),
        migrations: new
            .iter()
            .map(|m| NewMigration {
                version: m.version,
                description: m.description.clone(),
            })
            .collect(),
        postgres: (p.postgres_from != p.postgres_to).then(|| PostgresChange {
            from: p.postgres_from.clone(),
            to: p.postgres_to.clone(),
        }),
        can_return,
        blocker,
    }
}

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

fn read_json<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> Option<T> {
    let text = std::fs::read_to_string(dir.join(name)).ok()?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::warn!(file = name, error = %e, "the updater's file does not read");
            None
        }
    }
}

impl Host {
    pub(crate) fn run(&self) -> Option<Run> {
        let asked = self
            .request_dir
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join("request")).ok())
            .and_then(|t| Asked::parse(&t));
        latest(
            asked,
            self.dir.as_ref().and_then(|d| read_json(d, "status.json")),
            now(),
        )
    }

    /// The plan that still stands, if there is one.
    pub(crate) fn plan_file(&self) -> Option<PlanFile> {
        let p: PlanFile = read_json(self.dir.as_ref()?, "plan.json")?;
        (now() - p.made_at < PLAN_LIFE).then_some(p)
    }

    /// Hands the updater a request. Written whole or not at all, so it is never read half done.
    fn ask(&self, a: &Asked) -> std::io::Result<()> {
        let dir = self
            .request_dir
            .as_ref()
            .ok_or(std::io::ErrorKind::NotFound)?;
        let tmp = dir.join("request.tmp");
        std::fs::write(&tmp, a.render())?;
        std::fs::rename(tmp, dir.join("request"))
    }
}

/// The standing plan, judged against the database as it is now.
pub(crate) async fn plan(pool: &PgPool, host: &Host) -> Result<Option<Plan>, ApiError> {
    let Some(file) = host.plan_file() else {
        return Ok(None);
    };
    let applied = migrate::applied_versions(pool).await;
    let floor = migrate::rollback_floor(pool).await?;
    Ok(Some(judge(
        &file,
        env!("CARGO_PKG_VERSION"),
        &applied,
        floor.as_deref(),
    )))
}

fn cannot_ask(e: &std::io::Error) -> ApiError {
    tracing::error!(error = %e, "the upgrade request could not be written");
    ApiError::invalid("upgrade_request_failed")
}

fn refuse_while_running(host: &Host) -> Result<(), ApiError> {
    if host.run().is_some_and(|r| r.state == State::Running) {
        return Err(ApiError::invalid("already_running"));
    }
    Ok(())
}

/// Asks for a release to be fetched and looked at. The caller has checked that the mechanism is
/// `Ready` and that `tag` is a release that can be moved to.
pub(crate) async fn ask_plan(host: &Host, tag: &str) -> Result<(), ApiError> {
    let _one = host.asking.lock().await;
    refuse_while_running(host)?;
    host.ask(&Asked {
        id: Uuid::now_v7(),
        at: now(),
        mode: Mode::Plan,
        tag: tag.to_owned(),
        plan: None,
        postgres_ok: false,
        return_ok: false,
    })
    .map_err(|e| cannot_ask(&e))
}

/// Asks for the move a plan described, and records who asked.
pub(crate) async fn ask_apply(
    pool: &PgPool,
    host: &Host,
    plan_id: Uuid,
    postgres_ok: bool,
) -> Result<(), ApiError> {
    let _one = host.asking.lock().await;
    refuse_while_running(host)?;
    let expired = || ApiError::invalid("plan_expired");
    let file = host
        .plan_file()
        .filter(|p| p.id == plan_id)
        .ok_or_else(expired)?;
    let plan = plan(pool, host)
        .await?
        .filter(|p| p.id == plan_id)
        .ok_or_else(expired)?;
    if let Some(b) = plan.blocker {
        return Err(ApiError::invalid(b.code()));
    }
    if plan.postgres.is_some() && !postgres_ok {
        return Err(ApiError::invalid("postgres_change"));
    }
    // Said early to the person asking; the worker looks again just before it stops anything.
    let reading: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM source_runs WHERE status = 'running')")
            .fetch_one(pool)
            .await?;
    if reading {
        return Err(ApiError::invalid("intake_running"));
    }
    let id = Uuid::now_v7();
    let (actor, via) = crate::auth::current_actor();
    let mut tx = pool.begin().await?;
    audit_as(
        &mut tx,
        &actor,
        via,
        ENTITY,
        id,
        "create",
        None::<&()>,
        &json!({
            "name": file.tag,
            "from": env!("CARGO_PKG_VERSION"),
            "commit": file.commit,
            "core_image": file.core_image,
            "web_image": file.web_image,
        }),
    )
    .await?;
    tx.commit().await?;
    host.ask(&Asked {
        id,
        at: now(),
        mode: Mode::Apply,
        tag: file.tag,
        plan: Some(plan_id),
        postgres_ok,
        return_ok: plan.can_return,
    })
    .map_err(|e| cannot_ask(&e))
}

// --- The audit log ---

const ENTITY: &str = "upgrade";

/// Writes how each move ended into the audit log. The core that asked is gone by then, so it is
/// whichever core runs when the result is there, and it keeps looking: the new core starts before
/// the worker has finished checking it.
pub(crate) async fn record_results(pool: PgPool, host: std::sync::Arc<Host>) {
    if !host.installed() {
        return;
    }
    let mut tick = tokio::time::interval(RECORD_EVERY);
    let mut recorded = None;
    loop {
        tick.tick().await;
        let Some(run) = host.run() else { continue };
        if recorded == Some(run.id) || run.mode != Mode::Apply || run.state == State::Running {
            continue;
        }
        match record(&pool, &run).await {
            Ok(()) => recorded = Some(run.id),
            Err(e) => tracing::warn!(error = ?e, "the upgrade's result was not recorded"),
        }
    }
}

/// Once per run, and only for a run some core asked for.
async fn record(pool: &PgPool, run: &Run) -> Result<(), ApiError> {
    let mut tx = pool.begin().await?;
    let asked_by: Option<String> = sqlx::query_scalar(
        "SELECT actor FROM audit_log a WHERE entity = $1 AND entity_id = $2 AND action = 'create' \
           AND NOT EXISTS (SELECT 1 FROM audit_log r WHERE r.entity = a.entity \
                           AND r.entity_id = a.entity_id AND r.action = 'update')",
    )
    .bind(ENTITY)
    .bind(run.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(actor) = asked_by else { return Ok(()) };
    audit_as(
        &mut tx,
        &actor,
        "system",
        ENTITY,
        run.id,
        "update",
        Some(&json!({ "name": run.tag, "state": State::Running })),
        &json!({
            "name": run.tag,
            "state": run.state,
            "step": run.step,
            "error": run.error,
            "detail": run.detail,
            "backup": run.backup,
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[path = "upgrade_run_test.rs"]
mod tests;
