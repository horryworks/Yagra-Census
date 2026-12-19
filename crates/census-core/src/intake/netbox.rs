// SPDX-License-Identifier: AGPL-3.0-only
//! The NetBox adapter (ADR-017): reads devices and virtual machines from NetBox's REST API with a
//! read-only token. Every run reads everything, a page at a time by offset. NetBox's own `next`
//! link is not followed: it is an absolute URL the server chooses, and the token goes only to the
//! URL a person entered.
//!
//! - `GET /api/dcim/devices/?limit=…&offset=…`
//! - `GET /api/virtualization/virtual-machines/?limit=…&offset=…`

use std::net::IpAddr;

use serde::Deserialize;
use serde_json::Value;

use super::http::Client;
use super::{FetchError, Observation};
use crate::domain::Kind;

/// NetBox caps a page at its `MAX_PAGE_SIZE` (1000 unless changed) and says so by returning fewer.
const PAGE: usize = 1000;
const MAX_PAGES: usize = 1000;

#[derive(Debug, Deserialize)]
struct Page {
    count: usize,
    results: Vec<Value>,
}

#[derive(Debug, Default, Deserialize)]
struct Named {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct DeviceType {
    #[serde(default)]
    manufacturer: Option<Named>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Ip {
    #[serde(default)]
    address: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Record {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    serial: Option<String>,
    #[serde(default)]
    device_type: Option<DeviceType>,
    /// `role` since NetBox 3.6; `device_role` before it.
    #[serde(default)]
    role: Option<Named>,
    #[serde(default)]
    device_role: Option<Named>,
    #[serde(default)]
    platform: Option<Named>,
    #[serde(default)]
    site: Option<Named>,
    #[serde(default)]
    primary_ip: Option<Ip>,
}

pub(super) async fn fetch(client: &Client) -> Result<Vec<Observation>, FetchError> {
    let mut out = Vec::new();
    for raw in read_all(client, "api/dcim/devices/").await? {
        out.push(observe(raw, "device")?);
    }
    for raw in read_all(client, "api/virtualization/virtual-machines/").await? {
        out.push(observe(raw, "virtual_machine")?);
    }
    Ok(out)
}

async fn read_all(client: &Client, path: &str) -> Result<Vec<Value>, FetchError> {
    let mut all = Vec::new();
    for _ in 0..MAX_PAGES {
        let query = [
            ("limit", PAGE.to_string()),
            ("offset", all.len().to_string()),
        ];
        let page: Page = serde_json::from_value(client.get_json(path, &query).await?)
            .map_err(|_| FetchError::BadResponse)?;
        let got = page.results.len();
        all.extend(page.results);
        if got == 0 || all.len() >= page.count {
            return Ok(all);
        }
    }
    Err(FetchError::BadResponse)
}

fn observe(raw: Value, object_kind: &str) -> Result<Observation, FetchError> {
    let r: Record = serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
    let vm = object_kind == "virtual_machine";
    let role = r
        .role
        .or(r.device_role)
        .and_then(|n| n.name)
        .unwrap_or_default();
    let kind = if vm {
        Kind::Vm
    } else if role.to_lowercase().contains("server") {
        Kind::Server
    } else {
        Kind::NetworkDevice
    };
    let device_type = r.device_type.unwrap_or_default();
    Ok(Observation {
        // Devices and VMs number apart in NetBox, so the kind is part of the id.
        external_id: format!("{object_kind}:{}", r.id),
        object_kind: object_kind.to_owned(),
        kind,
        hostname: r.name.filter(|n| !n.trim().is_empty()),
        vendor: device_type.manufacturer.and_then(|m| m.name),
        model: device_type.model,
        serials: r
            .serial
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .into_iter()
            .collect(),
        os: r.platform.and_then(|p| p.name),
        os_version: None,
        // "192.0.2.10/24": the address without its prefix length.
        primary_ip: r
            .primary_ip
            .and_then(|ip| ip.address)
            .and_then(|a| a.split('/').next().and_then(|h| h.parse::<IpAddr>().ok())),
        macs: Vec::new(),
        place_hint: r.site.and_then(|s| s.name),
        raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_device_reads_its_maker_role_and_address() {
        let o = observe(
            json!({
                "id": 7, "name": "sw-01", "serial": " FOC0001 ",
                "device_type": {"manufacturer": {"name": "Cisco"}, "model": "C9300-48P"},
                "role": {"name": "Access switch"}, "platform": {"name": "IOS-XE"},
                "site": {"name": "Site A"}, "primary_ip": {"address": "192.0.2.10/24"}
            }),
            "device",
        )
        .unwrap();
        assert_eq!(o.external_id, "device:7");
        assert_eq!(o.kind, Kind::NetworkDevice);
        assert_eq!(o.serials, vec!["FOC0001"]);
        assert_eq!(o.vendor.as_deref(), Some("Cisco"));
        assert_eq!(o.os.as_deref(), Some("IOS-XE"));
        assert_eq!(o.primary_ip, Some("192.0.2.10".parse().unwrap()));
        assert_eq!(o.place_hint.as_deref(), Some("Site A"));
    }

    #[test]
    fn a_server_role_and_a_vm_get_their_kinds() {
        let o = observe(
            json!({"id": 8, "name": null, "serial": "", "device_role": {"name": "Server"}}),
            "device",
        )
        .unwrap();
        assert_eq!(o.kind, Kind::Server);
        assert!(o.serials.is_empty() && o.hostname.is_none());
        let vm = observe(json!({"id": 8, "name": "app-01"}), "virtual_machine").unwrap();
        assert_eq!(
            (vm.kind, vm.external_id.as_str()),
            (Kind::Vm, "virtual_machine:8")
        );
    }
}
