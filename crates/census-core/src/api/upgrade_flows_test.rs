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
