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

/// A NetBox that sees Yagra's switch (its maker named longer) and one server of its own, two
/// sites, four prefixes (one twice) and two addresses. When `shrunk` is set, `site-c` and the
/// `/26` leave.
fn fake_netbox(shrunk: Arc<AtomicBool>) -> Router {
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
    fn page(results: Vec<Value>) -> Json<Value> {
        Json(json!({"count": results.len(), "next": null, "results": results}))
    }
    async fn sites(State(shrunk): State<Arc<AtomicBool>>) -> Json<Value> {
        let mut r = vec![json!({
            "id": 3, "name": "site-a", "slug": "site-a", "facility": "SITE-A",
            "status": {"value": "active"}, "time_zone": "Asia/Tokyo",
            "latitude": 35.68, "longitude": 139.76, "physical_address": "1-2-3 Example"
        })];
        if !shrunk.load(Ordering::SeqCst) {
            r.push(json!({
                "id": 4, "name": "site-c", "slug": "site-c", "facility": "SITE-C",
                "status": {"value": "planned"}, "time_zone": "Asia/Singapore"
            }));
        }
        page(r)
    }
    async fn prefixes(State(shrunk): State<Arc<AtomicBool>>) -> Json<Value> {
        let mut r = vec![
            json!({"id": 1, "prefix": "192.0.2.0/24", "site": {"id": 3}, "status": {"value": "container"}}),
            json!({"id": 3, "prefix": "2001:db8::/32", "vrf": {"name": "mgmt"}, "description": "Out-of-band"}),
            json!({"id": 4, "prefix": "192.0.2.0/24", "description": "the same range again"}),
        ];
        if !shrunk.load(Ordering::SeqCst) {
            r.push(json!({"id": 2, "prefix": "192.0.2.128/26", "scope_type": "dcim.site", "scope_id": 3,
                          "description": "Device management"}));
        }
        page(r)
    }
    async fn addresses() -> Json<Value> {
        page(vec![
            json!({"id": 1, "address": "192.0.2.129/26", "dns_name": "sw-01.example.com",
                   "assigned_object_type": "dcim.interface",
                   "assigned_object": {"id": 9, "device": {"id": 1, "name": "sw-01"}}}),
            json!({"id": 2, "address": "2001:db8::10/64", "vrf": {"name": "mgmt"}, "status": {"value": "reserved"}}),
        ])
    }
    Router::new()
        .route("/api/dcim/devices/", get(devices))
        .route("/api/virtualization/virtual-machines/", get(vms))
        .route("/api/dcim/sites/", get(sites))
        .route("/api/ipam/prefixes/", get(prefixes))
        .route("/api/ipam/ip-addresses/", get(addresses))
        .with_state(shrunk)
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
    let netbox_url = serve(fake_netbox(Arc::new(AtomicBool::new(false)))).await;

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
    // The list carries what the freshest source says of it: NetBox read last.
    assert_eq!(cis["items"][0]["observed_model"], "C9300-48P");
    assert_eq!(cis["items"][0]["observed_vendor"], "Cisco Systems");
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

/// A fake Yagra over TLS with a self-signed certificate made for another name
/// (`yagra.example.com`), as a closed-network tool often has. Speaks just enough HTTP/1.1.
async fn serve_tls_yagra() -> String {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let certs =
        vec![
            CertificateDer::from_pem_slice(include_bytes!("../intake/testdata/fake-yagra.pem"))
                .unwrap(),
        ];
    let key =
        PrivateKeyDer::from_pem_slice(include_bytes!("../intake/testdata/fake-yagra.key")).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                // A handshake the client refuses ends here; that is the point of some tests.
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match tls.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let path = head.split_whitespace().nth(1).unwrap_or("");
                let body = if path.starts_with("/api/v1/node-groups") {
                    json!([])
                } else {
                    json!({"nodes": [{"id": "t1", "name": "tls-sw", "address": "192.0.2.30",
                                      "kind": "device", "serial_number": "TLS0001"}],
                           "next_cursor": null})
                }
                .to_string();
                let res = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                     connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tls.write_all(res.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    format!("https://{addr}")
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn a_self_signed_source_is_read_once_its_certificate_is_pasted(pool: sqlx::PgPool) {
    let url = serve_tls_yagra().await;
    let (_, src) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(json!({"adapter": "yagra", "name": "Yagra TLS", "url": url, "token": "yat_test"})),
    )
    .await;
    let id = src["id"].as_str().unwrap().to_owned();
    assert!(src["ca_cert"].is_null());

    // Untrusted, and said so: not a bare "unreachable".
    let r = run(&pool, &id).await;
    assert_eq!(r["error"], "tls_untrusted", "{r}");

    // A certificate is checked when pasted, and trusting another one takes the token again.
    let pem = include_str!("../intake/testdata/fake-yagra.pem");
    let path = format!("/api/v1/sources/{id}");
    let (_, v) = call(
        &pool,
        "PATCH",
        &path,
        Some(json!({"ca_cert": "not a certificate"})),
    )
    .await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "ca_cert"}));
    let (_, v) = call(&pool, "PATCH", &path, Some(json!({"ca_cert": pem}))).await;
    assert_eq!(v, json!({"error": "required", "field": "token"}));
    let (s, v) = call(
        &pool,
        "PATCH",
        &path,
        Some(json!({"ca_cert": pem, "token": "yat_test"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["ca_cert"]
        .as_str()
        .unwrap()
        .starts_with("-----BEGIN CERTIFICATE-----"));

    // Pinned: the server presents exactly that certificate, so its name does not matter.
    let r = run(&pool, &id).await;
    assert_eq!(
        (r["status"].as_str(), r["seen"].as_i64()),
        (Some("ok"), Some(1)),
        "{r}"
    );

    // Nothing listening is "refused", not "unreachable".
    let (_, closed) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "netbox", "name": "Closed", "url": "http://127.0.0.1:9",
                    "token": "t"}),
        ),
    )
    .await;
    let r = run(&pool, closed["id"].as_str().unwrap()).await;
    assert_eq!(r["error"], "refused", "{r}");

    // A name that cannot resolve (`.invalid` never does) is "dns".
    let (_, nowhere) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "netbox", "name": "Nowhere", "url": "https://nms.invalid",
                    "token": "t"}),
        ),
    )
    .await;
    let r = run(&pool, nowhere["id"].as_str().unwrap()).await;
    assert_eq!(r["error"], "dns", "{r}");
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn netbox_fills_sites_prefixes_and_addresses(pool: sqlx::PgPool) {
    let shrunk = Arc::new(AtomicBool::new(false));
    let netbox_url = serve(fake_netbox(shrunk.clone())).await;

    // Before any source: a country, a site with the Site ID NetBox will name, and a prefix.
    let (_, region) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "region", "name": "Asia Pacific"})),
    )
    .await;
    let region = region["id"].as_str().unwrap().to_owned();
    let (_, jp) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "country", "code": "JP", "parent_id": region})),
    )
    .await;
    let jp = jp["id"].as_str().unwrap().to_owned();
    let (s, mine) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(
            json!({"level": "site", "name": "Head office", "site_code": "site-a", "parent_id": jp}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{mine}");
    let site_a = mine["id"].as_str().unwrap().to_owned();
    assert_eq!(mine["status"], "active");
    let (s, p) = call(
        &pool,
        "POST",
        "/api/v1/prefixes",
        Some(json!({"cidr": "192.0.2.0/24"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    let adopted = p["id"].as_str().unwrap().to_owned();

    let (_, src) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "netbox", "name": "NetBox", "url": netbox_url, "token": "0123abcd"}),
        ),
    )
    .await;
    let src = src["id"].as_str().unwrap().to_owned();
    let r = run(&pool, &src).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(
        (
            r["sites"].as_i64(),
            r["prefixes"].as_i64(),
            r["addresses"].as_i64(),
            r["skipped"].as_i64()
        ),
        (Some(2), Some(3), Some(2), Some(1)),
        "{r}"
    );

    // The site people entered is NetBox's now, by its Site ID; the other one waits to be placed.
    let (_, places) = call(&pool, "GET", "/api/v1/places", None).await;
    let find = |name: &str| {
        places
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .cloned()
    };
    let a = find("site-a").expect("the entered site took NetBox's name");
    assert_eq!(a["id"], site_a.as_str());
    assert_eq!(
        (a["parent_id"].as_str(), a["time_zone"].as_str()),
        (Some(jp.as_str()), Some("Asia/Tokyo"))
    );
    assert_eq!(a["source"]["name"], "NetBox");
    let c = find("site-c").expect("a new site");
    assert!(c["parent_id"].is_null(), "not placed yet");
    assert_eq!(
        (c["site_code"].as_str(), c["status"].as_str()),
        (Some("SITE-C"), Some("planned"))
    );

    // What NetBox owns of a site is not a person's to change; the rest is.
    let (s, e) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{site_a}"),
        Some(json!({"name": "HQ"})),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str(), e["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("owned_by_source"),
            Some("name")
        )
    );
    let (s, e) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{site_a}"),
        Some(json!({"status": "retired"})),
    )
    .await;
    assert_eq!(e["field"], "status", "{s}");
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{site_a}"),
        Some(json!({"name_local": "本社"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let site_c = c["id"].as_str().unwrap().to_owned();
    let (s, moved) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{site_c}"),
        Some(json!({"parent_id": jp})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{moved}");
    let (s, e) = call(&pool, "DELETE", &format!("/api/v1/places/{site_c}"), None).await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("owned_by_source"))
    );

    // The prefix entered here is NetBox's; the range NetBox sent twice was taken once.
    let (_, list) = call(&pool, "GET", "/api/v1/prefixes", None).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 3, "{list:?}");
    let p24 = list.iter().find(|p| p["cidr"] == "192.0.2.0/24").unwrap();
    assert_eq!(p24["id"], adopted.as_str());
    assert_eq!(
        (p24["status"].as_str(), p24["site_id"].as_str()),
        (Some("container"), Some(site_a.as_str()))
    );
    assert_eq!(
        p24["address_count"], 1,
        "the /26's address is inside the /24 too"
    );
    let v6 = list.iter().find(|p| p["cidr"] == "2001:db8::/32").unwrap();
    assert_eq!(
        (v6["vrf"].as_str(), v6["address_count"].as_i64()),
        (Some("mgmt"), Some(1))
    );
    let (s, e) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/prefixes/{adopted}"),
        Some(json!({"description": "x"})),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("owned_by_source"))
    );
    let (s, _) = call(
        &pool,
        "DELETE",
        &format!("/api/v1/prefixes/{adopted}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, active) = call(&pool, "GET", "/api/v1/prefixes?status=container", None).await;
    assert_eq!(active.as_array().unwrap().len(), 1);

    // The address on NetBox's switch is assigned to the switch's CI.
    let (_, ips) = call(
        &pool,
        "GET",
        "/api/v1/ip-addresses?within=192.0.2.128/26",
        None,
    )
    .await;
    let ips = ips.as_array().unwrap();
    assert_eq!(ips.len(), 1, "{ips:?}");
    assert_eq!(
        (ips[0]["address"].as_str(), ips[0]["prefix_length"].as_i64()),
        (Some("192.0.2.129"), Some(26))
    );
    assert_eq!(ips[0]["ci_name"], "sw-01");
    assert_eq!(ips[0]["source"]["name"], "NetBox");
    let (_, none) = call(
        &pool,
        "GET",
        "/api/v1/ip-addresses?within=2001:db8::/32",
        None,
    )
    .await;
    assert!(
        none.as_array().unwrap().is_empty(),
        "another VRF's address is not in the plain table"
    );
    let (_, v6ips) = call(
        &pool,
        "GET",
        "/api/v1/ip-addresses?within=2001:db8::/32&vrf=mgmt",
        None,
    )
    .await;
    assert_eq!(v6ips[0]["status"], "reserved");

    // Without VRFs a range is unique; another VRF may hold it again.
    let (s, e) = call(
        &pool,
        "POST",
        "/api/v1/prefixes",
        Some(json!({"cidr": "192.0.2.0/24"})),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str(), e["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("duplicate"),
            Some("cidr")
        )
    );
    let (s, _) = call(
        &pool,
        "POST",
        "/api/v1/prefixes",
        Some(json!({"cidr": "192.0.2.0/24", "vrf": "customer-b"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, e) = call(
        &pool,
        "POST",
        "/api/v1/prefixes",
        Some(json!({"cidr": "192.0.2.1/24"})),
    )
    .await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("cidr"))
    );

    // Every status the vocabulary names is one the table takes.
    for (i, st) in crate::domain::PrefixStatus::ALL.iter().enumerate() {
        let (s, e) = call(
            &pool,
            "POST",
            "/api/v1/prefixes",
            Some(json!({"cidr": format!("10.{i}.0.0/16"), "status": st.as_str()})),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{e}");
    }
    for (i, st) in crate::domain::AddressStatus::ALL.iter().enumerate() {
        let (s, e) = call(
            &pool,
            "POST",
            "/api/v1/ip-addresses",
            Some(json!({"address": format!("10.0.0.{}/16", i + 1), "status": st.as_str()})),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{e}");
    }
    for st in crate::domain::PlaceStatus::ALL {
        let (s, e) = call(&pool, "POST", "/api/v1/places",
            Some(json!({"level": "site", "name": format!("x-{}", st.as_str()), "parent_id": jp, "status": st.as_str()}))).await;
        assert_eq!(s, StatusCode::CREATED, "{e}");
    }

    // An address entered here is a person's to change and remove.
    let (s, ip) = call(&pool, "POST", "/api/v1/ip-addresses",
        Some(json!({"address": "192.0.2.140", "dns_name": "printer-01.example.com", "status": "reserved"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{ip}");
    assert_eq!(ip["prefix_length"], 32);
    let ip_id = ip["id"].as_str().unwrap().to_owned();
    let (s, ip) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/ip-addresses/{ip_id}"),
        Some(json!({"address": "192.0.2.140/26"})),
    )
    .await;
    assert_eq!(
        (s, ip["prefix_length"].as_i64()),
        (StatusCode::OK, Some(26))
    );
    let (s, _) = call(
        &pool,
        "DELETE",
        &format!("/api/v1/ip-addresses/{ip_id}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // A prefix NetBox no longer sends is the ledger's again; the run marks it, nothing is deleted.
    shrunk.store(true, Ordering::SeqCst);
    let r = run(&pool, &src).await;
    assert_eq!(
        (r["sites"].as_i64(), r["prefixes"].as_i64()),
        (Some(1), Some(2)),
        "{r}"
    );
    let (_, list) = call(&pool, "GET", "/api/v1/prefixes", None).await;
    let p26 = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["cidr"] == "192.0.2.128/26")
        .unwrap()
        .clone();
    assert!(!p26["source"]["gone_at"].is_null());
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/prefixes/{}", p26["id"].as_str().unwrap()),
        Some(json!({"description": "kept by hand"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{site_c}"),
        Some(json!({"name": "Site C"})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "a site NetBox no longer sends is the ledger's"
    );

    // Each write left an audit entry by the source.
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE actor = $1 AND entity IN ('place', 'prefix', 'ip_address')",
    )
    .bind(format!("source:{src}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(audited >= 7, "{audited}");
}
