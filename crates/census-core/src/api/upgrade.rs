// SPDX-License-Identifier: AGPL-3.0-only
//! Settings › Upgrade (ADR-025): what is running, which releases there are, and moving to one.
//!
//! - `GET /system/upgrade` (`manage_settings`): version, commit, build profile, the schema this
//!   database carries against the one this binary embeds, the rollback floor, the state of the
//!   upgrade mechanism, and the releases the last check found.
//! - `POST /system/upgrade/check`: asks the registry now, and answers as the GET does. A registry
//!   that does not answer is `check.error`, not a failed request.
//! - `POST /system/upgrade/plan` `{tag}`: fetches a release and looks at it. Nothing that runs is
//!   touched; the GET then carries `plan`.
//! - `POST /system/upgrade` `{plan, postgres_ok}`: moves to what that plan found, forward or back.
//!   Both answer at once with the run they started, and the GET follows it.
//! - `PUT /system/upgrade/settings`: the switch, and the daily check.
//!
//! Every write needs `manage_settings` and `manage_access` together, which only Admin holds and an
//! API token never does.

use axum::{
    extract::{rejection::JsonRejection, State},
    routing::{get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::ErrorBody;
use super::ledger::body_object;
use super::system::{parse_group, rfc3339, save_group};
use super::{ApiError, AppState};
use crate::migrate;
use crate::settings::{self, OutboundSettings, UpgradeSettings};
use crate::upgrade::{self as mech, CheckError, Direction, Mechanism, Release};
use crate::upgrade_run::{self as runs, Plan, Run};

/// This domain's part of the OpenAPI document (`super::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(upgrade, apply, plan, check, put_settings))]
pub(crate) struct Doc;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/system/upgrade", get(upgrade).post(apply))
        .route("/system/upgrade/plan", post(plan))
        .route("/system/upgrade/check", post(check))
        .route("/system/upgrade/settings", put(put_settings))
}

/// The commit an image was built from (`/etc/census-source-ref`), or `dev` outside an image.
pub(crate) fn source_ref() -> String {
    std::fs::read_to_string("/etc/census-source-ref")
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| "dev".to_owned())
}

/// How the running binary was built (`/etc/census-build-profile`).
#[derive(Serialize, Debug, PartialEq, Eq, Clone, Copy, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BuildProfile {
    /// Built by a release from a tag.
    Release,
    /// Built from a working tree: a development image, or `cargo run` (no file at all).
    Dev,
    /// The file says something this binary does not know.
    Unknown,
}

fn build_profile_from(text: Option<&str>) -> BuildProfile {
    match text.map(str::trim) {
        None => BuildProfile::Dev,
        Some("release") => BuildProfile::Release,
        Some("dev") => BuildProfile::Dev,
        Some(_) => BuildProfile::Unknown,
    }
}

pub(crate) fn build_profile() -> BuildProfile {
    build_profile_from(
        std::fs::read_to_string("/etc/census-build-profile")
            .ok()
            .as_deref(),
    )
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(as = SchemaState)]
struct Schema {
    /// The newest migration applied to this database.
    applied: Option<i64>,
    /// The newest migration this binary embeds.
    embedded: Option<i64>,
    /// Applied migrations this binary does not know: non-empty only after a rollback.
    ahead: Vec<i64>,
    /// The oldest census-core this database can still run, if a migration narrowed the schema.
    rollback_floor: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
struct Upgrade {
    mechanism: Mechanism,
    version: &'static str,
    commit: String,
    build_profile: BuildProfile,
    schema: Schema,
    settings: UpgradeSettings,
    check: Check,
    /// Newest first. Empty until a check has run.
    releases: Vec<Release>,
    /// The latest plan or move, running or over.
    run: Option<Run>,
    /// What the last release fetched would do, while that still stands.
    plan: Option<Plan>,
}

/// The last time the registry was asked.
#[derive(Serialize, utoipa::ToSchema)]
#[schema(as = ReleaseCheck)]
struct Check {
    at: Option<String>,
    /// Why it failed, as the intake's codes (`auth`, `timeout`, …). `releases` is then what the
    /// last good check found.
    error: Option<String>,
    error_status: Option<i32>,
}

/// Refuses unless the host, the updater and both switches allow it.
async fn ready(st: &AppState) -> Result<OutboundSettings, ApiError> {
    let up = settings::load_upgrade(&st.pool).await?;
    let out: OutboundSettings = settings::load(&st.pool).await?;
    match st.upgrade.mechanism(&up, &out) {
        Mechanism::Ready => Ok(out),
        Mechanism::Unsupported => Err(ApiError::invalid("upgrade_unsupported")),
        Mechanism::Absent => Err(ApiError::invalid("upgrade_absent")),
        Mechanism::Stopped => Err(ApiError::invalid("upgrade_stopped")),
        Mechanism::Paused => Err(ApiError::invalid("sources_paused")),
    }
}

#[utoipa::path(
    post, path = "/api/v1/system/upgrade/check", tag = "upgrade",
    summary = "Ask the registry for releases",
    responses(
        (status = 200, description = "OK", body = Upgrade),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn check(State(st): State<AppState>) -> Result<Json<Upgrade>, ApiError> {
    let out = ready(&st).await?;
    mech::check(&st.pool, &st.upgrade, &out)
        .await
        .map_err(|e| match e {
            CheckError::AlreadyRunning => ApiError::invalid("already_running"),
            CheckError::Database(e) => e.into(),
        })?;
    upgrade(State(st)).await
}

#[derive(Deserialize, utoipa::ToSchema)]
struct PlanRequest {
    tag: String,
}

#[utoipa::path(
    post, path = "/api/v1/system/upgrade/plan", tag = "upgrade",
    summary = "Work out what a move would change",
    request_body = PlanRequest,
    responses(
        (status = 200, description = "OK", body = Upgrade),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn plan(
    State(st): State<AppState>,
    body: Result<Json<PlanRequest>, JsonRejection>,
) -> Result<Json<Upgrade>, ApiError> {
    let Json(req) = body.map_err(|_| ApiError::invalid("invalid_body"))?;
    ready(&st).await?;
    // Only a release the registry listed: a request never brings a name of its own.
    let last = mech::last_check(&st.pool, st.upgrade.registry()).await?;
    let floor = migrate::rollback_floor(&st.pool).await?;
    let release = mech::releases(
        &last.tags,
        env!("CARGO_PKG_VERSION"),
        build_profile() == BuildProfile::Release,
        floor.as_deref(),
    )
    .into_iter()
    .find(|r| r.tag == req.tag)
    .ok_or(ApiError::invalid_field("unknown_release", "tag"))?;
    if release.below_floor {
        return Err(ApiError::invalid("below_floor"));
    }
    if release.direction == Direction::Current {
        return Err(ApiError::invalid("already_current"));
    }
    runs::ask_plan(&st.upgrade, &release.tag).await?;
    upgrade(State(st)).await
}

#[derive(Deserialize, utoipa::ToSchema)]
struct ApplyRequest {
    plan: uuid::Uuid,
    /// Yes to another PostgreSQL image as well, when the plan has one.
    #[serde(default)]
    postgres_ok: bool,
}

#[utoipa::path(
    post, path = "/api/v1/system/upgrade", tag = "upgrade",
    summary = "Move to a planned release",
    request_body = ApplyRequest,
    responses(
        (status = 200, description = "OK", body = Upgrade),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn apply(
    State(st): State<AppState>,
    body: Result<Json<ApplyRequest>, JsonRejection>,
) -> Result<Json<Upgrade>, ApiError> {
    let Json(req) = body.map_err(|_| ApiError::invalid("invalid_body"))?;
    ready(&st).await?;
    runs::ask_apply(&st.pool, &st.upgrade, req.plan, req.postgres_ok).await?;
    upgrade(State(st)).await
}

#[utoipa::path(
    put, path = "/api/v1/system/upgrade/settings", tag = "upgrade",
    summary = "Change the upgrade settings",
    request_body = Object,
    responses(
        (status = 200, description = "OK", body = Upgrade),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn put_settings(
    State(st): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Upgrade>, ApiError> {
    let before = settings::load_upgrade(&st.pool).await?;
    let s: UpgradeSettings = parse_group(&before, body_object(body)?)?;
    save_group(&st, &s, &before).await?;
    upgrade(State(st)).await
}

#[utoipa::path(
    get, path = "/api/v1/system/upgrade", tag = "upgrade",
    summary = "The running version and the releases it can move to",
    responses(
        (status = 200, description = "OK", body = Upgrade),
        (status = "4XX", description = "Refused", body = ErrorBody),
    ),
)]
async fn upgrade(State(st): State<AppState>) -> Result<Json<Upgrade>, ApiError> {
    let embedded = migrate::embedded_versions();
    let applied = migrate::applied_versions(&st.pool).await;
    let rollback_floor = migrate::rollback_floor(&st.pool).await?;
    let settings = settings::load_upgrade(&st.pool).await?;
    let out: OutboundSettings = settings::load(&st.pool).await?;
    let last = mech::last_check(&st.pool, st.upgrade.registry()).await?;
    let version = env!("CARGO_PKG_VERSION");
    let build_profile = build_profile();
    Ok(Json(Upgrade {
        mechanism: st.upgrade.mechanism(&settings, &out),
        settings,
        run: st.upgrade.run(),
        plan: runs::plan(&st.pool, &st.upgrade).await?,
        releases: mech::releases(
            &last.tags,
            version,
            build_profile == BuildProfile::Release,
            rollback_floor.as_deref(),
        ),
        check: Check {
            at: last.checked_at.map(rfc3339),
            error: last.error,
            error_status: last.error_status,
        },
        version,
        commit: source_ref(),
        build_profile,
        schema: Schema {
            applied: applied.iter().copied().max(),
            embedded: embedded.iter().copied().max(),
            ahead: migrate::ahead(&embedded, &applied),
            rollback_floor,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_profile_is_read_strictly() {
        assert_eq!(build_profile_from(None), BuildProfile::Dev);
        assert_eq!(build_profile_from(Some("release\n")), BuildProfile::Release);
        assert_eq!(build_profile_from(Some("dev")), BuildProfile::Dev);
        assert_eq!(build_profile_from(Some("nightly")), BuildProfile::Unknown);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_floor_counts_only_applied_migrations_and_compares_as_numbers(pool: sqlx::PgPool) {
        assert_eq!(migrate::rollback_floor(&pool).await.unwrap(), None);
        // 9999 has not been applied here, so its floor must not count.
        sqlx::query(
            "INSERT INTO schema_compat (migration_version, min_core, reason) VALUES \
             (1, '0.1.9', 'test'), (2, '0.1.10', 'test'), (9999, '9.0.0', 'not applied')",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            migrate::rollback_floor(&pool).await.unwrap().as_deref(),
            Some("0.1.10")
        );
    }
}
