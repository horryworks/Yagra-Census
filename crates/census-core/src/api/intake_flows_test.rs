// SPDX-License-Identifier: AGPL-3.0-only
//! The intake end to end (ADR-017): a fake Yagra and a fake NetBox on loopback, read through the
//! API as a person would, and what lands in the observation layer, the links and the review queue.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tower::ServiceExt;

use super::{router, AppState};

async fn call(
    pool: &sqlx::PgPool,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri);
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = router(AppState { pool: pool.clone() })
        .oneshot(req)
        .await
        .unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let v = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, v)
}

/// Serves `app` on a free loopback port; returns its base URL.
async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn authorized(h: &HeaderMap, want: &str) -> bool {
    h.get("authorization").and_then(|v| v.to_str().ok()) == Some(want)
}

/// A Yagra with three devices and a URL monitor, over two pages. `core` (a stack) leaves when
/// `shrunk` is set.
fn fake_yagra(shrunk: Arc<AtomicBool>) -> Router {
    async fn groups(h: HeaderMap) -> Response {
        if !authorized(&h, "Bearer yat_test") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!([
            {"id": "g1", "name": "Site A", "group_type": "site", "parent_id": null},
            {"id": "g2", "name": "Rack 1", "group_type": "rack", "parent_id": "g1"}
        ]))
        .into_response()
    }
    async fn inventory(
        State(shrunk): State<Arc<AtomicBool>>,
        h: HeaderMap,
        Query(q): Query<std::collections::HashMap<String, String>>,
    ) -> Response {
        if !authorized(&h, "Bearer yat_test") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if !q.contains_key("cursor") {
            let mut nodes = vec![json!({
                "id": "n1", "name": "sw-01", "address": "192.0.2.10", "kind": "device",
                "group_id": "g2", "vendor": "Cisco", "model": "C9300", "sys_name": "sw-01",
                "os_version": "17.9", "serial_number": "foc0001", "mac": null
            })];
            if !shrunk.load(Ordering::SeqCst) {
                nodes.push(json!({
                    "id": "n2", "name": "core", "address": "192.0.2.1", "kind": "device",
                    "group_id": "g1", "serial_number": "FOC0002, FOC0003"
                }));
            }
            return Json(json!({"nodes": nodes, "next_cursor": "n2"})).into_response();
        }
        Json(json!({"nodes": [
            {"id": "n3", "name": "fw-01.example.com", "address": "192.0.2.2", "kind": "device"},
            {"id": "n4", "name": "portal", "address": "0.0.0.0", "kind": "url"}
        ], "next_cursor": null}))
        .into_response()
    }
    Router::new()
        .route("/api/v1/node-groups", get(groups))
        .route("/api/v1/nodes/inventory", get(inventory))
        .with_state(shrunk)
}

/// A NetBox that sees Yagra's switch (its maker named longer) and one server of its own.
fn fake_netbox() -> Router {
    async fn devices(h: HeaderMap) -> Response {
        if !authorized(&h, "Token 0123abcd") {
            return StatusCode::FORBIDDEN.into_response();
        }
        Json(json!({"count": 2, "next": null, "results": [
            {"id": 1, "name": "sw-01", "serial": "FOC0001",
             "device_type": {"manufacturer": {"name": "Cisco Systems"}, "model": "C9300-48P"},
             "role": {"name": "Access switch"}, "site": {"name": "Site A"},
             "primary_ip": {"address": "192.0.2.10/24"}},
            {"id": 2, "name": "app-srv", "serial": "SRV0001",
             "device_type": {"manufacturer": {"name": "Dell"}, "model": "R650"},
             "role": {"name": "Server"}, "site": {"name": "Site A"}}
        ]}))
        .into_response()
    }
    async fn vms() -> Json<Value> {
        Json(json!({"count": 0, "next": null, "results": []}))
    }
    Router::new()
        .route("/api/dcim/devices/", get(devices))
        .route("/api/virtualization/virtual-machines/", get(vms))
}

/// Starts a run and waits for it to end; returns the finished run.
async fn run(pool: &sqlx::PgPool, source: &str) -> Value {
    let (s, started) = call(
        pool,
        "POST",
        &format!("/api/v1/sources/{source}/runs"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{started}");
    for _ in 0..100 {
        let (_, runs) = call(pool, "GET", &format!("/api/v1/sources/{source}/runs"), None).await;
        let last = runs[0].clone();
        if last["id"] == started["id"] && last["status"] != "running" {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the run did not end");
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn yagra_and_netbox_feed_one_ledger(pool: sqlx::PgPool) {
    let shrunk = Arc::new(AtomicBool::new(false));
    let yagra_url = serve(fake_yagra(shrunk.clone())).await;
    let netbox_url = serve(fake_netbox()).await;

    // A firewall a person entered before any source existed.
    let (_, fw) = call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "network_device", "name": "FW-01"})),
    )
    .await;

    let (s, yagra) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "yagra", "name": "Yagra", "url": format!("{yagra_url}/"),
                    "token": "yat_test", "interval_hours": null}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{yagra}");
    assert_eq!(yagra["has_token"], true);
    assert!(yagra.get("token").is_none(), "the token is never returned");
    assert_eq!(yagra["url"], yagra_url);
    assert!(yagra["next_run_at"].is_null());
    let yagra_id = yagra["id"].as_str().unwrap().to_owned();

    // The switch and the stack are new: created, unclassified. The firewall is named like a CI a
    // person entered: a candidate, not a link. The URL monitor is not a device.
    let r = run(&pool, &yagra_id).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(
        (
            r["seen"].as_i64(),
            r["created_cis"].as_i64(),
            r["candidates"].as_i64()
        ),
        (Some(3), Some(2), Some(1))
    );
    let (_, cis) = call(&pool, "GET", "/api/v1/cis?q=core", None).await;
    assert_eq!(cis["items"][0]["kind"], "device_stack");
    assert_eq!(cis["items"][0]["review"], "unclassified");

    // NetBox sees the switch by its serial (case and maker spelling aside) and adds a server.
    let (_, netbox) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "netbox", "name": "NetBox", "url": netbox_url,
                    "token": "0123abcd", "interval_hours": 6}),
        ),
    )
    .await;
    assert!(!netbox["next_run_at"].is_null(), "a schedule starts now");
    let netbox_id = netbox["id"].as_str().unwrap().to_owned();
    let r = run(&pool, &netbox_id).await;
    assert_eq!(
        (r["linked"].as_i64(), r["created_cis"].as_i64()),
        (Some(1), Some(1)),
        "{r}"
    );
    let (_, cis) = call(&pool, "GET", "/api/v1/cis?q=sw-01", None).await;
    assert_eq!(
        cis["items"].as_array().unwrap().len(),
        1,
        "one switch, two sources"
    );
    let sw = cis["items"][0]["id"].as_str().unwrap().to_owned();
    let (_, seen) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis/{sw}/observations"),
        None,
    )
    .await;
    let names: Vec<&str> = seen
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["source_name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "{seen}");
    assert!(names.contains(&"Yagra") && names.contains(&"NetBox"));
    let (_, cis) = call(&pool, "GET", "/api/v1/cis?q=app-srv", None).await;
    assert_eq!(cis["items"][0]["kind"], "server");

    // The review queue holds the three new CIs and the firewall's candidate.
    let (_, queue) = call(&pool, "GET", "/api/v1/review-items", None).await;
    let kinds: Vec<&str> = queue
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.iter().filter(|k| **k == "unclassified").count(), 3);
    assert_eq!(kinds.iter().filter(|k| **k == "link_candidate").count(), 1);
    assert!(queue
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["kind"] == "link_candidate" && i["ci_id"] == fw["id"]));

    // A second read: nothing new, and the stack that left is gone.
    shrunk.store(true, Ordering::SeqCst);
    let r = run(&pool, &yagra_id).await;
    assert_eq!(
        (
            r["seen"].as_i64(),
            r["new_objects"].as_i64(),
            r["gone"].as_i64(),
            r["created_cis"].as_i64()
        ),
        (Some(2), Some(0), Some(1), Some(0)),
        "{r}"
    );

    // A wrong token is an auth failure with its status, and nothing else is kept of the answer.
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/sources/{yagra_id}"),
        Some(json!({"token": "yat_wrong"})),
    )
    .await;
    assert_eq!(v["has_token"], true);
    let r = run(&pool, &yagra_id).await;
    assert_eq!(
        (r["status"].as_str(), r["error"].as_str()),
        (Some("failed"), Some("auth"))
    );
    assert_eq!(r["error_status"], 401);

    // Pointing a source at another address takes a token with it: the stored one stays put.
    let (s, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/sources/{yagra_id}"),
        Some(json!({"url": "https://elsewhere.example.com"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v, json!({"error": "required", "field": "token"}));

    // The shapes a source refuses, each naming its field.
    for (body, field) in [
        (
            json!({"adapter": "zabbix", "name": "z", "url": "https://z.example.com", "token": "t"}),
            "adapter",
        ),
        (
            json!({"adapter": "yagra", "name": "y", "url": "z.example.com", "token": "t"}),
            "url",
        ),
        (
            json!({"adapter": "yagra", "name": "y", "url": "https://z.example.com", "token": "t",
                "interval_hours": 0}),
            "interval_hours",
        ),
        (
            json!({"adapter": "yagra", "name": "Yagra", "url": "https://z.example.com", "token": "t"}),
            "name",
        ),
    ] {
        let (s, v) = call(&pool, "POST", "/api/v1/sources", Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v["field"], field, "{v}");
    }
    // Manual entry is not read by Census.
    let (_, v) = call(
        &pool,
        "PATCH",
        "/api/v1/sources/00000000-0000-7000-8000-000000000001",
        Some(json!({"interval_hours": 1})),
    )
    .await;
    assert_eq!(v["error"], "not_a_pull_source");
    // The token never reaches the audit log.
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM audit_log WHERE after::text LIKE '%yat_%'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(n, 0);
}
