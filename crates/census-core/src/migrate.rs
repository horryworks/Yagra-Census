// SPDX-License-Identifier: AGPL-3.0-only
//! Migrations: what this binary embeds, and whether it may start against a given database
//! (ADR-025 decision 9, ported from Yagra's `repo/migrate.rs`, ADR-050 decision 7).
//!
//! [`MIGRATIONS`] is the one `sqlx::migrate!` call site of the binary. It has two readers:
//! [`run`] applies it at start-up, and `census-core migrations` prints it **without a database**,
//! so an upgrade can be planned from the target image before anything is touched.
//!
//! 🚨 **An applied migration is immutable.** `sqlx::migrate!` checksums every file, so one changed
//! byte — even a comment — in a migration that has already run makes every existing deployment
//! refuse to start. That is why the declarations for migrations that were already applied live in
//! `GRANDFATHERED_REVERSIBLE` in the tests below rather than in the files.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;

/// The migration set compiled into this binary.
pub(crate) static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// The versions this binary embeds, ascending.
pub(crate) fn embedded_versions() -> Vec<i64> {
    MIGRATIONS.iter().map(|m| m.version).collect()
}

/// May this binary start against a database whose migration history it does not fully know?
///
/// sqlx refuses by default: any applied version the binary does not embed is `VersionMissing`.
/// That is a policy check, not a data check — migrations are expand-contract, so an older binary
/// reads a newer schema; it just never selects the new columns. The relaxation is deliberately
/// narrow. `true` only when at least one applied version is unknown here **and** every such
/// version is newer than the newest one this binary embeds: "the database is simply ahead of me",
/// a rollback. A hole in the middle (the wrong database, someone else's migrations) still fails.
///
/// Checksum mismatches are untouched: an edited applied migration still refuses to boot.
pub(crate) fn relax_ignore_missing(embedded: &[i64], applied: &[i64]) -> bool {
    let Some(newest) = embedded.iter().copied().max() else {
        return false;
    };
    let known: BTreeSet<i64> = embedded.iter().copied().collect();
    let mut saw_newer = false;
    for v in applied {
        if known.contains(v) {
            continue;
        }
        if *v <= newest {
            return false;
        }
        saw_newer = true;
    }
    saw_newer
}

/// The applied versions this binary does not embed (non-empty only in a rollback).
pub(crate) fn ahead(embedded: &[i64], applied: &[i64]) -> Vec<i64> {
    let known: BTreeSet<i64> = embedded.iter().copied().collect();
    applied
        .iter()
        .copied()
        .filter(|v| !known.contains(v))
        .collect()
}

/// Versions recorded in `_sqlx_migrations`, ascending. A fresh database has no such table, so
/// every failure reads as "none" — which only ever *disables* the relaxation, and a database that
/// is really unreachable fails a moment later in `run` with a better error.
pub(crate) async fn applied_versions(pool: &PgPool) -> Vec<i64> {
    sqlx::query_scalar::<_, i64>(
        "SELECT version FROM _sqlx_migrations WHERE success ORDER BY version",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

/// Apply the embedded migrations, in rollback-compatibility mode when the database is ahead.
pub(crate) async fn run(pool: &PgPool) -> anyhow::Result<()> {
    let embedded = embedded_versions();
    let applied = applied_versions(pool).await;
    let migrator = sqlx::migrate::Migrator {
        migrations: MIGRATIONS.migrations.clone(),
        ignore_missing: relax_ignore_missing(&embedded, &applied),
        locking: MIGRATIONS.locking,
        no_tx: MIGRATIONS.no_tx,
    };
    if migrator.ignore_missing {
        tracing::warn!(
            versions = ?ahead(&embedded, &applied),
            core_version = env!("CARGO_PKG_VERSION"),
            "this database was migrated by a NEWER census-core; starting in rollback-compatibility \
             mode (ADR-025). What those migrations added stays in place, unread; upgrading again \
             makes it visible, and nothing is lost meanwhile."
        );
    }
    migrator.run(pool).await?;
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct Embedded {
    pub(crate) version: i64,
    pub(crate) description: String,
    /// The floor it declares in `schema_compat`: the oldest core that can run afterwards.
    #[serde(default)]
    pub(crate) min_core: Option<String>,
}

/// What `census-core migrations` prints. An upgrade reads the one of the release it fetched, so
/// a field added here must stay optional.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct Listing {
    pub(crate) core_version: String,
    pub(crate) migrations: Vec<Embedded>,
}

/// A migration's SQL without its comments.
fn code_of(sql: &str) -> String {
    sql.lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The floor a migration's own SQL declares, before it has run anywhere: the first quoted version
/// of its `INSERT INTO schema_compat`.
fn declared_floor(sql: &str) -> Option<String> {
    let code = code_of(sql).to_lowercase();
    let insert = &code[code.find("insert into schema_compat")?..];
    insert
        .split(';')
        .next()?
        .split('\'')
        .skip(1)
        .step_by(2)
        .find(|s| parse_version(s).is_some())
        .map(str::to_owned)
}

/// `census-core migrations`: the embedded set as JSON, with no database and no configuration.
pub(crate) fn print_embedded() -> anyhow::Result<()> {
    let listing = Listing {
        core_version: env!("CARGO_PKG_VERSION").to_owned(),
        migrations: MIGRATIONS
            .iter()
            .map(|m| Embedded {
                version: m.version,
                description: m.description.to_string(),
                min_core: declared_floor(&m.sql),
            })
            .collect(),
    };
    println!("{}", serde_json::to_string(&listing)?);
    Ok(())
}

/// A bare `MAJOR.MINOR.PATCH`, compared as numbers (a text comparison puts 0.1.10 before 0.1.9).
/// A pre-release suffix (`-beta.1`) is ignored: a floor names a release line.
pub(crate) fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let core = s.trim().trim_start_matches('v');
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let v = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(v)
}

/// The oldest census-core this database can still run: the highest `min_core` among the floors
/// applied here. `None` means no applied migration has narrowed the schema.
pub(crate) async fn rollback_floor(pool: &PgPool) -> Result<Option<String>, sqlx::Error> {
    let floors: Vec<String> = sqlx::query_scalar(
        "SELECT c.min_core FROM schema_compat c \
         JOIN _sqlx_migrations m ON m.version = c.migration_version AND m.success",
    )
    .fetch_all(pool)
    .await?;
    Ok(floors
        .into_iter()
        .filter_map(|f| parse_version(&f).map(|v| (v, f)))
        .max_by_key(|(v, _)| *v)
        .map(|(_, f)| f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_relaxation_only_opens_for_a_newer_database() {
        let embedded = [1, 2, 3];
        assert!(!relax_ignore_missing(&embedded, &[]), "fresh database");
        assert!(!relax_ignore_missing(&embedded, &[1, 2, 3]), "same level");
        assert!(
            !relax_ignore_missing(&embedded, &[1, 2]),
            "behind: sqlx applies the rest"
        );
        assert!(relax_ignore_missing(&embedded, &[1, 2, 3, 4, 5]), "ahead");
        // Only *unknown applied* versions decide it; one we embed but the database lacks is
        // sqlx's to apply (or to refuse), not a reason to relax or to stay strict.
        assert!(
            !relax_ignore_missing(&[1, 2, 4], &[1, 2, 3, 4]),
            "an unknown version below our newest is someone else's migration"
        );
        assert!(!relax_ignore_missing(&[], &[1]), "nothing embedded");
        assert_eq!(ahead(&embedded, &[1, 2, 3, 4, 5]), vec![4, 5]);
    }

    /// The real sqlx check, not only the decision: a database migrated one step past this binary
    /// still starts, and one carrying an unknown version inside our range still refuses.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_database_ahead_of_this_binary_still_starts(pool: PgPool) {
        let insert = |v: i64| {
            sqlx::query(
                "INSERT INTO _sqlx_migrations \
                 (version, description, success, checksum, execution_time) \
                 VALUES ($1, 'from a newer core', true, '\\x00'::bytea, 0)",
            )
            .bind(v)
        };
        insert(9_999).execute(&pool).await.unwrap();
        run(&pool).await.expect("a newer database is a rollback");

        // Version 0 is unknown and older than our newest: not a rollback, someone else's set.
        insert(0).execute(&pool).await.unwrap();
        assert!(
            run(&pool).await.is_err(),
            "an unknown version inside our range refuses"
        );
    }

    #[test]
    fn the_embedded_set_is_numbered_without_gaps() {
        let v = embedded_versions();
        assert!(v.len() >= 15, "migrations/ looks truncated");
        assert!(v.iter().copied().eq(1..=v.len() as i64), "{v:?}");
    }

    #[test]
    fn a_declared_floor_is_read_from_the_sql() {
        let sql = "-- INSERT INTO schema_compat ('9.9.9')\nALTER TABLE t DROP COLUMN c;\n\
                   INSERT INTO schema_compat (migration_version, min_core, reason)\n\
                   VALUES (17, '0.2.0', 'drops t.c');";
        assert_eq!(declared_floor(sql).as_deref(), Some("0.2.0"));
        assert_eq!(
            declared_floor("CREATE TABLE t (a TEXT DEFAULT '1.2.3');"),
            None
        );
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(parse_version("0.1.10") > parse_version("0.1.9"));
        assert_eq!(parse_version("v1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("dev"), None);
    }

    /// Migrations already applied somewhere when this rule arrived. Their files must not change
    /// (checksums), so the declaration lives here. All of them predate Census's first release:
    /// no older census-core exists that a rollback could reach, so none of them can strand one.
    /// Each is also the drop-and-re-add of a CHECK that only grows wider.
    const GRANDFATHERED_REVERSIBLE: &[(&str, &str)] = &[
        (
            "0003",
            "re-adds the action CHECK wider; before the first release",
        ),
        (
            "0005",
            "re-adds the place level CHECK wider; before the first release",
        ),
        ("0012", "re-adds two CHECKs wider; before the first release"),
        (
            "0013",
            "re-adds the action CHECK wider; before the first release",
        ),
        (
            "0014",
            "re-adds three CHECKs wider; before the first release",
        ),
    ];

    /// A migration that narrows the schema or rewrites rows must say how far back it can still be
    /// run: an `INSERT INTO schema_compat` floor, or a `-- reversible: <why>` marker. Nothing else
    /// catches a forgotten floor, and a forgotten floor makes the WebUI offer a rollback that does
    /// not start (ADR-025 decision 9). Comments are stripped before the scan.
    #[test]
    fn every_destructive_migration_declares_its_reversibility() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .expect("migrations/ is readable")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "sql"))
            .collect();
        files.sort();
        assert!(files.len() >= 15, "migrations/ looks truncated");

        for path in files {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let raw = std::fs::read_to_string(&path).expect("migration is readable");
            let code = code_of(&raw).to_lowercase();
            // The upgrade page reads the floor out of the text, before the migration has run.
            assert_eq!(
                code.contains("insert into schema_compat"),
                declared_floor(&raw).is_some(),
                "{name}: its schema_compat floor does not read"
            );
            let destructive = code.split(';').any(|stmt| {
                let s = stmt.trim();
                s.starts_with("update ")
                    || s.starts_with("delete ")
                    || (s.starts_with("with ") && (s.contains("update ") || s.contains("delete ")))
                    || s.contains("drop column")
                    || s.contains("drop table")
                    || s.contains("drop constraint")
                    || s.contains("rename column")
                    || s.contains("rename to")
                    || (s.contains("alter column") && s.contains(" type "))
            });
            if !destructive {
                continue;
            }
            let grandfathered = GRANDFATHERED_REVERSIBLE
                .iter()
                .any(|(prefix, _)| name.starts_with(prefix));
            assert!(
                grandfathered
                    || raw.to_lowercase().contains("-- reversible:")
                    || code.contains("insert into schema_compat"),
                "{name} narrows the schema or rewrites rows in place, but declares neither an \
                 `INSERT INTO schema_compat` floor nor a `-- reversible: <why>` marker (ADR-025 \
                 decision 9). If it has ALREADY been applied anywhere, do not edit the file — it \
                 is checksummed and every deployment would stop starting. Add it to \
                 GRANDFATHERED_REVERSIBLE instead."
            );
        }
    }
}
