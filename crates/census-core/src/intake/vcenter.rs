// SPDX-License-Identifier: AGPL-3.0-only
//! The vCenter adapter (ADR-020 §5, ADR-024): on-premises VMs, and the ESXi hosts they run on.
//! A read-only user signs in with `POST /api/session` (HTTP basic); the session id it returns goes
//! in `vmware-api-session-id` on every later call.
//!
//! - `GET /api/vcenter/host`: the hosts. Their maker, model and serial are not in the REST API;
//!   they come from VI/JSON (`/sdk/vim25/8.0.1.0/HostSystem/{host}/hardware`, vSphere 8.0 U1 and
//!   later). An older vCenter answers 404 there, and the host keeps those fields empty.
//! - `GET /api/vcenter/vm?hosts={host}`: each host's VMs, so a VM knows its host.
//! - `GET /api/vcenter/vm/{vm}`: its guest OS and NICs (MACs); `.../guest/identity` its host name
//!   and address, when VMware Tools runs (503 otherwise, and the VM keeps them empty).

use data_encoding::BASE64;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::{Client, Request};
use super::{FetchError, Fetched, Observation};
use crate::domain::Kind;

/// The VI/JSON release path. 8.0.1.0 is the first that has VI/JSON.
const VIM: &str = "sdk/vim25/8.0.1.0";

/// A managed-object id as vCenter gives one (`host-10`, `vm-42`): nothing that could leave the path.
fn moid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

#[derive(Deserialize)]
struct HostRow {
    host: String,
    name: String,
}

#[derive(Deserialize)]
struct VmRow {
    vm: String,
    name: String,
}

pub(super) async fn fetch(
    bare: &Client,
    url: &str,
    user: &str,
    password: &str,
) -> Result<Fetched, FetchError> {
    let base = Url::parse(url).map_err(|_| FetchError::Unreachable)?;
    let basic = format!(
        "Basic {}",
        BASE64.encode(format!("{user}:{password}").as_bytes())
    );
    let login = bare.with_auth(&base, "authorization", &basic)?;
    let session = login
        .json(Request {
            method: reqwest::Method::POST,
            path: "api/session",
            query: &[],
            headers: Vec::new(),
            body: None,
            retry: true,
        })
        .await?;
    let session = session.as_str().ok_or(FetchError::BadResponse)?;
    let api = bare.with_auth(&base, "vmware-api-session-id", session)?;

    let hosts: Vec<HostRow> =
        serde_json::from_value(api.json(Request::get("api/vcenter/host", &[])).await?)
            .map_err(|_| FetchError::BadResponse)?;
    let mut devices = Vec::new();
    for h in hosts {
        if !moid(&h.host) {
            return Err(FetchError::BadResponse);
        }
        let hardware = api
            .json_or_none(Request::get(
                &format!("{VIM}/HostSystem/{}/hardware", h.host),
                &[],
            ))
            .await?;
        devices.push(host(&h, hardware.as_ref()));
        let query = [("hosts", h.host.clone())];
        let vms: Vec<VmRow> =
            serde_json::from_value(api.json(Request::get("api/vcenter/vm", &query)).await?)
                .map_err(|_| FetchError::BadResponse)?;
        for v in vms {
            if !moid(&v.vm) {
                return Err(FetchError::BadResponse);
            }
            let detail = api
                .json_or_none(Request::get(&format!("api/vcenter/vm/{}", v.vm), &[]))
                .await?;
            let guest = api
                .json_or_none(Request::get(
                    &format!("api/vcenter/vm/{}/guest/identity", v.vm),
                    &[],
                ))
                .await?;
            devices.push(vm(&v, &h, detail, guest));
        }
    }
    Ok(Fetched {
        devices,
        ..Fetched::default()
    })
}

/// A host's serial: `systemInfo.serialNumber` (8.0 and later), else the service tag among the
/// other identifying info.
fn host_serial(hw: &Value) -> Option<String> {
    let info = &hw["systemInfo"];
    let direct = info["serialNumber"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tagged = || {
        info["otherIdentifyingInfo"]
            .as_array()?
            .iter()
            .find_map(|i| {
                let key = i["identifierType"]["key"].as_str()?;
                matches!(key, "SerialNumberTag" | "ServiceTag")
                    .then(|| i["identifierValue"].as_str())
                    .flatten()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    };
    direct.or_else(tagged).map(str::to_owned)
}

fn host(h: &HostRow, hw: Option<&Value>) -> Observation {
    let info = hw.map(|v| &v["systemInfo"]);
    let text = |k: &str| {
        info.and_then(|i| i[k].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    Observation {
        external_id: format!("host:{}", h.host),
        object_kind: "esxi_host".to_owned(),
        kind: Kind::Server,
        hostname: Some(h.name.clone()),
        vendor: text("vendor"),
        model: text("model"),
        serials: hw.and_then(host_serial).into_iter().collect(),
        os: Some("VMware ESXi".to_owned()),
        os_version: None,
        primary_ip: h.name.parse().ok(),
        macs: Vec::new(),
        place_hint: None,
        published: None,
        cloud: None,
        raw: json!({ "host": h.host, "name": h.name, "hardware": hw }),
    }
}

fn vm(v: &VmRow, h: &HostRow, detail: Option<Value>, guest: Option<Value>) -> Observation {
    let d = detail.unwrap_or(Value::Null);
    let g = guest.unwrap_or(Value::Null);
    // `nics` is a map from NIC key to its settings in vSphere 7 and 8.
    let macs = d["nics"]
        .as_object()
        .map(|nics| {
            nics.values()
                .filter_map(|n| n["mac_address"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let hostname = g["host_name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| v.name.clone());
    let os = g["full_name"]["default_message"]
        .as_str()
        .or(d["guest_OS"].as_str())
        .map(str::to_owned);
    Observation {
        external_id: format!("vm:{}", v.vm),
        object_kind: "vm".to_owned(),
        kind: Kind::Vm,
        hostname: Some(hostname),
        vendor: None,
        model: None,
        serials: Vec::new(),
        os,
        os_version: None,
        primary_ip: g["ip_address"].as_str().and_then(|a| a.parse().ok()),
        macs,
        place_hint: None,
        published: None,
        cloud: None,
        raw: json!({ "vm": v.vm, "name": v.name, "host": h.host, "detail": d, "guest": g }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_reads_its_serial_from_either_place() {
        let h = HostRow {
            host: "host-10".into(),
            name: "esx-01.example.com".into(),
        };
        let hw = json!({"systemInfo": {"vendor": "Dell Inc.", "model": "PowerEdge R650",
                         "serialNumber": "", "otherIdentifyingInfo": [
                            {"identifierType": {"key": "AssetTag"}, "identifierValue": "x"},
                            {"identifierType": {"key": "ServiceTag"}, "identifierValue": "ABC1234"}]}});
        let o = host(&h, Some(&hw));
        assert_eq!(o.serials, vec!["ABC1234"]);
        assert_eq!(o.vendor.as_deref(), Some("Dell Inc."));
        let bare = host(&h, None);
        assert!(bare.serials.is_empty() && bare.vendor.is_none());
        assert!(moid("vm-42") && !moid("../x") && !moid(""));
    }

    #[test]
    fn a_vm_takes_its_guest_name_and_macs() {
        let h = HostRow {
            host: "host-10".into(),
            name: "esx-01".into(),
        };
        let v = VmRow {
            vm: "vm-42".into(),
            name: "app-01 (copy)".into(),
        };
        let o = vm(
            &v,
            &h,
            Some(
                json!({"guest_OS": "UBUNTU_64", "nics": {"4000": {"mac_address": "00:50:56:00:00:01"}}}),
            ),
            Some(
                json!({"host_name": "app-01.example.com", "ip_address": "192.0.2.40",
                        "full_name": {"default_message": "Ubuntu Linux (64-bit)"}}),
            ),
        );
        assert_eq!(o.hostname.as_deref(), Some("app-01.example.com"));
        assert_eq!(o.os.as_deref(), Some("Ubuntu Linux (64-bit)"));
        assert_eq!(o.macs, vec!["00:50:56:00:00:01"]);
        assert_eq!(o.raw["host"], "host-10");
        let no_tools = vm(&v, &h, None, None);
        assert_eq!(no_tools.hostname.as_deref(), Some("app-01 (copy)"));
        assert!(no_tools.primary_ip.is_none());
    }
}
