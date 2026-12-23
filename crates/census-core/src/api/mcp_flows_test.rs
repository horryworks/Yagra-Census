// SPDX-License-Identifier: AGPL-3.0-only
//! `/mcp` over HTTP against a real database (ADR-029): who gets in, what the tools answer, and
//! what never comes out. Needs the dev PostgreSQL; run with `cargo test -- --include-ignored`.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use sqlx::PgPool;
use tower::ServiceExt;

use super::tests::{admin_bearer, bearer_for};
use super::AppState;

fn app(pool: &PgPool) -> Router {
    let st = AppState::new(pool.clone());
    super::router(st.clone()).merge(crate::mcp::router(st, Vec::new()))
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn rest(
    app: &Router,
    bearer: &str,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"))
        .header(header::AUTHORIZATION, bearer)
        .header(header::CONTENT_TYPE, "application/json")
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    send(app, req).await
}

async fn rpc(app: &Router, bearer: &str, method: &str, params: Value) -> (StatusCode, Value) {
    let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let req = Request::post("/mcp")
        .header(header::HOST, "census.example.com")
        .header(header::AUTHORIZATION, bearer)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .body(Body::from(msg.to_string()))
        .unwrap();
    send(app, req).await
}

/// A tool's answer, and whether it was an error.
async fn tool(app: &Router, bearer: &str, name: &str, args: Value) -> (bool, Value) {
    let (status, v) = rpc(
        app,
        bearer,
        "tools/call",
        json!({ "name": name, "arguments": args }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{name}: {v}");
    let r = &v["result"];
    let text = r["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{name}: {v}"));
    (
        r["isError"] == json!(true),
        serde_json::from_str(text).unwrap(),
    )
}

async fn ok(app: &Router, bearer: &str, name: &str, args: Value) -> Value {
    let (failed, v) = tool(app, bearer, name, args).await;
    assert!(!failed, "{name}: {v}");
    v
}

async fn token(app: &Router, admin: &str, body: Value) -> String {
    let (status, v) = rest(app, admin, "POST", "/api-tokens", body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    format!("Bearer {}", v["token"].as_str().unwrap())
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs the dev PostgreSQL"]
async fn a_token_opens_only_the_surfaces_it_names(pool: PgPool) {
    let app = app(&pool);
    let admin = admin_bearer(&pool).await;
    let list = || rpc(&app, "", "tools/list", json!({}));
    assert_eq!(list().await.0, StatusCode::UNAUTHORIZED);

    let mcp = token(
        &app,
        &admin,
        json!({"name": "m", "access": "read", "surfaces": ["mcp"]}),
    )
    .await;
    let both = token(
        &app,
        &admin,
        json!({"name": "b", "access": "read", "surfaces": ["mcp", "rest", "mcp"]}),
    )
    .await;
    // Named no surface, as every client did before there was one to name.
    let old = token(&app, &admin, json!({"name": "o", "access": "read"})).await;
    for (bearer, on_mcp, on_rest) in [
        (&mcp, StatusCode::OK, StatusCode::UNAUTHORIZED),
        (&both, StatusCode::OK, StatusCode::OK),
        (&old, StatusCode::UNAUTHORIZED, StatusCode::OK),
        (&admin, StatusCode::OK, StatusCode::OK),
    ] {
        assert_eq!(rpc(&app, bearer, "tools/list", json!({})).await.0, on_mcp);
        assert_eq!(
            rest(&app, bearer, "GET", "/teams", Value::Null).await.0,
            on_rest
        );
    }
    let (_, v) = rest(&app, &admin, "GET", "/api-tokens", Value::Null).await;
    let b = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "b")
        .unwrap();
    assert_eq!(b["surfaces"], json!(["rest", "mcp"]));

    for bad in [json!([]), json!(["ssh"])] {
        let body = json!({"name": "x", "access": "read", "surfaces": bad});
        let (status, v) = rest(&app, &admin, "POST", "/api-tokens", body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v["field"], "surfaces");
    }

    // A revoked token is out at once.
    let id = b["id"].as_str().unwrap();
    rest(
        &app,
        &admin,
        "POST",
        &format!("/api-tokens/{id}/revoke"),
        Value::Null,
    )
    .await;
    assert_eq!(
        rpc(&app, &both, "tools/list", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs the dev PostgreSQL"]
async fn the_tools_answer_what_the_ledger_holds(pool: PgPool) {
    let app = app(&pool);
    let admin = admin_bearer(&pool).await;
    let viewer = bearer_for(&pool, "reader", "viewer").await;
    let post = |path: &'static str, body: Value| {
        let (app, admin) = (app.clone(), admin.clone());
        async move {
            let (status, v) = rest(&app, &admin, "POST", path, body).await;
            assert_eq!(status, StatusCode::CREATED, "{path}: {v}");
            v
        }
    };
    let team = post("/teams", json!({"name": "Network"})).await;
    let region = post("/places", json!({"level": "region", "name": "APAC"})).await;
    let country = json!({"level": "country", "code": "JP", "parent_id": region["id"]});
    let country = post("/places", country).await;
    let site = json!({"level": "site", "name": "site-a", "site_code": "A1",
                      "parent_id": country["id"]});
    let site = post("/places", site).await;
    let building = post(
        "/places",
        json!({"level": "building", "name": "East", "parent_id": site["id"]}),
    )
    .await;
    let sw = post(
        "/cis",
        json!({"kind": "network_device", "name": "sw-01", "place_id": building["id"],
               "owner_team_id": team["id"]}),
    )
    .await;
    post("/cis", json!({"kind": "server", "name": "100% & más"})).await;
    let app_svc = post("/services", json!({"tier": "application", "name": "Mail"})).await;
    let biz = post("/services", json!({"tier": "business", "name": "Office"})).await;
    let (biz_id, app_id, sw_id) = (
        biz["id"].as_str().unwrap(),
        app_svc["id"].as_str().unwrap(),
        sw["id"].as_str().unwrap(),
    );
    for path in [
        format!("/services/{biz_id}/dependencies/{app_id}"),
        format!("/services/{app_id}/members/{sw_id}"),
    ] {
        let (status, v) = rest(&app, &admin, "PUT", &path, Value::Null).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    }
    for n in 1..=3 {
        let a = json!({"address": format!("192.0.2.{n}/24"), "ci_id": sw_id});
        post("/ip-addresses", a).await;
    }

    let v = ok(&app, &viewer, "list_cis", json!({"kind": "network_device"})).await;
    assert_eq!(v["items"][0]["name"], "sw-01");
    // What a client wrote is encoded, not pasted into the URL.
    let v = ok(&app, &viewer, "list_cis", json!({"q": "0% & m"})).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1);

    let v = ok(&app, &viewer, "get_ci", json!({"id": sw_id})).await;
    assert_eq!(v["item"]["owner_team_name"], "Network");
    assert_eq!(v["ip_addresses"].as_array().unwrap().len(), 3);
    assert_eq!(v["more_ip_addresses"], false);
    assert_eq!(v["services"].as_array().unwrap().len(), 2);
    assert_eq!(v["history_total"], 1);

    let v = ok(&app, &viewer, "get_place", json!({"id": building["id"]})).await;
    let path: Vec<&str> = v["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["level"].as_str().unwrap())
        .collect();
    assert_eq!(path, ["region", "country", "site"]);
    let v = ok(
        &app,
        &viewer,
        "list_places",
        json!({"q": "a1", "level": "site"}),
    )
    .await;
    assert_eq!(v["total"], 1);

    let v = ok(&app, &viewer, "get_service", json!({"id": app_id})).await;
    assert_eq!(v["service"]["supports"][0]["name"], "Office");
    assert_eq!(v["members"][0]["name"], "sw-01");

    let page = json!({"within": "192.0.2.0/24", "limit": 2});
    let v = ok(&app, &viewer, "list_ip_addresses", page).await;
    assert_eq!(
        (v["items"].as_array().unwrap().len(), &v["next_offset"]),
        (2, &json!(2))
    );
    let page = json!({"within": "192.0.2.0/24", "limit": 2, "offset": 2});
    let v = ok(&app, &viewer, "list_ip_addresses", page).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    assert!(v.get("next_offset").is_none());

    // A refusal says why; a value that does not exist is refused rather than matching nothing.
    let none = json!({"id": "00000000-0000-0000-0000-000000000000"});
    for name in [
        "get_ci",
        "get_place",
        "get_service",
        "get_contract",
        "get_source_runs",
    ] {
        let (failed, v) = tool(&app, &viewer, name, none.clone()).await;
        assert!(failed && v["error"] == "not_found", "{name}: {v}");
    }
    let (failed, v) = tool(
        &app,
        &viewer,
        "list_ip_addresses",
        json!({"within": "nope"}),
    )
    .await;
    assert!(failed && v["field"] == "within", "{v}");
    let args = json!({"name": "list_services", "arguments": {"tier": "platform"}});
    let (_, v) = rpc(&app, &viewer, "tools/call", args).await;
    assert!(
        v.get("error").is_some() || v["result"]["isError"] == true,
        "{v}"
    );
}

/// Every tool answers a read-only token, and no answer holds a stored secret.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs the dev PostgreSQL"]
async fn every_tool_answers_a_read_only_token_and_no_secret_comes_out(pool: PgPool) {
    const SECRET: &str = "canary-3f9a";
    let app = app(&pool);
    let admin = admin_bearer(&pool).await;
    let source = json!({"adapter": "netbox", "name": "nb", "url": "https://netbox.example.com",
                        "token": SECRET});
    let (status, source) = rest(&app, &admin, "POST", "/sources", source).await;
    assert_eq!(status, StatusCode::CREATED, "{source}");
    let proxy = json!({"proxy": format!("http://u:{SECRET}@proxy.example.com:3128")});
    let (status, v) = rest(&app, &admin, "PUT", "/settings/outbound", proxy).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let auth = json!({"oidc": {"client_secret": SECRET}});
    let (status, v) = rest(&app, &admin, "PUT", "/settings/authentication", auth).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (_, ci) = rest(
        &app,
        &admin,
        "POST",
        "/cis",
        json!({"kind": "server", "name": "s"}),
    )
    .await;
    let (_, place) = rest(
        &app,
        &admin,
        "POST",
        "/places",
        json!({"level": "region", "name": "APAC"}),
    )
    .await;
    let service = json!({"tier": "business", "name": "Office"});
    let (_, service) = rest(&app, &admin, "POST", "/services", service).await;
    let contract = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO contracts (id, name, kind) VALUES ($1, 'c', 'license')")
        .bind(contract)
        .execute(&pool)
        .await
        .unwrap();

    let t = token(
        &app,
        &admin,
        json!({"name": "ai", "access": "read", "surfaces": ["mcp"]}),
    )
    .await;
    let (_, v) = rpc(&app, &t, "tools/list", json!({})).await;
    let tools = v["result"]["tools"].as_array().unwrap().clone();
    assert!(tools.len() > 20, "{}", tools.len());
    for x in &tools {
        let name = x["name"].as_str().unwrap();
        let calls = match name {
            "get_ci" => vec![json!({"id": ci["id"]})],
            "get_place" => vec![json!({"id": place["id"]})],
            "get_service" => vec![json!({"id": service["id"]})],
            "get_contract" => vec![json!({"id": contract})],
            "get_source_runs" => vec![json!({"id": source["id"]})],
            "list_cloud_resources" | "list_cloud_accounts" => vec![json!({"provider": "aws"})],
            "get_config" => [
                "ci_vocabulary",
                "custom_fields",
                "roles",
                "intake",
                "outbound",
                "destinations",
            ]
            .iter()
            .map(|s| json!({ "section": s }))
            .collect(),
            _ => vec![json!({})],
        };
        for args in calls {
            let v = ok(&app, &t, name, args).await;
            assert!(!v.to_string().contains(SECRET), "{name}: {v}");
        }
    }
}

/// An item with more addresses than one answer holds says so.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs the dev PostgreSQL"]
async fn an_item_with_too_many_addresses_says_the_list_was_cut(pool: PgPool) {
    let app = app(&pool);
    let admin = admin_bearer(&pool).await;
    let body = json!({"kind": "server", "name": "lb-01"});
    let (_, ci) = rest(&app, &admin, "POST", "/cis", body).await;
    let id: uuid::Uuid = ci["id"].as_str().unwrap().parse().unwrap();
    sqlx::query(
        "INSERT INTO ip_addresses (id, address, prefix_length, status, ci_id) \
         SELECT gen_random_uuid(), '10.0.0.0'::inet + n, 32, 'active', $1 \
         FROM generate_series(1, 501) n",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    let v = ok(&app, &admin, "get_ci", json!({"id": id})).await;
    assert_eq!(v["ip_addresses"].as_array().unwrap().len(), 500);
    assert_eq!(v["more_ip_addresses"], true);
}

/// `CENSUS_MCP_ALLOWED_HOSTS` may name a port, which is only seen if nginx passes it on.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs the dev PostgreSQL"]
async fn an_allowed_host_with_a_port_admits_that_port_only(pool: PgPool) {
    let admin = admin_bearer(&pool).await;
    let app = crate::mcp::router(
        AppState::new(pool.clone()),
        vec!["census.example.com:8280".to_owned()],
    );
    for (host, want) in [
        ("census.example.com:8280", StatusCode::OK),
        ("census.example.com", StatusCode::FORBIDDEN),
        ("other.example.com:8280", StatusCode::FORBIDDEN),
    ] {
        let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
        let req = Request::post("/mcp")
            .header(header::HOST, host)
            .header(header::AUTHORIZATION, &admin)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .body(Body::from(msg.to_string()))
            .unwrap();
        assert_eq!(send(&app, req).await.0, want, "{host}");
    }
}

#[test]
fn nginx_passes_the_host_on_with_its_port() {
    let conf = include_str!("../../../../web/nginx-proxy-core.conf");
    assert!(conf.contains("proxy_set_header Host $http_host;"));
}
