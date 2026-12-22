// SPDX-License-Identifier: AGPL-3.0-only
//! The Redfish adapter (ADR-020 §6, ADR-024): physical servers read from their BMCs (iDRAC, iLO,
//! XClarity, …). One source holds a list of BMC addresses and one read-only account they share,
//! sent with HTTP basic over https.
//!
//! - `GET /redfish/v1/Systems`: the systems a BMC manages (one, for most servers).
//! - `GET <member>`: its maker, model, serial, host name and power state. A system whose serial is
//!   blank takes its chassis's (`Links.Chassis`).
//!
//! Eight BMCs are read at a time. A BMC that does not answer, or refuses the account, is skipped
//! and counted, and the server it showed before is kept (ADR-024); if none answers, the read fails
//! with the first one's reason.

use std::sync::Arc;

use data_encoding::BASE64;
use reqwest::Url;
use serde_json::{json, Value};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::http::{Client, Request};
use super::ingest::real_serial;
use super::{FetchError, Fetched, Observation};
use crate::domain::Kind;

const AT_ONCE: usize = 8;
/// The most systems one BMC may list (a blade chassis manager lists its blades).
const MAX_SYSTEMS: usize = 64;

/// The BMC's own URL for a host from the list (validated when saved: a name or an address, with
/// an optional port).
pub(super) fn base(host: &str) -> Option<Url> {
    Url::parse(&format!("https://{host}/")).ok()
}

/// Every host a Redfish source reaches, for the outbound list.
pub(super) fn hosts(options: &Value) -> Vec<Url> {
    options["hosts"]
        .as_array()
        .map(|a| a.iter().filter_map(|h| h.as_str().and_then(base)).collect())
        .unwrap_or_default()
}

/// A link a BMC gives must stay under `/redfish/v1/` on the same BMC: only its path is taken.
fn member_path(v: &Value) -> Option<String> {
    let p = v["@odata.id"].as_str()?;
    let ok = p.starts_with("/redfish/v1/")
        && !p.contains("..")
        && !p.contains("//")
        && p.chars()
            .all(|c| c.is_ascii_graphic() && c != '?' && c != '#');
    ok.then(|| p.trim_start_matches('/').to_owned())
}

pub(super) async fn fetch(
    bare: &Client,
    user: &str,
    password: &str,
    options: &Value,
) -> Result<Fetched, FetchError> {
    let list: Vec<String> = options["hosts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|h| h.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let basic = format!(
        "Basic {}",
        BASE64.encode(format!("{user}:{password}").as_bytes())
    );
    let gate = Arc::new(Semaphore::new(AT_ONCE));
    let mut tasks = JoinSet::new();
    for (i, host) in list.iter().enumerate() {
        let url = base(host).ok_or(FetchError::Unreachable)?;
        let client = bare.with_auth(&url, "authorization", &basic)?;
        let (gate, host) = (gate.clone(), host.clone());
        tasks.spawn(async move {
            let _turn = gate.acquire_owned().await;
            (i, host.clone(), read_bmc(&client, &host).await)
        });
    }
    let mut results = Vec::with_capacity(list.len());
    while let Some(done) = tasks.join_next().await {
        results.push(done.map_err(|_| FetchError::BadResponse)?);
    }
    results.sort_by_key(|(i, _, _)| *i);

    let mut found = Fetched::default();
    let mut first_error = None;
    let mut any = false;
    for (_, host, r) in results {
        match r {
            Ok(devices) => {
                any = true;
                found.devices.extend(devices);
            }
            Err(e) => {
                tracing::info!(bmc = %host, code = ?e, "intake: a BMC could not be read");
                first_error.get_or_insert(e);
                found.unread += 1;
                found.kept.starts.push(format!("{host}/"));
            }
        }
    }
    match (any, first_error) {
        (false, Some(e)) => Err(e),
        _ => Ok(found),
    }
}

async fn read_bmc(client: &Client, host: &str) -> Result<Vec<Observation>, FetchError> {
    let systems = client.json(Request::get("redfish/v1/Systems", &[])).await?;
    let members = systems["Members"]
        .as_array()
        .ok_or(FetchError::BadResponse)?;
    let mut out = Vec::new();
    for m in members.iter().take(MAX_SYSTEMS) {
        let path = member_path(m).ok_or(FetchError::BadResponse)?;
        let sys = client.json(Request::get(&path, &[])).await?;
        let blank = sys["SerialNumber"].as_str().is_none_or(|s| !real_serial(s));
        let chassis = match sys["Links"]["Chassis"].as_array().and_then(|c| c.first()) {
            Some(c) if blank => match member_path(c) {
                Some(p) => client.json_or_none(Request::get(&p, &[])).await?,
                None => None,
            },
            _ => None,
        };
        out.push(system(host, &sys, chassis.as_ref()));
    }
    Ok(out)
}

fn text(v: &Value, k: &str) -> Option<String> {
    v[k].as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn system(host: &str, sys: &Value, chassis: Option<&Value>) -> Observation {
    let id = text(sys, "Id").unwrap_or_else(|| "1".to_owned());
    let serial = text(sys, "SerialNumber")
        .filter(|s| real_serial(s))
        .or_else(|| {
            chassis
                .and_then(|c| text(c, "SerialNumber"))
                .filter(|s| real_serial(s))
        });
    Observation {
        external_id: format!("{host}/{id}"),
        object_kind: "redfish_system".to_owned(),
        kind: Kind::Server,
        hostname: text(sys, "HostName").or_else(|| Some(host.to_owned())),
        vendor: text(sys, "Manufacturer").or_else(|| chassis.and_then(|c| text(c, "Manufacturer"))),
        model: text(sys, "Model").or_else(|| chassis.and_then(|c| text(c, "Model"))),
        serials: serial.into_iter().collect(),
        os: None,
        os_version: None,
        primary_ip: None,
        macs: Vec::new(),
        place_hint: None,
        published: None,
        cloud: None,
        raw: json!({ "bmc": host, "system": sys, "chassis": chassis }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_link_stays_under_redfish_on_the_same_bmc() {
        assert_eq!(
            member_path(&json!({"@odata.id": "/redfish/v1/Systems/System.Embedded.1"})).as_deref(),
            Some("redfish/v1/Systems/System.Embedded.1")
        );
        for bad in [
            "https://evil.example.com/redfish/v1/Systems/1",
            "/redfish/v1/../../etc",
            "/other/1",
            "/redfish/v1/Systems/1?x=1",
        ] {
            assert_eq!(member_path(&json!({"@odata.id": bad})), None, "{bad}");
        }
    }

    #[test]
    fn a_blank_serial_comes_from_the_chassis() {
        let sys = json!({"Id": "1", "Manufacturer": "HPE", "Model": "ProLiant DL360 Gen10",
                         "SerialNumber": " ", "HostName": ""});
        let o = system(
            "bmc-01.example.com",
            &sys,
            Some(&json!({"SerialNumber": "CZJ0000001"})),
        );
        assert_eq!(o.serials, vec!["CZJ0000001"]);
        assert_eq!(o.hostname.as_deref(), Some("bmc-01.example.com"));
        assert_eq!(o.external_id, "bmc-01.example.com/1");
        assert_eq!(
            hosts(&json!({"hosts": ["bmc-01.example.com", "192.0.2.9:8443"]}))
                .iter()
                .map(Url::as_str)
                .collect::<Vec<_>>(),
            ["https://bmc-01.example.com/", "https://192.0.2.9:8443/"]
        );
    }
}
