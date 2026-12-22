// SPDX-License-Identifier: AGPL-3.0-only
//! The GCP adapter (ADR-020 §2, ADR-024): a service account's JSON key, and a scope (an
//! organisation, a folder or a project). The key signs a JWT (RS256) that Google's token endpoint
//! trades for an access token; Cloud Asset Inventory's `searchAllResources` then lists the
//! resource types Census keeps, a page at a time by `pageToken`.
//!
//! Hosts (ADR-024): with the URL `https://cloudasset.googleapis.com`, the token comes from
//! `https://oauth2.googleapis.com`. Any other URL is a stand-in that answers both. The key's own
//! `token_uri` is not followed.

use std::collections::HashMap;

use data_encoding::BASE64URL_NOPAD;
use reqwest::Url;
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::PrivatePkcs8KeyDer;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::http::{Client, Request};
use super::{CloudFacts, FetchError, Fetched, Observation};
use crate::domain::{CloudProvider, Kind};

const ASSET_HOST: &str = "cloudasset.googleapis.com";
const TOKEN_AUDIENCE: &str = "https://oauth2.googleapis.com/token";
const READ_ONLY: &str = "https://www.googleapis.com/auth/cloud-platform.read-only";
const PROJECT_TYPE: &str = "cloudresourcemanager.googleapis.com/Project";
const PAGE: &str = "500";
const MAX_PAGES: usize = 2000;

/// The asset types Census keeps as they are (scope.md "そのまま持つ").
const TYPES: &[&str] = &[
    "compute.googleapis.com/Instance",
    "compute.googleapis.com/InstanceGroupManager",
    "container.googleapis.com/Cluster",
    "run.googleapis.com/Service",
    "cloudfunctions.googleapis.com/Function",
    "cloudfunctions.googleapis.com/CloudFunction",
    "sqladmin.googleapis.com/Instance",
    "redis.googleapis.com/Instance",
    "spanner.googleapis.com/Instance",
    "storage.googleapis.com/Bucket",
    "compute.googleapis.com/Network",
    "compute.googleapis.com/Subnetwork",
    "compute.googleapis.com/ForwardingRule",
    "compute.googleapis.com/Router",
    "compute.googleapis.com/VpnGateway",
    "compute.googleapis.com/VpnTunnel",
    "compute.googleapis.com/Interconnect",
    "compute.googleapis.com/InterconnectAttachment",
    "dns.googleapis.com/ManagedZone",
];

/// The token host for a URL, by ADR-024's rule.
fn token_base(url: &str) -> Option<Url> {
    let u = Url::parse(url).ok()?;
    if u.host_str() == Some(ASSET_HOST) {
        return Url::parse("https://oauth2.googleapis.com/").ok();
    }
    Some(u)
}

/// Every host a GCP source reaches, for the outbound list.
pub(super) fn hosts(url: &str) -> Vec<Url> {
    let mut out: Vec<Url> = Url::parse(url).ok().into_iter().collect();
    out.extend(token_base(url));
    out.dedup();
    out
}

/// `organizations/123`, `folders/456` or `projects/my-project`: what `searchAllResources` scopes to.
pub(crate) fn valid_scope(s: &str) -> bool {
    let Some((kind, id)) = s.split_once('/') else {
        return false;
    };
    matches!(kind, "organizations" | "folders" | "projects")
        && !id.is_empty()
        && id.len() <= 100
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '_'))
}

#[derive(Deserialize)]
struct Key {
    client_email: String,
    private_key: String,
    #[serde(default)]
    private_key_id: Option<String>,
}

/// The signed assertion a service account presents (RFC 7523).
fn assertion(key: &Key, now: i64) -> Result<String, FetchError> {
    let der = PrivatePkcs8KeyDer::from_pem_slice(key.private_key.as_bytes())
        .map_err(|_| FetchError::Auth(400))?;
    let pair = RsaKeyPair::from_pkcs8(der.secret_pkcs8_der()).map_err(|_| FetchError::Auth(400))?;
    let mut header = json!({ "alg": "RS256", "typ": "JWT" });
    if let Some(kid) = &key.private_key_id {
        header["kid"] = Value::String(kid.clone());
    }
    let claims = json!({
        "iss": key.client_email,
        "scope": READ_ONLY,
        "aud": TOKEN_AUDIENCE,
        "iat": now,
        "exp": now + 3600,
    });
    let signing = format!(
        "{}.{}",
        BASE64URL_NOPAD.encode(header.to_string().as_bytes()),
        BASE64URL_NOPAD.encode(claims.to_string().as_bytes())
    );
    let mut sig = vec![0u8; pair.public().modulus_len()];
    pair.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        signing.as_bytes(),
        &mut sig,
    )
    .map_err(|_| FetchError::Auth(400))?;
    Ok(format!("{signing}.{}", BASE64URL_NOPAD.encode(&sig)))
}

pub(super) async fn fetch(
    bare: &Client,
    url: &str,
    secret: &str,
    options: &Value,
) -> Result<Fetched, FetchError> {
    let scope = options["scope"].as_str().unwrap_or_default();
    if !valid_scope(scope) {
        return Err(FetchError::Auth(400));
    }
    let key: Key = serde_json::from_str(secret).map_err(|_| FetchError::Auth(400))?;
    let base = token_base(url).ok_or(FetchError::Unreachable)?;
    let jwt = assertion(&key, time::OffsetDateTime::now_utc().unix_timestamp())?;
    let form = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
        ("assertion", jwt.as_str()),
    ];
    let answer = bare
        .at(&base)
        .json(Request::post_form("token", &form))
        .await
        .map_err(|e| match e {
            // Google answers a key it does not know, or a revoked one, with 400 invalid_grant.
            FetchError::Http(400) => FetchError::Auth(400),
            other => other,
        })?;
    let token = answer["access_token"]
        .as_str()
        .ok_or(FetchError::BadResponse)?;
    let api_base = Url::parse(url).map_err(|_| FetchError::Unreachable)?;
    let api = bare.with_auth(&api_base, "authorization", &format!("Bearer {token}"))?;

    let rows = search(&api, scope).await?;
    let names: HashMap<String, String> = rows
        .iter()
        .filter(|r| r["assetType"] == PROJECT_TYPE)
        .filter_map(|r| {
            Some((
                r["project"].as_str()?.to_owned(),
                r["displayName"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let mut devices = Vec::new();
    for raw in rows {
        if raw["assetType"] == PROJECT_TYPE {
            continue;
        }
        devices.extend(resource(raw, &names)?);
    }
    Ok(Fetched {
        devices,
        ..Fetched::default()
    })
}

/// Every resource of the kept types (and the projects, for their names) in the scope.
async fn search(api: &Client, scope: &str) -> Result<Vec<Value>, FetchError> {
    let path = format!("v1/{scope}:searchAllResources");
    let mut all = Vec::new();
    let mut page_token: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query: Vec<(&str, String)> = TYPES
            .iter()
            .chain(std::iter::once(&PROJECT_TYPE))
            .map(|t| ("assetTypes", (*t).to_owned()))
            .collect();
        query.push(("pageSize", PAGE.to_owned()));
        if let Some(t) = &page_token {
            query.push(("pageToken", t.clone()));
        }
        let mut page = api.json(Request::get(&path, &query)).await?;
        match page.get_mut("results").map(Value::take) {
            Some(Value::Array(rows)) => all.extend(rows),
            // An empty scope answers with no `results` at all.
            None | Some(Value::Null) => {}
            Some(_) => return Err(FetchError::BadResponse),
        }
        page_token = page["nextPageToken"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        if page_token.is_none() {
            return Ok(all);
        }
    }
    Err(FetchError::BadResponse)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
    name: String,
    asset_type: String,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    labels: Option<Map<String, Value>>,
}

/// `us-central1-a` is a zone of `us-central1`; `us-central1` and `global` are regions.
fn region_and_zone(location: Option<String>) -> (Option<String>, Option<String>) {
    let Some(l) = location.filter(|l| !l.is_empty()) else {
        return (None, None);
    };
    match l.rsplit_once('-') {
        Some((region, z))
            if z.len() == 1
                && z.chars().all(|c| c.is_ascii_lowercase())
                && region.contains('-') =>
        {
            (Some(region.to_owned()), Some(l))
        }
        _ => (Some(l), None),
    }
}

fn resource(
    raw: Value,
    names: &HashMap<String, String>,
) -> Result<Option<Observation>, FetchError> {
    let a: Asset = serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
    // A resource outside any project (an organisation-level one) has no owning unit to list.
    let Some(project) = a.project.filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let (region, zone) = region_and_zone(a.location);
    let short = a.name.rsplit('/').next().unwrap_or(&a.name).to_owned();
    Ok(Some(Observation {
        external_id: format!("gcp:{}", a.name),
        object_kind: a.asset_type.clone(),
        kind: Kind::CloudResource,
        hostname: a.display_name.filter(|n| !n.is_empty()).or(Some(short)),
        vendor: None,
        model: None,
        serials: Vec::new(),
        os: None,
        os_version: None,
        primary_ip: None,
        macs: Vec::new(),
        place_hint: region.clone(),
        published: None,
        cloud: Some(CloudFacts {
            provider: CloudProvider::Gcp,
            account_name: names.get(&project).cloned(),
            account: project.trim_start_matches("projects/").to_owned(),
            resource_type: a.asset_type,
            region,
            zone,
            tags: a.labels.unwrap_or_default(),
        }),
        raw,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;
    use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};

    #[test]
    fn the_assertion_is_signed_by_the_key_and_names_the_account() {
        let key = Key {
            client_email: "census@example-project.iam.gserviceaccount.com".into(),
            private_key: include_str!("testdata/fake-gcp.key").into(),
            private_key_id: Some("k1".into()),
        };
        let jwt = assertion(&key, 1_700_000_000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims: Value =
            serde_json::from_slice(&BASE64URL_NOPAD.decode(parts[1].as_bytes()).unwrap()).unwrap();
        assert_eq!(claims["iss"], key.client_email);
        assert_eq!(claims["exp"], 1_700_003_600);
        let der = PrivatePkcs8KeyDer::from_pem_slice(key.private_key.as_bytes()).unwrap();
        let pair = RsaKeyPair::from_pkcs8(der.secret_pkcs8_der()).unwrap();
        let public =
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref());
        let sig = BASE64URL_NOPAD.decode(parts[2].as_bytes()).unwrap();
        public
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
            .unwrap();
        let bad = Key {
            private_key: "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n".into(),
            ..key
        };
        assert_eq!(assertion(&bad, 0), Err(FetchError::Auth(400)));
    }

    #[test]
    fn a_scope_is_an_organisation_folder_or_project() {
        for ok in [
            "organizations/123456",
            "folders/42",
            "projects/my-project-1",
        ] {
            assert!(valid_scope(ok), "{ok}");
        }
        for bad in [
            "123456",
            "projects/",
            "projects/a/b",
            "billing/1",
            "projects/a b",
        ] {
            assert!(!valid_scope(bad), "{bad}");
        }
    }

    #[test]
    fn a_location_splits_into_region_and_zone() {
        assert_eq!(
            region_and_zone(Some("asia-northeast1-b".into())),
            (
                Some("asia-northeast1".into()),
                Some("asia-northeast1-b".into())
            )
        );
        assert_eq!(
            region_and_zone(Some("asia-northeast1".into())),
            (Some("asia-northeast1".into()), None)
        );
        assert_eq!(
            region_and_zone(Some("global".into())),
            (Some("global".into()), None)
        );
        assert_eq!(
            region_and_zone(Some("US".into())),
            (Some("US".into()), None)
        );
    }

    #[test]
    fn an_asset_carries_its_project_and_labels() {
        let names = HashMap::from([("projects/111".to_owned(), "Shop".to_owned())]);
        let o = resource(
            json!({"name": "//compute.googleapis.com/projects/shop-prod/zones/asia-northeast1-b/instances/web-1",
                   "assetType": "compute.googleapis.com/Instance", "project": "projects/111",
                   "displayName": "web-1", "location": "asia-northeast1-b", "labels": {"service": "shop"}}),
            &names,
        )
        .unwrap()
        .unwrap();
        let c = o.cloud.unwrap();
        assert_eq!(
            (c.account.as_str(), c.account_name.as_deref()),
            ("111", Some("Shop"))
        );
        assert_eq!(c.zone.as_deref(), Some("asia-northeast1-b"));
        assert_eq!(c.tags["service"], "shop");
        assert!(resource(
            json!({"name": "//x/organizations/1/y", "assetType": "t"}),
            &names
        )
        .unwrap()
        .is_none());
        assert_eq!(hosts("https://cloudasset.googleapis.com").len(), 2);
        assert_eq!(hosts("http://127.0.0.1:9/g").len(), 1);
    }
}
