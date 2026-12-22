// SPDX-License-Identifier: AGPL-3.0-only
//! The AWS adapter (ADR-020 §3, ADR-024): an AWS Config aggregator, read with one query.
//! `SelectAggregateResourceConfig` (JSON 1.1, signed with SigV4) lists the resource types Census
//! keeps across every account and region the aggregator gathers, a page at a time by `NextToken`.
//!
//! Settings: the access key id, the aggregator's region and its name. The secret access key is
//! the source's secret. The URL is Config's endpoint in that region,
//! `https://config.<region>.amazonaws.com`. AWS Config gives zones by name, not by AZ ID; the
//! zone kept is that name (ADR-024).

use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::http::{Client, Request};
use super::sign::{aws_v4, host_header, stamp};
use super::{CloudFacts, FetchError, Fetched, Observation};
use crate::domain::{CloudProvider, Kind};

const TARGET: &str = "StarlingDoveService.SelectAggregateResourceConfig";
const CONTENT_TYPE: &str = "application/x-amz-json-1.1";
const MAX_PAGES: usize = 5000;

/// The resource types Census keeps as they are (scope.md "そのまま持つ").
const TYPES: &[&str] = &[
    "AWS::EC2::Instance",
    "AWS::AutoScaling::AutoScalingGroup",
    "AWS::EKS::Cluster",
    "AWS::ECS::Cluster",
    "AWS::ECS::Service",
    "AWS::Lambda::Function",
    "AWS::RDS::DBInstance",
    "AWS::RDS::DBCluster",
    "AWS::DynamoDB::Table",
    "AWS::ElastiCache::CacheCluster",
    "AWS::S3::Bucket",
    "AWS::EC2::VPC",
    "AWS::EC2::Subnet",
    "AWS::ElasticLoadBalancingV2::LoadBalancer",
    "AWS::ElasticLoadBalancing::LoadBalancer",
    "AWS::EC2::NatGateway",
    "AWS::EC2::VPNConnection",
    "AWS::EC2::TransitGateway",
    "AWS::Route53::HostedZone",
];

/// A region name: `ap-northeast-1`, `us-gov-west-1`.
pub(crate) fn valid_region(s: &str) -> bool {
    s.len() <= 30
        && s.split('-').count() >= 3
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn expression() -> String {
    let types = TYPES
        .iter()
        .map(|t| format!("'{t}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "SELECT resourceId, resourceName, resourceType, awsRegion, availabilityZone, accountId, \
         arn, tags WHERE resourceType IN ({types})"
    )
}

pub(super) async fn fetch(
    bare: &Client,
    url: &str,
    secret: &str,
    options: &Value,
) -> Result<Fetched, FetchError> {
    let opt = |k: &str| options[k].as_str().unwrap_or_default();
    let (key_id, region, aggregator) = (opt("access_key_id"), opt("region"), opt("aggregator"));
    if !valid_region(region) || key_id.is_empty() || aggregator.is_empty() {
        return Err(FetchError::Auth(400));
    }
    let base = Url::parse(url).map_err(|_| FetchError::Unreachable)?;
    let api = bare.at(&base);
    let mut rows = Vec::new();
    let mut next: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut body = json!({
            "ConfigurationAggregatorName": aggregator,
            "Expression": expression(),
            "Limit": 100,
        });
        if let Some(t) = &next {
            body["NextToken"] = Value::String(t.clone());
        }
        let bytes = serde_json::to_vec(&body).map_err(|_| FetchError::BadResponse)?;
        let target = api.url_of("", &[])?;
        let date = stamp(time::OffsetDateTime::now_utc());
        let signed_headers = [
            ("content-type", CONTENT_TYPE.to_owned()),
            ("host", host_header(&target)),
            ("x-amz-date", date.clone()),
            ("x-amz-target", TARGET.to_owned()),
        ];
        let s = aws_v4(
            "POST",
            &target,
            &signed_headers,
            &bytes,
            &date,
            region,
            "config",
            key_id,
            secret,
        );
        let req = Request {
            method: reqwest::Method::POST,
            path: "",
            query: &[],
            headers: Vec::new(),
            body: Some(bytes),
            retry: true,
        }
        .header("content-type", CONTENT_TYPE)?
        .header("x-amz-date", &date)?
        .header("x-amz-target", TARGET)?
        .header("authorization", &s.authorization)?;
        let page = api.json(req).await.map_err(|e| match e {
            // AWS's JSON APIs answer a bad key or signature with 400.
            FetchError::Http(400) => FetchError::Auth(400),
            other => other,
        })?;
        for r in page["Results"].as_array().ok_or(FetchError::BadResponse)? {
            let text = r.as_str().ok_or(FetchError::BadResponse)?;
            rows.push(serde_json::from_str::<Value>(text).map_err(|_| FetchError::BadResponse)?);
        }
        next = page["NextToken"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        if next.is_none() {
            let devices = rows.into_iter().filter_map(resource).collect();
            return Ok(Fetched {
                devices,
                ..Fetched::default()
            });
        }
    }
    Err(FetchError::BadResponse)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    resource_id: String,
    #[serde(default)]
    resource_name: Option<String>,
    resource_type: String,
    #[serde(default)]
    aws_region: Option<String>,
    #[serde(default)]
    availability_zone: Option<String>,
    account_id: String,
    #[serde(default)]
    arn: Option<String>,
    #[serde(default)]
    tags: Option<Vec<Tag>>,
}

#[derive(Deserialize)]
struct Tag {
    key: String,
    #[serde(default)]
    value: Option<String>,
}

fn resource(raw: Value) -> Option<Observation> {
    let i: Item = serde_json::from_value(raw.clone()).ok()?;
    let mut tags = Map::new();
    for t in i.tags.unwrap_or_default() {
        tags.insert(t.key, Value::String(t.value.unwrap_or_default()));
    }
    let name = tags
        .get("Name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or(i.resource_name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| i.resource_id.clone());
    let id = i.arn.clone().unwrap_or_else(|| {
        format!(
            "{}/{}/{}/{}",
            i.account_id,
            i.aws_region.as_deref().unwrap_or("-"),
            i.resource_type,
            i.resource_id
        )
    });
    let zone = i.availability_zone.filter(|z| {
        !z.is_empty()
            && !matches!(
                z.as_str(),
                "Not Applicable" | "Regional" | "Multiple Availability Zones"
            )
    });
    Some(Observation {
        external_id: format!("aws:{id}"),
        object_kind: i.resource_type.clone(),
        kind: Kind::CloudResource,
        hostname: Some(name),
        vendor: None,
        model: None,
        serials: Vec::new(),
        os: None,
        os_version: None,
        primary_ip: None,
        macs: Vec::new(),
        place_hint: i.aws_region.clone(),
        published: None,
        cloud: Some(CloudFacts {
            provider: CloudProvider::Aws,
            account: i.account_id,
            account_name: None,
            resource_type: i.resource_type,
            region: i.aws_region,
            zone,
            tags,
        }),
        raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_reads_its_name_from_its_tag() {
        let o = resource(json!({
            "resourceId": "i-0abc", "resourceName": null, "resourceType": "AWS::EC2::Instance",
            "awsRegion": "ap-northeast-1", "availabilityZone": "ap-northeast-1a",
            "accountId": "111122223333", "arn": "arn:aws:ec2:ap-northeast-1:111122223333:instance/i-0abc",
            "tags": [{"key": "Name", "value": "web-1"}, {"key": "service", "value": "shop"}]
        }))
        .unwrap();
        assert_eq!(o.hostname.as_deref(), Some("web-1"));
        assert_eq!(
            o.external_id,
            "aws:arn:aws:ec2:ap-northeast-1:111122223333:instance/i-0abc"
        );
        let c = o.cloud.unwrap();
        assert_eq!(
            (c.account.as_str(), c.zone.as_deref()),
            ("111122223333", Some("ap-northeast-1a"))
        );
        assert_eq!(c.tags["service"], "shop");
        let b = resource(json!({"resourceId": "logs", "resourceName": "logs", "resourceType": "AWS::S3::Bucket",
                                "awsRegion": "us-east-1", "availabilityZone": "Regional", "accountId": "1"}))
        .unwrap();
        assert_eq!(b.external_id, "aws:1/us-east-1/AWS::S3::Bucket/logs");
        assert!(resource(json!({"no": "fields"})).is_none());
    }

    #[test]
    fn a_region_and_the_query_have_their_shape() {
        assert!(valid_region("ap-northeast-1") && valid_region("us-gov-west-1"));
        assert!(!valid_region("Tokyo") && !valid_region("us_east_1") && !valid_region("x"));
        assert!(expression().contains("'AWS::EC2::Instance', 'AWS::AutoScaling::AutoScalingGroup'"));
    }
}
