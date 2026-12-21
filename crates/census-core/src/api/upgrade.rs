// SPDX-License-Identifier: AGPL-3.0-only
//! Settings › Upgrade (ADR-025), first increment: what is running, never what to move to.
//!
//! - `GET /system/upgrade` (`manage_settings`): version, commit, build profile, the schema this
//!   database carries against the one this binary embeds, the rollback floor, and whether this
//!   deployment has an upgrade mechanism at all.
//!
//! The mechanism is always `unsupported` here: the `census-updater` sidecar arrives with a later
//! increment, and until it does no deployment can be upgraded from the WebUI. Saying so is better
//! than drawing controls that fail (Yagra ADR-050 decision 1).

use axum::{extract::State, routing::get, Json, Router};
use serde::Serialize;

use super::{ApiError, AppState};
use crate::migrate;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/system/upgrade", get(upgrade))
}

/// The commit an image was built from (`/etc/census-source-ref`), or `dev` outside an image.
pub(crate) fn source_ref() -> String {
    std::fs::read_to_string("/etc/census-source-ref")
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| "dev".to_owned())
}

/// How the running binary was built (`/etc/census-build-profile`).
#[derive(Serialize, Debug, PartialEq, Eq, Clone, Copy)]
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

/// Whether this deployment can upgrade itself from the WebUI.
#[derive(Serialize, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mechanism {
    /// No sidecar is wired into this deployment.
    Unsupported,
}

#[derive(Serialize)]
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

#[derive(Serialize)]
struct Upgrade {
    mechanism: Mechanism,
    version: &'static str,
    commit: String,
    build_profile: BuildProfile,
    schema: Schema,
}

async fn upgrade(State(st): State<AppState>) -> Result<Json<Upgrade>, ApiError> {
    let embedded = migrate::embedded_versions();
    let applied = migrate::applied_versions(&st.pool).await;
    let rollback_floor = migrate::rollback_floor(&st.pool).await?;
    Ok(Json(Upgrade {
        mechanism: Mechanism::Unsupported,
        version: env!("CARGO_PKG_VERSION"),
        commit: source_ref(),
        build_profile: build_profile(),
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
