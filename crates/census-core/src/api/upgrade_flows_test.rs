// SPDX-License-Identifier: AGPL-3.0-only
//! Settings › Upgrade end to end (ADR-025), against a real database and a registry on this
//! machine that answers as GHCR does (`cargo test -- --include-ignored`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::{routing::get, Json, Router};
use serde_json::{json, Value};
use tower::ServiceExt;

use super::tests::bearer_for;
use super::{router, AppState};
use crate::upgrade::Host;

type Params = std::collections::HashMap<String, String>;

async fn call(
    st: &AppState,
    bearer: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", bearer)
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let res = router(st.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A registry with a token endpoint. It serves two tags a page whatever `n` says, and refuses
/// everything while `down`.
async fn registry(down: Arc<AtomicBool>) -> String {
    async fn token(
        State(down): State<Arc<AtomicBool>>,
        Query(q): Query<Params>,
        h: HeaderMap,
    ) -> Result<Json<Value>, StatusCode> {
        // "x:host-token"
        let known = h
            .get("authorization")
            .is_some_and(|a| a == "Basic eDpob3N0LXRva2Vu");
        if down.load(Ordering::Relaxed) || !known {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(Json(json!({ "token": q["scope"] })))
    }
    async fn tags(
        Path(image): Path<String>,
        Query(q): Query<Params>,
        h: HeaderMap,
    ) -> Result<Json<Value>, StatusCode> {
        let want = format!("Bearer repository:org/{image}:pull");
        if h.get("authorization").is_none_or(|a| a != want.as_str()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let all: &[&str] = match image.as_str() {
            "census-core" => &["049da6f", "latest", "v0.0.9", "v0.1.0", "v9.0.0", "v9.1.0"],
            // v9.1.0 is half published.
            _ => &["latest", "v0.0.9", "v0.1.0", "v9.0.0"],
        };
        let from = q
            .get("last")
            .and_then(|l| all.iter().position(|t| t == l))
            .map_or(0, |i| i + 1);
        let page: Vec<&str> = all[from..].iter().take(2).copied().collect();
        Ok(Json(json!({ "name": image, "tags": page })))
    }
    let app = Router::new()
        .route("/token", get(token))
        .route("/v2/org/:image/tags/list", get(tags))
        .with_state(down);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("{addr}/org")
}

fn tags_of(v: &Value) -> Vec<&str> {
    v["releases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["tag"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn an_admin_checks_for_releases_within_what_the_host_and_the_switches_allow(
    pool: sqlx::PgPool,
) {
    const PAGE: &str = "/api/v1/system/upgrade";
    const CHECK: &str = "/api/v1/system/upgrade/check";
    const SETTINGS: &str = "/api/v1/system/upgrade/settings";
    let down = Arc::new(AtomicBool::new(false));
    let repo = registry(down.clone()).await;
    let dir = std::env::temp_dir().join(format!("census-upgrade-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let host = Host::from_lookup(move |n| match n {
        "CENSUS_UPGRADE_DIR" => Some(d.clone()),
        "CENSUS_IMAGE_REPO" => Some(repo.clone()),
        "CENSUS_REGISTRY_TOKEN" => Some("host-token".to_owned()),
        _ => None,
    });
    let st = AppState::new(pool.clone()).with_upgrade(Arc::new(host));
    let admin = bearer_for(&pool, "root", "admin").await;
    let editor = bearer_for(&pool, "ed", "editor").await;

    for (m, uri) in [("GET", PAGE), ("POST", CHECK), ("PUT", SETTINGS)] {
        let (s, _) = call(&st, &editor, m, uri, Some(json!({}))).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{m} {uri}");
    }

    // A deployment with no updater: nothing to check, and no destination.
    let bare = AppState::new(pool.clone());
    let (_, v) = call(&bare, &admin, "GET", PAGE, None).await;
    assert_eq!(v["mechanism"], "unsupported");
    let (s, v) = call(&bare, &admin, "POST", CHECK, None).await;
    assert_eq!(
        (s, &v["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("upgrade_unsupported")
        )
    );
    let (_, v) = call(&bare, &admin, "GET", "/api/v1/outbound", None).await;
    assert_eq!(v["items"], json!([]));

    // Wired, but the updater has not said anything.
    let (_, v) = call(&st, &admin, "GET", PAGE, None).await;
    assert_eq!(v["mechanism"], "absent");
    assert_eq!(
        v["settings"],
        json!({"enabled": true, "daily_check": false})
    );
    let (_, v) = call(&st, &admin, "POST", CHECK, None).await;
    assert_eq!(v["error"], "upgrade_absent");

    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    std::fs::write(
        dir.join("heartbeat.json"),
        format!(r#"{{"v":1,"at":{now}}}"#),
    )
    .unwrap();
    let (s, v) = call(&st, &admin, "POST", CHECK, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["mechanism"], "ready");
    assert_eq!(v["check"]["error"], Value::Null);
    // Every page was read, tags that are no release dropped, and the half-published one with them.
    assert_eq!(tags_of(&v), ["v9.0.0", "v0.1.0", "v0.0.9"]);
    assert_eq!(v["releases"][0]["direction"], "upgrade");
    assert_eq!(v["releases"][2]["direction"], "rollback");

    // A failed check says so and keeps what the last good one found.
    down.store(true, Ordering::Relaxed);
    let (s, v) = call(&st, &admin, "POST", CHECK, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["check"]["error"], "auth");
    assert_eq!(v["check"]["error_status"], 403);
    assert_eq!(tags_of(&v).len(), 3);
    let (_, v) = call(&st, &admin, "GET", "/api/v1/outbound", None).await;
    assert_eq!(v["items"][0]["used_by"], json!({"kind": "upgrade"}));
    assert_eq!(v["items"][0]["last_ok"], false);
    assert!(!v.to_string().contains("host-token"));
    down.store(false, Ordering::Relaxed);

    // Outbound connections paused, then the switch: either stops a check.
    let out = "/api/v1/settings/outbound";
    call(
        &st,
        &admin,
        "PUT",
        out,
        Some(json!({"sources_paused": true})),
    )
    .await;
    let (_, v) = call(&st, &admin, "POST", CHECK, None).await;
    assert_eq!(v["error"], "sources_paused");
    let (s, v) = call(
        &st,
        &admin,
        "PUT",
        SETTINGS,
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["mechanism"], "stopped");
    call(
        &st,
        &admin,
        "PUT",
        out,
        Some(json!({"sources_paused": false})),
    )
    .await;
    let (_, v) = call(&st, &admin, "POST", CHECK, None).await;
    assert_eq!(v["error"], "upgrade_stopped");
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE entity = 'setting' AND after ? 'daily_check'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(logged, 1);

    // Nothing but the two switches can be set: not a registry, not a token.
    for body in [
        json!({"registry": "registry.example.com/x"}),
        json!({"enabled": "yes"}),
    ] {
        let (s, _) = call(&st, &admin, "PUT", SETTINGS, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }

    // A stored switch that no longer reads is off, not back to the default.
    sqlx::query("UPDATE settings SET value = '{\"enabled\": \"maybe\"}' WHERE key = 'upgrade'")
        .execute(&pool)
        .await
        .unwrap();
    let (_, v) = call(&st, &admin, "GET", PAGE, None).await;
    assert_eq!(v["mechanism"], "stopped");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn an_admin_moves_to_a_release_through_a_plan_and_the_log_says_how_it_ended(
    pool: sqlx::PgPool,
) {
    const PAGE: &str = "/api/v1/system/upgrade";
    const PLAN: &str = "/api/v1/system/upgrade/plan";
    let dir = std::env::temp_dir().join(format!("census-upgrade-{}", uuid::Uuid::now_v7()));
    let (said, asked) = (dir.join("status"), dir.join("request"));
    std::fs::create_dir_all(&said).unwrap();
    std::fs::create_dir_all(&asked).unwrap();
    let (s, a) = (said.clone(), asked.clone());
    let host = Arc::new(Host::from_lookup(move |n| match n {
        "CENSUS_UPGRADE_DIR" => Some(s.to_string_lossy().into_owned()),
        "CENSUS_UPGRADE_REQUEST_DIR" => Some(a.to_string_lossy().into_owned()),
        "CENSUS_IMAGE_REPO" => Some("registry.example.com/org".to_owned()),
        _ => None,
    }));
    let st = AppState::new(pool.clone()).with_upgrade(host.clone());
    let admin = bearer_for(&pool, "root", "admin").await;
    let editor = bearer_for(&pool, "ed", "editor").await;
    sqlx::query(
        "INSERT INTO release_check (registry, checked_at, tags) \
         VALUES ('registry.example.com/org', now(), '{v0.0.1,v9.0.0}')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let request = || std::fs::read_to_string(asked.join("request")).unwrap_or_default();
    let field = |k: &str| {
        let r = request();
        let line = r.lines().find(|l| l.starts_with(&format!("{k}="))).unwrap();
        line.split_once('=').unwrap().1.to_owned()
    };
    let go = json!({ "tag": "v9.0.0" });

    for uri in [PAGE, PLAN] {
        let (s, _) = call(&st, &editor, "POST", uri, Some(go.clone())).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    // The updater is not there yet.
    let (_, v) = call(&st, &admin, "POST", PLAN, Some(go.clone())).await;
    assert_eq!(v["error"], "upgrade_absent");
    std::fs::write(said.join("heartbeat.json"), format!(r#"{{"at":{now}}}"#)).unwrap();

    // Only a release the registry listed, whatever the request says.
    for tag in ["v9.9.9", "latest", "v9.0.0\nmode=apply", ""] {
        let (s, v) = call(&st, &admin, "POST", PLAN, Some(json!({ "tag": tag }))).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v["error"], "unknown_release", "{tag}");
    }
    assert_eq!(request(), "");

    let (s, v) = call(&st, &admin, "POST", PLAN, Some(go.clone())).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["run"]["state"], "running");
    assert_eq!(
        (field("mode"), field("tag")),
        ("plan".into(), "v9.0.0".into())
    );
    let (_, v) = call(&st, &admin, "POST", PLAN, Some(go)).await;
    assert_eq!(v["error"], "already_running");

    // The worker answers.
    let report = |id: &str, mode: &str, state: &str, error: Value| {
        let r = json!({"v": 1, "id": id, "mode": mode, "tag": "v9.0.0", "from": "v0.1.0",
            "state": state, "step": "verify", "error": error, "detail": null,
            "backup": null, "started_at": now, "updated_at": now});
        std::fs::write(said.join("status.json"), r.to_string()).unwrap();
    };
    report(&field("id"), "plan", "succeeded", Value::Null);
    let plan_id = field("id");
    let plan = |postgres: &str| {
        let applied: Vec<Value> = crate::migrate::embedded_versions()
            .into_iter()
            .chain([9999])
            .map(|v| json!({"version": v, "description": "x"}))
            .collect();
        let p = json!({"v": 1, "id": plan_id, "tag": "v9.0.0", "made_at": now,
            "commit": "abc1234", "core_image": "sha256:a", "web_image": "sha256:b",
            "postgres_from": "postgres:17.12-alpine", "postgres_to": postgres,
            "listing": {"core_version": "9.0.0", "migrations": applied}});
        std::fs::write(said.join("plan.json"), p.to_string()).unwrap();
    };
    plan("postgres:17.13-alpine");
    let (_, v) = call(&st, &admin, "GET", PAGE, None).await;
    assert_eq!(v["plan"]["migrations"][0]["version"], 9999);
    assert_eq!(v["plan"]["can_return"], true);
    assert_eq!(v["plan"]["postgres"]["to"], "postgres:17.13-alpine");

    // Another plan's id, PostgreSQL without its own yes, and a source being read.
    let other = json!({ "plan": uuid::Uuid::now_v7() });
    let (_, v) = call(&st, &admin, "POST", PAGE, Some(other)).await;
    assert_eq!(v["error"], "plan_expired");
    let (_, v) = call(&st, &admin, "POST", PAGE, Some(json!({ "plan": plan_id }))).await;
    assert_eq!(v["error"], "postgres_change");
    plan("postgres:17.12-alpine");
    sqlx::query(
        "WITH s AS (INSERT INTO sources (id, name, adapter, delivery, url, token) \
                    VALUES (gen_random_uuid(), 'x', 'netbox', 'pull', 'https://x.example.com', 't') RETURNING id) \
         INSERT INTO source_runs (id, source_id, trigger) \
         SELECT gen_random_uuid(), id, 'manual' FROM s",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, v) = call(&st, &admin, "POST", PAGE, Some(json!({ "plan": plan_id }))).await;
    assert_eq!(v["error"], "intake_running");
    sqlx::query("UPDATE source_runs SET status = 'ok', finished_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(field("mode"), "plan");

    let (s, v) = call(&st, &admin, "POST", PAGE, Some(json!({ "plan": plan_id }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // The plan can be returned from, so the worker may do it by itself.
    assert_eq!(field("return_ok"), "1");
    assert_eq!(
        (field("mode"), field("plan")),
        ("apply".into(), plan_id.clone())
    );

    // It ends, and the log gets one line for it however many cores look.
    let id = field("id");
    report(&id, "apply", "failed", json!("not_healthy"));
    let mut looking = Vec::new();
    for _ in 0..2 {
        looking.push(tokio::spawn(crate::upgrade_run::record_results(
            pool.clone(),
            host.clone(),
        )));
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    looking.iter().for_each(|t| t.abort());
    let log: Vec<(String, String, Value)> = sqlx::query_as(
        "SELECT action, actor, after FROM audit_log WHERE entity = 'upgrade' \
           AND entity_id = $1::uuid ORDER BY at, id",
    )
    .bind(&id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(
        (log[0].0.as_str(), log[0].1.as_str()),
        ("create", log[1].1.as_str())
    );
    assert_eq!(log[0].2["core_image"], "sha256:a");
    assert_eq!(log[1].2["error"], "not_healthy");
    std::fs::remove_dir_all(&dir).unwrap();
}
