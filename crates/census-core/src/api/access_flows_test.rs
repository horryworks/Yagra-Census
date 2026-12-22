// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end tests of sign-in, privileges and Settings (ADR-022), against a real database
//! (`cargo test -- --include-ignored`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;

use super::tests::bearer_for;
use super::{router, AppState};

async fn call(
    state: &AppState,
    bearer: Option<&str>,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(b) = bearer {
        req = req.header("authorization", b);
    }
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = router(state.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 22)
        .await
        .unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, v)
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn the_first_admin_signs_in_and_out_and_a_wrong_password_is_one_answer(pool: sqlx::PgPool) {
    std::env::remove_var("CENSUS_ADMIN_PASSWORD");
    crate::auth::ensure_first_admin(&pool).await.unwrap();
    // Running it again on a database with users does nothing.
    crate::auth::ensure_first_admin(&pool).await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    // Give the admin a known password to sign in with.
    let hash = crate::auth::hash_password("a known admin password").unwrap();
    sqlx::query("UPDATE users SET password_hash = $1")
        .bind(hash)
        .execute(&pool)
        .await
        .unwrap();

    let st = AppState::new(pool.clone());
    let (s, _) = call(&st, None, "GET", "/api/v1/cis", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) = call(&st, None, "GET", "/api/v1/session/options", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v, json!({"local": true, "sso": false}));

    let (s, wrong) = call(
        &st,
        None,
        "POST",
        "/api/v1/session",
        Some(json!({"username": "admin", "password": "nope"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, unknown) = call(
        &st,
        None,
        "POST",
        "/api/v1/session",
        Some(json!({"username": "nobody", "password": "nope"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong, unknown);

    let (s, v) = call(
        &st,
        None,
        "POST",
        "/api/v1/session",
        Some(json!({"username": "ADMIN", "password": "a known admin password"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let bearer = format!("Bearer {}", v["token"].as_str().unwrap());
    let (s, me) = call(&st, Some(&bearer), "GET", "/api/v1/session", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["username"], "admin");
    assert_eq!(me["role"], "admin");
    assert!(me["privileges"]
        .as_array()
        .unwrap()
        .contains(&json!("manage_access")));

    let (s, _) = call(
        &st,
        Some(&bearer),
        "PATCH",
        "/api/v1/session/preferences",
        Some(json!({"language": "ja", "place_names": "local"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = call(
        &st,
        Some(&bearer),
        "PATCH",
        "/api/v1/session/preferences",
        Some(json!({"language": "fr"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["field"], "language");

    // The sign-in is in the audit log, by the user.
    let (_, log) = call(
        &st,
        Some(&bearer),
        "GET",
        "/api/v1/audit?action=sign_in",
        None,
    )
    .await;
    assert_eq!(log["items"][0]["actor"], "admin");

    let (s, _) = call(&st, Some(&bearer), "DELETE", "/api/v1/session", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&st, Some(&bearer), "GET", "/api/v1/session", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn each_role_does_what_the_table_says_and_writes_carry_its_name(pool: sqlx::PgPool) {
    let st = AppState::new(pool.clone());
    let admin = bearer_for(&pool, "boss", "admin").await;
    let viewer = bearer_for(&pool, "reader", "viewer").await;
    let editor = bearer_for(&pool, "writer", "editor").await;
    let finance = bearer_for(&pool, "money", "finance").await;

    let (s, _) = call(&st, Some(&viewer), "GET", "/api/v1/cis", None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &st,
        Some(&viewer),
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Ops"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, team) = call(
        &st,
        Some(&editor),
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Ops"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = call(
        &st,
        Some(&finance),
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Fin"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(&st, Some(&editor), "GET", "/api/v1/users", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(&st, Some(&finance), "GET", "/api/v1/audit", None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &st,
        Some(&editor),
        "PUT",
        "/api/v1/settings/intake",
        Some(json!({"stale_days": 3})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let actor: String = sqlx::query_scalar(
        "SELECT actor FROM audit_log WHERE entity = 'team' AND entity_id = $1::uuid",
    )
    .bind(team["id"].as_str().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(actor, "writer");

    let (_, roles) = call(&st, Some(&viewer), "GET", "/api/v1/roles", None).await;
    let viewer_row = roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == "viewer")
        .unwrap()
        .clone();
    assert_eq!(viewer_row["privileges"], json!(["read"]));
    let _ = admin;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn users_keep_one_admin_and_a_disabled_user_is_signed_out(pool: sqlx::PgPool) {
    let st = AppState::new(pool.clone());
    let admin = bearer_for(&pool, "boss", "admin").await;
    let (s, u) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/users",
        Some(json!({
        "username": "ken.mori", "display_name": "Ken Mori", "role": "editor",
        "password": "twelve-chars-long"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, v) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/users",
        Some(json!({
        "username": "KEN.MORI", "display_name": "Other", "role": "viewer",
        "password": "twelve-chars-long"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "duplicate");
    let (s, v) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/users",
        Some(json!({
        "username": "short", "display_name": "S", "role": "viewer", "password": "short"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "password_too_short");

    // The new user signs in, then is disabled: the session stops working.
    let (s, v) = call(
        &st,
        None,
        "POST",
        "/api/v1/session",
        Some(json!({"username": "ken.mori", "password": "twelve-chars-long"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let ken = format!("Bearer {}", v["token"].as_str().unwrap());
    let uri = format!("/api/v1/users/{}", u["id"].as_str().unwrap());
    let (s, _) = call(
        &st,
        Some(&admin),
        "PATCH",
        &uri,
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(&st, Some(&ken), "GET", "/api/v1/cis", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // The only Admin cannot demote or disable themself.
    let boss: String = sqlx::query_scalar("SELECT id::text FROM users WHERE username = 'boss'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let (s, v) = call(
        &st,
        Some(&admin),
        "PATCH",
        &format!("/api/v1/users/{boss}"),
        Some(json!({"role": "viewer"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "last_admin");
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn an_api_token_is_shown_once_capped_and_revocable(pool: sqlx::PgPool) {
    let st = AppState::new(pool.clone());
    let admin = bearer_for(&pool, "boss", "admin").await;
    let (s, t) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/api-tokens",
        Some(json!({"name": "Yagra reads Census", "access": "read"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let raw = t["token"].as_str().unwrap().to_owned();
    assert!(raw.starts_with("cat_"));
    let (_, list) = call(&st, Some(&admin), "GET", "/api/v1/api-tokens", None).await;
    assert!(!list.to_string().contains(&raw));

    let tok = format!("Bearer {raw}");
    let (s, _) = call(&st, Some(&tok), "GET", "/api/v1/cis", None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &st,
        Some(&tok),
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "X"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // Even an Admin's token never manages access, nor changes its owner's preferences.
    let (s, _) = call(&st, Some(&tok), "GET", "/api/v1/users", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(
        &st,
        Some(&tok),
        "PATCH",
        "/api/v1/session/preferences",
        Some(json!({"theme": "dark"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, w) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/api-tokens",
        Some(json!({"name": "Inventory script", "access": "write"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let wtok = format!("Bearer {}", w["token"].as_str().unwrap());
    let (s, _) = call(
        &st,
        Some(&wtok),
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Y"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let actor: String = sqlx::query_scalar(
        "SELECT actor || '/' || via FROM audit_log WHERE entity = 'team' ORDER BY at DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(actor, "boss (token:Inventory script)/api_token");

    let id = t["id"].as_str().unwrap();
    let (s, v) = call(
        &st,
        Some(&admin),
        "DELETE",
        &format!("/api/v1/api-tokens/{id}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "token_still_active");
    let (s, _) = call(
        &st,
        Some(&admin),
        "POST",
        &format!("/api/v1/api-tokens/{id}/revoke"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(&st, Some(&tok), "GET", "/api/v1/cis", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = call(
        &st,
        Some(&admin),
        "DELETE",
        &format!("/api/v1/api-tokens/{id}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn settings_save_with_defaults_and_keep_the_secret_write_only(pool: sqlx::PgPool) {
    let st = AppState::new(pool.clone());
    let admin = bearer_for(&pool, "boss", "admin").await;
    let (s, v) = call(&st, Some(&admin), "GET", "/api/v1/settings/intake", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["stale_days"], 7);
    let (s, v) = call(
        &st,
        Some(&admin),
        "PUT",
        "/api/v1/settings/intake",
        Some(json!({"retire_days": {"vm": 5}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let vm = v["retire"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "vm")
        .unwrap()
        .clone();
    assert_eq!(vm["days"], 5);
    let (s, v) = call(
        &st,
        Some(&admin),
        "PUT",
        "/api/v1/settings/intake",
        Some(json!({"retire_days": {"circuit": 5}})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["field"], "retire_days.circuit");

    let (s, _) = call(
        &st,
        Some(&admin),
        "PUT",
        "/api/v1/settings/authentication",
        Some(json!({
        "oidc": {"enabled": true, "issuer": "https://accounts.example.com/",
                 "client_id": "census-web", "client_secret": "s3cret-value",
                 "redirect_uri": "https://census.example.com/sign-in/callback",
                 "role_map": [{"group": "census-admins", "role": "admin"}]}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = call(
        &st,
        Some(&admin),
        "GET",
        "/api/v1/settings/authentication",
        None,
    )
    .await;
    assert_eq!(v["oidc"]["issuer"], "https://accounts.example.com");
    assert_eq!(v["oidc"]["has_client_secret"], true);
    assert!(!v.to_string().contains("s3cret-value"));
    // Saving without the secret keeps it.
    let (s, _) = call(
        &st,
        Some(&admin),
        "PUT",
        "/api/v1/settings/authentication",
        Some(json!({"idle_hours": 4})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let stored: String = sqlx::query_scalar(
        "SELECT value->'oidc'->>'client_secret' FROM settings WHERE key = 'authentication'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, "s3cret-value");
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE entity = 'setting' AND (before::text LIKE '%s3cret%' \
         OR after::text LIKE '%s3cret%')")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(logged, 0);
    let (_, v) = call(&st, None, "GET", "/api/v1/session/options", None).await;
    assert_eq!(v["sso"], true);

    // Paused sources do not run, and the outbound list names the IdP.
    let (s, _) = call(
        &st,
        Some(&admin),
        "PUT",
        "/api/v1/settings/outbound",
        Some(json!({"sources_paused": true, "proxy": "ftp://x"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = call(
        &st,
        Some(&admin),
        "PUT",
        "/api/v1/settings/outbound",
        Some(json!({"sources_paused": true})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let src = uuid::Uuid::now_v7();
    sqlx::query(
        "INSERT INTO sources (id, delivery, adapter, name, url, token) \
                 VALUES ($1, 'pull', 'yagra', 'Yagra', 'https://yagra.example.com', 't')",
    )
    .bind(src)
    .execute(&pool)
    .await
    .unwrap();
    let (s, v) = call(
        &st,
        Some(&admin),
        "POST",
        &format!("/api/v1/sources/{src}/runs"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "sources_paused");
    let (_, v) = call(&st, Some(&admin), "GET", "/api/v1/outbound", None).await;
    let dests: Vec<&str> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["destination"].as_str().unwrap())
        .collect();
    assert_eq!(
        dests,
        vec!["yagra.example.com:443", "accounts.example.com:443"]
    );

    let (s, v) = call(&st, Some(&admin), "GET", "/api/v1/health", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["sources"]["active"], 1);
    let (s, v) = call(&st, Some(&admin), "GET", "/api/v1/export/ledger", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["format"], "census-ledger/1");
    assert!(v["tables"]["config_items"].is_array());
    assert!(!v.to_string().contains("s3cret-value"));
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn custom_fields_check_ci_values_and_stay_while_in_use(pool: sqlx::PgPool) {
    let st = AppState::new(pool.clone());
    let admin = bearer_for(&pool, "boss", "admin").await;
    let (s, f) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/custom-fields",
        Some(json!({
        "key": "asset_number", "label": "Asset number", "format": "text"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/custom-fields",
        Some(json!({
        "key": "tier", "label": "Tier", "format": "list", "choices": ["gold", "silver"],
        "kinds": ["server"]})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    let (s, ci) = call(
        &st,
        Some(&admin),
        "POST",
        "/api/v1/cis",
        Some(json!({
        "kind": "network_device", "name": "sw-01", "custom": {"asset_number": " A-1 "}})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(ci["custom"], json!({"asset_number": "A-1"}));
    let uri = format!("/api/v1/cis/{}", ci["id"].as_str().unwrap());
    let (s, v) = call(
        &st,
        Some(&admin),
        "PATCH",
        &uri,
        Some(json!({"custom": {"tier": "gold"}})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["field"], "custom.tier");

    let (_, list) = call(&st, Some(&admin), "GET", "/api/v1/custom-fields", None).await;
    let asset = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == "asset_number")
        .unwrap()
        .clone();
    assert_eq!(asset["in_use"], 1);
    let fid = f["id"].as_str().unwrap();
    let (s, v) = call(
        &st,
        Some(&admin),
        "DELETE",
        &format!("/api/v1/custom-fields/{fid}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "field_in_use");
    // Narrowed to a kind this item is not: its old value goes, and no new one comes.
    let (s, _) = call(
        &st,
        Some(&admin),
        "PATCH",
        &format!("/api/v1/custom-fields/{fid}"),
        Some(json!({"kinds": ["pc"]})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = call(
        &st,
        Some(&admin),
        "PATCH",
        &uri,
        Some(json!({"custom": {"asset_number": "A-2"}})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "unknown_field");
    let (s, v) = call(
        &st,
        Some(&admin),
        "PATCH",
        &uri,
        Some(json!({"custom": {"asset_number": null}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["custom"], json!({}));
    let (s, _) = call(
        &st,
        Some(&admin),
        "DELETE",
        &format!("/api/v1/custom-fields/{fid}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn the_lists_are_not_cut_short(pool: sqlx::PgPool) {
    // More audit rows than the CSV reads at a time, all of one moment, about one item.
    let ci = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'vm', 'vm-01')")
        .bind(ci)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO audit_log (id, actor, via, entity, entity_id, action, after) \
         SELECT gen_random_uuid(), 'pat', 'webui', 'config_item', $1, 'update', \
                '{\"name\": \"vm-01\"}' FROM generate_series(1, 5001)",
    )
    .bind(ci)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO review_items (id, kind, ci_id) \
         SELECT gen_random_uuid(), 'unclassified', $1 FROM generate_series(1, 501)",
    )
    .bind(ci)
    .execute(&pool)
    .await
    .unwrap();
    let count = |uri: String| {
        let pool = pool.clone();
        async move {
            let req = Request::builder()
                .uri(uri)
                .header("authorization", super::tests::admin_bearer(&pool).await)
                .body(Body::empty())
                .unwrap();
            let res = router(AppState::new(pool)).oneshot(req).await.unwrap();
            let bytes = axum::body::to_bytes(res.into_body(), 1 << 24)
                .await
                .unwrap();
            String::from_utf8(bytes.to_vec()).unwrap()
        }
    };
    let csv = count("/api/v1/audit.csv?q=vm-01".into()).await;
    assert_eq!(csv.lines().count(), 5002);
    let items = |t: String| {
        serde_json::from_str::<Value>(&t)
            .unwrap()
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(
        items(count(format!("/api/v1/cis/{ci}/history")).await),
        5001
    );
    assert_eq!(items(count("/api/v1/review-items".into()).await), 501);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn another_issuer_never_gets_the_stored_secret(pool: sqlx::PgPool) {
    let st = AppState::new(pool.clone());
    let admin = bearer_for(&pool, "boss", "admin").await;
    let put = |oidc: Value| {
        let (st, admin) = (st.clone(), admin.clone());
        async move {
            let uri = "/api/v1/settings/authentication";
            call(&st, Some(&admin), "PUT", uri, Some(json!({ "oidc": oidc }))).await
        }
    };
    let (a, b) = ("https://a.example.com", "https://b.example.com");
    let (s, _) = put(json!({"issuer": a, "client_secret": "one"})).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = put(json!({"issuer": a, "client_id": "census-web"})).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = put(json!({"issuer": b})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v,
        json!({"error": "required", "field": "oidc.client_secret"})
    );
    // Nor by way of no issuer at all.
    let (s, _) = put(json!({"issuer": ""})).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = put(json!({"issuer": b})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = put(json!({"issuer": b, "client_secret": "two"})).await;
    assert_eq!(s, StatusCode::OK);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn a_person_changes_their_own_password(pool: sqlx::PgPool) {
    const PASSWORD: &str = "a known admin password";
    crate::auth::ensure_first_admin(&pool).await.unwrap();
    let hash = crate::auth::hash_password(PASSWORD).unwrap();
    sqlx::query("UPDATE users SET password_hash = $1")
        .bind(hash)
        .execute(&pool)
        .await
        .unwrap();
    let st = AppState::new(pool);
    let body = json!({"username": "admin", "password": PASSWORD});
    let (_, v) = call(&st, None, "POST", "/api/v1/session", Some(body)).await;
    let admin = format!("Bearer {}", v["token"].as_str().unwrap());
    let change = |current: &'static str, new: &'static str| json!({"current": current, "new": new});
    let uri = "/api/v1/session/password";
    let new = "a-longer-password-2";
    let (s, _) = call(&st, Some(&admin), "PUT", uri, Some(change("wrong", new))).await;
    assert_ne!(s, StatusCode::NO_CONTENT);
    let (s, v) = call(&st, Some(&admin), "PUT", uri, Some(change(PASSWORD, new))).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    for (password, want) in [(PASSWORD, StatusCode::UNAUTHORIZED), (new, StatusCode::OK)] {
        let body = json!({"username": "admin", "password": password});
        let (s, _) = call(&st, None, "POST", "/api/v1/session", Some(body)).await;
        assert_eq!(s, want);
    }
}
