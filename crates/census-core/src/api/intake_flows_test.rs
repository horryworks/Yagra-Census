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
    let bearer = super::tests::admin_bearer(pool).await;
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", bearer);
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = router(AppState::new(pool.clone()))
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

/// A Meraki with four organisations: one on co-term, one on per-device licences over two pages,
/// one on subscriptions, and one whose API is off. Its first call answers 429 once. When `later`
/// is set, the co-term organisation drops a licence name and moves its end date.
fn fake_meraki(
    later: Arc<AtomicBool>,
    busy_once: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
) -> Router {
    #[derive(Clone)]
    struct S {
        later: Arc<AtomicBool>,
        busy_once: Arc<AtomicBool>,
        closed: Arc<AtomicBool>,
    }
    fn day(days: i64) -> time::Date {
        time::OffsetDateTime::now_utc().date() + time::Duration::days(days)
    }
    fn iso(days: i64) -> String {
        let d = day(days);
        format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
    }
    async fn orgs(State(s): State<S>, h: HeaderMap) -> Response {
        if !authorized(&h, "Bearer mk_test") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if s.busy_once.swap(false, Ordering::SeqCst) {
            return (StatusCode::TOO_MANY_REQUESTS, [("Retry-After", "1")]).into_response();
        }
        Json(json!([
            {"id": "1", "name": "corp"}, {"id": "2", "name": "branches"},
            {"id": "3", "name": "campus"}, {"id": "4", "name": "lab"}
        ]))
        .into_response()
    }
    async fn overview(
        State(s): State<S>,
        axum::extract::Path(org): axum::extract::Path<String>,
    ) -> Response {
        if s.closed.load(Ordering::SeqCst) {
            return StatusCode::FORBIDDEN.into_response();
        }
        match org.as_str() {
            "1" => {
                let d = day(if s.later.load(Ordering::SeqCst) {
                    400
                } else {
                    40
                });
                let months = [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec",
                ];
                let text = format!(
                    "{} {}, {} UTC",
                    months[u8::from(d.month()) as usize - 1],
                    d.day(),
                    d.year()
                );
                let counts = if s.later.load(Ordering::SeqCst) {
                    json!({"MS": 120})
                } else {
                    json!({"MS": 100, "wireless": 40})
                };
                Json(
                    json!({"status": "OK", "expirationDate": text, "licensedDeviceCounts": counts}),
                )
                .into_response()
            }
            "2" => {
                Json(json!({"status": "OK", "states": {"active": {"count": 3}}})).into_response()
            }
            "3" => (
                StatusCode::BAD_REQUEST,
                Json(json!({"errors": ["subscription"]})),
            )
                .into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }
    async fn licences(
        axum::extract::Path(org): axum::extract::Path<String>,
        Query(q): Query<std::collections::HashMap<String, String>>,
    ) -> Response {
        if org != "2" {
            return StatusCode::NOT_FOUND.into_response();
        }
        if !q.contains_key("startingAfter") {
            let link = "<https://elsewhere.example.com/api/v1/organizations/2/licenses?perPage=1000&startingAfter=L2>; rel=next";
            return (
                [("Link", link)],
                Json(json!([
                    {"licenseType": "MR-ENT", "state": "active", "deviceSerial": "Q2XX-0001", "expirationDate": format!("{}T00:00:00Z", iso(400))},
                    {"licenseType": "MR-ENT", "state": "unused", "deviceSerial": null}
                ])),
            )
                .into_response();
        }
        Json(json!([
            {"licenseType": "MX64-ENT", "state": "active", "deviceSerial": "Q2XX-0002", "expirationDate": format!("{}T00:00:00Z", iso(500))}
        ]))
        .into_response()
    }
    async fn subscriptions(
        State(s): State<S>,
        Query(q): Query<std::collections::HashMap<String, String>>,
    ) -> Response {
        if s.closed.load(Ordering::SeqCst) {
            return StatusCode::FORBIDDEN.into_response();
        }
        match q.get("organizationIds[]").map(String::as_str) {
            Some("3") => Json(json!([{
                "subscriptionId": "S-100", "name": "Campus switching", "status": "active",
                "startDate": iso(-165), "endDate": iso(200),
                "entitlements": [{"sku": "LIC-MS-A", "seats": {"assigned": 5, "available": 3, "limit": 8}}]
            }]))
            .into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }
    Router::new()
        .route("/api/v1/organizations", get(orgs))
        .route(
            "/api/v1/organizations/:org/licenses/overview",
            get(overview),
        )
        .route("/api/v1/organizations/:org/licenses", get(licences))
        .route(
            "/api/v1/administered/licensing/subscription/subscriptions",
            get(subscriptions),
        )
        .with_state(S {
            later,
            busy_once,
            closed,
        })
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn meraki_fills_contracts_and_renewals(pool: sqlx::PgPool) {
    let later = Arc::new(AtomicBool::new(false));
    let closed = Arc::new(AtomicBool::new(false));
    let busy = Arc::new(AtomicBool::new(true));
    let url = serve(fake_meraki(later.clone(), busy, closed.clone())).await;
    let (s, src) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(json!({"adapter": "meraki", "name": "Meraki", "url": format!("{url}/api/v1"), "token": "mk_test"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    let src = src["id"].as_str().unwrap().to_owned();
    let r = run(&pool, &src).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(
        (r["contracts"].as_i64(), r["skipped"].as_i64()),
        (Some(3), Some(1)),
        "{r}"
    );

    let (_, list) = call(&pool, "GET", "/api/v1/contracts", None).await;
    let list = list.as_array().unwrap().clone();
    assert_eq!(list.len(), 3, "{list:?}");
    let by = |name: &str| {
        list.iter()
            .find(|c| c["name"].as_str().unwrap().contains(name))
            .unwrap()
            .clone()
    };
    let coterm = by("co-term");
    assert_eq!(
        (coterm["kind"].as_str(), coterm["party_name"].as_str()),
        (Some("license"), Some("Cisco Meraki"))
    );
    assert_eq!(
        (
            coterm["source_status"].as_str(),
            coterm["decision"].as_str()
        ),
        (Some("OK"), Some("undecided"))
    );
    assert_eq!(coterm["source"]["name"], "Meraki");
    let sub = by("Campus switching");
    assert_eq!(
        (sub["kind"].as_str(), sub["reference"].as_str()),
        (Some("subscription"), Some("S-100"))
    );

    // Per-device licences: both pages read, counted by type, the soonest end on the contract.
    let pdl = by("per-device");
    let (_, detail) = call(
        &pool,
        "GET",
        &format!("/api/v1/contracts/{}", pdl["id"].as_str().unwrap()),
        None,
    )
    .await;
    let ents = detail["entitlements"].as_array().unwrap();
    assert_eq!(ents.len(), 2, "{ents:?}");
    let mr = ents.iter().find(|e| e["product"] == "MR-ENT").unwrap();
    assert_eq!(
        (
            mr["quantity"].as_i64(),
            mr["in_use"].as_i64(),
            mr["binds_to"].as_str()
        ),
        (Some(2), Some(1), Some("ci"))
    );
    assert_eq!(detail["ends_on"], mr["ends_on"]);

    // Renewals: three months holds the co-term only; twelve the subscription too.
    let (_, three) = call(&pool, "GET", "/api/v1/renewals?months=3", None).await;
    assert_eq!(three.as_array().unwrap().len(), 1, "{three}");
    let (_, twelve) = call(&pool, "GET", "/api/v1/renewals?months=12", None).await;
    assert_eq!(twelve.as_array().unwrap().len(), 2, "{twelve}");
    let (s, _) = call(&pool, "GET", "/api/v1/renewals?months=4", None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // A person decides; what Meraki fills is not theirs to change.
    let cid = coterm["id"].as_str().unwrap().to_owned();
    let (s, c) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/contracts/{cid}"),
        Some(json!({"decision": "considering", "notice_days": 30, "notes": "Ask for a quote"})),
    )
    .await;
    assert_eq!(
        (s, c["decision"].as_str(), c["notice_days"].as_i64()),
        (StatusCode::OK, Some("considering"), Some(30))
    );
    let (s, e) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/contracts/{cid}"),
        Some(json!({"ends_on": "2030-01-01"})),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str(), e["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("owned_by_source"),
            Some("ends_on")
        )
    );
    let (s, e) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/contracts/{cid}"),
        Some(json!({"decision": "maybe"})),
    )
    .await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("decision"))
    );

    // Meraki renews the co-term: the end moves, a licence name leaves; the decision stays.
    later.store(true, Ordering::SeqCst);
    let r = run(&pool, &src).await;
    assert_eq!(r["status"], "ok", "{r}");
    let (_, detail) = call(&pool, "GET", &format!("/api/v1/contracts/{cid}"), None).await;
    assert_eq!(detail["decision"], "considering");
    let ents = detail["entitlements"].as_array().unwrap();
    assert_eq!(ents.len(), 1);
    assert_eq!(
        (ents[0]["product"].as_str(), ents[0]["quantity"].as_i64()),
        (Some("MS"), Some(120))
    );
    let (_, three) = call(&pool, "GET", "/api/v1/renewals?months=3", None).await;
    assert!(three.as_array().unwrap().is_empty(), "{three}");
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE actor = $1 AND entity = 'contract' AND action = 'update'",
    )
    .bind(format!("source:{src}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 1);

    // The API access is switched off: nothing could be read, and nothing is called gone.
    closed.store(true, Ordering::SeqCst);
    let r = run(&pool, &src).await;
    assert_eq!(
        (r["status"].as_str(), r["skipped"].as_i64()),
        (Some("ok"), Some(4)),
        "{r}"
    );
    let gone: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM record_links WHERE entity = 'contract' AND gone_at IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(gone, 0);
}

/// A fake Microsoft Graph tenant answering every part on one base (ADR-024's stand-in URL): two
/// pages of people, Intune and Defender PCs that overlap, one SKU and two Azure resources over two
/// pages. `no_defender` makes Defender refuse, as a tenant without the permission does.
fn fake_graph(base: Arc<std::sync::Mutex<String>>, no_defender: Arc<AtomicBool>) -> Router {
    #[derive(Clone)]
    struct S {
        base: Arc<std::sync::Mutex<String>>,
        no_defender: Arc<AtomicBool>,
    }
    async fn token(
        axum::extract::Path(tenant): axum::extract::Path<String>,
        body: String,
    ) -> Response {
        let form: std::collections::HashMap<String, String> = body
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.replace("%2F", "/").replace("%3A", ":")))
            .collect();
        if tenant != "contoso.example.com"
            || form.get("client_secret").map(String::as_str) != Some("s3cret")
        {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "invalid_client"})),
            )
                .into_response();
        }
        let scope = form.get("scope").cloned().unwrap_or_default();
        let t = if scope.contains("securitycenter") {
            "tok-def"
        } else if scope.contains("management") {
            "tok-mgmt"
        } else {
            "tok-graph"
        };
        Json(json!({"access_token": t, "token_type": "Bearer", "expires_in": 3599})).into_response()
    }
    async fn users(
        State(s): State<S>,
        h: HeaderMap,
        Query(q): Query<std::collections::HashMap<String, String>>,
    ) -> Response {
        if !authorized(&h, "Bearer tok-graph") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if q.get("$skiptoken").map(String::as_str) == Some("2") {
            return Json(json!({"value": [
                {"id": "u3", "displayName": "Guest One", "mail": "guest@partner.example", "accountEnabled": true, "userType": "Guest"},
                {"id": "u4", "displayName": "Old Account", "mail": "old@example.com", "accountEnabled": false, "userType": "Member"}
            ]}))
            .into_response();
        }
        let next = format!("{}/ms/v1.0/users?$skiptoken=2", s.base.lock().unwrap());
        Json(json!({"value": [
            {"id": "u1", "displayName": "Pat Example", "mail": "Pat@Example.com", "accountEnabled": true, "userType": "Member"},
            {"id": "u2", "displayName": "Sam Example", "mail": "sam@example.com", "accountEnabled": true, "userType": "Member"}
        ], "@odata.nextLink": next}))
        .into_response()
    }
    async fn devices(h: HeaderMap) -> Response {
        if !authorized(&h, "Bearer tok-graph") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({"value": [
            {"id": "i1", "deviceName": "PC-001", "manufacturer": "Lenovo", "model": "ThinkPad T14",
             "serialNumber": "PF0TEST1", "operatingSystem": "Windows", "osVersion": "10.0.22631",
             "wiFiMacAddress": "AABBCC000001", "ethernetMacAddress": "", "azureADDeviceId": "E1"},
            {"id": "i2", "deviceName": "MAC-002", "manufacturer": "Apple", "model": "MacBook Air",
             "serialNumber": "C02TEST2", "operatingSystem": "macOS", "osVersion": "15.1",
             "azureADDeviceId": "00000000-0000-0000-0000-000000000000"},
            {"id": "i3", "deviceName": "PHONE-1", "operatingSystem": "iOS", "azureADDeviceId": "E9"}
        ]}))
        .into_response()
    }
    async fn machines(State(s): State<S>, h: HeaderMap) -> Response {
        if s.no_defender.load(Ordering::SeqCst) {
            return StatusCode::FORBIDDEN.into_response();
        }
        if !authorized(&h, "Bearer tok-def") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({"value": [
            {"id": "m1", "computerDnsName": "pc-001.example.com", "osPlatform": "Windows11",
             "lastIpAddress": "192.0.2.21", "aadDeviceId": "e1"},
            {"id": "m2", "computerDnsName": "pc-003.example.com", "osPlatform": "Windows10",
             "lastIpAddress": "192.0.2.23", "aadDeviceId": null},
            {"id": "m3", "computerDnsName": "srv-01.example.com", "osPlatform": "WindowsServer2022"}
        ]}))
        .into_response()
    }
    async fn skus(h: HeaderMap) -> Response {
        if !authorized(&h, "Bearer tok-graph") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({"value": [
            {"skuId": "sku-e3", "skuPartNumber": "SPE_E3", "capabilityStatus": "Enabled",
             "consumedUnits": 2, "prepaidUnits": {"enabled": 25}, "appliesTo": "User"}
        ]}))
        .into_response()
    }
    async fn graph_query(h: HeaderMap, Json(body): Json<Value>) -> Response {
        if !authorized(&h, "Bearer tok-mgmt") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let q = body["query"].as_str().unwrap_or_default();
        if q.starts_with("ResourceContainers") {
            return Json(json!({"data": [{"subscriptionId": "sub-1", "name": "Production"}]}))
                .into_response();
        }
        assert!(q.contains("microsoft.compute/virtualmachines"), "{q}");
        if body["options"]["$skipToken"] == "p2" {
            return Json(json!({"data": [
                {"id": "/subscriptions/sub-1/resourceGroups/rg/providers/Microsoft.Storage/storageAccounts/stexample",
                 "name": "stexample", "type": "microsoft.storage/storageaccounts", "location": "japaneast",
                 "subscriptionId": "sub-1", "tags": {}, "zones": null}
            ]}))
            .into_response();
        }
        Json(json!({"data": [
            {"id": "/subscriptions/sub-1/resourceGroups/RG/providers/Microsoft.Compute/virtualMachines/vm-web-01",
             "name": "vm-web-01", "type": "microsoft.compute/virtualmachines", "location": "japaneast",
             "subscriptionId": "sub-1", "tags": {"service": "web", "env": "prod"}, "zones": ["1"]}
        ], "$skipToken": "p2"}))
        .into_response()
    }
    Router::new()
        .route("/ms/:tenant/oauth2/v2.0/token", axum::routing::post(token))
        .route("/ms/v1.0/users", get(users))
        .route("/ms/v1.0/deviceManagement/managedDevices", get(devices))
        .route("/ms/v1.0/subscribedSkus", get(skus))
        .route("/ms/api/machines", get(machines))
        .route(
            "/ms/providers/Microsoft.ResourceGraph/resources",
            axum::routing::post(graph_query),
        )
        .with_state(S { base, no_defender })
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn msgraph_fills_people_pcs_licences_and_azure(pool: sqlx::PgPool) {
    let base = Arc::new(std::sync::Mutex::new(String::new()));
    let no_defender = Arc::new(AtomicBool::new(false));
    let url = serve(fake_graph(base.clone(), no_defender.clone())).await;
    *base.lock().unwrap() = url.clone();

    // Pat was entered by hand before the tenant was connected.
    let (s, pat) = call(
        &pool,
        "POST",
        "/api/v1/people",
        Some(json!({"name": "Pat (typed)", "email": "pat@example.com"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{pat}");

    // The tenant and client ids are required, and checked.
    let (s, e) = call(&pool, "POST", "/api/v1/sources",
        Some(json!({"adapter": "msgraph", "name": "Entra", "url": format!("{url}/ms"), "token": "s3cret",
                    "options": {"tenant_id": "contoso.example.com"}}))).await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("options.client_id")),
        "{e}"
    );
    let (s, src) = call(&pool, "POST", "/api/v1/sources",
        Some(json!({"adapter": "msgraph", "name": "Entra", "url": format!("{url}/ms"), "token": "s3cret",
                    "options": {"tenant_id": "contoso.example.com", "client_id": "app-1"}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    assert_eq!(src["options"]["client_id"], "app-1");
    let id = src["id"].as_str().unwrap().to_owned();

    let r = run(&pool, &id).await;
    assert_eq!(r["status"], "ok", "{r}");
    // PCs: PC-001 (Intune and Defender, one object), MAC-002 (Intune only, not joined), pc-003
    // (Defender only); the phone and the server are not PCs. Azure: two resources over two pages.
    assert_eq!(
        (
            r["seen"].as_i64(),
            r["people"].as_i64(),
            r["contracts"].as_i64(),
            r["skipped"].as_i64()
        ),
        (Some(5), Some(2), Some(1), Some(0)),
        "{r}"
    );

    // Pat is the person typed by hand, now filled by the tenant; guests and disabled accounts are not.
    let (_, people) = call(&pool, "GET", "/api/v1/people", None).await;
    let people = people.as_array().unwrap().clone();
    assert_eq!(people.len(), 2, "{people:?}");
    let pat_row = people.iter().find(|p| p["id"] == pat["id"]).unwrap();
    assert_eq!(
        (pat_row["name"].as_str(), pat_row["email"].as_str()),
        (Some("Pat Example"), Some("Pat@Example.com"))
    );
    assert_eq!(pat_row["source"]["name"], "Entra");
    // Its name and address are the tenant's; the local name is still a person's.
    let pat_id = pat["id"].as_str().unwrap();
    let (s, e) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/people/{pat_id}"),
        Some(json!({"name": "Patricia"})),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("owned_by_source")),
        "{e}"
    );
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/people/{pat_id}"),
        Some(json!({"name_local": "パット"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    // One PC both parts see: Intune's facts and Defender's address.
    let pcs: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT external_id, hostname, host(primary_ip) FROM observed_objects \
         WHERE source_id = $1::uuid AND cloud_provider IS NULL ORDER BY external_id",
    )
    .bind(&id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        pcs,
        vec![
            (
                "defender:m2".to_owned(),
                Some("pc-003.example.com".to_owned()),
                Some("192.0.2.23".to_owned())
            ),
            (
                "device:e1".to_owned(),
                Some("PC-001".to_owned()),
                Some("192.0.2.21".to_owned())
            ),
            ("intune:i2".to_owned(), Some("MAC-002".to_owned()), None),
        ]
    );

    // The SKU is a subscription with seats given to people.
    let (_, contracts) = call(&pool, "GET", "/api/v1/contracts", None).await;
    assert_eq!(contracts[0]["name"], "SPE_E3", "{contracts}");
    assert_eq!(contracts[0]["party_name"], "Microsoft");

    // Azure lands under Cloud, with its subscription's name.
    let (s, res) = call(&pool, "GET", "/api/v1/cloud/azure/resources", None).await;
    assert_eq!(s, StatusCode::OK, "{res}");
    let res = res.as_array().unwrap().clone();
    assert_eq!(res.len(), 2, "{res:?}");
    let vm = res.iter().find(|x| x["name"] == "vm-web-01").unwrap();
    assert_eq!(
        (
            vm["resource_type"].as_str(),
            vm["account_name"].as_str(),
            vm["zone"].as_str(),
            vm["tags"]["service"].as_str()
        ),
        (
            Some("microsoft.compute/virtualmachines"),
            Some("Production"),
            Some("1"),
            Some("web")
        )
    );
    assert!(vm["ci_id"].is_string());
    let (_, accounts) = call(&pool, "GET", "/api/v1/cloud/azure/accounts", None).await;
    assert_eq!(
        accounts,
        json!([{"account": "sub-1", "name": "Production", "resources": 2, "last_seen": accounts[0]["last_seen"]}])
    );
    let (s, _) = call(&pool, "GET", "/api/v1/cloud/oracle/resources", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Defender stops answering: the read still ends well, counts the part it skipped, and the PC
    // only Defender saw is not gone.
    no_defender.store(true, Ordering::SeqCst);
    let r = run(&pool, &id).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(
        (r["skipped"].as_i64(), r["gone"].as_i64()),
        (Some(1), Some(0)),
        "{r}"
    );

    // A wrong secret is the token's fault.
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/sources/{id}"),
        Some(json!({"token": "wrong"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let r = run(&pool, &id).await;
    assert_eq!(
        (r["status"].as_str(), r["error"].as_str()),
        (Some("failed"), Some("auth")),
        "{r}"
    );
}

/// A fake Google: its token endpoint takes a signed assertion from the right account, and Cloud
/// Asset Inventory answers two pages for one organisation.
fn fake_google() -> Router {
    async fn token(body: String) -> Response {
        let assertion = body
            .split('&')
            .find_map(|kv| kv.strip_prefix("assertion="))
            .unwrap_or_default()
            .to_owned();
        let claims = assertion
            .split('.')
            .nth(1)
            .and_then(|c| data_encoding::BASE64URL_NOPAD.decode(c.as_bytes()).ok())
            .and_then(|c| serde_json::from_slice::<Value>(&c).ok())
            .unwrap_or_default();
        if !body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer")
            || claims["iss"] != "census@example-project.iam.gserviceaccount.com"
            || assertion.split('.').count() != 3
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "invalid_grant"})),
            )
                .into_response();
        }
        Json(json!({"access_token": "ya29.test", "expires_in": 3599, "token_type": "Bearer"}))
            .into_response()
    }
    async fn search(
        axum::extract::Path(scope): axum::extract::Path<String>,
        h: HeaderMap,
        axum::extract::RawQuery(q): axum::extract::RawQuery,
    ) -> Response {
        if !authorized(&h, "Bearer ya29.test") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if scope != "123456:searchAllResources" {
            return StatusCode::NOT_FOUND.into_response();
        }
        let q = q.unwrap_or_default();
        assert!(
            q.contains("assetTypes=compute.googleapis.com%2FInstance"),
            "{q}"
        );
        if q.contains("pageToken=p2") {
            return Json(json!({"results": [
                {"name": "//storage.googleapis.com/shop-assets", "assetType": "storage.googleapis.com/Bucket",
                 "project": "projects/111", "displayName": "shop-assets", "location": "asia-northeast1"}
            ]}))
            .into_response();
        }
        Json(json!({"results": [
            {"name": "//cloudresourcemanager.googleapis.com/projects/shop-prod",
             "assetType": "cloudresourcemanager.googleapis.com/Project", "project": "projects/111",
             "displayName": "Shop production"},
            {"name": "//compute.googleapis.com/projects/shop-prod/zones/asia-northeast1-b/instances/web-1",
             "assetType": "compute.googleapis.com/Instance", "project": "projects/111",
             "displayName": "web-1", "location": "asia-northeast1-b", "labels": {"service": "shop"}}
        ], "nextPageToken": "p2"}))
        .into_response()
    }
    Router::new()
        .route("/g/token", axum::routing::post(token))
        .route("/g/v1/organizations/:scope", get(search))
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn gcp_fills_cloud_resources(pool: sqlx::PgPool) {
    let url = serve(fake_google()).await;
    let key = json!({
        "type": "service_account", "project_id": "example-project", "private_key_id": "k1",
        "private_key": include_str!("../intake/testdata/fake-gcp.key"),
        "client_email": "census@example-project.iam.gserviceaccount.com",
        "token_uri": "https://attacker.example.com/token"
    })
    .to_string();
    let (s, e) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "gcp", "name": "GCP", "url": format!("{url}/g"), "token": key,
                    "options": {"scope": "123456"}}),
        ),
    )
    .await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("options.scope")),
        "{e}"
    );
    let (s, e) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "gcp", "name": "GCP", "url": format!("{url}/g"), "token": "not json",
                    "options": {"scope": "organizations/123456"}}),
        ),
    )
    .await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("token")),
        "{e}"
    );
    let (s, src) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "gcp", "name": "GCP", "url": format!("{url}/g"), "token": key,
                    "options": {"scope": "organizations/123456"}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    let id = src["id"].as_str().unwrap().to_owned();
    let r = run(&pool, &id).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(
        (r["seen"].as_i64(), r["created_cis"].as_i64()),
        (Some(2), Some(2)),
        "{r}"
    );

    let (_, res) = call(&pool, "GET", "/api/v1/cloud/gcp/resources", None).await;
    let web = res
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "web-1")
        .unwrap()
        .clone();
    assert_eq!(
        (
            web["account"].as_str(),
            web["account_name"].as_str(),
            web["region"].as_str(),
            web["zone"].as_str()
        ),
        (
            Some("111"),
            Some("Shop production"),
            Some("asia-northeast1"),
            Some("asia-northeast1-b")
        )
    );
    let (_, ci) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis/{}", web["ci_id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(ci["kind"], "cloud_resource", "{ci}");
    // The cloud says what exists: nobody is asked to confirm it.
    assert_eq!(ci["review"], "confirmed", "{ci}");
    let queued: i64 = sqlx::query_scalar("SELECT count(*) FROM review_items")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(queued, 0);
}

/// An observed object's id, host name, serials and address, as the vCenter test reads them.
type SeenHost = (String, Option<String>, Vec<String>, Option<String>);

/// A fake vCenter: a session from basic auth, one host (VI/JSON answers its hardware), two VMs on
/// it, one of them without VMware Tools.
fn fake_vcenter() -> Router {
    fn session_ok(h: &HeaderMap) -> bool {
        h.get("vmware-api-session-id").and_then(|v| v.to_str().ok()) == Some("sess-1")
    }
    async fn login(h: HeaderMap) -> Response {
        // census-ro:pass word, as basic auth.
        if !authorized(&h, "Basic Y2Vuc3VzLXJvOnBhc3Mgd29yZA==") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        (StatusCode::CREATED, Json(json!("sess-1"))).into_response()
    }
    async fn hosts(h: HeaderMap) -> Response {
        if !session_ok(&h) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!([{"host": "host-10", "name": "esx-01.example.com", "connection_state": "CONNECTED"}])).into_response()
    }
    async fn hardware(h: HeaderMap) -> Response {
        if !session_ok(&h) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({"systemInfo": {"vendor": "Dell Inc.", "model": "PowerEdge R650", "serialNumber": "SVC0001"}})).into_response()
    }
    async fn vms(
        h: HeaderMap,
        Query(q): Query<std::collections::HashMap<String, String>>,
    ) -> Response {
        if !session_ok(&h) || q.get("hosts").map(String::as_str) != Some("host-10") {
            return StatusCode::BAD_REQUEST.into_response();
        }
        Json(json!([{"vm": "vm-1", "name": "app-01"}, {"vm": "vm-2", "name": "old-02"}]))
            .into_response()
    }
    async fn vm(axum::extract::Path(id): axum::extract::Path<String>) -> Response {
        Json(json!({"name": id, "guest_OS": "UBUNTU_64",
                    "nics": {"4000": {"mac_address": "00:50:56:00:00:01"}}}))
        .into_response()
    }
    async fn identity(axum::extract::Path(id): axum::extract::Path<String>) -> Response {
        if id == "vm-2" {
            return (StatusCode::SERVICE_UNAVAILABLE, "tools not running").into_response();
        }
        Json(
            json!({"host_name": "app-01.example.com", "ip_address": "192.0.2.40",
                    "full_name": {"default_message": "Ubuntu Linux (64-bit)"}}),
        )
        .into_response()
    }
    Router::new()
        .route("/api/session", axum::routing::post(login))
        .route("/api/vcenter/host", get(hosts))
        .route(
            "/sdk/vim25/8.0.1.0/HostSystem/host-10/hardware",
            get(hardware),
        )
        .route("/api/vcenter/vm", get(vms))
        .route("/api/vcenter/vm/:id", get(vm))
        .route("/api/vcenter/vm/:id/guest/identity", get(identity))
}

/// A fake Proxmox VE cluster: one node, a VM with the guest agent, a container, and a template.
fn fake_proxmox() -> Router {
    fn ok(h: &HeaderMap) -> bool {
        authorized(h, "PVEAPIToken=census@pve!ro=0000-secret")
    }
    async fn resources(h: HeaderMap) -> Response {
        if !ok(&h) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({"data": [
            {"id": "node/pve1", "type": "node", "node": "pve1", "status": "online"},
            {"id": "qemu/100", "type": "qemu", "vmid": 100, "name": "web-01", "node": "pve1", "template": 0},
            {"id": "lxc/101", "type": "lxc", "vmid": 101, "name": "dns-01", "node": "pve1"},
            {"id": "qemu/9000", "type": "qemu", "vmid": 9000, "name": "tmpl", "node": "pve1", "template": 1},
            {"id": "storage/pve1/local", "type": "storage", "node": "pve1"}
        ]}))
        .into_response()
    }
    /// A second token, `none`, signs in but has been given no permission, as a new token has.
    async fn permissions(h: HeaderMap) -> Response {
        if authorized(&h, "PVEAPIToken=census@pve!none=0000-secret") {
            return Json(json!({"data": {}})).into_response();
        }
        if !ok(&h) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({"data": {"/": {"VM.Audit": 1, "Sys.Audit": 1}}})).into_response()
    }
    async fn status() -> Json<Value> {
        Json(json!({"data": {"pveversion": "pve-manager/8.2.4/faa83925c9641325"}}))
    }
    async fn qemu_config() -> Json<Value> {
        Json(
            json!({"data": {"name": "web-01", "ostype": "l26", "net0": "virtio=BC:24:11:00:00:01,bridge=vmbr0"}}),
        )
    }
    async fn agent() -> Json<Value> {
        Json(
            json!({"data": {"result": [{"name": "eth0", "ip-addresses": [{"ip-address": "192.0.2.60"}]}]}}),
        )
    }
    async fn lxc_config() -> Json<Value> {
        Json(json!({"data": {"hostname": "dns-01", "ostype": "debian",
                             "net0": "name=eth0,bridge=vmbr0,hwaddr=BC:24:11:00:00:02,ip=dhcp"}}))
    }
    async fn no_interfaces() -> Response {
        // As Proxmox VE 8 answers a token whose role may not ask a guest.
        (StatusCode::FORBIDDEN, "Permission check failed").into_response()
    }
    Router::new()
        .route("/api2/json/access/permissions", get(permissions))
        .route("/api2/json/cluster/resources", get(resources))
        .route("/api2/json/nodes/pve1/status", get(status))
        .route("/api2/json/nodes/pve1/qemu/100/config", get(qemu_config))
        .route(
            "/api2/json/nodes/pve1/qemu/100/agent/network-get-interfaces",
            get(agent),
        )
        .route("/api2/json/nodes/pve1/lxc/101/config", get(lxc_config))
        .route(
            "/api2/json/nodes/pve1/lxc/101/interfaces",
            get(no_interfaces),
        )
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn vcenter_and_proxmox_fill_hosts_and_vms(pool: sqlx::PgPool) {
    let vc = serve(fake_vcenter()).await;
    let pve = serve(fake_proxmox()).await;
    let (s, src) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "vcenter", "name": "vCenter", "url": vc, "token": "pass word",
                    "options": {"username": "census-ro"}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    let r = run(&pool, src["id"].as_str().unwrap()).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(
        (r["seen"].as_i64(), r["created_cis"].as_i64()),
        (Some(3), Some(3)),
        "{r}"
    );
    let rows: Vec<SeenHost> = sqlx::query_as(
        "SELECT external_id, hostname, serials, host(primary_ip) FROM observed_objects \
         WHERE source_id = $1::uuid ORDER BY external_id",
    )
    .bind(src["id"].as_str().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "host:host-10".to_owned(),
                Some("esx-01.example.com".to_owned()),
                vec!["SVC0001".to_owned()],
                None
            ),
            (
                "vm:vm-1".to_owned(),
                Some("app-01.example.com".to_owned()),
                vec![],
                Some("192.0.2.40".to_owned())
            ),
            (
                "vm:vm-2".to_owned(),
                Some("old-02".to_owned()),
                vec![],
                None
            ),
        ]
    );

    let (s, e) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "proxmox", "name": "PVE", "url": pve, "token": "0000-secret",
                    "options": {"token_id": "census"}}),
        ),
    )
    .await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("options.token_id")),
        "{e}"
    );
    let (s, src) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "proxmox", "name": "PVE", "url": pve, "token": "0000-secret",
                    "options": {"token_id": "census@pve!ro"}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    let r = run(&pool, src["id"].as_str().unwrap()).await;
    assert_eq!(r["status"], "ok", "{r}");
    // The node, the VM and the container; the template and the storage are not.
    assert_eq!(r["seen"].as_i64(), Some(3), "{r}");
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT o.external_id, c.kind, o.os, host(o.primary_ip) FROM observed_objects o \
         JOIN ci_links l ON l.observed_object_id = o.id JOIN config_items c ON c.id = l.ci_id \
         WHERE o.source_id = $1::uuid ORDER BY o.external_id",
    )
    .bind(src["id"].as_str().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "lxc/101".to_owned(),
                "vm".to_owned(),
                Some("debian".to_owned()),
                None
            ),
            (
                "node/pve1".to_owned(),
                "server".to_owned(),
                Some("Proxmox VE".to_owned()),
                None
            ),
            (
                "qemu/100".to_owned(),
                "vm".to_owned(),
                Some("Linux".to_owned()),
                Some("192.0.2.60".to_owned())
            ),
        ]
    );

    // A token with no permission is refused, not read as a cluster whose guests are all gone.
    let id = src["id"].as_str().unwrap();
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/sources/{id}"),
        Some(json!({"options": {"token_id": "census@pve!none"}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let r = run(&pool, id).await;
    assert_eq!(
        (r["error"].as_str(), r["error_status"].as_i64()),
        (Some("auth"), Some(403)),
        "{r}"
    );
    let gone: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM observed_objects WHERE source_id = $1::uuid AND gone_at IS NOT NULL",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(gone, 0);
}

/// A fake AWS Config: checks the SigV4 header's shape and the target, answers two pages.
fn fake_aws() -> Router {
    async fn select(h: HeaderMap, body: String) -> Response {
        // AWS sends `application/x-amz-json-1.1`, which axum's Json extractor refuses.
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            h.get("content-type").and_then(|v| v.to_str().ok()),
            Some("application/x-amz-json-1.1")
        );
        let auth = h
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let signed = auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/")
            && auth.contains("/ap-northeast-1/config/aws4_request")
            && auth.contains("SignedHeaders=content-type;host;x-amz-date;x-amz-target");
        if !signed
            || h.get("x-amz-target").and_then(|v| v.to_str().ok())
                != Some("StarlingDoveService.SelectAggregateResourceConfig")
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"__type": "InvalidSignatureException"})),
            )
                .into_response();
        }
        assert_eq!(body["ConfigurationAggregatorName"], "org-agg");
        let item = |id: &str, t: &str, name: &str| {
            json!({"resourceId": id, "resourceType": t, "resourceName": name, "awsRegion": "ap-northeast-1",
                   "availabilityZone": "ap-northeast-1a", "accountId": "111122223333",
                   "arn": format!("arn:aws:x:ap-northeast-1:111122223333:{id}"),
                   "tags": [{"key": "env", "value": "prod"}]})
            .to_string()
        };
        if body["NextToken"] == "n2" {
            return Json(json!({"Results": [item("vpc-1", "AWS::EC2::VPC", "main")]}))
                .into_response();
        }
        Json(json!({"Results": [item("i-1", "AWS::EC2::Instance", "web-1")], "NextToken": "n2"}))
            .into_response()
    }
    Router::new().route("/aws/", axum::routing::post(select))
}

/// A fake Huawei RMS: checks the signature header's shape, answers one page of the account's list.
fn fake_huawei() -> Router {
    async fn all(
        h: HeaderMap,
        Query(q): Query<std::collections::HashMap<String, String>>,
    ) -> Response {
        let auth = h
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if !auth
            .starts_with("SDK-HMAC-SHA256 Access=HWAK, SignedHeaders=host;x-sdk-date, Signature=")
            || h.get("x-sdk-date").is_none()
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error_code": "APIGW.0301"})),
            )
                .into_response();
        }
        assert_eq!(q.get("limit").map(String::as_str), Some("200"));
        Json(json!({"resources": [
            {"id": "e1", "name": "app-1", "provider": "ecs", "type": "cloudservers", "region_id": "ap-southeast-1", "tags": {"service": "shop"}},
            {"id": "k1", "name": "key", "provider": "kms", "type": "keys", "region_id": "ap-southeast-1"}
        ], "page_info": {"current_count": 2, "next_marker": null}}))
        .into_response()
    }
    /// What an aggregator gathered, as Huawei's Config API names it, over two pages.
    async fn gathered(
        h: HeaderMap,
        Query(q): Query<std::collections::HashMap<String, String>>,
        Json(body): Json<Value>,
    ) -> Json<Value> {
        assert!(h["authorization"].to_str().unwrap().contains("Access=HWAK"));
        assert_eq!(body, json!({"aggregator_id": "agg1"}));
        let last = q.get("marker").map(String::as_str) == Some("m2");
        let (n, next) = if last {
            (2, json!(null))
        } else {
            (1, json!("m2"))
        };
        Json(json!({"resource_identifiers": [
            {"resource_id": format!("v{n}"), "resource_name": format!("vpc-{n}"), "provider": "vpc",
             "type": "vpcs", "source_account_id": format!("member{n}"), "region_id": "ap-southeast-1"}
        ], "page_info": {"current_count": 1, "next_marker": next}}))
    }
    Router::new()
        .route(
            "/hw/v1/resource-manager/domains/dom1/all-resources",
            get(all),
        )
        .route(
            "/hw/v1/resource-manager/domains/dom1/aggregators/aggregate-data/aggregate-discovered-resources",
            axum::routing::post(gathered),
        )
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn aws_and_huawei_fill_cloud_resources(pool: sqlx::PgPool) {
    let aws = serve(fake_aws()).await;
    let hw = serve(fake_huawei()).await;
    let (s, e) = call(&pool, "POST", "/api/v1/sources",
        Some(json!({"adapter": "aws", "name": "AWS", "url": format!("{aws}/aws"), "token": "secret",
                    "options": {"access_key_id": "AKIDEXAMPLE", "region": "Tokyo", "aggregator": "org-agg"}}))).await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("options.region")),
        "{e}"
    );
    let (s, src) = call(&pool, "POST", "/api/v1/sources",
        Some(json!({"adapter": "aws", "name": "AWS", "url": format!("{aws}/aws"), "token": "secret",
                    "options": {"access_key_id": "AKIDEXAMPLE", "region": "ap-northeast-1", "aggregator": "org-agg"}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    let r = run(&pool, src["id"].as_str().unwrap()).await;
    assert_eq!(
        (r["status"].as_str(), r["seen"].as_i64()),
        (Some("ok"), Some(2)),
        "{r}"
    );
    let (_, res) = call(&pool, "GET", "/api/v1/cloud/aws/resources", None).await;
    let web = res
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "web-1")
        .unwrap()
        .clone();
    assert_eq!(
        (
            web["account"].as_str(),
            web["zone"].as_str(),
            web["tags"]["env"].as_str()
        ),
        (Some("111122223333"), Some("ap-northeast-1a"), Some("prod"))
    );

    let (s, src) = call(&pool, "POST", "/api/v1/sources",
        Some(json!({"adapter": "huawei", "name": "Huawei", "url": format!("{hw}/hw"), "token": "HWSK",
                    "options": {"access_key": "HWAK", "domain_id": "dom1"}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    let r = run(&pool, src["id"].as_str().unwrap()).await;
    // The key-management key is not a kind Census keeps.
    assert_eq!(
        (r["status"].as_str(), r["seen"].as_i64()),
        (Some("ok"), Some(1)),
        "{r}"
    );
    let (_, res) = call(&pool, "GET", "/api/v1/cloud/huawei/resources", None).await;
    assert_eq!(res[0]["resource_type"], "ecs.cloudservers", "{res}");
    assert_eq!(res[0]["account"], "dom1");

    // Through an aggregator, each resource is its own account's.
    let (s, agg) = call(&pool, "POST", "/api/v1/sources",
        Some(json!({"adapter": "huawei", "name": "Huawei all", "url": format!("{hw}/hw"), "token": "HWSK",
                    "options": {"access_key": "HWAK", "domain_id": "dom1", "aggregator_id": "agg1"}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{agg}");
    let r = run(&pool, agg["id"].as_str().unwrap()).await;
    assert_eq!(
        (r["status"].as_str(), r["seen"].as_i64()),
        (Some("ok"), Some(2)),
        "{r}"
    );
    let (_, res) = call(&pool, "GET", "/api/v1/cloud/huawei/resources", None).await;
    let account = |name: &str| {
        let r = res.as_array().unwrap().iter().find(|x| x["name"] == name);
        r.unwrap()["account"].clone()
    };
    assert_eq!(
        (account("vpc-1"), account("vpc-2")),
        (json!("member1"), json!("member2"))
    );

    // A wrong key: Huawei answers 400, which is the key's fault.
    let id = src["id"].as_str().unwrap();
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/sources/{id}"),
        Some(json!({"options": {"access_key": "OTHER", "domain_id": "dom1"}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let r = run(&pool, id).await;
    assert_eq!(
        (r["status"].as_str(), r["error"].as_str()),
        (Some("failed"), Some("auth")),
        "{r}"
    );
}

/// A fake BMC over TLS with the test certificate: one system whose serial is on its chassis. It
/// answers only the account `census-ro` / `bmc pass`.
async fn serve_tls_bmc() -> String {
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
                let head = String::from_utf8_lossy(&buf).to_lowercase();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_owned();
                // census-ro:bmc pass
                let (status, body) = if !head
                    .contains("authorization: basic y2vuc3vzlxjvomjtyybwyxnz")
                {
                    ("401 Unauthorized", json!({}))
                } else if path == "/redfish/v1/systems" {
                    (
                        "200 OK",
                        json!({"Members": [{"@odata.id": "/redfish/v1/Systems/1"}]}),
                    )
                } else if path == "/redfish/v1/systems/1" {
                    (
                        "200 OK",
                        json!({"Id": "1", "Manufacturer": "HPE", "Model": "ProLiant DL360 Gen10",
                                      "SerialNumber": "", "HostName": "srv-01",
                                      "Links": {"Chassis": [{"@odata.id": "/redfish/v1/Chassis/1"}]}}),
                    )
                } else if path == "/redfish/v1/chassis/1" {
                    ("200 OK", json!({"SerialNumber": "CZJ0000001"}))
                } else {
                    ("404 Not Found", json!({}))
                };
                let body = body.to_string();
                let res = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                     connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tls.write_all(res.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    addr.to_string()
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn redfish_reads_each_bmc_and_links_by_serial(pool: sqlx::PgPool) {
    let bmc = serve_tls_bmc().await;
    // A port nothing listens on: a BMC that is down.
    let down = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };
    let pem = include_str!("../intake/testdata/fake-yagra.pem");

    // The same server, already known from Yagra by its serial.
    let yagra_url = serve(fake_yagra(Arc::new(AtomicBool::new(false)))).await;
    let (_, y) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(json!({"adapter": "yagra", "name": "Yagra", "url": yagra_url, "token": "yat_test"})),
    )
    .await;
    let r = run(&pool, y["id"].as_str().unwrap()).await;
    assert_eq!(r["status"], "ok", "{r}");
    sqlx::query("UPDATE observed_objects SET serials = '{CZJ0000001}', vendor = 'HPE' WHERE external_id = (SELECT external_id FROM observed_objects ORDER BY external_id LIMIT 1)")
        .execute(&pool).await.unwrap();

    // Redfish takes no URL; its hosts are a list.
    let (s, e) = call(&pool, "POST", "/api/v1/sources",
        Some(json!({"adapter": "redfish", "name": "BMCs", "url": "https://x.example.com", "token": "bmc pass",
                    "options": {"username": "census-ro", "hosts": bmc}}))).await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("url")),
        "{e}"
    );
    let (s, src) = call(
        &pool,
        "POST",
        "/api/v1/sources",
        Some(
            json!({"adapter": "redfish", "name": "BMCs", "token": "bmc pass", "ca_cert": pem,
                    "options": {"username": "census-ro", "hosts": format!("{bmc}\n{down}\n")}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    assert_eq!(src["options"]["hosts"], json!([bmc, down]));
    assert!(src["url"].is_null());
    let id = src["id"].as_str().unwrap().to_owned();
    let r = run(&pool, &id).await;
    assert_eq!(r["status"], "ok", "{r}");
    // One server read and linked by serial to Yagra's; the BMC that is down is skipped.
    assert_eq!(
        (
            r["seen"].as_i64(),
            r["linked"].as_i64(),
            r["skipped"].as_i64()
        ),
        (Some(1), Some(1), Some(1)),
        "{r}"
    );

    // Every BMC is a destination of its own.
    let (_, out) = call(&pool, "GET", "/api/v1/outbound", None).await;
    let dests: Vec<String> = out["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["used_by"]["name"] == "BMCs")
        .map(|i| i["destination"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(dests, vec![bmc.clone(), down.clone()], "{out}");

    // A new host list sends the password elsewhere: it takes the password again.
    let (s, e) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/sources/{id}"),
        Some(json!({"options": {"username": "census-ro", "hosts": bmc}})),
    )
    .await;
    assert_eq!(
        (s, e["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("token")),
        "{e}"
    );

    // Only BMCs that are down: the read fails with their reason.
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/sources/{id}"),
        Some(json!({"options": {"username": "census-ro", "hosts": down}, "token": "bmc pass"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let r = run(&pool, &id).await;
    assert_eq!(
        (r["status"].as_str(), r["error"].as_str()),
        (Some("failed"), Some("refused")),
        "{r}"
    );
}

/// A fake Akamai: hostname coverage for a signed call, `429` on the first one (the call is
/// allowed once a minute). `shrunk` drops one host name.
#[derive(Clone, Default)]
struct FakeAkamai {
    seen: Arc<std::sync::Mutex<Vec<String>>>,
    shrunk: Arc<AtomicBool>,
}

fn fake_akamai(st: FakeAkamai) -> Router {
    async fn coverage(
        State(st): State<FakeAkamai>,
        Query(q): Query<std::collections::HashMap<String, String>>,
        h: HeaderMap,
    ) -> Response {
        let auth = h
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let signed =
            auth.starts_with("EG1-HMAC-SHA256 client_token=akab-client;access_token=akab-access;");
        if !signed || !auth.contains(";signature=") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        assert_eq!(
            q.get("accountSwitchKey").map(String::as_str),
            Some("1-ABCD:1-2RBL")
        );
        let calls = {
            let mut seen = st.seen.lock().unwrap();
            seen.push(auth);
            seen.len()
        };
        if calls == 1 {
            return StatusCode::TOO_MANY_REQUESTS.into_response();
        }
        let mut rows = vec![
            json!({"hostname": "www.example.com", "status": "covered", "hasMatchTarget": true,
                   "configuration": {"id": 1, "name": "Main", "version": 12},
                   "policyNames": ["Public sites"]}),
            json!({"hostname": "api.example.com", "status": "covered", "hasMatchTarget": false,
                   "configuration": {"id": 1, "name": "Main", "version": 12}, "policyNames": []}),
        ];
        if !st.shrunk.load(Ordering::SeqCst) {
            rows.push(
                json!({"hostname": "old.example.com", "status": "not_covered",
                             "hasMatchTarget": false, "policyNames": []}),
            );
        }
        Json(json!({ "hostnameCoverage": rows })).into_response()
    }
    Router::new()
        .route("/a/appsec/v1/hostname-coverage", get(coverage))
        .with_state(st)
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn akamai_fills_host_names_and_their_protection(pool: sqlx::PgPool) {
    let st = FakeAkamai::default();
    let url = format!("{}/a", serve(fake_akamai(st.clone())).await);
    let section = "[default]\nclient_secret = c2VjcmV0LWV4YW1wbGU=\n\
                   host = akab-example.luna.akamaiapis.net\naccess_token = akab-access\n\
                   client_token = akab-client\naccount_key = 1-ABCD:1-2RBL\n";
    let body = |url: &str, token: &str| json!({"adapter": "akamai", "name": "Akamai", "url": url, "token": token});

    // Half a section, and a section for another Akamai host, are refused.
    for (u, t, code) in [
        (url.as_str(), "client_token = akab-client", "invalid_value"),
        (
            "https://akab-other.luna.akamaiapis.net",
            section,
            "wrong_host",
        ),
    ] {
        let (s, e) = call(&pool, "POST", "/api/v1/sources", Some(body(u, t))).await;
        assert_eq!(
            (s, e["error"].as_str(), e["field"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code), Some("token")),
            "{e}"
        );
    }

    let (s, src) = call(&pool, "POST", "/api/v1/sources", Some(body(&url, section))).await;
    assert_eq!(s, StatusCode::CREATED, "{src}");
    assert!(!src.to_string().contains("c2VjcmV0"), "{src}");
    let id = src["id"].as_str().unwrap().to_owned();
    let r = run(&pool, &id).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(
        (r["seen"].as_i64(), r["created_cis"].as_i64()),
        (Some(3), Some(3)),
        "{r}"
    );
    {
        // Busy once, then asked again under a signature of its own.
        let seen = st.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_ne!(seen[0], seen[1]);
    }

    let (_, page) = call(&pool, "GET", "/api/v1/cis?kind=hostname", None).await;
    let mut got: Vec<_> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_owned(),
                c["observed_protection"].as_str().unwrap().to_owned(),
                c["observed_policies"].clone(),
                c["review"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    let row = |n: &str, p: &str, pol: Value| (n.to_owned(), p.to_owned(), pol, "confirmed".into());
    assert_eq!(
        got,
        vec![
            row("api.example.com", "no_match_target", json!([])),
            row("old.example.com", "unprotected", json!([])),
            row("www.example.com", "protected", json!(["Public sites"])),
        ]
    );
    let www = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "www.example.com")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, obs) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis/{www}/observations"),
        None,
    )
    .await;
    assert_eq!(
        obs[0]["configurations"],
        json!([{"name": "Main", "version": 12}]),
        "{obs}"
    );
    // Protection is the WAF's to say: a person cannot write it, nor rename the host name.
    let (s, _) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/cis/{www}"),
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // A host name that left the account is gone, and says nothing of its protection any more.
    st.shrunk.store(true, Ordering::SeqCst);
    let r = run(&pool, &id).await;
    assert_eq!(
        (r["status"].as_str(), r["gone"].as_i64()),
        (Some("ok"), Some(1)),
        "{r}"
    );
    let (_, page) = call(&pool, "GET", "/api/v1/cis?kind=hostname&q=old", None).await;
    assert_eq!(page["items"][0]["observed_protection"], Value::Null);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn the_database_takes_every_protection(pool: sqlx::PgPool) {
    let source = uuid::Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_0001);
    for p in crate::domain::Protection::ALL {
        let id = uuid::Uuid::now_v7();
        sqlx::query(
            "INSERT INTO observed_objects (id, source_id, external_id, object_kind) \
             VALUES ($1, $2, $3, 'hostname')",
        )
        .bind(id)
        .bind(source)
        .bind(p.as_str())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO observed_hostnames (observed_object_id, protection) VALUES ($1, $2)",
        )
        .bind(id)
        .bind(p.as_str())
        .execute(&pool)
        .await
        .unwrap();
    }
}
