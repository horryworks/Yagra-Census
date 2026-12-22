// SPDX-License-Identifier: AGPL-3.0-only
//! The retire-candidate sweep (ADR-022, ADR-028, Settings › Intake defaults). A CI that every source
//! showing it has since read without finding, for its kind's number of days, is put up in the
//! review queue as a retire candidate. A source that stopped being read says nothing about its CIs.
//! People decide; nothing is retired here. A candidate that a source sees again, or that a person
//! has retired, has nothing left to decide and is closed.

use sqlx::PgPool;

use crate::settings::{self, IntakeSettings, OBSERVED_KINDS};

/// Puts up the CIs whose time has come and returns how many it put up.
pub(super) async fn sweep(pool: &PgPool) -> Result<i64, sqlx::Error> {
    let s: IntakeSettings = settings::load(pool).await?;
    let mut found = 0;
    for kind in OBSERVED_KINDS {
        let Some(days) = s.retire_days_for(kind) else {
            continue;
        };
        let days = i32::try_from(days).unwrap_or(i32::MAX);
        sqlx::query(
            "UPDATE review_items r SET status = 'resolved', resolved_at = now(), \
               resolved_by = 'system', \
               resolution = CASE WHEN c.lifecycle = 'retired' THEN 'fix_ledger' \
                                 ELSE 'take_observed' END, \
               reason = CASE WHEN c.lifecycle = 'retired' THEN 'retired' ELSE 'seen_again' END \
             FROM config_items c \
             WHERE c.id = r.ci_id AND c.kind = $1 AND r.kind = 'retire_candidate' \
               AND r.status = 'open' \
               AND (c.lifecycle = 'retired' \
                    OR EXISTS (SELECT 1 FROM ci_links l \
                               JOIN observed_objects o ON o.id = l.observed_object_id \
                               WHERE l.ci_id = c.id \
                                 AND (o.gone_at IS NULL \
                                      OR o.last_seen >= now() - make_interval(days => $2))))",
        )
        .bind(kind.as_str())
        .bind(days)
        .execute(pool)
        .await?;
        // Last seen = the latest any linked observation was seen; a CI with no link is the
        // ledger's own and is never a candidate.
        let due: Vec<uuid::Uuid> = sqlx::query_scalar(
            "SELECT c.id FROM config_items c \
             JOIN ci_links l ON l.ci_id = c.id \
             JOIN observed_objects o ON o.id = l.observed_object_id \
             WHERE c.kind = $1 AND c.lifecycle <> 'retired' \
               AND NOT EXISTS (SELECT 1 FROM review_items r WHERE r.ci_id = c.id \
                               AND r.kind = 'retire_candidate' AND r.status = 'open') \
             GROUP BY c.id \
             HAVING bool_and(o.gone_at IS NOT NULL) \
                AND max(o.last_seen) < now() - make_interval(days => $2)",
        )
        .bind(kind.as_str())
        .bind(days)
        .fetch_all(pool)
        .await?;
        for ci in due {
            // Census ids are UUIDv7 (ADR-005), so they are made here rather than in SQL.
            sqlx::query(
                "INSERT INTO review_items (id, kind, ci_id) VALUES ($1, 'retire_candidate', $2)",
            )
            .bind(uuid::Uuid::now_v7())
            .bind(ci)
            .execute(pool)
            .await?;
            found += 1;
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs DATABASE_URL"]
    async fn an_item_unseen_past_its_days_is_put_up_once(pool: PgPool) {
        let src = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO sources (id, delivery, adapter, name, url, token) \
             VALUES ($1, 'pull', 'yagra', 'Yagra', 'https://yagra.example.com', 't')",
        )
        .bind(src)
        .execute(&pool)
        .await
        .unwrap();
        // Two VMs that are gone, one last seen 10 days ago and one an hour ago, and one that a
        // source stopped 10 days ago still shows. VMs wait 3 days by default.
        for (name, age, gone) in [
            ("vm-old", "10 days", "now()"),
            ("vm-new", "1 hour", "now()"),
            ("vm-unread", "10 days", "NULL"),
        ] {
            let ci = Uuid::now_v7();
            let obj = Uuid::now_v7();
            sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'vm', $2)")
                .bind(ci)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query(&format!(
                "INSERT INTO observed_objects \
                   (id, source_id, external_id, object_kind, last_seen, gone_at) \
                 VALUES ($1, $2, $3, 'vm', now() - interval '{age}', {gone})"
            ))
            .bind(obj)
            .bind(src)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO ci_links (observed_object_id, ci_id, linked_by, rule) \
                 VALUES ($1, $2, 'auto', 'serial')",
            )
            .bind(obj)
            .bind(ci)
            .execute(&pool)
            .await
            .unwrap();
        }
        // A CI no source ever saw is the ledger's own: never a candidate.
        sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'server', 'by-hand')")
            .bind(Uuid::now_v7())
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(sweep(&pool).await.unwrap(), 1);
        assert_eq!(sweep(&pool).await.unwrap(), 0);
        let name: String = sqlx::query_scalar(
            "SELECT c.name FROM review_items r JOIN config_items c ON c.id = r.ci_id \
             WHERE r.kind = 'retire_candidate'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(name, "vm-old");

        // Its source sees it again: nothing is left to decide. Gone once more, it is put up anew,
        // and retiring it closes that one too.
        let open = || async {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM review_items WHERE status = 'open'")
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        let seen = |age: &'static str, gone: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query(&format!(
                    "UPDATE observed_objects \
                     SET last_seen = now() - interval '{age}', gone_at = {gone} \
                     WHERE external_id = 'vm-old'"
                ))
                .execute(&pool)
                .await
                .unwrap();
            }
        };
        seen("1 minute", "NULL").await;
        assert_eq!(sweep(&pool).await.unwrap(), 0);
        assert_eq!(open().await, 0);
        seen("10 days", "now()").await;
        assert_eq!(sweep(&pool).await.unwrap(), 1);
        assert_eq!(open().await, 1);
        sqlx::query("UPDATE config_items SET lifecycle = 'retired', retired_at = now() WHERE name = 'vm-old'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(sweep(&pool).await.unwrap(), 0);
        assert_eq!(open().await, 0);
    }
}
