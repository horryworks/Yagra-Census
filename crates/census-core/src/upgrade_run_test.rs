// SPDX-License-Identifier: AGPL-3.0-only
use super::*;

const WORKER: &str = include_str!("../../../docker/census-upgrade.sh");
const COMPOSE: &str = include_str!("../../../docker-compose.deploy.yml");
const LOCALES: [&str; 2] = [
    include_str!("../../../web/src/locales/en/common.json"),
    include_str!("../../../web/src/locales/ja/common.json"),
];

/// The first word after each `<before>` that starts a command (not one inside a definition).
fn words_after(text: &str, before: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .flat_map(|l| {
            l.match_indices(before)
                .filter(|(i, _)| l[..*i].chars().last().is_none_or(|c| c == ' ' || c == ';'))
                .map(|(i, _)| {
                    l[i + before.len()..]
                        .chars()
                        .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn set(words: &[&str]) -> BTreeSet<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// A step or an error the page has no word for would show as a key. The shell, this file and both
/// languages must name the same ones.
#[test]
fn the_shell_the_core_and_the_page_use_the_same_words() {
    let mut steps = words_after(WORKER, "step ");
    steps.insert("start".to_owned());
    assert_eq!(steps, set(&STEPS));

    let mut errors = words_after(WORKER, "fail ");
    errors.extend(words_after(WORKER, "put failed "));
    errors.extend(words_after(COMPOSE, "status failed '\""));
    assert!(COMPOSE.contains(r#""error":"interrupted""#));
    errors.extend(set(&["interrupted", "no_answer"]));
    assert_eq!(errors, set(&ERRORS));

    for l in LOCALES {
        let v: serde_json::Value = serde_json::from_str(l).unwrap();
        let keys = |k: &str| -> BTreeSet<String> {
            v["settings"]["upgrade"][k]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect()
        };
        assert_eq!(keys("steps"), set(&STEPS));
        let mut errors = set(&ERRORS);
        errors.insert("unknown".to_owned());
        assert_eq!(keys("runErrors"), errors);
        assert_eq!(
            keys("blockers"),
            set(&["version_mismatch", "below_floor", "schema_unknown"])
        );
    }
}

/// Otherwise a move that was recorded as failed could still be carried out.
#[test]
fn the_updater_refuses_a_request_before_core_calls_it_failed() {
    let (_, rest) = COMPOSE.split_once("- AT))\" -lt ").unwrap();
    let limit: i64 = rest.split(' ').next().unwrap().parse().unwrap();
    assert!(limit + 5 <= TAKE_WITHIN);
}

fn asked(at: i64) -> Asked {
    Asked {
        id: Uuid::from_u128(1),
        at,
        mode: Mode::Apply,
        tag: "v0.2.0".to_owned(),
        plan: Some(Uuid::from_u128(2)),
        postgres_ok: true,
        return_ok: true,
    }
}

fn said(id: u128) -> Run {
    serde_json::from_value(json!({
        "v": 1, "id": Uuid::from_u128(id), "mode": "plan", "tag": "v0.1.1", "from": "v0.1.0",
        "state": "succeeded", "step": "plan", "error": null, "detail": null, "backup": null,
        "started_at": 50, "updated_at": 60
    }))
    .unwrap()
}

#[test]
fn a_request_reads_back_as_it_was_written() {
    let a = asked(100);
    assert_eq!(Asked::parse(&a.render()), Some(a));
    let plan = Asked {
        mode: Mode::Plan,
        plan: None,
        postgres_ok: false,
        return_ok: false,
        ..asked(100)
    };
    assert_eq!(Asked::parse(&plan.render()), Some(plan));
    assert_eq!(Asked::parse("id=x\n"), None);
}

#[test]
fn a_request_nobody_took_is_running_and_then_failed() {
    assert_eq!(latest(None, Some(said(7)), 100), Some(said(7)));
    // The answer to another request is not the answer to this one.
    let r = latest(Some(asked(100)), Some(said(7)), 101).unwrap();
    assert_eq!((r.id, r.state), (Uuid::from_u128(1), State::Running));
    let r = latest(Some(asked(100)), None, 100 + TAKE_WITHIN + 1).unwrap();
    assert_eq!(
        (r.state, r.error.as_deref()),
        (State::Failed, Some("no_answer"))
    );
    let r = latest(Some(asked(100)), Some(said(1)), 9_999).unwrap();
    assert_eq!(r, said(1));
}

fn file(tag: &str, version: &str, migrations: serde_json::Value) -> PlanFile {
    serde_json::from_value(json!({
        "v": 1, "id": Uuid::from_u128(2), "tag": tag, "made_at": 0, "commit": "abc1234",
        "core_image": "sha256:a", "web_image": "sha256:b",
        "postgres_from": "postgres:17.12-alpine", "postgres_to": "postgres:17.12-alpine",
        "listing": { "core_version": version, "migrations": migrations }
    }))
    .unwrap()
}

fn upto(n: i64) -> serde_json::Value {
    (1..=n)
        .map(|v| json!({ "version": v, "description": format!("m{v}") }))
        .collect()
}

#[test]
fn a_plan_names_what_is_new_and_whether_there_is_a_way_back() {
    let p = judge(&file("v0.2.0", "0.2.0", upto(4)), "0.1.0", &[1, 2], None);
    assert_eq!(
        p.migrations.iter().map(|m| m.version).collect::<Vec<_>>(),
        [3, 4]
    );
    assert!(p.can_return && p.blocker.is_none() && p.postgres.is_none());

    // One of them raises the floor above the version that is running.
    let mut ms = upto(4);
    ms[3]["min_core"] = json!("0.1.10");
    let f = file("v0.2.0", "0.2.0", ms);
    assert!(!judge(&f, "0.1.9", &[1, 2], None).can_return);
    assert!(judge(&f, "0.1.10", &[1, 2], None).can_return);
    // It has run already, so this move is not what closes the way back.
    assert!(judge(&f, "0.1.9", &[1, 2, 3, 4], None).can_return);

    let mut f = file("v0.2.0", "0.2.0", upto(2));
    f.postgres_to = "postgres:17.13-alpine".to_owned();
    assert!(judge(&f, "0.1.0", &[1, 2], None).postgres.is_some());
}

#[test]
fn a_release_that_cannot_run_here_is_blocked() {
    let blocker = |tag: &str, version: &str, n: i64, applied: &[i64], floor: Option<&str>| {
        judge(&file(tag, version, upto(n)), "0.2.0", applied, floor).blocker
    };
    // Going back: the database is only ahead.
    assert_eq!(blocker("v0.1.0", "0.1.0", 2, &[1, 2, 3], None), None);
    assert_eq!(
        blocker("v0.1.0", "0.1.0", 2, &[1, 2, 3], Some("0.1.1")),
        Some(Blocker::BelowFloor)
    );
    assert_eq!(
        blocker("v0.1.0", "0.1.1", 2, &[1, 2], None),
        Some(Blocker::VersionMismatch)
    );
    // 0 is no migration of ours, and it is not a newer one either.
    assert_eq!(
        blocker("v0.3.0", "0.3.0", 3, &[0, 1, 2], None),
        Some(Blocker::SchemaUnknown)
    );
}

/// What this binary prints is what another one reads.
#[test]
fn the_listing_reads_back() {
    let l = Listing {
        core_version: "0.1.0".to_owned(),
        migrations: vec![migrate::Embedded {
            version: 1,
            description: "init".to_owned(),
            min_core: None,
        }],
    };
    let back: Listing = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
    assert_eq!(back.migrations[0].version, 1);
}
