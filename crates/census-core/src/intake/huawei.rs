// SPDX-License-Identifier: AGPL-3.0-only
//! The Huawei Cloud adapter (ADR-020 §4, ADR-024): Config (RMS), signed with SDK-HMAC-SHA256.
//!
//! - Without an aggregator: `GET /v1/resource-manager/domains/{domain_id}/all-resources`, every
//!   resource of the account, with its project, region and tags.
//! - With one (`options.aggregator_id`):
//!   `POST .../aggregators/aggregate-data/aggregate-discovered-resources`, the resources of every
//!   account it gathers (without tags; Huawei's aggregate list has none).
//!
//! Pages follow `page_info.next_marker`. The URL is RMS's endpoint,
//! `https://rms.myhuaweicloud.com`.

use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::http::{Client, Request};
use super::sign::{host_header, huawei, stamp};
use super::{CloudFacts, FetchError, Fetched, Observation};
use crate::domain::{CloudProvider, Kind};

const MAX_PAGES: usize = 5000;
const LIMIT: &str = "200";

/// The `provider.type` pairs Census keeps as they are (scope.md "そのまま持つ").
const TYPES: &[&str] = &[
    "ecs.cloudservers",
    "as.scaling_groups",
    "cce.clusters",
    "functiongraph.functions",
    "rds.instances",
    "gaussdb.instances",
    "dds.instances",
    "dcs.instances",
    "obs.buckets",
    "vpc.vpcs",
    "vpc.subnets",
    "elb.loadbalancers",
    "nat.natGateways",
    "vpn.vpnConnections",
    "er.instances",
    "dc.directConnects",
    "dns.publicZones",
    "dns.privateZones",
];

/// An account (domain) id or an aggregator id: letters and digits.
pub(crate) fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub(super) async fn fetch(
    bare: &Client,
    url: &str,
    secret: &str,
    options: &Value,
) -> Result<Fetched, FetchError> {
    let opt = |k: &str| options[k].as_str().unwrap_or_default();
    let (ak, domain, aggregator) = (opt("access_key"), opt("domain_id"), opt("aggregator_id"));
    if ak.is_empty() || !valid_id(domain) || !(aggregator.is_empty() || valid_id(aggregator)) {
        return Err(FetchError::Auth(400));
    }
    let base = Url::parse(url).map_err(|_| FetchError::Unreachable)?;
    let api = bare.at(&base);
    let prefix = format!("v1/resource-manager/domains/{domain}");
    let (path, list, body) = if aggregator.is_empty() {
        (format!("{prefix}/all-resources"), "resources", None)
    } else {
        (
            format!("{prefix}/aggregators/aggregate-data/aggregate-discovered-resources"),
            "resource_identifiers",
            Some(json!({ "aggregator_id": aggregator })),
        )
    };
    let mut devices = Vec::new();
    let mut marker: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = vec![("limit", LIMIT.to_owned())];
        if let Some(m) = &marker {
            query.push(("marker", m.clone()));
        }
        let page = signed(&api, &path, &query, body.as_ref(), ak, secret).await?;
        for raw in page[list].as_array().ok_or(FetchError::BadResponse)? {
            devices.extend(resource(raw.clone(), domain));
        }
        marker = page["page_info"]["next_marker"]
            .as_str()
            .filter(|m| !m.is_empty())
            .map(str::to_owned);
        if marker.is_none() {
            return Ok(Fetched {
                devices,
                ..Fetched::default()
            });
        }
    }
    Err(FetchError::BadResponse)
}

async fn signed(
    api: &Client,
    path: &str,
    query: &[(&str, String)],
    body: Option<&Value>,
    ak: &str,
    sk: &str,
) -> Result<Value, FetchError> {
    let url = api.url_of(path, query)?;
    let bytes = body
        .map(|b| serde_json::to_vec(b).unwrap_or_default())
        .unwrap_or_default();
    let date = stamp(time::OffsetDateTime::now_utc());
    let (method, mut headers) = if body.is_some() {
        (
            "POST",
            vec![("content-type", "application/json".to_owned())],
        )
    } else {
        ("GET", Vec::new())
    };
    headers.push(("host", host_header(&url)));
    headers.push(("x-sdk-date", date.clone()));
    let s = huawei(method, &url, &headers, &bytes, &date, ak, sk);
    let mut req = match body {
        Some(b) => Request::post_json(path, query, b),
        None => Request::get(path, query),
    };
    req = req
        .header("x-sdk-date", &date)?
        .header("authorization", &s.authorization)?;
    api.json(req).await.map_err(|e| match e {
        // RMS answers a bad key or signature with 400 (APIGW.0101 and the like).
        FetchError::Http(400) => FetchError::Auth(400),
        other => other,
    })
}

#[derive(Deserialize)]
struct Item {
    #[serde(alias = "resource_id")]
    id: String,
    #[serde(default, alias = "resource_name")]
    name: Option<String>,
    #[serde(default, alias = "service_type")]
    provider: Option<String>,
    #[serde(default, rename = "type", alias = "resource_type")]
    kind: Option<String>,
    #[serde(default)]
    region_id: Option<String>,
    #[serde(default, alias = "source_account_id")]
    domain_id: Option<String>,
    #[serde(default)]
    tags: Option<Map<String, Value>>,
}

fn resource(raw: Value, domain: &str) -> Option<Observation> {
    let i: Item = serde_json::from_value(raw.clone()).ok()?;
    let kind = format!("{}.{}", i.provider.as_deref()?, i.kind.as_deref()?);
    if !TYPES.contains(&kind.as_str()) {
        return None;
    }
    let account = i
        .domain_id
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| domain.to_owned());
    Some(Observation {
        external_id: format!("huawei:{kind}:{}", i.id),
        object_kind: kind.clone(),
        kind: Kind::CloudResource,
        hostname: i.name.filter(|n| !n.is_empty()).or(Some(i.id)),
        vendor: None,
        model: None,
        serials: Vec::new(),
        os: None,
        os_version: None,
        primary_ip: None,
        macs: Vec::new(),
        place_hint: i.region_id.clone(),
        published: None,
        cloud: Some(CloudFacts {
            provider: CloudProvider::Huawei,
            account,
            account_name: None,
            resource_type: kind,
            region: i.region_id,
            zone: None,
            tags: i.tags.unwrap_or_default(),
        }),
        raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_lists_read_into_one_shape() {
        let own = resource(
            json!({"id": "ecs-1", "name": "web-1", "provider": "ecs", "type": "cloudservers",
                   "region_id": "ap-southeast-1", "project_id": "p1", "tags": {"service": "shop"}}),
            "dom1",
        )
        .unwrap();
        assert_eq!(own.external_id, "huawei:ecs.cloudservers:ecs-1");
        let c = own.cloud.unwrap();
        assert_eq!(
            (c.account.as_str(), c.tags["service"].as_str()),
            ("dom1", Some("shop"))
        );
        let agg = resource(
            json!({"resource_id": "v1", "resource_name": "vpc-a", "service_type": "vpc",
                   "resource_type": "vpcs", "region_id": "cn-north-4", "domain_id": "dom2"}),
            "dom1",
        )
        .unwrap();
        assert_eq!(agg.cloud.unwrap().account, "dom2");
        assert!(resource(json!({"id": "k", "provider": "kms", "type": "keys"}), "d").is_none());
        assert!(valid_id("0a1b2c") && !valid_id("a/b") && !valid_id(""));
    }
}
