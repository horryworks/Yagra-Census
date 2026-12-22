// SPDX-License-Identifier: AGPL-3.0-only
//! The NetBox adapter (ADR-017, ADR-019): reads devices, virtual machines, sites, prefixes and IP
//! addresses from NetBox's REST API with a read-only token. Every run reads everything, a page at a time by offset. NetBox's own `next`
//! link is not followed: it is an absolute URL the server chooses, and the token goes only to the
//! URL a person entered.
//!
//! - `GET /api/dcim/devices/?limit=…&offset=…`
//! - `GET /api/virtualization/virtual-machines/?limit=…&offset=…`
//! - `GET /api/dcim/sites/`, `GET /api/ipam/prefixes/`, `GET /api/ipam/ip-addresses/`, the same way

use std::net::IpAddr;

use serde::Deserialize;
use serde_json::Value;

use super::http::Client;
use super::{
    AddressObservation, FetchError, Fetched, Observation, PrefixObservation, SiteObservation,
};
use crate::domain::{AddressStatus, Kind, PlaceStatus, PrefixStatus};
use crate::net::{parse_address, parse_cidr};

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

pub(super) async fn fetch(client: &Client) -> Result<Fetched, FetchError> {
    let mut devices = Vec::new();
    for raw in read_all(client, "api/dcim/devices/").await? {
        devices.push(observe(raw, "device")?);
    }
    for raw in read_all(client, "api/virtualization/virtual-machines/").await? {
        devices.push(observe(raw, "virtual_machine")?);
    }
    let mut sites = Vec::new();
    for raw in read_all(client, "api/dcim/sites/").await? {
        sites.push(site(raw)?);
    }
    let mut prefixes = Vec::new();
    for raw in read_all(client, "api/ipam/prefixes/").await? {
        // A prefix that does not parse is left out rather than failing the read.
        prefixes.extend(prefix(raw)?);
    }
    let mut addresses = Vec::new();
    for raw in read_all(client, "api/ipam/ip-addresses/").await? {
        addresses.extend(address(raw)?);
    }
    Ok(Fetched {
        devices,
        sites: Some(sites),
        prefixes: Some(prefixes),
        addresses: Some(addresses),
        ..Fetched::default()
    })
}

/// `{"value": "active", "label": "Active"}`, as NetBox gives a choice.
#[derive(Debug, Default, Deserialize)]
struct Choice {
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Ref {
    id: i64,
}

#[derive(Debug, Deserialize)]
struct SiteRecord {
    id: i64,
    name: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    facility: Option<String>,
    #[serde(default)]
    status: Option<Choice>,
    #[serde(default)]
    time_zone: Option<String>,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    #[serde(default)]
    physical_address: Option<String>,
}

fn site(raw: Value) -> Result<SiteObservation, FetchError> {
    let r: SiteRecord = serde_json::from_value(raw).map_err(|_| FetchError::BadResponse)?;
    // NetBox has five site statuses; Census keeps three. A site being set up is planned; one
    // being taken down is still in use until it is retired.
    let status = match r.status.and_then(|s| s.value).as_deref() {
        Some("planned" | "staging") => PlaceStatus::Planned,
        Some("retired") => PlaceStatus::Retired,
        _ => PlaceStatus::Active,
    };
    Ok(SiteObservation {
        external_id: format!("site:{}", r.id),
        name: r.name,
        slug: r.slug,
        facility: r.facility,
        status,
        time_zone: r.time_zone,
        latitude: r.latitude,
        longitude: r.longitude,
        address: r.physical_address,
    })
}

#[derive(Debug, Deserialize)]
struct PrefixRecord {
    id: i64,
    prefix: String,
    #[serde(default)]
    vrf: Option<Named>,
    #[serde(default)]
    status: Option<Choice>,
    #[serde(default)]
    description: Option<String>,
    /// NetBox 4.1 and before.
    #[serde(default)]
    site: Option<Ref>,
    /// NetBox 4.2 and after: a prefix's scope may be a site, among other things.
    #[serde(default)]
    scope_type: Option<String>,
    #[serde(default)]
    scope_id: Option<i64>,
}

fn prefix(raw: Value) -> Result<Option<PrefixObservation>, FetchError> {
    let r: PrefixRecord = serde_json::from_value(raw).map_err(|_| FetchError::BadResponse)?;
    let Some(cidr) = parse_cidr(&r.prefix) else {
        return Ok(None);
    };
    let site = match (r.site, r.scope_type.as_deref(), r.scope_id) {
        (Some(s), _, _) => Some(s.id),
        (None, Some("dcim.site"), Some(id)) => Some(id),
        _ => None,
    };
    let status = match r.status.and_then(|s| s.value).as_deref() {
        Some("container") => PrefixStatus::Container,
        Some("reserved") => PrefixStatus::Reserved,
        Some("deprecated") => PrefixStatus::Deprecated,
        _ => PrefixStatus::Active,
    };
    Ok(Some(PrefixObservation {
        external_id: format!("prefix:{}", r.id),
        cidr,
        vrf: r.vrf.and_then(|v| v.name),
        site: site.map(|id| format!("site:{id}")),
        status,
        description: r.description,
    }))
}

#[derive(Debug, Default, Deserialize)]
struct Assigned {
    #[serde(default)]
    device: Option<Ref>,
    #[serde(default)]
    virtual_machine: Option<Ref>,
}

#[derive(Debug, Deserialize)]
struct AddressRecord {
    id: i64,
    address: String,
    #[serde(default)]
    vrf: Option<Named>,
    #[serde(default)]
    status: Option<Choice>,
    #[serde(default)]
    dns_name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    assigned_object: Option<Assigned>,
}

fn address(raw: Value) -> Result<Option<AddressObservation>, FetchError> {
    let r: AddressRecord = serde_json::from_value(raw).map_err(|_| FetchError::BadResponse)?;
    let Some((ip, len)) = parse_address(&r.address) else {
        return Ok(None);
    };
    let status = match r.status.and_then(|s| s.value).as_deref() {
        Some("reserved") => AddressStatus::Reserved,
        Some("deprecated") => AddressStatus::Deprecated,
        Some("dhcp") => AddressStatus::Dhcp,
        Some("slaac") => AddressStatus::Slaac,
        _ => AddressStatus::Active,
    };
    // The same ids the device observations carry.
    let device = r
        .assigned_object
        .and_then(|a| match (a.device, a.virtual_machine) {
            (Some(d), _) => Some(format!("device:{}", d.id)),
            (None, Some(vm)) => Some(format!("virtual_machine:{}", vm.id)),
            _ => None,
        });
    Ok(Some(AddressObservation {
        external_id: format!("ip:{}", r.id),
        address: ip,
        prefix_length: len,
        vrf: r.vrf.and_then(|v| v.name),
        status,
        dns_name: r.dns_name,
        description: r.description,
        device,
    }))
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
        published: None,
        cloud: None,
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
    fn a_site_prefix_and_address_read_into_the_common_format() {
        let s = site(json!({
            "id": 3, "name": "site-a", "slug": "site-a", "facility": "SITE-A",
            "status": {"value": "staging", "label": "Staging"},
            "time_zone": "Asia/Tokyo", "latitude": 35.68, "longitude": 139.76,
            "physical_address": "1-2-3 Example"
        }))
        .unwrap();
        assert_eq!(s.external_id, "site:3");
        assert_eq!(s.status, PlaceStatus::Planned);
        assert_eq!(s.facility.as_deref(), Some("SITE-A"));

        // 4.1 names the site; 4.2 gives a scope.
        let old = prefix(json!({"id": 5, "prefix": "192.0.2.0/24", "site": {"id": 3}}))
            .unwrap()
            .unwrap();
        assert_eq!(
            (old.site.as_deref(), old.status),
            (Some("site:3"), PrefixStatus::Active)
        );
        let new = prefix(json!({
            "id": 6, "prefix": "2001:db8::/32", "scope_type": "dcim.site", "scope_id": 3,
            "status": {"value": "container"}, "vrf": {"name": "mgmt"}
        }))
        .unwrap()
        .unwrap();
        assert_eq!(new.site.as_deref(), Some("site:3"));
        assert_eq!(
            (new.status, new.vrf.as_deref()),
            (PrefixStatus::Container, Some("mgmt"))
        );
        let region = prefix(json!({"id": 7, "prefix": "198.51.100.0/24", "scope_type": "dcim.region", "scope_id": 1})).unwrap().unwrap();
        assert_eq!(region.site, None);
        assert_eq!(
            prefix(json!({"id": 8, "prefix": "192.0.2.1/24"})).unwrap(),
            None
        );

        let a = address(json!({
            "id": 9, "address": "192.0.2.10/24", "dns_name": "sw-01.example.com",
            "status": {"value": "dhcp"},
            "assigned_object_type": "dcim.interface",
            "assigned_object": {"id": 44, "name": "Gi0/1", "device": {"id": 7, "name": "sw-01"}}
        }))
        .unwrap()
        .unwrap();
        assert_eq!(a.external_id, "ip:9");
        assert_eq!((a.prefix_length, a.status), (24, AddressStatus::Dhcp));
        assert_eq!(a.device.as_deref(), Some("device:7"));
        let vm = address(json!({"id": 10, "address": "2001:db8::10/64", "assigned_object": {"virtual_machine": {"id": 8}}})).unwrap().unwrap();
        assert_eq!(vm.device.as_deref(), Some("virtual_machine:8"));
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
