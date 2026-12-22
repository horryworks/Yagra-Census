// SPDX-License-Identifier: AGPL-3.0-only
//! The Akamai adapter (ADR-026): every host name of the account and whether the WAF protects it,
//! from one call, `GET /appsec/v1/hostname-coverage`. Rules, attacks and counts are not read.
//!
//! The secret is the API client's `.edgerc` section, pasted whole: `client_token`,
//! `client_secret`, `access_token` and `host`, and `account_key` for a client that manages other
//! accounts. The URL is `https://<host>`; at any other host than Akamai's own it is a stand-in
//! (a relay, a test) and the section's `host` is not compared (ADR-024).
//!
//! Akamai allows this call once a minute, across every client of the account.

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;

use super::http::{Client, Request};
use super::sign::{edgegrid, edgegrid_stamp};
use super::{FetchError, Fetched, HostnameFacts, Observation, WafConfiguration};
use crate::domain::{Kind, Protection};

const PATH: &str = "appsec/v1/hostname-coverage";
/// Where Akamai's API clients live.
const OFFICIAL: &str = ".luna.akamaiapis.net";
/// How long a "too many requests" is waited out: the call is allowed once a minute.
const BUSY_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(20)
} else {
    Duration::from_secs(61)
};

/// An API client's credential, as `.edgerc` holds it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Credential {
    pub(super) host: String,
    pub(super) client_token: String,
    pub(super) client_secret: String,
    pub(super) access_token: String,
    pub(super) account_key: Option<String>,
}

/// Reads one `.edgerc` section: `key = value` lines, its `[name]` and comments skipped. Two
/// sections at once are refused, since nothing says which one is meant.
pub(super) fn parse_edgerc(text: &str) -> Option<Credential> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';', '[']) {
            continue;
        }
        // A client secret may itself end with `=`.
        let (key, value) = line.split_once('=')?;
        let (key, value) = (key.trim().replace('-', "_"), value.trim());
        if value.is_empty() || !value.chars().all(|c| c.is_ascii_graphic()) {
            return None;
        }
        if found.insert(key, value.to_owned()).is_some() {
            return None;
        }
    }
    let host = found.remove("host")?;
    let host = host.strip_prefix("https://").unwrap_or(&host);
    Some(Credential {
        host: host.trim_end_matches('/').to_ascii_lowercase(),
        client_token: found.remove("client_token")?,
        client_secret: found.remove("client_secret")?,
        access_token: found.remove("access_token")?,
        account_key: found.remove("account_key"),
    })
}

/// Whether the section is for the server at `url`. Only Akamai's own hosts are compared.
pub(crate) fn fits(secret: &str, url: &str) -> bool {
    let Some(host) = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
    else {
        return false;
    };
    !host.ends_with(OFFICIAL) || parse_edgerc(secret).is_some_and(|c| c.host == host)
}

pub(super) async fn fetch(bare: &Client, url: &str, secret: &str) -> Result<Fetched, FetchError> {
    let cred = parse_edgerc(secret).ok_or(FetchError::Auth(401))?;
    let base = Url::parse(url).map_err(|_| FetchError::Unreachable)?;
    let api = bare.at(&base);
    let query: Vec<(&str, String)> = cred
        .account_key
        .iter()
        .map(|k| ("accountSwitchKey", k.clone()))
        .collect();
    let answer = match read(&api, &query, &cred).await {
        Err(FetchError::Http(429)) => {
            tokio::time::sleep(BUSY_WAIT).await;
            read(&api, &query, &cred).await?
        }
        other => other?,
    };
    found(&answer)
}

/// One signed call. The signature holds for 30 seconds, so the client's own retry, which sends
/// the same headers again, is off.
async fn read(
    api: &Client,
    query: &[(&str, String)],
    cred: &Credential,
) -> Result<Value, FetchError> {
    let target = api.url_of(PATH, query)?;
    let authorization = edgegrid(
        "GET",
        &target,
        &cred.client_token,
        &cred.client_secret,
        &cred.access_token,
        &edgegrid_stamp(time::OffsetDateTime::now_utc()),
        &uuid::Uuid::now_v7().to_string(),
    );
    let mut req = Request::get(PATH, query).header("authorization", &authorization)?;
    req.retry = false;
    api.json(req).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    hostname: String,
    status: String,
    #[serde(default)]
    has_match_target: bool,
    configuration: Option<Configuration>,
    #[serde(default)]
    policy_names: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Configuration {
    name: String,
    version: Option<i64>,
}

fn found(answer: &Value) -> Result<Fetched, FetchError> {
    let rows = answer["hostnameCoverage"]
        .as_array()
        .ok_or(FetchError::BadResponse)?;
    let mut out = Fetched::default();
    // A host name that comes twice (two configurations name it) is one, as protected as the best
    // of its rows says, under all of their configurations and policies.
    let mut by_name: BTreeMap<String, (HostnameFacts, Vec<Value>)> = BTreeMap::new();
    for raw in rows {
        let row: Row = serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
        let name = row.hostname.trim().trim_end_matches('.').to_lowercase();
        if name.is_empty() {
            out.unread += 1;
            continue;
        }
        let Some(protection) = protection(&row) else {
            // A status Census does not know says nothing: what was known of it stays.
            out.unread += 1;
            out.kept.ids.push(name);
            continue;
        };
        let (facts, raws) = by_name.entry(name).or_insert_with(|| {
            (
                HostnameFacts {
                    protection,
                    configurations: Vec::new(),
                    policies: Vec::new(),
                },
                Vec::new(),
            )
        });
        if rank(protection) > rank(facts.protection) {
            facts.protection = protection;
        }
        if let Some(c) = row.configuration {
            let c = WafConfiguration {
                name: c.name,
                version: c.version,
            };
            if !facts.configurations.contains(&c) {
                facts.configurations.push(c);
            }
        }
        for p in row.policy_names.unwrap_or_default() {
            if !facts.policies.contains(&p) {
                facts.policies.push(p);
            }
        }
        raws.push(raw.clone());
    }
    out.devices = by_name
        .into_iter()
        .map(|(name, (facts, raws))| Observation {
            // Akamai gives a host name no id of its own.
            external_id: name.clone(),
            object_kind: "hostname".to_owned(),
            kind: Kind::Hostname,
            hostname: Some(name),
            vendor: None,
            model: None,
            serials: Vec::new(),
            os: None,
            os_version: None,
            primary_ip: None,
            macs: Vec::new(),
            place_hint: None,
            cloud: None,
            published: Some(facts),
            raw: serde_json::json!({ "coverage": raws }),
        })
        .collect();
    Ok(out)
}

/// Covered is not protected yet: Akamai needs at least one match target for that.
fn protection(row: &Row) -> Option<Protection> {
    match (row.status.as_str(), row.has_match_target) {
        ("covered", true) => Some(Protection::Protected),
        ("covered", false) => Some(Protection::NoMatchTarget),
        ("not_covered", _) => Some(Protection::Unprotected),
        _ => None,
    }
}

fn rank(p: Protection) -> u8 {
    match p {
        Protection::Protected => 2,
        Protection::NoMatchTarget => 1,
        Protection::Unprotected => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const EDGERC: &str = "[default]\nclient_secret = c2VjcmV0LWV4YW1wbGU=\n\
        host = akab-example.luna.akamaiapis.net\naccess_token = akab-access\n\
        ; a comment\nclient_token = akab-client\n";

    #[test]
    fn an_edgerc_section_is_read_whole_or_not_at_all() {
        let c = parse_edgerc(EDGERC).unwrap();
        assert_eq!(c.client_secret, "c2VjcmV0LWV4YW1wbGU=");
        assert_eq!(c.host, "akab-example.luna.akamaiapis.net");
        assert_eq!(c.account_key, None);
        let switched = parse_edgerc(&format!("{EDGERC}account_key = 1-ABCD:1-2RBL")).unwrap();
        assert_eq!(switched.account_key.as_deref(), Some("1-ABCD:1-2RBL"));
        // Two sections, a missing part, and text that is no section.
        assert!(parse_edgerc(&format!("{EDGERC}{EDGERC}")).is_none());
        assert!(parse_edgerc(&EDGERC.replace("access_token", "other")).is_none());
        assert!(parse_edgerc("akab-client-token").is_none());
    }

    #[test]
    fn a_section_goes_with_its_own_akamai_host_only() {
        assert!(fits(EDGERC, "https://akab-example.luna.akamaiapis.net"));
        assert!(!fits(EDGERC, "https://akab-other.luna.akamaiapis.net"));
        assert!(fits(EDGERC, "https://relay.example.com/akamai"));
    }

    #[test]
    fn a_host_name_is_as_protected_as_its_best_row() {
        let f = found(&json!({"hostnameCoverage": [
            {"hostname": "www.example.com", "status": "covered", "hasMatchTarget": false,
             "configuration": {"id": 1, "name": "Old", "version": 3}, "policyNames": ["a"]},
            {"hostname": "WWW.example.com", "status": "covered", "hasMatchTarget": true,
             "configuration": {"id": 2, "name": "Main", "version": 12}, "policyNames": ["a", "b"]},
            {"hostname": "api.example.com", "status": "covered", "hasMatchTarget": false,
             "configuration": {"id": 2, "name": "Main", "version": 12}, "policyNames": []},
            {"hostname": "old.example.com", "status": "not_covered", "hasMatchTarget": false},
            {"hostname": "new.example.com", "status": "something_new", "hasMatchTarget": false},
        ]}))
        .unwrap();
        let seen: Vec<_> = f
            .devices
            .iter()
            .map(|d| {
                let p = d.published.as_ref().unwrap();
                (
                    d.external_id.as_str(),
                    p.protection.as_str(),
                    p.configurations.len(),
                    p.policies.join(","),
                )
            })
            .collect();
        assert_eq!(
            seen,
            vec![
                ("api.example.com", "no_match_target", 1, String::new()),
                ("old.example.com", "unprotected", 0, String::new()),
                ("www.example.com", "protected", 2, "a,b".to_owned()),
            ]
        );
        assert_eq!(
            (f.unread, f.kept.ids),
            (1, vec!["new.example.com".to_owned()])
        );
        assert_eq!(
            found(&json!({"detail": "?"})).unwrap_err(),
            FetchError::BadResponse
        );
    }
}
