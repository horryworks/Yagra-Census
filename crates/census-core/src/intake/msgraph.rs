// SPDX-License-Identifier: AGPL-3.0-only
//! The Microsoft Graph adapter (ADR-020 §1, ADR-024): one app registration, read with the client
//! credentials grant, gives five parts. Each is read on its own; a part the app may not read
//! (403) is skipped and counted, and what it showed before is kept.
//!
//! - People: `GET /v1.0/users` (members with a mailbox address, enabled).
//! - Intune PCs: `GET /v1.0/deviceManagement/managedDevices` (Windows and macOS).
//! - Defender devices: `GET /api/machines` on the Defender for Endpoint API (Windows but Server,
//!   and macOS). A device Intune also has is one observation, keyed by its Entra device id.
//! - Microsoft 365 licences: `GET /v1.0/subscribedSkus`, a contract per SKU.
//! - Azure: Resource Graph, `POST /providers/Microsoft.ResourceGraph/resources`.
//!
//! Hosts (ADR-024): with the URL `https://graph.microsoft.com`, the sign-in, Defender and Azure
//! hosts are Microsoft's own. Any other URL is a stand-in that answers every part itself.

use std::collections::HashMap;
use std::net::IpAddr;

use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::http::{Client, Request};
use super::{
    CloudFacts, ContractObservation, EntitlementObservation, FetchError, Fetched, Observation,
    PersonObservation,
};
use crate::domain::{BindsTo, CloudProvider, ContractKind, Kind, Metric};

const GRAPH: &str = "graph.microsoft.com";
/// The most pages one part reads; past it the answer is not an inventory.
const MAX_PAGES: usize = 2000;

/// Where each part is read.
pub(super) struct Hosts {
    pub(super) graph: Url,
    pub(super) login: Url,
    pub(super) defender: Url,
    pub(super) management: Url,
}

impl Hosts {
    fn of(url: &str) -> Option<Self> {
        let graph = Url::parse(url).ok()?;
        if graph.host_str() == Some(GRAPH) {
            return Some(Self {
                graph,
                login: Url::parse("https://login.microsoftonline.com/").ok()?,
                defender: Url::parse("https://api.securitycenter.microsoft.com/").ok()?,
                management: Url::parse("https://management.azure.com/").ok()?,
            });
        }
        Some(Self {
            login: graph.clone(),
            defender: graph.clone(),
            management: graph.clone(),
            graph,
        })
    }
}

/// Every host a Graph source reaches, for the outbound list.
pub(super) fn hosts(url: &str) -> Vec<Url> {
    let Some(h) = Hosts::of(url) else {
        return Vec::new();
    };
    let mut out = vec![h.graph, h.login, h.defender, h.management];
    out.dedup();
    out
}

/// The scope a token is asked for, per resource. Microsoft's names, whatever host answers.
const SCOPE_GRAPH: &str = "https://graph.microsoft.com/.default";
const SCOPE_DEFENDER: &str = "https://api.securitycenter.microsoft.com/.default";
const SCOPE_MANAGEMENT: &str = "https://management.azure.com/.default";

/// A tenant or client id: letters, digits, dots and hyphens (a GUID or a domain).
fn plain_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

pub(super) async fn fetch(
    bare: &Client,
    url: &str,
    secret: &str,
    options: &Value,
) -> Result<Fetched, FetchError> {
    let hosts = Hosts::of(url).ok_or(FetchError::Unreachable)?;
    let tenant = options["tenant_id"].as_str().unwrap_or_default();
    let client_id = options["client_id"].as_str().unwrap_or_default();
    if !plain_id(tenant) || !plain_id(client_id) {
        return Err(FetchError::Auth(400));
    }
    let login = bare.at(&hosts.login);
    let sign_in = |scope: &'static str| token(&login, tenant, client_id, secret, scope);

    // The Graph token is the one every tenant has; failing it fails the read.
    let graph_token = sign_in(SCOPE_GRAPH).await?;
    let graph = bare.with_auth(
        &hosts.graph,
        "authorization",
        &format!("Bearer {graph_token}"),
    )?;

    let mut found = Fetched::default();
    found.people = part(&mut found, "user:", people(&graph).await?);
    let intune = part(&mut found, "intune:", intune(&graph).await?);
    let defender = match sign_in(SCOPE_DEFENDER).await {
        Ok(t) => {
            let c = bare.with_auth(&hosts.defender, "authorization", &format!("Bearer {t}"))?;
            part(&mut found, "defender:", defender(&c).await?)
        }
        // A tenant without Defender for Endpoint has no such resource to sign in to.
        Err(FetchError::Auth(_) | FetchError::Http(400)) => part(&mut found, "defender:", None),
        Err(e) => return Err(e),
    };
    if intune.is_none() || defender.is_none() {
        // A PC both parts see is keyed by its Entra device id; with one part missing, the other
        // must not leave it gone.
        found.kept.push("device:".to_owned());
    }
    found.devices = merge(intune.unwrap_or_default(), defender.unwrap_or_default());
    found.contracts = part(&mut found, "sku:", licences(&graph, tenant).await?);
    let azure = match sign_in(SCOPE_MANAGEMENT).await {
        Ok(t) => {
            let c = bare.with_auth(&hosts.management, "authorization", &format!("Bearer {t}"))?;
            part(&mut found, "azure:", azure(&c).await?)
        }
        Err(FetchError::Auth(_) | FetchError::Http(400)) => part(&mut found, "azure:", None),
        Err(e) => return Err(e),
    };
    found.devices.extend(azure.unwrap_or_default());
    Ok(found)
}

/// A part that could not be read is counted, and what it showed before is kept.
fn part<T>(found: &mut Fetched, prefix: &str, read: Option<T>) -> Option<T> {
    if read.is_none() {
        found.unread += 1;
        found.kept.push(prefix.to_owned());
    }
    read
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
}

async fn token(
    login: &Client,
    tenant: &str,
    client_id: &str,
    secret: &str,
    scope: &str,
) -> Result<String, FetchError> {
    let path = format!("{tenant}/oauth2/v2.0/token");
    let form = [
        ("client_id", client_id),
        ("client_secret", secret),
        ("grant_type", "client_credentials"),
        ("scope", scope),
    ];
    let answer = login
        .json(Request::post_form(&path, &form))
        .await
        .map_err(|e| match e {
            // Entra answers a wrong secret or an unknown app with 400 or 401.
            FetchError::Http(400) => FetchError::Auth(400),
            other => other,
        })?;
    let t: TokenAnswer = serde_json::from_value(answer).map_err(|_| FetchError::BadResponse)?;
    Ok(t.access_token)
}

/// Every item of an OData list, following `@odata.nextLink` on the same host only. `None` when
/// the first page is refused (403, 400 or 404): a part this app may not read.
async fn odata(client: &Client, path: &str) -> Result<Option<Vec<Value>>, FetchError> {
    let Some(mut page) = client.json_if_any(Request::get(path, &[])).await? else {
        return Ok(None);
    };
    let mut all = Vec::new();
    for _ in 0..MAX_PAGES {
        let next = page["@odata.nextLink"].as_str().map(str::to_owned);
        match page.get_mut("value").map(Value::take) {
            Some(Value::Array(items)) => all.extend(items),
            _ => return Err(FetchError::BadResponse),
        }
        let Some(next) = next else {
            return Ok(Some(all));
        };
        page = client.get_next(&next).await?;
    }
    Err(FetchError::BadResponse)
}

// ---------------------------------------------------------------------------------------------
// People
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    mail: Option<String>,
    #[serde(default)]
    account_enabled: Option<bool>,
    #[serde(default)]
    user_type: Option<String>,
}

async fn people(graph: &Client) -> Result<Option<Vec<PersonObservation>>, FetchError> {
    let path = "v1.0/users?$select=id,displayName,mail,accountEnabled,userType&$top=999";
    let Some(items) = odata(graph, path).await? else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for raw in items {
        let u: User = serde_json::from_value(raw).map_err(|_| FetchError::BadResponse)?;
        out.extend(person(u));
    }
    Ok(Some(out))
}

/// A member with a mailbox address, enabled. Guests, disabled accounts and accounts with no
/// address are not people Census tracks (ADR-024).
fn person(u: User) -> Option<PersonObservation> {
    if u.account_enabled == Some(false) || u.user_type.as_deref() == Some("Guest") {
        return None;
    }
    let email = u
        .mail
        .map(|m| m.trim().to_owned())
        .filter(|m| m.contains('@'))?;
    let name = u
        .display_name
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| email.clone());
    Some(PersonObservation {
        external_id: format!("user:{}", u.id),
        name,
        email,
    })
}

// ---------------------------------------------------------------------------------------------
// PCs: Intune and Defender
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedDevice {
    id: String,
    #[serde(default)]
    device_name: Option<String>,
    #[serde(default)]
    manufacturer: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    serial_number: Option<String>,
    #[serde(default)]
    operating_system: Option<String>,
    #[serde(default)]
    os_version: Option<String>,
    #[serde(default)]
    wi_fi_mac_address: Option<String>,
    #[serde(default)]
    ethernet_mac_address: Option<String>,
    #[serde(default, rename = "azureADDeviceId")]
    azure_ad_device_id: Option<String>,
}

/// One PC as one part sees it, before the two are merged.
struct Pc {
    entra_id: Option<String>,
    obs: Observation,
}

/// Serials a maker leaves unset read as no serial: matching on them would join unrelated PCs.
fn real_serial(s: &str) -> bool {
    let t = s.trim().to_ascii_lowercase();
    !(t.is_empty()
        || t.chars().all(|c| c == '0')
        || [
            "to be filled by o.e.m.",
            "system serial number",
            "default string",
            "not specified",
            "none",
            "n/a",
        ]
        .contains(&t.as_str()))
}

/// An Entra device id, unless it is the all-zero one Intune gives a device not joined.
fn entra_id(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s.chars().any(|c| c.is_ascii_hexdigit() && c != '0'))
}

async fn intune(graph: &Client) -> Result<Option<Vec<Pc>>, FetchError> {
    let path = "v1.0/deviceManagement/managedDevices?$select=id,deviceName,manufacturer,model,\
                serialNumber,operatingSystem,osVersion,wiFiMacAddress,ethernetMacAddress,\
                azureADDeviceId";
    let Some(items) = odata(graph, path).await? else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for raw in items {
        let d: ManagedDevice =
            serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
        let pc_os = matches!(d.operating_system.as_deref(), Some("Windows" | "macOS"));
        if !pc_os {
            // Phones and tablets are out of scope (ADR-002).
            continue;
        }
        let entra = entra_id(d.azure_ad_device_id);
        out.push(Pc {
            obs: Observation {
                external_id: format!("intune:{}", d.id),
                object_kind: "intune_device".to_owned(),
                kind: Kind::Pc,
                hostname: d.device_name,
                vendor: d.manufacturer,
                model: d.model,
                serials: d
                    .serial_number
                    .filter(|s| real_serial(s))
                    .into_iter()
                    .collect(),
                os: d.operating_system,
                os_version: d.os_version,
                primary_ip: None,
                macs: [d.ethernet_mac_address, d.wi_fi_mac_address]
                    .into_iter()
                    .flatten()
                    .filter(|m| !m.trim().is_empty())
                    .collect(),
                place_hint: None,
                cloud: None,
                raw: json!({ "intune": raw }),
            },
            entra_id: entra,
        });
    }
    Ok(Some(out))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Machine {
    id: String,
    #[serde(default)]
    computer_dns_name: Option<String>,
    #[serde(default)]
    os_platform: Option<String>,
    #[serde(default)]
    os_version: Option<String>,
    #[serde(default)]
    last_ip_address: Option<String>,
    #[serde(default)]
    aad_device_id: Option<String>,
}

/// A Defender platform name that is a PC: Windows but Server, and macOS.
fn pc_platform(p: &str) -> bool {
    (p.starts_with("Windows") && !p.starts_with("WindowsServer")) || p == "macOS"
}

async fn defender(client: &Client) -> Result<Option<Vec<Pc>>, FetchError> {
    let Some(items) = odata(client, "api/machines").await? else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for raw in items {
        let m: Machine =
            serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
        if !m.os_platform.as_deref().is_some_and(pc_platform) {
            continue;
        }
        out.push(Pc {
            entra_id: entra_id(m.aad_device_id),
            obs: Observation {
                external_id: format!("defender:{}", m.id),
                object_kind: "defender_device".to_owned(),
                kind: Kind::Pc,
                hostname: m.computer_dns_name,
                vendor: None,
                model: None,
                serials: Vec::new(),
                os: m.os_platform,
                os_version: m.os_version,
                primary_ip: m.last_ip_address.and_then(|a| a.parse::<IpAddr>().ok()),
                macs: Vec::new(),
                place_hint: None,
                cloud: None,
                raw: json!({ "defender": raw }),
            },
        });
    }
    Ok(Some(out))
}

/// One observation per PC: a PC both parts see (by its Entra device id) is keyed by that id, takes
/// Intune's facts, and Defender's address. A PC only one part sees keeps that part's id, unless it
/// has an Entra id (then it is keyed by it, so the other part finds the same object later).
fn merge(intune: Vec<Pc>, defender: Vec<Pc>) -> Vec<Observation> {
    let mut by_entra: HashMap<String, Observation> = HashMap::new();
    let mut out = Vec::new();
    for pc in intune {
        match pc.entra_id {
            Some(id) => {
                let mut o = pc.obs;
                o.external_id = format!("device:{id}");
                by_entra.insert(id, o);
            }
            None => out.push(pc.obs),
        }
    }
    for pc in defender {
        let Some(id) = pc.entra_id else {
            out.push(pc.obs);
            continue;
        };
        match by_entra.get_mut(&id) {
            Some(o) => {
                if o.primary_ip.is_none() {
                    o.primary_ip = pc.obs.primary_ip;
                }
                if let (Value::Object(into), Value::Object(from)) = (&mut o.raw, pc.obs.raw) {
                    into.extend(from);
                }
            }
            None => {
                let mut o = pc.obs;
                o.external_id = format!("device:{id}");
                by_entra.insert(id, o);
            }
        }
    }
    let mut merged: Vec<Observation> = by_entra.into_values().collect();
    merged.sort_by(|a, b| a.external_id.cmp(&b.external_id));
    out.extend(merged);
    out
}

// ---------------------------------------------------------------------------------------------
// Microsoft 365 licences
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sku {
    sku_id: String,
    sku_part_number: String,
    #[serde(default)]
    capability_status: Option<String>,
    #[serde(default)]
    consumed_units: Option<i64>,
    #[serde(default)]
    prepaid_units: Option<Prepaid>,
    #[serde(default)]
    applies_to: Option<String>,
}

#[derive(Deserialize)]
struct Prepaid {
    #[serde(default)]
    enabled: Option<i64>,
}

async fn licences(
    graph: &Client,
    tenant: &str,
) -> Result<Option<Vec<ContractObservation>>, FetchError> {
    let Some(items) = odata(graph, "v1.0/subscribedSkus").await? else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for raw in items {
        let s: Sku = serde_json::from_value(raw).map_err(|_| FetchError::BadResponse)?;
        out.push(sku(s, tenant));
    }
    Ok(Some(out))
}

/// A SKU is a subscription with one entitlement: seats given to people (or, for a SKU that applies
/// to the company, a pool). Graph gives no dates for it.
fn sku(s: Sku, tenant: &str) -> ContractObservation {
    let binds_to = if s.applies_to.as_deref() == Some("Company") {
        BindsTo::Pool
    } else {
        BindsTo::Person
    };
    ContractObservation {
        external_id: format!("sku:{}", s.sku_id),
        vendor: "Microsoft".to_owned(),
        name: s.sku_part_number.clone(),
        kind: ContractKind::Subscription,
        reference: None,
        starts_on: None,
        ends_on: None,
        status: s.capability_status,
        entitlements: vec![EntitlementObservation {
            external_id: format!("sku:{}", s.sku_id),
            product: s.sku_part_number,
            binds_to,
            metric: Metric::Users,
            quantity: s.prepaid_units.and_then(|p| p.enabled),
            in_use: s.consumed_units,
            ends_on: None,
            scope: Some(tenant.to_owned()),
        }],
    }
}

// ---------------------------------------------------------------------------------------------
// Azure
// ---------------------------------------------------------------------------------------------

/// The resource types Census keeps as they are (scope.md "そのまま持つ").
const AZURE_TYPES: &[&str] = &[
    "microsoft.compute/virtualmachines",
    "microsoft.compute/virtualmachinescalesets",
    "microsoft.containerservice/managedclusters",
    "microsoft.web/sites",
    "microsoft.sql/servers",
    "microsoft.sql/servers/databases",
    "microsoft.dbforpostgresql/flexibleservers",
    "microsoft.dbformysql/flexibleservers",
    "microsoft.documentdb/databaseaccounts",
    "microsoft.storage/storageaccounts",
    "microsoft.network/virtualnetworks",
    "microsoft.network/loadbalancers",
    "microsoft.network/applicationgateways",
    "microsoft.network/natgateways",
    "microsoft.network/virtualnetworkgateways",
    "microsoft.network/expressroutecircuits",
    "microsoft.network/azurefirewalls",
    "microsoft.network/dnszones",
    "microsoft.network/privatednszones",
];

const RG_PATH: &str = "providers/Microsoft.ResourceGraph/resources";
const RG_VERSION: &str = "2022-10-01";

/// Every row of one Resource Graph query, a page at a time by `$skipToken`. `None` when the app
/// may not query (403).
async fn resource_graph(mgmt: &Client, query: &str) -> Result<Option<Vec<Value>>, FetchError> {
    let q = [("api-version", RG_VERSION.to_owned())];
    let mut skip: Option<String> = None;
    let mut all = Vec::new();
    for _ in 0..MAX_PAGES {
        let mut options = json!({ "$top": 1000, "resultFormat": "objectArray" });
        if let Some(s) = &skip {
            options["$skipToken"] = Value::String(s.clone());
        }
        let body = json!({ "query": query, "options": options });
        let Some(mut page) = mgmt
            .json_if_any(Request::post_json(RG_PATH, &q, &body))
            .await?
        else {
            return Ok(None);
        };
        skip = page["$skipToken"].as_str().map(str::to_owned);
        match page.get_mut("data").map(Value::take) {
            Some(Value::Array(rows)) => all.extend(rows),
            _ => return Err(FetchError::BadResponse),
        }
        if skip.is_none() {
            return Ok(Some(all));
        }
    }
    Err(FetchError::BadResponse)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Resource {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    location: Option<String>,
    subscription_id: String,
    #[serde(default)]
    tags: Option<Map<String, Value>>,
    #[serde(default)]
    zones: Option<Vec<String>>,
}

async fn azure(mgmt: &Client) -> Result<Option<Vec<Observation>>, FetchError> {
    let types = AZURE_TYPES
        .iter()
        .map(|t| format!("'{t}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let query = format!(
        "Resources | where type in~ ({types}) \
         | project id, name, type, location, subscriptionId, tags, zones"
    );
    let Some(rows) = resource_graph(mgmt, &query).await? else {
        return Ok(None);
    };
    // Subscription names, for the Accounts list. A subscription the app cannot list keeps its id.
    let subs = resource_graph(
        mgmt,
        "ResourceContainers | where type =~ 'microsoft.resources/subscriptions' \
         | project subscriptionId, name",
    )
    .await?
    .unwrap_or_default();
    let names: HashMap<String, String> = subs
        .into_iter()
        .filter_map(|s| {
            Some((
                s["subscriptionId"].as_str()?.to_owned(),
                s["name"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let mut out = Vec::new();
    for raw in rows {
        let r: Resource =
            serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
        out.push(azure_resource(r, &names, raw));
    }
    Ok(Some(out))
}

fn azure_resource(r: Resource, names: &HashMap<String, String>, raw: Value) -> Observation {
    let kind = r.kind.to_ascii_lowercase();
    Observation {
        // Azure ids compare without case.
        external_id: format!("azure:{}", r.id.to_ascii_lowercase()),
        object_kind: kind.clone(),
        kind: Kind::CloudResource,
        hostname: Some(r.name),
        // The provider is in `cloud`; a maker would only feed serial matching, which clouds lack.
        vendor: None,
        model: None,
        serials: Vec::new(),
        os: None,
        os_version: None,
        primary_ip: None,
        macs: Vec::new(),
        place_hint: r.location.clone(),
        cloud: Some(CloudFacts {
            provider: CloudProvider::Azure,
            account_name: names.get(&r.subscription_id).cloned(),
            account: r.subscription_id,
            resource_type: kind,
            region: r.location,
            zone: r.zones.and_then(|z| z.into_iter().next()),
            tags: r.tags.unwrap_or_default(),
        }),
        raw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc(id: &str, entra: Option<&str>, ip: Option<&str>) -> Pc {
        Pc {
            entra_id: entra.map(str::to_owned),
            obs: Observation {
                external_id: id.to_owned(),
                object_kind: "x".to_owned(),
                kind: Kind::Pc,
                hostname: Some(id.to_owned()),
                vendor: None,
                model: None,
                serials: Vec::new(),
                os: None,
                os_version: None,
                primary_ip: ip.map(|a| a.parse().unwrap()),
                macs: Vec::new(),
                place_hint: None,
                cloud: None,
                raw: json!({ id: true }),
            },
        }
    }

    #[test]
    fn the_hosts_follow_the_url() {
        let h = Hosts::of("https://graph.microsoft.com").unwrap();
        assert_eq!(h.login.as_str(), "https://login.microsoftonline.com/");
        assert_eq!(h.management.as_str(), "https://management.azure.com/");
        let fake = Hosts::of("http://127.0.0.1:9000/ms").unwrap();
        assert_eq!(fake.login, fake.graph);
        assert_eq!(hosts("http://127.0.0.1:9000/ms").len(), 1);
        assert_eq!(hosts("https://graph.microsoft.com").len(), 4);
    }

    #[test]
    fn a_pc_both_parts_see_is_one_observation() {
        let out = merge(
            vec![pc("intune:1", Some("e1"), None), pc("intune:2", None, None)],
            vec![
                pc("defender:a", Some("e1"), Some("192.0.2.5")),
                pc("defender:b", Some("e2"), None),
                pc("defender:c", None, None),
            ],
        );
        let ids: Vec<&str> = out.iter().map(|o| o.external_id.as_str()).collect();
        assert_eq!(ids, ["intune:2", "defender:c", "device:e1", "device:e2"]);
        let both = &out[2];
        assert_eq!(both.hostname.as_deref(), Some("intune:1"));
        assert_eq!(both.primary_ip, Some("192.0.2.5".parse().unwrap()));
        assert_eq!(both.raw, json!({"intune:1": true, "defender:a": true}));
    }

    #[test]
    fn only_members_with_an_address_are_people() {
        let u = |enabled, kind: &str, mail: Option<&str>| User {
            id: "u1".into(),
            display_name: Some("Pat Example".into()),
            mail: mail.map(str::to_owned),
            account_enabled: Some(enabled),
            user_type: Some(kind.into()),
        };
        let p = person(u(true, "Member", Some("pat@example.com"))).unwrap();
        assert_eq!(
            (p.external_id.as_str(), p.name.as_str()),
            ("user:u1", "Pat Example")
        );
        assert!(person(u(false, "Member", Some("pat@example.com"))).is_none());
        assert!(person(u(true, "Guest", Some("pat@example.com"))).is_none());
        assert!(person(u(true, "Member", None)).is_none());
    }

    #[test]
    fn unset_serials_and_ids_are_dropped() {
        for junk in [
            "0",
            "000000",
            "To be filled by O.E.M.",
            "System Serial Number",
            " ",
        ] {
            assert!(!real_serial(junk), "{junk}");
        }
        assert!(real_serial("PF0ABCDE"));
        assert_eq!(
            entra_id(Some("00000000-0000-0000-0000-000000000000".into())),
            None
        );
        assert_eq!(entra_id(Some(" ABCD-1 ".into())).as_deref(), Some("abcd-1"));
        assert!(pc_platform("Windows11") && pc_platform("macOS"));
        assert!(!pc_platform("WindowsServer2022") && !pc_platform("Linux") && !pc_platform("iOS"));
    }

    #[test]
    fn a_sku_is_a_subscription_with_seats() {
        let s: Sku = serde_json::from_value(json!({
            "skuId": "s1", "skuPartNumber": "SPE_E5", "capabilityStatus": "Enabled",
            "consumedUnits": 40, "prepaidUnits": {"enabled": 50}, "appliesTo": "User"
        }))
        .unwrap();
        let c = sku(s, "contoso.onmicrosoft.com");
        assert_eq!(
            (c.name.as_str(), c.kind),
            ("SPE_E5", ContractKind::Subscription)
        );
        let e = &c.entitlements[0];
        assert_eq!(
            (e.quantity, e.in_use, e.binds_to),
            (Some(50), Some(40), BindsTo::Person)
        );
    }

    #[test]
    fn an_azure_resource_carries_its_cloud_facts() {
        let raw = json!({
            "id": "/subscriptions/S1/resourceGroups/rg/providers/Microsoft.Compute/virtualMachines/vm-01",
            "name": "vm-01", "type": "Microsoft.Compute/virtualMachines", "location": "japaneast",
            "subscriptionId": "S1", "tags": {"service": "web"}, "zones": ["1"]
        });
        let r: Resource = serde_json::from_value(raw.clone()).unwrap();
        let names = HashMap::from([("S1".to_owned(), "Production".to_owned())]);
        let o = azure_resource(r, &names, raw);
        assert!(o.external_id.starts_with("azure:/subscriptions/s1/"));
        let c = o.cloud.unwrap();
        assert_eq!(c.resource_type, "microsoft.compute/virtualmachines");
        assert_eq!(
            (c.region.as_deref(), c.zone.as_deref()),
            (Some("japaneast"), Some("1"))
        );
        assert_eq!(c.account_name.as_deref(), Some("Production"));
        assert_eq!(c.tags["service"], "web");
    }
}
