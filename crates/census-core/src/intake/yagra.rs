// SPDX-License-Identifier: AGPL-3.0-only
//! The Yagra adapter (ADR-005 §8, ADR-017): reads Yagra's public API with a read-only token, the
//! same way any client would. Yagra has no "what changed" view, so every run reads every node.
//!
//! - `GET /api/v1/node-groups`: the folders, to give each node a site-like hint.
//! - `GET /api/v1/nodes/inventory?limit=500&cursor=…`: the nodes, one page after another (Yagra
//!   shares a few list seats among its clients, so pages are never read in parallel).
//!
//! URL and DNS monitors are not devices and are left out. A stack lists its members' serials in
//! one string, comma-separated; the node becomes one `device_stack` observation with them all.

use std::collections::HashMap;
use std::net::IpAddr;

use serde::Deserialize;
use serde_json::Value;

use super::http::Client;
use super::{FetchError, Observation};
use crate::domain::Kind;

const PAGE: u32 = 500;
/// Stops a server that keeps handing out cursors from holding a run forever.
const MAX_PAGES: usize = 1000;

#[derive(Debug, Deserialize)]
struct Group {
    id: String,
    name: String,
    #[serde(default)]
    group_type: Option<String>,
    #[serde(default)]
    parent_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Page {
    nodes: Vec<Value>,
    next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Node {
    id: String,
    name: String,
    #[serde(default)]
    address: Option<String>,
    kind: String,
    #[serde(default)]
    group_id: Option<String>,
    #[serde(default)]
    vendor: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    sys_name: Option<String>,
    #[serde(default)]
    os_version: Option<String>,
    #[serde(default)]
    serial_number: Option<String>,
    #[serde(default)]
    mac: Option<String>,
}

/// The node kinds that are devices. `url` and `dns` are monitors.
const DEVICE_KINDS: [&str; 3] = ["device", "meraki", "wireless_ap"];

pub(super) async fn fetch(client: &Client) -> Result<Vec<Observation>, FetchError> {
    let groups: Vec<Group> =
        serde_json::from_value(client.get_json("api/v1/node-groups", &[]).await?)
            .map_err(|_| FetchError::BadResponse)?;
    let groups: HashMap<String, Group> = groups.into_iter().map(|g| (g.id.clone(), g)).collect();

    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = vec![("limit", PAGE.to_string())];
        if let Some(c) = &cursor {
            query.push(("cursor", c.clone()));
        }
        let page: Page =
            serde_json::from_value(client.get_json("api/v1/nodes/inventory", &query).await?)
                .map_err(|_| FetchError::BadResponse)?;
        for raw in page.nodes {
            let node: Node =
                serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
            if let Some(o) = observe(node, raw, &groups) {
                out.push(o);
            }
        }
        match page.next_cursor {
            Some(c) => cursor = Some(c),
            None => return Ok(out),
        }
    }
    Err(FetchError::BadResponse)
}

/// One node as an observation; `None` for a monitor that is not a device.
fn observe(node: Node, raw: Value, groups: &HashMap<String, Group>) -> Option<Observation> {
    if !DEVICE_KINDS.contains(&node.kind.as_str()) {
        return None;
    }
    let serials: Vec<String> = node
        .serial_number
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    // "0.0.0.0" and "::" mean the node has no address (a mesh repeater).
    let primary_ip = node
        .address
        .as_deref()
        .and_then(|a| a.parse::<IpAddr>().ok())
        .filter(|ip| !ip.is_unspecified());
    let kind = if serials.len() > 1 {
        Kind::DeviceStack
    } else {
        Kind::NetworkDevice
    };
    Some(Observation {
        external_id: node.id,
        object_kind: node.kind,
        kind,
        hostname: node
            .sys_name
            .filter(|s| !s.trim().is_empty())
            .or(Some(node.name)),
        vendor: node.vendor,
        model: node.model,
        serials,
        os: None,
        os_version: node.os_version,
        primary_ip,
        macs: node.mac.into_iter().collect(),
        place_hint: node.group_id.as_deref().and_then(|g| site_of(g, groups)),
        published: None,
        cloud: None,
        raw,
    })
}

/// The folder a node is filed under, as a site hint: its nearest ancestor that Yagra marks as a
/// site, or else its own folder.
fn site_of(group_id: &str, groups: &HashMap<String, Group>) -> Option<String> {
    let own = groups.get(group_id)?;
    let mut at = Some(own);
    // A loop in the folders cannot hold the walk: no path is longer than the folder count.
    for _ in 0..=groups.len() {
        let Some(g) = at else { break };
        if g.group_type.as_deref() == Some("site") {
            return Some(g.name.clone());
        }
        at = g.parent_id.as_deref().and_then(|p| groups.get(p));
    }
    Some(own.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn groups() -> HashMap<String, Group> {
        [
            ("g1", "Site A", Some("site"), None),
            ("g2", "Rack 1", Some("rack"), Some("g1")),
            ("g3", "Lab", None, None),
        ]
        .into_iter()
        .map(|(id, name, t, p)| {
            (
                id.to_owned(),
                Group {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    group_type: t.map(str::to_owned),
                    parent_id: p.map(str::to_owned),
                },
            )
        })
        .collect()
    }

    fn node(v: Value) -> Option<Observation> {
        observe(serde_json::from_value(v.clone()).unwrap(), v, &groups())
    }

    #[test]
    fn a_node_becomes_an_observation_with_its_site() {
        let o = node(json!({
            "id": "n1", "name": "sw-01", "address": "192.0.2.10", "kind": "device",
            "group_id": "g2", "vendor": "Cisco", "model": "C9300", "sys_name": "sw-01.example.com",
            "os_version": "17.9", "serial_number": "FOC0001", "mac": null
        }))
        .unwrap();
        assert_eq!(o.kind, Kind::NetworkDevice);
        assert_eq!(o.hostname.as_deref(), Some("sw-01.example.com"));
        assert_eq!(o.serials, vec!["FOC0001"]);
        assert_eq!(o.place_hint.as_deref(), Some("Site A"));
        assert_eq!(o.primary_ip, Some("192.0.2.10".parse().unwrap()));
    }

    #[test]
    fn a_stack_carries_every_serial_and_a_monitor_is_left_out() {
        let o = node(json!({
            "id": "n2", "name": "core", "address": "0.0.0.0", "kind": "device", "group_id": "g3",
            "serial_number": "FOC0001, FOC0002"
        }))
        .unwrap();
        assert_eq!(o.kind, Kind::DeviceStack);
        assert_eq!(o.serials, vec!["FOC0001", "FOC0002"]);
        assert_eq!(o.primary_ip, None);
        assert_eq!(o.hostname.as_deref(), Some("core"));
        assert_eq!(o.place_hint.as_deref(), Some("Lab"));
        assert!(node(json!({"id": "n3", "name": "web", "kind": "url"})).is_none());
    }
}
