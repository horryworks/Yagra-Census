// SPDX-License-Identifier: AGPL-3.0-only
//! Upgrading from the WebUI (ADR-025): what this host allows, whether the updater answers, and
//! which releases there are to move to.
//!
//! What the host allows comes from its environment and nowhere else: no request can name a
//! registry, a token or a directory. A person can only narrow it (switch it off, pause outbound
//! connections).
//!
//! core reads the list of releases itself, through the one HTTP client the intake uses, so the
//! registry is reached with its certificate checked and through the configured proxy. The
//! `census-updater` container has no network at all; it writes a heartbeat to a volume core can
//! only read. Moving to a release is `upgrade_run`.

use std::cmp::Ordering;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::intake::http::{Client, Request};
use crate::intake::FetchError;
use crate::settings::{self, OutboundSettings, UpgradeSettings};

pub(crate) const DEFAULT_REGISTRY: &str = "ghcr.io/horryworks";
/// Both images must carry a tag for it to be a release: a half-finished publish is not offered.
const IMAGES: [&str; 2] = ["census-core", "census-web"];
/// The updater writes every 10 seconds; this many without a word means it is gone.
const HEARTBEAT_FRESH: i64 = 60;
/// The longest one check may take, the token request included.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const PAGE: usize = 1000;
const MAX_PAGES: usize = 20;
/// How often the daily check looks at whether it is due.
const TICK: Duration = Duration::from_secs(300);

/// What the host's environment gives this deployment.
#[derive(Default)]
pub(crate) struct Host {
    /// Where the updater leaves its files. `None`: this deployment has no updater.
    pub(crate) dir: Option<PathBuf>,
    /// Where core leaves a request for the updater (`upgrade_run`).
    pub(crate) request_dir: Option<PathBuf>,
    /// `host/path` the images are under.
    registry: String,
    /// A token that may read the images, while they are private.
    token: Option<String>,
    /// Held while a check runs, so two do not run at once.
    checking: tokio::sync::Mutex<()>,
    /// Held while a request is written, so two do not pass the same "nothing is running".
    pub(crate) asking: tokio::sync::Mutex<()>,
}

impl Host {
    pub(crate) fn from_env() -> Self {
        Self::from_lookup(|n| std::env::var(n).ok())
    }

    pub(crate) fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let set = |n: &str| get(n).filter(|v| !v.trim().is_empty());
        Self {
            dir: set("CENSUS_UPGRADE_DIR").map(PathBuf::from),
            request_dir: set("CENSUS_UPGRADE_REQUEST_DIR").map(PathBuf::from),
            registry: set("CENSUS_IMAGE_REPO")
                .map(|r| r.trim().trim_end_matches('/').to_owned())
                .unwrap_or_else(|| DEFAULT_REGISTRY.to_owned()),
            token: set("CENSUS_REGISTRY_TOKEN").map(|t| t.trim().to_owned()),
            checking: tokio::sync::Mutex::default(),
            asking: tokio::sync::Mutex::default(),
        }
    }

    pub(crate) fn installed(&self) -> bool {
        self.dir.is_some()
    }

    pub(crate) fn registry(&self) -> &str {
        &self.registry
    }

    /// The registry's base URL and the path of the images under it. Only a registry on this very
    /// machine is spoken to in plain HTTP.
    pub(crate) fn registry_url(&self) -> (String, &str) {
        let (host, path) = self
            .registry
            .split_once('/')
            .unwrap_or((&self.registry, ""));
        let name = host.rsplit_once(':').map_or(host, |(h, _)| h);
        let scheme = if matches!(name, "localhost" | "127.0.0.1") {
            "http"
        } else {
            "https"
        };
        (format!("{scheme}://{host}"), path)
    }

    fn heartbeat_fresh(&self, now: i64) -> bool {
        #[derive(Deserialize)]
        struct Beat {
            at: i64,
        }
        self.dir
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join("heartbeat.json")).ok())
            .and_then(|s| serde_json::from_str::<Beat>(&s).ok())
            .is_some_and(|b| (now - b.at).abs() <= HEARTBEAT_FRESH)
    }

    pub(crate) fn mechanism(&self, up: &UpgradeSettings, out: &OutboundSettings) -> Mechanism {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        mechanism(
            self.installed(),
            self.heartbeat_fresh(now),
            up.enabled,
            out.sources_paused,
        )
    }
}

/// Whether this deployment can upgrade itself from the WebUI. "Never had it", "it died" and
/// "someone switched it off" call for different next steps, so each is its own state.
#[derive(Serialize, Debug, PartialEq, Eq, Clone, Copy, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mechanism {
    /// No updater is wired into this deployment.
    Unsupported,
    /// One is, and it is not answering: a fault.
    Absent,
    /// Switched off on this page.
    Stopped,
    /// Outbound connections are paused.
    Paused,
    Ready,
}

/// `installed` is what the host wired, not whether the updater answers: judging by the heartbeat
/// would make the page go quiet exactly when the updater breaks. A dead updater is named before a
/// switch someone chose, because the fault is the news.
fn mechanism(installed: bool, alive: bool, enabled: bool, paused: bool) -> Mechanism {
    if !installed {
        Mechanism::Unsupported
    } else if !alive {
        Mechanism::Absent
    } else if !enabled {
        Mechanism::Stopped
    } else if paused {
        Mechanism::Paused
    } else {
        Mechanism::Ready
    }
}

// --- Releases ---

/// A release tag's version. Only `v1.2.3` and `v1.2.3-beta1` are releases; every other tag in the
/// registry is ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    pub(crate) base: (u64, u64, u64),
    pre: Option<String>,
}

impl Version {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        let s = s.strip_prefix('v').unwrap_or(s);
        if s.len() > 60 {
            return None;
        }
        let (base, pre) = match s.split_once('-') {
            Some((b, p)) => (b, Some(p)),
            None => (s, None),
        };
        let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        if !base.split('.').all(digits) {
            return None;
        }
        if pre.is_some_and(|p| {
            p.is_empty() || !p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
        }) {
            return None;
        }
        Some(Self {
            base: crate::migrate::parse_version(base)?,
            pre: pre.map(str::to_owned),
        })
    }

    fn from_tag(tag: &str) -> Option<Self> {
        tag.starts_with('v').then(|| Self::parse(tag)).flatten()
    }
}

/// Runs of digits compare as numbers and the rest as text, so beta10 is after beta2.
fn natural(a: &str, b: &str) -> Ordering {
    fn runs(s: &str) -> Vec<Result<u64, &str>> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(first) = rest.bytes().next() {
            let digit = first.is_ascii_digit();
            let end = rest
                .bytes()
                .position(|b| b.is_ascii_digit() != digit)
                .unwrap_or(rest.len());
            let (run, tail) = rest.split_at(end);
            out.push(match run.parse() {
                Ok(n) if digit => Ok(n),
                _ => Err(run),
            });
            rest = tail;
        }
        out
    }
    runs(a).cmp(&runs(b))
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        self.base
            .cmp(&o.base)
            .then_with(|| match (&self.pre, &o.pre) {
                (None, None) => Ordering::Equal,
                // 1.0.0 is after every 1.0.0-beta.
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => natural(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// What moving to a release would be.
#[derive(Serialize, Debug, PartialEq, Eq, Clone, Copy, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Direction {
    Upgrade,
    /// The release that is running.
    Current,
    /// The running version's number, but a development build is running: not this release.
    Same,
    Rollback,
}

#[derive(Serialize, Debug, PartialEq, Eq, utoipa::ToSchema)]
pub(crate) struct Release {
    pub(crate) tag: String,
    pub(crate) direction: Direction,
    /// Older than what this database can still run (`schema_compat`). Listed and refused, not
    /// hidden: a version that seems to be missing is worse than one that says why it cannot run.
    pub(crate) below_floor: bool,
}

/// The releases among `tags`, newest first, each judged against what is running.
pub(crate) fn releases(
    tags: &[String],
    running: &str,
    release_build: bool,
    floor: Option<&str>,
) -> Vec<Release> {
    let running = Version::parse(running);
    let floor = floor.and_then(crate::migrate::parse_version);
    let mut found: Vec<(Version, &String)> = tags
        .iter()
        .filter_map(|t| Version::from_tag(t).map(|v| (v, t)))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.dedup_by(|a, b| a.1 == b.1);
    found
        .into_iter()
        .map(|(v, tag)| {
            let direction = match running.as_ref().map(|r| v.cmp(r)) {
                Some(Ordering::Less) => Direction::Rollback,
                Some(Ordering::Equal) if release_build => Direction::Current,
                Some(Ordering::Equal) => Direction::Same,
                Some(Ordering::Greater) | None => Direction::Upgrade,
            };
            Release {
                tag: tag.clone(),
                direction,
                below_floor: floor.is_some_and(|f| v.base < f),
            }
        })
        .collect()
}

/// The release tags both images carry.
async fn fetch_tags(host: &Host, out: &OutboundSettings) -> Result<Vec<String>, FetchError> {
    let (base, path) = host.registry_url();
    let open = Client::bare(&base, None, out)?;
    let service = base.split_once("://").map_or("", |(_, h)| h).to_owned();
    let mut common: Option<Vec<String>> = None;
    for image in IMAGES {
        let repo = if path.is_empty() {
            image.to_owned()
        } else {
            format!("{path}/{image}")
        };
        let client = authorize(&open, &service, &repo, host.token.as_deref()).await?;
        let tags = list_tags(&client, &repo).await?;
        common = Some(match common {
            None => tags,
            Some(seen) => seen.into_iter().filter(|t| tags.contains(t)).collect(),
        });
    }
    Ok(common.unwrap_or_default())
}

/// Trades the host's token (or none, for a public image) for one that reads `repo`, at the
/// registry's own `/token` as GHCR does it. A registry without that endpoint needs no token.
async fn authorize(
    open: &Client,
    service: &str,
    repo: &str,
    token: Option<&str>,
) -> Result<Client, FetchError> {
    let base = open.base().clone();
    let query = [
        ("service", service.to_owned()),
        ("scope", format!("repository:{repo}:pull")),
    ];
    let mut req = Request::get("token", &query);
    if let Some(t) = token {
        // The user name is not looked at when the password is a token.
        let basic = data_encoding::BASE64.encode(format!("x:{t}").as_bytes());
        req = req.header("authorization", &format!("Basic {basic}"))?;
    }
    match open.json(req).await {
        Ok(v) => {
            let t = v["token"].as_str().ok_or(FetchError::BadResponse)?;
            open.with_auth(&base, "authorization", &format!("Bearer {t}"))
        }
        Err(FetchError::Http(404)) => Ok(open.clone()),
        Err(e) => Err(e),
    }
}

/// Every release tag of one image. An image nobody has published yet has none.
async fn list_tags(client: &Client, repo: &str) -> Result<Vec<String>, FetchError> {
    let url = format!("v2/{repo}/tags/list");
    let mut all = Vec::new();
    let mut last: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = vec![("n", PAGE.to_string())];
        if let Some(l) = &last {
            query.push(("last", l.clone()));
        }
        let page = match client.json(Request::get(&url, &query)).await {
            Ok(v) => v,
            Err(FetchError::Http(404)) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        // `null` is how some registries say an image has no tags left.
        let tags: Vec<String> = match &page["tags"] {
            serde_json::Value::Null => Vec::new(),
            v => serde_json::from_value(v.clone()).map_err(|_| FetchError::BadResponse)?,
        };
        let next = tags.last().cloned();
        all.extend(tags.into_iter().filter(|t| Version::from_tag(t).is_some()));
        // A registry may cap a page below what was asked, so only an empty page is the end; one
        // that ignores `last` answers the same page again.
        if next.is_none() || next == last {
            break;
        }
        last = next;
    }
    Ok(all)
}

// --- The last check ---

#[derive(sqlx::FromRow, Default)]
pub(crate) struct LastCheck {
    pub(crate) checked_at: Option<OffsetDateTime>,
    pub(crate) error: Option<String>,
    pub(crate) error_status: Option<i32>,
    pub(crate) tags: Vec<String>,
}

pub(crate) async fn last_check(pool: &PgPool, registry: &str) -> Result<LastCheck, sqlx::Error> {
    Ok(sqlx::query_as(
        "SELECT checked_at, error, error_status, tags FROM release_check WHERE registry = $1",
    )
    .bind(registry)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

#[derive(Debug)]
pub(crate) enum CheckError {
    AlreadyRunning,
    Database(sqlx::Error),
}

/// Reads the registry now and records what came of it. A registry that does not answer is a
/// recorded result, not an error of this call. The caller has checked that the mechanism is
/// `Ready`.
pub(crate) async fn check(
    pool: &PgPool,
    host: &Host,
    out: &OutboundSettings,
) -> Result<(), CheckError> {
    let _one = host
        .checking
        .try_lock()
        .map_err(|_| CheckError::AlreadyRunning)?;
    let result = tokio::time::timeout(CHECK_TIMEOUT, fetch_tags(host, out))
        .await
        .unwrap_or(Err(FetchError::Timeout));
    let (tags, error) = match result {
        Ok(t) => (Some(t), None),
        Err(e) => (None, Some(e)),
    };
    if let Some(e) = error {
        tracing::warn!(registry = %host.registry, error = e.code(), status = ?e.status(), "release check failed");
    }
    sqlx::query(
        "INSERT INTO release_check (registry, checked_at, error, error_status, tags) \
         VALUES ($1, now(), $2, $3, COALESCE($4, '{}')) \
         ON CONFLICT (only_row) DO UPDATE SET registry = EXCLUDED.registry, \
             checked_at = EXCLUDED.checked_at, error = EXCLUDED.error, \
             error_status = EXCLUDED.error_status, \
             tags = COALESCE($4, CASE WHEN release_check.registry = EXCLUDED.registry \
                                      THEN release_check.tags ELSE '{}' END)",
    )
    .bind(&host.registry)
    .bind(error.map(FetchError::code))
    .bind(error.and_then(FetchError::status))
    .bind(tags)
    .execute(pool)
    .await
    .map_err(CheckError::Database)?;
    Ok(())
}

/// Checks once a day, only while someone has switched that on and nothing is stopped or paused.
/// Every setting is read again each time, so a switch takes effect without a restart.
pub(crate) async fn schedule(pool: PgPool, host: std::sync::Arc<Host>) {
    if !host.installed() {
        return;
    }
    let mut tick = tokio::time::interval(TICK);
    loop {
        tick.tick().await;
        if let Err(e) = check_if_due(&pool, &host).await {
            tracing::warn!(error = ?e, "the daily release check did not run");
        }
    }
}

async fn check_if_due(pool: &PgPool, host: &Host) -> Result<(), CheckError> {
    let db = CheckError::Database;
    let up = settings::load_upgrade(pool).await.map_err(db)?;
    let out: OutboundSettings = settings::load(pool).await.map_err(db)?;
    if !up.daily_check || host.mechanism(&up, &out) != Mechanism::Ready {
        return Ok(());
    }
    let last = last_check(pool, &host.registry).await.map_err(db)?;
    let due = last
        .checked_at
        .is_none_or(|t| OffsetDateTime::now_utc() - t >= time::Duration::hours(24));
    if !due {
        return Ok(());
    }
    match check(pool, host, &out).await {
        // Someone pressed "Check now" at this very moment.
        Err(CheckError::AlreadyRunning) => Ok(()),
        r => r,
    }
}

#[cfg(test)]
#[path = "upgrade_test.rs"]
mod tests;
