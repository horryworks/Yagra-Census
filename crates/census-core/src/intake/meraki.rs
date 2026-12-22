// SPDX-License-Identifier: AGPL-3.0-only
//! The Meraki adapter (ADR-021): reads the licences of every organisation an API key can see.
//! Devices come through Yagra (ADR-020), so this adapter reads licences only.
//!
//! An organisation's licences follow one of three models, told apart by what it answers:
//! - **co-term**: `GET organizations/{id}/licenses/overview` gives one end date and a count per
//!   licence name. One contract for the organisation, one pooled entitlement per licence name.
//! - **per-device**: the same overview gives `states`. `GET organizations/{id}/licenses` lists
//!   each licence. One contract for the organisation, one entitlement per licence type: how many,
//!   how many sit on a device, and the soonest end among those still running.
//! - **subscription**: the overview is refused (400).
//!   `GET administered/licensing/subscription/subscriptions?organizationIds[]={id}` lists them.
//!   One contract per subscription, one entitlement per SKU with its seats.
//!
//! An organisation whose API is off, or that this key may not read, is left out and counted.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;
use time::{Date, Month};

use super::http::Client;
use super::{ContractObservation, EntitlementObservation, FetchError, Fetched, Kept};
use crate::domain::{BindsTo, ContractKind, Metric};

const VENDOR: &str = "Cisco Meraki";
const PER_PAGE: usize = 1000;
const MAX_PAGES: usize = 1000;

#[derive(Debug, Deserialize)]
struct Org {
    id: String,
    name: String,
}

pub(super) async fn fetch(client: &Client) -> Result<Fetched, FetchError> {
    let orgs: Vec<Org> = serde_json::from_value(client.get_json("organizations", &[]).await?)
        .map_err(|_| FetchError::BadResponse)?;
    let mut contracts = Vec::new();
    let mut unread = 0;
    let mut kept = Kept::default();
    for org in &orgs {
        let overview = client
            .get_json_if_any(&format!("organizations/{}/licenses/overview", org.id), &[])
            .await?;
        match overview {
            Some(o) if o.get("states").is_some() => {
                let licences =
                    read_all(client, &format!("organizations/{}/licenses", org.id)).await?;
                contracts.push(per_device(org, &o, &licences)?);
            }
            Some(o) if o.get("licensedDeviceCounts").is_some() => contracts.push(coterm(org, &o)?),
            _ => {
                let query = [("organizationIds[]", org.id.clone())];
                match client
                    .get_json_if_any("administered/licensing/subscription/subscriptions", &query)
                    .await?
                {
                    Some(v) => contracts.extend(subscriptions(org, v)?),
                    None => {
                        // What it showed before stays. A subscription's id does not name its
                        // organisation, so none of them can be called gone in this read.
                        unread += 1;
                        kept.ids.push(format!("coterm:{}", org.id));
                        kept.ids.push(format!("pdl:{}", org.id));
                        kept.starts = vec!["subscription:".to_owned()];
                    }
                }
            }
        }
    }
    Ok(Fetched {
        contracts: Some(contracts),
        unread,
        kept_contracts: kept,
        ..Fetched::default()
    })
}

async fn read_all(client: &Client, path: &str) -> Result<Vec<Value>, FetchError> {
    let mut all = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = vec![("perPage", PER_PAGE.to_string())];
        if let Some(a) = &after {
            query.push(("startingAfter", a.clone()));
        }
        let (page, next) = client.get_page(path, &query).await?;
        let Value::Array(items) = page else {
            return Err(FetchError::BadResponse);
        };
        all.extend(items);
        match next {
            Some(n) if Some(&n) != after.as_ref() => after = Some(n),
            _ => return Ok(all),
        }
    }
    Err(FetchError::BadResponse)
}

/// A Meraki date: `2027-02-08T00:00:00Z`, `2027-02-08`, or the co-term overview's
/// `Feb 8, 2027 UTC`.
pub(super) fn date(raw: &str) -> Option<Date> {
    let raw = raw.trim();
    if let Some(iso) = raw.get(..10).filter(|d| d.as_bytes().get(4) == Some(&b'-')) {
        let mut p = iso.split('-');
        let y: i32 = p.next()?.parse().ok()?;
        let m: u8 = p.next()?.parse().ok()?;
        let d: u8 = p.next()?.parse().ok()?;
        return Date::from_calendar_date(y, Month::try_from(m).ok()?, d).ok();
    }
    let mut words = raw.split([' ', ',']).filter(|w| !w.is_empty());
    let month = match words.next()?.get(..3)?.to_ascii_lowercase().as_str() {
        "jan" => Month::January,
        "feb" => Month::February,
        "mar" => Month::March,
        "apr" => Month::April,
        "may" => Month::May,
        "jun" => Month::June,
        "jul" => Month::July,
        "aug" => Month::August,
        "sep" => Month::September,
        "oct" => Month::October,
        "nov" => Month::November,
        "dec" => Month::December,
        _ => return None,
    };
    let day: u8 = words.next()?.parse().ok()?;
    let year: i32 = words.next()?.parse().ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn coterm(org: &Org, o: &Value) -> Result<ContractObservation, FetchError> {
    let counts = o
        .get("licensedDeviceCounts")
        .and_then(Value::as_object)
        .ok_or(FetchError::BadResponse)?;
    let entitlements = counts
        .iter()
        .map(|(name, n)| EntitlementObservation {
            external_id: format!("coterm:{}:{name}", org.id),
            product: name.clone(),
            binds_to: BindsTo::Pool,
            metric: Metric::Devices,
            quantity: n.as_i64(),
            // Co-term counts licences, not which device holds one; Meraki's status says whether
            // the organisation has enough.
            in_use: None,
            ends_on: None,
            scope: Some(org.name.clone()),
        })
        .collect();
    Ok(ContractObservation {
        external_id: format!("coterm:{}", org.id),
        vendor: VENDOR.to_owned(),
        name: format!("Meraki co-term · {}", org.name),
        kind: ContractKind::License,
        reference: None,
        starts_on: None,
        ends_on: text(o, "expirationDate").as_deref().and_then(date),
        status: text(o, "status"),
        entitlements,
    })
}

#[derive(Debug, Deserialize)]
struct Licence {
    #[serde(rename = "licenseType")]
    license_type: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(rename = "deviceSerial", default)]
    device_serial: Option<String>,
    #[serde(rename = "expirationDate", default)]
    expiration_date: Option<String>,
}

#[derive(Default)]
struct Tally {
    quantity: i64,
    on_device: i64,
    soonest: Option<Date>,
}

fn per_device(org: &Org, o: &Value, licences: &[Value]) -> Result<ContractObservation, FetchError> {
    let mut by_type: BTreeMap<String, Tally> = BTreeMap::new();
    for raw in licences {
        let l: Licence =
            serde_json::from_value(raw.clone()).map_err(|_| FetchError::BadResponse)?;
        // An expired licence entitles nothing.
        if l.state.as_deref() == Some("expired") {
            continue;
        }
        let t = by_type
            .entry(l.license_type.unwrap_or_else(|| "?".to_owned()))
            .or_default();
        t.quantity += 1;
        if l.device_serial.as_deref().is_some_and(|s| !s.is_empty()) {
            t.on_device += 1;
        }
        if let Some(d) = l.expiration_date.as_deref().and_then(date) {
            t.soonest = Some(t.soonest.map_or(d, |s| s.min(d)));
        }
    }
    let ends_on = by_type.values().filter_map(|t| t.soonest).min();
    let entitlements = by_type
        .into_iter()
        .map(|(kind, t)| EntitlementObservation {
            external_id: format!("pdl:{}:{kind}", org.id),
            product: kind,
            binds_to: BindsTo::Ci,
            metric: Metric::Devices,
            quantity: Some(t.quantity),
            in_use: Some(t.on_device),
            ends_on: t.soonest,
            scope: Some(org.name.clone()),
        })
        .collect();
    Ok(ContractObservation {
        external_id: format!("pdl:{}", org.id),
        vendor: VENDOR.to_owned(),
        name: format!("Meraki per-device licences · {}", org.name),
        kind: ContractKind::License,
        reference: None,
        starts_on: None,
        ends_on,
        status: text(o, "status"),
        entitlements,
    })
}

#[derive(Debug, Deserialize)]
struct Seats {
    #[serde(default)]
    assigned: Option<i64>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct Sku {
    sku: String,
    #[serde(default)]
    seats: Option<Seats>,
}

#[derive(Debug, Deserialize)]
struct Subscription {
    #[serde(rename = "subscriptionId")]
    subscription_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(rename = "startDate", default)]
    start_date: Option<String>,
    #[serde(rename = "endDate", default)]
    end_date: Option<String>,
    #[serde(default)]
    entitlements: Vec<Sku>,
}

fn subscriptions(org: &Org, v: Value) -> Result<Vec<ContractObservation>, FetchError> {
    let subs: Vec<Subscription> = serde_json::from_value(v).map_err(|_| FetchError::BadResponse)?;
    Ok(subs
        .into_iter()
        .map(|s| {
            let id = s.subscription_id;
            ContractObservation {
                external_id: format!("subscription:{id}"),
                vendor: VENDOR.to_owned(),
                name: s
                    .name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| format!("Meraki subscription {id}")),
                kind: ContractKind::Subscription,
                reference: Some(id.clone()),
                starts_on: s.start_date.as_deref().and_then(date),
                ends_on: s.end_date.as_deref().and_then(date),
                status: s.status,
                entitlements: s
                    .entitlements
                    .into_iter()
                    .map(|e| EntitlementObservation {
                        external_id: format!("subscription:{id}:{}", e.sku),
                        product: e.sku,
                        binds_to: BindsTo::Pool,
                        metric: Metric::Devices,
                        quantity: e.seats.as_ref().and_then(|s| s.limit),
                        in_use: e.seats.as_ref().and_then(|s| s.assigned),
                        ends_on: None,
                        scope: Some(org.name.clone()),
                    })
                    .collect(),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn org() -> Org {
        Org {
            id: "100".into(),
            name: "corp".into(),
        }
    }

    #[test]
    fn meraki_dates_read_in_each_form() {
        let want = Date::from_calendar_date(2027, Month::February, 8).unwrap();
        assert_eq!(date("Feb 8, 2027 UTC"), Some(want));
        assert_eq!(date("2027-02-08T00:00:00Z"), Some(want));
        assert_eq!(date("2027-02-08"), Some(want));
        assert_eq!(date("N/A"), None);
    }

    #[test]
    fn a_coterm_organisation_is_one_pooled_contract() {
        let c = coterm(
            &org(),
            &json!({"status": "OK", "expirationDate": "Feb 8, 2027 UTC",
                    "licensedDeviceCounts": {"MS": 100, "wireless": 40}}),
        )
        .unwrap();
        assert_eq!(c.external_id, "coterm:100");
        assert_eq!(c.status.as_deref(), Some("OK"));
        assert_eq!(c.ends_on, date("2027-02-08"));
        assert_eq!(c.entitlements.len(), 2);
        let ms = c.entitlements.iter().find(|e| e.product == "MS").unwrap();
        assert_eq!(
            (ms.binds_to, ms.quantity, ms.in_use),
            (BindsTo::Pool, Some(100), None)
        );
    }

    #[test]
    fn per_device_licences_are_counted_by_type() {
        let c = per_device(
            &org(),
            &json!({"status": "OK", "states": {}}),
            &[
                json!({"licenseType": "MR-ENT", "state": "active", "deviceSerial": "Q2XX-0001", "expirationDate": "2027-05-01T00:00:00Z"}),
                json!({"licenseType": "MR-ENT", "state": "unused", "deviceSerial": null, "expirationDate": null}),
                json!({"licenseType": "MR-ENT", "state": "active", "deviceSerial": "Q2XX-0002", "expirationDate": "2027-03-01T00:00:00Z"}),
                json!({"licenseType": "MX64-ENT", "state": "expired", "deviceSerial": "Q2XX-0003", "expirationDate": "2025-01-01T00:00:00Z"}),
            ],
        )
        .unwrap();
        assert_eq!(
            c.entitlements.len(),
            1,
            "an expired licence entitles nothing"
        );
        let mr = &c.entitlements[0];
        assert_eq!(
            (mr.quantity, mr.in_use, mr.binds_to),
            (Some(3), Some(2), BindsTo::Ci)
        );
        assert_eq!(mr.ends_on, date("2027-03-01"));
        assert_eq!(c.ends_on, date("2027-03-01"));
    }

    #[test]
    fn each_subscription_is_a_contract_with_its_seats() {
        let subs = subscriptions(
            &org(),
            json!([{"subscriptionId": "S-1", "name": "Campus", "status": "active",
                    "startDate": "2026-01-01", "endDate": "2029-01-01",
                    "entitlements": [{"sku": "LIC-MS-A", "seats": {"assigned": 5, "available": 3, "limit": 8}}]}]),
        )
        .unwrap();
        assert_eq!(subs.len(), 1);
        let s = &subs[0];
        assert_eq!(
            (s.kind, s.reference.as_deref()),
            (ContractKind::Subscription, Some("S-1"))
        );
        assert_eq!(s.ends_on, date("2029-01-01"));
        assert_eq!(
            (s.entitlements[0].quantity, s.entitlements[0].in_use),
            (Some(8), Some(5))
        );
    }
}
