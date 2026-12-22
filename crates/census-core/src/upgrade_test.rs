// SPDX-License-Identifier: AGPL-3.0-only
use super::*;

fn v(s: &str) -> Version {
    Version::parse(s).unwrap_or_else(|| panic!("{s} is a version"))
}

#[test]
fn each_mechanism_state_has_one_cause_and_a_fault_is_named_before_a_choice() {
    //                  installed alive enabled paused
    assert_eq!(mechanism(false, true, true, false), Mechanism::Unsupported);
    assert_eq!(mechanism(true, false, true, false), Mechanism::Absent);
    assert_eq!(mechanism(true, false, false, true), Mechanism::Absent);
    assert_eq!(mechanism(true, true, false, true), Mechanism::Stopped);
    assert_eq!(mechanism(true, true, true, true), Mechanism::Paused);
    assert_eq!(mechanism(true, true, true, false), Mechanism::Ready);
}

#[test]
fn only_release_shaped_tags_are_versions() {
    for ok in ["v0.1.0", "v0.10.2-beta1", "v1.0.0-rc.2"] {
        assert!(Version::from_tag(ok).is_some(), "{ok}");
    }
    for bad in [
        "latest",
        "049da6f",
        "0.1.0",
        "v1.2",
        "v1.2.3.4",
        "v1.2.3-",
        "v1.2.3-a b",
        "v1.2.3-$(id)",
        "v1..3",
        "v+1.2.3",
        "vv1.2.3",
        "",
    ] {
        assert!(Version::from_tag(bad).is_none(), "{bad}");
    }
}

#[test]
fn versions_order_by_number_and_a_beta_is_before_its_release() {
    let order = [
        "0.9.0",
        "0.10.0-beta2",
        "0.10.0-beta10",
        "0.10.0-rc1",
        "0.10.0",
        "0.10.1",
        "1.0.0",
    ];
    for w in order.windows(2) {
        assert!(v(w[0]) < v(w[1]), "{} < {}", w[0], w[1]);
    }
}

#[test]
fn releases_are_newest_first_and_say_what_moving_to_them_would_be() {
    let tags: Vec<String> = [
        "v0.1.0",
        "latest",
        "v0.3.0",
        "v0.2.0",
        "v0.2.0-beta1",
        "v0.3.0",
    ]
    .map(String::from)
    .to_vec();
    let got = |release_build| -> Vec<(String, Direction, bool)> {
        releases(&tags, "0.2.0", release_build, Some("0.2.0"))
            .into_iter()
            .map(|r| (r.tag, r.direction, r.below_floor))
            .collect()
    };
    let row = |t: &str, d, f| (t.to_owned(), d, f);
    assert_eq!(
        got(true),
        vec![
            row("v0.3.0", Direction::Upgrade, false),
            row("v0.2.0", Direction::Current, false),
            row("v0.2.0-beta1", Direction::Rollback, false),
            row("v0.1.0", Direction::Rollback, true),
        ]
    );
    // A development build carries the number of a release without being it.
    assert_eq!(got(false)[1].1, Direction::Same);
}

#[test]
fn a_registry_is_https_unless_it_is_this_machine() {
    let host = |r: &str| {
        let r = r.to_owned();
        Host::from_lookup(move |n| (n == "CENSUS_IMAGE_REPO").then(|| r.clone()))
    };
    assert_eq!(
        Host::from_lookup(|_| None).registry_url(),
        ("https://ghcr.io".to_owned(), "horryworks")
    );
    assert_eq!(
        host("registry.example.com:5000/a/b/").registry_url().1,
        "a/b"
    );
    assert_eq!(
        host("registry.example.com:5000/a").registry_url().0,
        "https://registry.example.com:5000"
    );
    assert_eq!(
        host("127.0.0.1:5001/x").registry_url().0,
        "http://127.0.0.1:5001"
    );
    assert_eq!(
        host("localhost.example.com/x").registry_url().0,
        "https://localhost.example.com"
    );
}

#[test]
fn an_empty_variable_is_as_good_as_none() {
    let h = Host::from_lookup(|_| Some(" ".to_owned()));
    assert!(!h.installed());
    assert!(h.token.is_none());
    assert_eq!(h.registry(), DEFAULT_REGISTRY);
}

#[test]
fn a_heartbeat_goes_stale_and_garbage_is_no_heartbeat() {
    let dir = std::env::temp_dir().join(format!("census-beat-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let h = Host::from_lookup(move |n| (n == "CENSUS_UPGRADE_DIR").then(|| d.clone()));
    assert!(!h.heartbeat_fresh(1000), "no file yet");
    std::fs::write(dir.join("heartbeat.json"), r#"{"v":1,"at":1000}"#).unwrap();
    assert!(h.heartbeat_fresh(1000 + HEARTBEAT_FRESH));
    assert!(!h.heartbeat_fresh(1001 + HEARTBEAT_FRESH));
    std::fs::write(dir.join("heartbeat.json"), "{\"at\":").unwrap();
    assert!(!h.heartbeat_fresh(1000));
    std::fs::remove_dir_all(&dir).unwrap();
}
