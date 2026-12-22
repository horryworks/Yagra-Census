// SPDX-License-Identifier: AGPL-3.0-only
//! The Proxmox VE adapter (ADR-020, ADR-024): a cluster's nodes, VMs and containers, read with an
//! API token (`Authorization: PVEAPIToken=<user@realm!name>=<secret>`), Auditor role or the like.
//!
//! - `GET /api2/json/access/permissions`: what the token may read. `cluster/resources` leaves out
//!   what it may not, without an error, so a token with no `VM.Audit` anywhere would look like a
//!   cluster whose guests are all gone; it is refused here instead.
//! - `GET /api2/json/cluster/resources`: every node, VM (`qemu`) and container (`lxc`), templates
//!   left out.
//! - `GET /api2/json/nodes/{node}/{qemu|lxc}/{vmid}/config`: its OS type and NICs (MACs).
//! - `.../qemu/{vmid}/agent/network-get-interfaces` or `.../lxc/{vmid}/interfaces`: its address,
//!   when the guest agent runs. A node that is down, or a guest without an agent, answers with an
//!   error; the guest is still listed, without those details.
//!
//! Proxmox gives the number of a deleted guest to a new one. A VM's own UUID (`smbios1` in its
//! config) tells them apart; a container has nothing of the kind.
//!
//! Proxmox does not give a node's serial: the same box seen by Redfish meets it by name, and a
//! person confirms (ADR-024).

use std::net::IpAddr;

use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::{Client, Request};
use super::{FetchError, Fetched, Observation, IDENTITY};
use crate::domain::Kind;

/// A token id: `user@realm!name`.
pub(crate) fn valid_token_id(s: &str) -> bool {
    let Some((user, name)) = s.split_once('!') else {
        return false;
    };
    user.contains('@')
        && !name.is_empty()
        && s.len() <= 200
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '!' | '.' | '-' | '_'))
}

/// A node name or a guest number: nothing that could leave the path.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Deserialize)]
struct Res {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    vmid: Option<u64>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    template: Option<u8>,
}

pub(super) async fn fetch(
    bare: &Client,
    url: &str,
    token_id: &str,
    secret: &str,
) -> Result<Fetched, FetchError> {
    if !valid_token_id(token_id) {
        return Err(FetchError::Auth(400));
    }
    let base = Url::parse(url).map_err(|_| FetchError::Unreachable)?;
    let api = bare.with_auth(
        &base,
        "authorization",
        &format!("PVEAPIToken={token_id}={secret}"),
    )?;
    let allowed = api
        .json(Request::get("api2/json/access/permissions", &[]))
        .await?;
    if !may_audit_guests(&allowed) {
        return Err(FetchError::Auth(403));
    }
    let all = data(
        api.json(Request::get("api2/json/cluster/resources", &[]))
            .await?,
    )?;
    let mut devices = Vec::new();
    for raw in all {
        let r: Res = serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
        match r.kind.as_str() {
            "node" => {
                let Some(node) = r.node.clone().filter(|n| plain(n)) else {
                    continue;
                };
                let status = api
                    .json_or_none(Request::get(&format!("api2/json/nodes/{node}/status"), &[]))
                    .await?;
                devices.push(node_observation(&r, &node, status, raw));
            }
            "qemu" | "lxc" if r.template != Some(1) => {
                let (Some(node), Some(vmid)) = (r.node.clone().filter(|n| plain(n)), r.vmid) else {
                    continue;
                };
                let at = format!("api2/json/nodes/{node}/{}/{vmid}", r.kind);
                let config = api
                    .json_or_none(Request::get(&format!("{at}/config"), &[]))
                    .await?;
                let ifaces = if r.kind == "qemu" {
                    format!("{at}/agent/network-get-interfaces")
                } else {
                    format!("{at}/interfaces")
                };
                let nets = api.json_or_none(Request::get(&ifaces, &[])).await?;
                devices.push(guest(&r, config, nets, raw));
            }
            _ => {}
        }
    }
    Ok(Fetched {
        devices,
        ..Fetched::default()
    })
}

/// Whether the token holds `VM.Audit` on any path. `data` maps each path to its privileges.
fn may_audit_guests(answer: &Value) -> bool {
    answer["data"]
        .as_object()
        .is_some_and(|paths| paths.values().any(|p| !p["VM.Audit"].is_null()))
}

/// Proxmox's code for a VM's OS type, in words. A container's (`debian`) and one not listed stay
/// as they are.
fn os_name(code: &str) -> &str {
    match code {
        "l24" | "l26" => "Linux",
        "wxp" => "Windows XP",
        "w2k" => "Windows 2000",
        "w2k3" => "Windows Server 2003",
        "w2k8" => "Windows Server 2008",
        "wvista" => "Windows Vista",
        "win7" => "Windows 7",
        "win8" => "Windows 8",
        "win10" => "Windows 10",
        "win11" => "Windows 11",
        "solaris" => "Solaris",
        "other" => "Other",
        c => c,
    }
}

/// The parts of a guest's config that are not Census's to keep: free text a person wrote, sign-in
/// details, and raw QEMU arguments.
const NOT_KEPT: [&str; 5] = ["description", "cipassword", "ciuser", "sshkeys", "args"];

/// The `data` array Proxmox wraps every answer in.
fn data(v: Value) -> Result<Vec<Value>, FetchError> {
    match v {
        Value::Object(mut m) => match m.remove("data") {
            Some(Value::Array(a)) => Ok(a),
            _ => Err(FetchError::BadResponse),
        },
        _ => Err(FetchError::BadResponse),
    }
}

fn node_observation(r: &Res, node: &str, status: Option<Value>, raw: Value) -> Observation {
    let st = status.map(|s| s["data"].clone()).unwrap_or(Value::Null);
    // `pve-manager/8.2.4/faa83925c9641325`: the version is the middle part.
    let version = st["pveversion"]
        .as_str()
        .and_then(|v| v.split('/').nth(1))
        .map(str::to_owned);
    Observation {
        external_id: r.id.clone(),
        object_kind: "pve_node".to_owned(),
        kind: Kind::Server,
        hostname: Some(node.to_owned()),
        vendor: None,
        model: None,
        serials: Vec::new(),
        os: Some("Proxmox VE".to_owned()),
        os_version: version,
        primary_ip: None,
        macs: Vec::new(),
        place_hint: None,
        published: None,
        cloud: None,
        raw: json!({ "resource": raw, "status": st }),
    }
}

/// The MACs in a guest's `netN` lines: `virtio=BC:24:11:00:00:01,bridge=vmbr0` (a VM) or
/// `name=eth0,bridge=vmbr0,hwaddr=BC:24:11:00:00:02` (a container).
fn macs(config: &Value) -> Vec<String> {
    let Some(m) = config.as_object() else {
        return Vec::new();
    };
    let mut keys: Vec<&String> = m
        .keys()
        .filter(|k| {
            k.strip_prefix("net")
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    keys.sort();
    keys.into_iter()
        .filter_map(|k| m[k].as_str())
        .filter_map(|line| {
            line.split(',').find_map(|part| {
                let (_, v) = part.split_once('=')?;
                let hex = v.chars().filter(char::is_ascii_hexdigit).count();
                (v.len() == 17 && hex == 12 && v.matches(':').count() == 5).then(|| v.to_owned())
            })
        })
        .collect()
}

/// The first address that is not loopback or link-local, from what the guest agent reports.
fn address(nets: &Value) -> Option<IpAddr> {
    let list = nets["data"]["result"]
        .as_array()
        .or(nets["data"].as_array())?;
    list.iter()
        .flat_map(|i| {
            i["ip-addresses"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|a| {
                    a["ip-address"]
                        .as_str()
                        .and_then(|s| s.parse::<IpAddr>().ok())
                })
                .chain(
                    ["inet", "inet6"]
                        .into_iter()
                        .filter_map(|k| i[k].as_str())
                        .filter_map(|s| s.split('/').next()?.parse::<IpAddr>().ok()),
                )
                .collect::<Vec<_>>()
        })
        .find(|ip| match ip {
            IpAddr::V4(v) => !v.is_loopback() && !v.is_link_local(),
            IpAddr::V6(v) => !v.is_loopback() && (v.segments()[0] & 0xffc0) != 0xfe80,
        })
}

/// The VM's own UUID, from `smbios1` (`uuid=<uuid>,serial=...`).
fn own_uuid(cfg: &Value) -> Option<String> {
    cfg["smbios1"]
        .as_str()?
        .split(',')
        .find_map(|p| p.trim().strip_prefix("uuid="))
        .filter(|u| !u.is_empty())
        .map(str::to_lowercase)
}

fn guest(r: &Res, config: Option<Value>, nets: Option<Value>, raw: Value) -> Observation {
    let mut cfg = config.map(|c| c["data"].clone()).unwrap_or(Value::Null);
    if let Some(m) = cfg.as_object_mut() {
        m.retain(|k, _| !NOT_KEPT.contains(&k.as_str()));
    }
    let uuid = own_uuid(&cfg);
    Observation {
        external_id: r.id.clone(),
        object_kind: r.kind.clone(),
        kind: Kind::Vm,
        hostname: r
            .name
            .clone()
            .or_else(|| cfg["hostname"].as_str().map(str::to_owned))
            .or_else(|| cfg["name"].as_str().map(str::to_owned)),
        vendor: None,
        model: None,
        serials: Vec::new(),
        os: cfg["ostype"].as_str().map(|c| os_name(c).to_owned()),
        os_version: None,
        primary_ip: nets.as_ref().and_then(address),
        macs: macs(&cfg),
        place_hint: None,
        published: None,
        cloud: None,
        raw: match uuid {
            Some(u) => json!({ "resource": raw, "config": cfg, IDENTITY: u }),
            None => json!({ "resource": raw, "config": cfg }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_id_names_a_user_and_a_token() {
        assert!(valid_token_id("census@pve!readonly"));
        for bad in [
            "census@pve",
            "census!x",
            "census@pve!",
            "a b@pve!x",
            "x@pve!a=b",
        ] {
            assert!(!valid_token_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_vm_is_told_apart_by_its_own_uuid() {
        let uuid = "00000000-0000-4000-8000-00000000000A";
        let cfg = json!({"smbios1": format!("base64=1,uuid={uuid},serial=eA==")});
        assert_eq!(own_uuid(&cfg), Some(uuid.to_lowercase()));
        assert_eq!(own_uuid(&json!({"ostype": "debian"})), None);
    }

    #[test]
    fn a_token_without_vm_audit_is_told_apart() {
        assert!(may_audit_guests(
            &json!({"data": {"/pool/a": {"VM.Audit": 1}}})
        ));
        assert!(!may_audit_guests(&json!({"data": {}})));
        assert!(!may_audit_guests(&json!({"data": {"/": {"Sys.Audit": 1}}})));
    }

    #[test]
    fn a_guest_keeps_no_notes_or_sign_in_details() {
        let r: Res =
            serde_json::from_value(json!({"id": "qemu/1", "type": "qemu", "vmid": 1})).unwrap();
        let cfg = json!({"data": {"ostype": "win11", "cores": 2, "description": "pw: x",
                                  "sshkeys": "k", "cipassword": "**"}});
        let o = guest(&r, Some(cfg), None, Value::Null);
        assert_eq!(o.os.as_deref(), Some("Windows 11"));
        assert_eq!(o.raw["config"], json!({"ostype": "win11", "cores": 2}));
    }

    #[test]
    fn macs_come_from_vm_and_container_nics() {
        let vm = json!({"net0": "virtio=BC:24:11:00:00:01,bridge=vmbr0,firewall=1",
                        "net1": "e1000=BC:24:11:00:00:03,bridge=vmbr1", "netx": "ignored=1"});
        assert_eq!(macs(&vm), vec!["BC:24:11:00:00:01", "BC:24:11:00:00:03"]);
        let ct = json!({"net0": "name=eth0,bridge=vmbr0,hwaddr=BC:24:11:00:00:02,ip=dhcp"});
        assert_eq!(macs(&ct), vec!["BC:24:11:00:00:02"]);
    }

    #[test]
    fn the_first_routable_address_is_the_guest_s() {
        let agent = json!({"data": {"result": [
            {"name": "lo", "ip-addresses": [{"ip-address": "127.0.0.1"}]},
            {"name": "eth0", "ip-addresses": [{"ip-address": "fe80::1"}, {"ip-address": "192.0.2.50"}]}
        ]}});
        assert_eq!(address(&agent), Some("192.0.2.50".parse().unwrap()));
        let lxc = json!({"data": [{"name": "lo", "inet": "127.0.0.1/8"}, {"name": "eth0", "inet": "192.0.2.51/24"}]});
        assert_eq!(address(&lxc), Some("192.0.2.51".parse().unwrap()));
        assert_eq!(address(&json!({"data": null})), None);
    }
}
