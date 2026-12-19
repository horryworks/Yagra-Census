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
    let (_, site) = call(
        &pool,
        "POST",
        "/api/v1/places",
        Some(json!({"level": "site", "name": "site-a", "parent_id": id(&region)})),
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
async fn services_form_a_tree_take_members_and_feed_the_overview(pool: sqlx::PgPool) {
    let (_, team) = call(
        &pool,
        "POST",
        "/api/v1/teams",
        Some(json!({"name": "Network"})),
    )
    .await;
    let (s, platform) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "Platform", "criticality": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, lan) = call(&pool, "POST", "/api/v1/services", Some(json!({"tier": "technical", "name": "LAN", "parent_id": id(&platform), "owner_team_id": id(&team)}))).await;
    assert_eq!(lan["parent_id"], id(&platform));
    // A service may not sit under its own child.
    let (_, v) = call(
        &pool,
        "PATCH",
        &format!("/api/v1/services/{}", id(&platform)),
        Some(json!({"parent_id": id(&lan)})),
    )
    .await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "parent_id"}));
    let (_, v) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "galaxy", "name": "x"})),
    )
    .await;
    assert_eq!(v, json!({"error": "invalid_value", "field": "tier"}));

    let (s, _) = call(
        &pool,
        "PUT",
        &format!(
            "/api/v1/services/{}/dependencies/{}",
            id(&platform),
            id(&lan)
        ),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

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
    let member = format!("/api/v1/services/{}/members/{}", id(&lan), id(&sw));
    let (s, _) = call(&pool, "PUT", &member, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    // Adding twice is not an error and does not add twice.
    call(&pool, "PUT", &member, None).await;

    // A PC is never a service member.
    let pc = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO config_items (id, kind, name) VALUES ($1, 'pc', 'pc-01')")
        .bind(pc)
        .execute(&pool)
        .await
        .unwrap();
    let (_, v) = call(
        &pool,
        "PUT",
        &format!("/api/v1/services/{}/members/{pc}", id(&lan)),
        None,
    )
    .await;
    assert_eq!(v, json!({"error": "kind_not_allowed", "field": "ci_id"}));

    let (_, list) = call(&pool, "GET", "/api/v1/services", None).await;
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "LAN")
        .unwrap();
    assert_eq!(row["member_count"], 1);
    assert_eq!(row["owner_team_name"], "Network");
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "Platform")
        .unwrap();
    assert_eq!(row["depends_on"], json!([id(&lan)]));

    let (_, of) = call(
        &pool,
        "GET",
        &format!("/api/v1/cis/{}/services", id(&sw)),
        None,
    )
    .await;
    assert_eq!(of[0]["name"], "LAN");

    // Two devices, one with an owner and a service.
    let (_, ov) = call(&pool, "GET", "/api/v1/overview", None).await;
    assert_eq!(
        ov["coverage"],
        json!({"devices": 2, "with_owner_and_service": 1})
    );
    assert_eq!(ov["review_open"], 0);
    assert_eq!(ov["sources"], 1);

    let (s, _) = call(&pool, "DELETE", &member, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, members) = call(
        &pool,
        "GET",
        &format!("/api/v1/services/{}/members", id(&lan)),
        None,
    )
    .await;
    assert_eq!(members, json!([]));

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
async fn a_loop_already_in_a_tree_does_not_hang_the_loop_check(pool: sqlx::PgPool) {
    use std::time::Duration;
    let (_, a) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "A"})),
    )
    .await;
    let (_, b) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "B", "parent_id": id(&a)})),
    )
    .await;
    let (_, c) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "C"})),
    )
    .await;
    // Close a loop behind the API's back: A under B, while B is under A.
    sqlx::query(
        "INSERT INTO service_relations (from_service_id, to_service_id, relation) \
         VALUES ($1::uuid, $2::uuid, 'parent_of')",
    )
    .bind(id(&b))
    .bind(id(&a))
    .execute(&pool)
    .await
    .unwrap();
    // Moving A under C walks down from A: A, B, then A again. The walk must end, and since C
    // is not under A the move is allowed (it also breaks the loop).
    let uri = format!("/api/v1/services/{}", id(&a));
    let patch = call(&pool, "PATCH", &uri, Some(json!({"parent_id": id(&c)})));
    let (s, v) = tokio::time::timeout(Duration::from_secs(10), patch)
        .await
        .expect("the loop check ran forever");
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["parent_id"], id(&c));

    // The same for places: S1 under R1 and R1 under S1, then S1 moves under R2.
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
        Some(json!({"level": "site", "name": "S1", "parent_id": id(&r1)})),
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
async fn a_service_has_at_most_one_parent(pool: sqlx::PgPool) {
    let (_, a) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "A"})),
    )
    .await;
    let (_, b) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "B"})),
    )
    .await;
    let (_, c) = call(
        &pool,
        "POST",
        "/api/v1/services",
        Some(json!({"tier": "business", "name": "C", "parent_id": id(&a)})),
    )
    .await;
    let second = sqlx::query(
        "INSERT INTO service_relations (from_service_id, to_service_id, relation) \
         VALUES ($1::uuid, $2::uuid, 'parent_of')",
    )
    .bind(id(&b))
    .bind(id(&c))
    .execute(&pool)
    .await;
    assert!(second.is_err(), "a second parent was accepted");
}
