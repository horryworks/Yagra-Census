// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end tests of the ledger API added with ADR-011, against a real database
//! (`cargo test -- --include-ignored`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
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

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn places_nest_by_level_and_carry_aliases_and_racks(pool: sqlx::PgPool) {
    let (s, region) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "region", "name": "East"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, country) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "country", "code": "JP", "parent_id": id(&region)})),
    )
    .await;
    let (_, site) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "site", "name": "site-a", "parent_id": id(&country)})),
    )
    .await;
    let (s, building) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "building", "name": "Main", "parent_id": id(&site)})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    // A building belongs under a site, and a person never creates a cloud level.
    let (s, v) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "building", "name": "x"})),
    )
    .await;
    assert_eq!(
        (s, v),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "invalid_value", "field": "parent_id"})
        )
    );
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "cloud_zone", "name": "x"})),
    )
    .await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "level"}));
    // A site may not move under its own building.
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{}", id(&site)),
        Some(json!({"parent_id": id(&building)})),
    )
    .await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "parent_id"}));

    let aliases = format!("/api/v1/places/{}/aliases", id(&site));
    let (s, alias) = call(&pool, "POST", &aliases, Some(json!({"alias": "Tokyo  HQ"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    // The same name in another case or spacing is the same alias.
    let (_, v) = call(&pool, "POST", &aliases, Some(json!({"alias": "tokyo hq"}))).await;
    assert_eq!(v, json!({"error": "duplicate", "field": "alias"}));
    let (s, _) = call(
        &pool,
        "DELETE",
        &format!("/api/v1/place-aliases/{}", id(&alias)),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, list) = call(&pool, "GET", &aliases, None).await;
    assert_eq!(list, json!([]));

    let (s, _) = call(
        &pool,
        "POST",
        "/api/v1/racks",
        Some(json!({"place_id": id(&building), "name": "R-01"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/racks",
        Some(json!({"place_id": id(&building), "name": "R-01"})),
    )
    .await;
    assert_eq!(v, json!({"error": "duplicate", "field": "name"}));

    // A CI in the site is counted on it, and the CI list carries the site's name.
    call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "circuit", "name": "wan-a", "place_id": id(&site)})),
    )
    .await;
    let (_, places) = call(&pool, "GET", "/api/v1/places", None).await;
    let row = places
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "site-a")
        .unwrap();
    assert_eq!(row["ci_count"], 1);
    let (_, page) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis?place_id={}", id(&site)),
        None,
    )
    .await;
    assert_eq!(page["items"][0]["place_name"], "site-a");

    let deletes: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'delete'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(deletes, 1);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn teams_and_vendors_are_named_once_and_can_be_renamed(pool: sqlx::PgPool) {
    let (s, team) = call(
        &pool,
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Network"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Network"})),
    )
    .await;
    assert_eq!(v, json!({"error": "duplicate", "field": "name"}));
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/teams/{}", id(&team)),
        Some(json!({"name": "Network team"})),
    )
    .await;
    assert_eq!(v["name"], "Network team");

    let (s, party) = call(
        &pool,
        "POST",
        "/api/v1/parties",
        Some(json!({"name": "Reseller B", "support": " 0120-000-000 "})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(party["support"], "0120-000-000");
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/parties/{}", id(&party)),
        Some(json!({"support": null})),
    )
    .await;
    assert!(v["support"].is_null());
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/parties",
        Some(json!({"name": "x", "colour": "red"})),
    )
    .await;
    assert_eq!(v, json!({"error": "unknown_field", "field": "colour"}));

    // The CI list can be narrowed to a team and by part of a name, and carries the team's name.
    call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "circuit", "name": "wan-a", "owner_team_id": id(&team)})),
    )
    .await;
    call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "circuit", "name": "wan_b"})),
    )
    .await;
    let (_, page) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis?owner_team_id={}", id(&team)),
        None,
    )
    .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["owner_team_name"], "Network team");
    let (_, page) = call(&pool, "GET", "/api/v1/cis?q=WAN", None).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    // `_` is a literal underscore, not LIKE's any-one-character.
    let (_, page) = call(&pool, "GET", "/api/v1/cis?q=n_b", None).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn services_link_one_tier_down_take_members_and_feed_the_overview(pool: sqlx::PgPool) {
    let (_, team) = call(
        &pool,
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Network"})),
    )
    .await;
    let (s, orders) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "Orders", "criticality": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, erp) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "application", "name": "ERP", "criticality": 2})),
    )
    .await;
    let (_, lan) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "technical", "name": "LAN", "owner_team_id": id(&team)})),
    )
    .await;
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "galaxy", "name": "x"})),
    )
    .await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "tier"}));
    // The tier is fixed once the service exists, and there is no parent any more.
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/services/{}", id(&lan)),
        Some(json!({"tier": "business"})),
    )
    .await;
    assert_eq!(v, json!({"error": "field_not_writable", "field": "tier"}));
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "y", "parent_id": id(&orders)})),
    )
    .await;
    assert_eq!(v, json!({"error": "unknown_field", "field": "parent_id"}));

    // Only the tier directly below supports a service.
    let dep = |upper: &Value, lower: &Value| {
        format!("/api/v1/services/{}/dependencies/{}", id(upper), id(lower))
    };
    let (s, _) = call(&pool, "PUT", &dep(&orders, &erp), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&pool, "PUT", &dep(&erp, &lan), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = call(&pool, "PUT", &dep(&orders, &lan), None).await;
    assert_eq!(v, json!({"error": "wrong_tier", "field": "other"}));
    let (_, v) = call(&pool, "PUT", &dep(&lan, &erp), None).await;
    assert_eq!(v, json!({"error": "wrong_tier", "field": "other"}));

    let (_, sw) = call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "network_device", "name": "sw-01", "owner_team_id": id(&team)})),
    )
    .await;
    call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "server", "name": "srv-01"})),
    )
    .await;
    // A business service takes no CIs; it reaches them through what supports it.
    let (_, v) = call(
        &pool,
        "PUT",
        &format!("/api/v1/services/{}/members/{}", id(&orders), id(&sw)),
        None,
    )
    .await;
    assert_eq!(v, json!({"error": "tier_takes_no_members", "field": "id"}));
    let member = format!("/api/v1/services/{}/members/{}", id(&lan), id(&sw));
    let (s, _) = call(&pool, "PUT", &member, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    call(&pool, "PUT", &member, None).await;

    // A PC joins a platform like any other CI (ADR-023).
    let pc = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'pc', 'pc-01')")
        .bind(pc)
        .execute(&pool)
        .await
        .unwrap();
    let (s, _) = call(
        &pool,
        "PUT",
        &format!("/api/v1/services/{}/members/{pc}", id(&lan)),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    let (_, list) = call(&pool, "GET", "/api/v1/services", None).await;
    let row = |name: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(row("LAN")["member_count"], 2);
    assert_eq!(row("LAN")["owner_team_name"], "Network");
    assert_eq!(row("LAN")["supports"], json!([id(&erp)]));
    assert_eq!(row("ERP")["supported_by"], json!([id(&lan)]));
    assert!(row("ERP").get("parent_id").is_none());

    // The switch is in LAN, and through it supports ERP and Orders.
    let (_, of) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis/{}/services", id(&sw)),
        None,
    )
    .await;
    let rel: Vec<(String, String)> = of
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap().to_owned(),
                s["relation"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let want = [("Orders", "through"), ("ERP", "through"), ("LAN", "member")];
    assert_eq!(rel, want.map(|(a, b)| (a.to_owned(), b.to_owned())));

    // Two devices, one with an owner and a service.
    let (_, ov) = call(&pool, "GET", "/api/v1/overview", None).await;
    assert_eq!(
        ov["coverage"],
        json!({"devices": 2, "with_owner_and_service": 1})
    );
    assert_eq!(ov["review_open"], 0);
    assert_eq!(ov["sources"], 1);

    let (s, _) = call(&pool, "DELETE", &dep(&erp, &lan), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, of) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis/{}/services", id(&sw)),
        None,
    )
    .await;
    assert_eq!(of.as_array().unwrap().len(), 1);
    let (s, _) = call(&pool, "DELETE", &member, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, members) = call(
        &pool,
        "GET",
        &format!("/api/v1/services/{}/members", id(&lan)),
        None,
    )
    .await;
    // The PC stays: only the switch was taken out.
    assert_eq!(members.as_array().unwrap().len(), 1);
    assert_eq!(members[0]["kind"], "pc");

    let (_, hist) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis/{}/history", id(&sw)),
        None,
    )
    .await;
    assert_eq!(hist[0]["action"], "create");
    let (_, src) = call(&pool, "GET", "/api/v1/sources", None).await;
    assert_eq!(src[0]["delivery"], "manual");
    let (_, items) = call(&pool, "GET", "/api/v1/review-items", None).await;
    assert_eq!(items, json!([]));
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn an_observed_cloud_place_is_not_changed_by_a_person(pool: sqlx::PgPool) {
    // Cloud regions and zones arrive from observations; here one is put in directly.
    let zone = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO places (id, level, name) VALUES ($1, 'cloud_zone', 'zone-a')")
        .bind(zone)
        .execute(&pool)
        .await
        .unwrap();
    let (s, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{zone}"),
        Some(json!({"name": "mine"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v, json!({"error": "place_is_observed", "field": "id"}));
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/racks",
        Some(json!({"place_id": zone, "name": "R-01"})),
    )
    .await;
    assert_eq!(
        v,
        json!({"error": "place_is_observed", "field": "place_id"})
    );
    let name: String = sqlx::query_scalar("SELECT name FROM places WHERE id = $1")
        .bind(zone)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "zone-a");
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn a_loop_already_in_the_place_tree_does_not_hang_the_loop_check(pool: sqlx::PgPool) {
    use std::time::Duration;
    // Country S1 under region R1 and R1 under S1, then S1 moves under region R2.
    let (_, r1) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "region", "name": "R1"})),
    )
    .await;
    let (_, r2) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "region", "name": "R2"})),
    )
    .await;
    let (_, s1) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "country", "code": "JP", "parent_id": id(&r1)})),
    )
    .await;
    sqlx::query("UPDATE places SET parent_id = $1::uuid WHERE id = $2::uuid")
        .bind(id(&s1))
        .bind(id(&r1))
        .execute(&pool)
        .await
        .unwrap();
    let uri = format!("/api/v1/places/{}", id(&s1));
    let patch = call(&pool, "PATCH", &uri, Some(json!({"parent_id": id(&r2)})));
    let (s, v) = tokio::time::timeout(Duration::from_secs(10), patch)
        .await
        .expect("the place loop check ran forever");
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn countries_and_states_come_from_the_bundled_list(pool: sqlx::PgPool) {
    let post = |body: Value| {
        let pool = pool.clone();
        async move { call(&pool, "POST", "/api/v1/places", Some(body)).await }
    };
    let (_, apac) = post(json!({"level": "region", "name": "APAC"})).await;
    let (s, jp) = post(json!({"level": "country", "code": "JP", "parent_id": id(&apac)})).await;
    assert_eq!(s, StatusCode::CREATED);
    // The name is the list's, not the person's.
    assert_eq!(jp["name"], "Japan");
    assert_eq!(jp["code"], "JP");
    // One place per country; an unknown code is refused; a country sits under a region.
    let (_, v) = post(json!({"level": "country", "code": "JP", "parent_id": id(&apac)})).await;
    assert_eq!(v, json!({"error": "duplicate", "field": "code"}));
    let (_, v) = post(json!({"level": "country", "code": "ZZ", "parent_id": id(&apac)})).await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "code"}));
    let (_, v) = post(json!({"level": "country", "code": "US"})).await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "parent_id"}));

    // A state belongs under its own country.
    let (s, tokyo) = post(json!({"level": "state", "code": "JP-13", "parent_id": id(&jp)})).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(tokyo["name"], "Tokyo");
    let (_, v) = post(json!({"level": "state", "code": "US-CA", "parent_id": id(&jp)})).await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "code"}));

    // A site sits under a state, or straight under a country, but no longer under a region.
    let (s, _) = post(json!({"level": "site", "name": "HQ", "parent_id": id(&tokyo)})).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = post(json!({"level": "site", "name": "Lab", "parent_id": id(&jp)})).await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, v) = post(json!({"level": "site", "name": "x", "parent_id": id(&apac)})).await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "parent_id"}));
    // Other levels take a name, not a code.
    let (_, v) =
        post(json!({"level": "site", "name": "y", "code": "JP", "parent_id": id(&jp)})).await;
    assert_eq!(v, json!({"error": "unknown_field", "field": "code"}));

    // A person does not rename a country; the list carries its other names.
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/places/{}", id(&jp)),
        Some(json!({"name": "Nippon"})),
    )
    .await;
    assert_eq!(v, json!({"error": "field_not_writable", "field": "name"}));
    let (_, list) = call(&pool, "GET", "/api/v1/places", None).await;
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["code"] == "JP-13")
        .unwrap()
        .clone();
    assert_eq!(row["names"]["ja"], "東京都");

    // The lists to choose from.
    let (_, countries) = call(&pool, "GET", "/api/v1/geo/countries", None).await;
    assert!(countries
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["code"] == "JP" && c["ja"] == "日本"));
    let (_, states) = call(&pool, "GET", "/api/v1/geo/countries/JP/states", None).await;
    assert_eq!(states.as_array().unwrap().len(), 47);
    let (s, _) = call(&pool, "GET", "/api/v1/geo/countries/ZZ/states", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn an_empty_place_is_removed_and_a_full_one_is_not(pool: sqlx::PgPool) {
    let post = |body: Value| {
        let pool = pool.clone();
        async move { call(&pool, "POST", "/api/v1/places", Some(body)).await }
    };
    let del = |id: String| {
        let pool = pool.clone();
        async move { call(&pool, "DELETE", &format!("/api/v1/places/{id}"), None).await }
    };
    let (_, region) = post(json!({"level": "region", "name": "Japan"})).await;
    let (_, apac) = post(json!({"level": "region", "name": "APAC"})).await;
    let (_, jp) = post(json!({"level": "country", "code": "JP", "parent_id": id(&apac)})).await;
    let (_, site) = post(json!({"level": "site", "name": "HQ", "parent_id": id(&jp)})).await;

    // Something under it, a rack in it, or a CI in it keeps a place; the reason is named.
    let (_, v) = del(id(&jp)).await;
    assert_eq!(v, json!({"error": "place_not_empty", "field": "children"}));
    call(
        &pool,
        "POST",
        "/api/v1/racks",
        Some(json!({"place_id": id(&site), "name": "R-01"})),
    )
    .await;
    let (_, v) = del(id(&site)).await;
    assert_eq!(v, json!({"error": "place_not_empty", "field": "racks"}));
    let (_, building) =
        post(json!({"level": "building", "name": "Main", "parent_id": id(&site)})).await;
    call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "circuit", "name": "wan-a", "place_id": id(&building)})),
    )
    .await;
    let (_, v) = del(id(&building)).await;
    assert_eq!(v, json!({"error": "place_not_empty", "field": "cis"}));

    // So does a prefix that belongs to it.
    let (_, branch) = post(json!({"level": "site", "name": "Branch", "parent_id": id(&jp)})).await;
    let (s, v) = call(
        &pool,
        "POST",
        "/api/v1/prefixes",
        Some(json!({"cidr": "192.0.2.0/24", "site_id": id(&branch)})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (_, v) = del(id(&branch)).await;
    assert_eq!(v, json!({"error": "place_not_empty", "field": "prefixes"}));

    // An empty place goes, with its aliases, and the audit log keeps what it was.
    call(
        &pool,
        "POST",
        &format!("/api/v1/places/{}/aliases", id(&region)),
        Some(json!({"alias": "JP"})),
    )
    .await;
    let (s, _) = del(id(&region)).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = del(id(&region)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let aliases: i64 = sqlx::query_scalar("SELECT count(*) FROM place_aliases")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(aliases, 0);
    let kept: Value = sqlx::query_scalar(
        "SELECT before FROM audit_log WHERE entity = 'place' AND action = 'delete'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept["place"]["name"], "Japan");
    assert_eq!(kept["aliases"], json!(["JP"]));
    // The audit log finds the deletion by the name the place had.
    let (_, v) = call(&pool, "GET", "/api/v1/audit?q=japan&action=delete", None).await;
    assert_eq!(v["items"][0]["label"], "Japan", "{v}");

    // An observed cloud place is not a person's to remove.
    let zone = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO places (id, level, name) VALUES ($1, 'cloud_zone', 'zone-a')")
        .bind(zone)
        .execute(&pool)
        .await
        .unwrap();
    let (_, v) = del(zone.to_string()).await;
    assert_eq!(v, json!({"error": "place_is_observed", "field": "id"}));
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn a_site_code_is_unique_among_sites(pool: sqlx::PgPool) {
    let post = |body: Value| {
        let pool = pool.clone();
        async move { call(&pool, "POST", "/api/v1/places", Some(body)).await }
    };
    let patch = |id: String, body: Value| {
        let pool = pool.clone();
        async move { call(&pool, "PATCH", &format!("/api/v1/places/{id}"), Some(body)).await }
    };
    let (_, apac) = post(json!({"level": "region", "name": "APAC"})).await;
    let (_, jp) = post(json!({"level": "country", "code": "JP", "parent_id": id(&apac)})).await;
    let (s, hq) = post(json!({
        "level": "site", "name": "HQ", "site_code": " TYO-01 ", "parent_id": id(&jp)
    }))
    .await;
    assert_eq!(s, StatusCode::CREATED, "{hq}");
    assert_eq!(hq["site_code"], "TYO-01");

    // No two sites share a code, whatever its case; a site without one is fine.
    let (_, v) = post(json!({
        "level": "site", "name": "Lab", "site_code": "tyo-01", "parent_id": id(&jp)
    }))
    .await;
    assert_eq!(v, json!({"error": "duplicate", "field": "site_code"}));
    let (s, lab) = post(json!({"level": "site", "name": "Lab", "parent_id": id(&jp)})).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(lab["site_code"], Value::Null);
    let (_, v) = patch(id(&lab), json!({"site_code": "TYO-01"})).await;
    assert_eq!(v, json!({"error": "duplicate", "field": "site_code"}));

    // Only a site carries one, and it is short and plain.
    let (_, v) = post(json!({"level": "region", "name": "EMEA", "site_code": "X"})).await;
    assert_eq!(v, json!({"error": "unknown_field", "field": "site_code"}));
    let (_, v) = patch(id(&apac), json!({"site_code": "X"})).await;
    assert_eq!(v, json!({"error": "unknown_field", "field": "site_code"}));
    let (_, v) = patch(id(&lab), json!({"site_code": "TYO 02"})).await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "site_code"}));

    // A code is changed or cleared, and the change is audited.
    let (s, v) = patch(id(&lab), json!({"site_code": "TYO-02"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["site_code"], "TYO-02");
    let (_, v) = patch(id(&hq), json!({"site_code": null})).await;
    assert_eq!(v["site_code"], Value::Null);
    let (_, v) = patch(id(&lab), json!({"site_code": "TYO-01"})).await;
    assert_eq!(v["site_code"], "TYO-01");
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE entity = 'place' AND action = 'update'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 3);
    let (_, list) = call(&pool, "GET", "/api/v1/places", None).await;
    assert!(list
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "Lab" && p["site_code"] == "TYO-01"));
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn a_site_carries_its_location_and_local_names(pool: sqlx::PgPool) {
    let post = |body: Value| {
        let pool = pool.clone();
        async move { call(&pool, "POST", "/api/v1/places", Some(body)).await }
    };
    let (_, apac) = post(json!({"level": "region", "name": "APAC"})).await;
    let (_, jp) = post(json!({"level": "country", "code": "JP", "parent_id": id(&apac)})).await;
    let (s, hq) = post(json!({
        "level": "site", "name": "Tokyo HQ", "name_local": "東京本社", "parent_id": id(&jp),
        "time_zone": "Asia/Tokyo", "latitude": 35.68, "longitude": 139.76,
        "postal_code": "100-0001", "address": "1-2-3 Example, Chiyoda-ku",
        "address_local": "千代田区例 1-2-3"
    }))
    .await;
    assert_eq!(s, StatusCode::CREATED, "{hq}");
    assert_eq!(hq["name_local"], "東京本社");
    assert_eq!(hq["latitude"], 35.68);
    assert_eq!(hq["time_zone"], "Asia/Tokyo");

    // A building takes a local name, never an address; the database agrees with the API.
    let (s, b) = post(json!({
        "level": "building", "name": "Main", "name_local": "本館", "parent_id": id(&hq)
    }))
    .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let (_, v) = post(json!({
        "level": "building", "name": "Annex", "address": "x", "parent_id": id(&hq)
    }))
    .await;
    assert_eq!(v, json!({"error": "unknown_field", "field": "address"}));
    let refused = sqlx::query("UPDATE places SET address = 'x' WHERE id = $1::uuid")
        .bind(id(&b))
        .execute(&pool)
        .await;
    assert!(refused.is_err());

    // Changing one field keeps the others; clearing the position takes both coordinates.
    let uri = format!("/api/v1/places/{}", id(&hq));
    let (_, v) = call(
        &pool,
        "PATCH",
        &uri,
        Some(json!({"postal_code": "100-0002"})),
    )
    .await;
    assert_eq!(v["postal_code"], "100-0002");
    assert_eq!(v["address_local"], "千代田区例 1-2-3");
    let (_, v) = call(&pool, "PATCH", &uri, Some(json!({"latitude": null}))).await;
    assert_eq!(v, json!({"error": "required", "field": "latitude"}));
    let (s, v) = call(
        &pool,
        "PATCH",
        &uri,
        Some(json!({"latitude": null, "longitude": null})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["longitude"], Value::Null);

    // The CI list carries the local name beside the English one; the zones are listed.
    call(
        &pool,
        "POST",
        "/api/v1/cis",
        Some(json!({"kind": "circuit", "name": "wan-a", "place_id": id(&hq)})),
    )
    .await;
    let (_, page) = call(&pool, "GET", "/api/v1/cis", None).await;
    assert_eq!(page["items"][0]["place_name"], "Tokyo HQ");
    assert_eq!(page["items"][0]["place_name_local"], "東京本社");
    let (_, zones) = call(&pool, "GET", "/api/v1/geo/time-zones", None).await;
    assert!(zones
        .as_array()
        .unwrap()
        .iter()
        .any(|z| z["zone"] == "Asia/Tokyo" && z["country"] == "JP"));
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn people_join_and_leave_teams(pool: sqlx::PgPool) {
    let (_, net) = call(
        &pool,
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Network"})),
    )
    .await;
    let (_, ops) = call(&pool, "POST", "/api/v1/teams", Some(json!({"name": "Ops"}))).await;
    let (s, pat) = call(
        &pool,
        "POST",
        "/api/v1/people",
        Some(json!({"name": "Pat Doe", "name_local": " パット ", "email": "pat@example.com"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(pat["name_local"], "パット");

    // One address per person, whatever its case; a bad one is named.
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/people",
        Some(json!({"name": "Someone", "email": "PAT@example.com"})),
    )
    .await;
    assert_eq!(v, json!({"error": "duplicate", "field": "email"}));
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/people",
        Some(json!({"name": "Someone", "email": "not-an-address"})),
    )
    .await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "email"}));
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/people",
        Some(json!({"email": null})),
    )
    .await;
    assert_eq!(v, json!({"error": "required", "field": "name"}));

    // A person may be in several teams; adding twice is harmless.
    for team in [&net, &ops, &net] {
        let (s, _) = call(
            &pool,
            "PUT",
            &format!("/api/v1/teams/{}/members/{}", id(team), id(&pat)),
            None,
        )
        .await;
        assert_eq!(s, StatusCode::NO_CONTENT);
    }
    let (_, people) = call(&pool, "GET", "/api/v1/people", None).await;
    assert_eq!(people[0]["team_ids"].as_array().unwrap().len(), 2);
    let (_, teams) = call(&pool, "GET", "/api/v1/teams", None).await;
    assert!(teams
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["member_count"] == 1));

    // Someone who does not exist cannot join.
    let (s, v) = call(
        &pool,
        "PUT",
        &format!(
            "/api/v1/teams/{}/members/{}",
            id(&net),
            uuid::Uuid::now_v7()
        ),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    // Leaving one team keeps the other; the address can be cleared.
    call(
        &pool,
        "DELETE",
        &format!("/api/v1/teams/{}/members/{}", id(&ops), id(&pat)),
        None,
    )
    .await;
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/people/{}", id(&pat)),
        Some(json!({"email": null})),
    )
    .await;
    assert!(v["email"].is_null());
    let (_, people) = call(&pool, "GET", "/api/v1/people", None).await;
    assert_eq!(people[0]["team_ids"], json!([id(&net)]));
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM audit_log WHERE entity = 'team_member'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(n, 3);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn a_nul_in_a_query_is_the_callers_mistake(pool: sqlx::PgPool) {
    for (path, field) in [
        ("/api/v1/cis?q=a%00b", "q"),
        ("/api/v1/audit?q=%00", "q"),
        ("/api/v1/ip-addresses?within=192.0.2.0/24&vrf=%00", "vrf"),
    ] {
        let (s, e) = call(&pool, "GET", path, None).await;
        assert_eq!(
            (s, e["error"].as_str(), e["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("invalid_value"),
                Some(field)
            ),
            "{path}"
        );
    }
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn an_empty_rack_is_removed_and_frees_its_place(pool: sqlx::PgPool) {
    let (_, region) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "region", "name": "APAC"})),
    )
    .await;
    let (_, country) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "country", "code": "JP", "parent_id": region["id"]})),
    )
    .await;
    let (s, site) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "site", "name": "site-a", "parent_id": country["id"]})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{site}");
    let (_, rack) = call(
        &pool,
        "POST",
        "/api/v1/racks",
        Some(json!({"place_id": site["id"], "name": "R-01"})),
    )
    .await;
    let rack_id = rack["id"].as_str().unwrap();
    let uri = format!("/api/v1/racks/{rack_id}");
    let ci = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'server', 'srv-01')")
        .bind(ci)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO servers (ci_id, rack_id) VALUES ($1, $2::uuid)")
        .bind(ci)
        .bind(rack_id)
        .execute(&pool)
        .await
        .unwrap();
    let (s, e) = call(&pool, "DELETE", &uri, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e, json!({"error": "rack_not_empty", "field": "cis"}));
    sqlx::query("UPDATE servers SET rack_id = NULL")
        .execute(&pool)
        .await
        .unwrap();
    let (s, _) = call(&pool, "DELETE", &uri, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&pool, "DELETE", &uri, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let before: Value = sqlx::query_scalar(
        "SELECT before FROM audit_log WHERE entity = 'rack' AND action = 'delete'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(before["name"], "R-01");
    let place = format!("/api/v1/places/{}", site["id"].as_str().unwrap());
    let (s, _) = call(&pool, "DELETE", &place, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs DATABASE_URL"]
async fn a_prefix_people_entered_is_removed(pool: sqlx::PgPool) {
    let body = json!({"cidr": "192.0.2.0/24"});
    let (s, p) = call(&pool, "POST", "/api/v1/prefixes", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED);
    let uri = format!("/api/v1/prefixes/{}", p["id"].as_str().unwrap());
    let (s, _) = call(&pool, "DELETE", &uri, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, left) = call(&pool, "GET", "/api/v1/prefixes", None).await;
    assert_eq!(left.as_array().unwrap().len(), 0);
}
