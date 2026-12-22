// SPDX-License-Identifier: AGPL-3.0-only
//! Which side is the source of truth for each field of each kind (ADR-003), as one table.
//!
//! The write API reads it to refuse a write to a device-authoritative field; reconciliation and
//! the WebUI will read the same table. It lives in code, not in the database, because a field that
//! changes changes the code too, and two copies drift (ADR-005 §4).
//!
//! Field names are the API's names. `existence` is a field too: where it is device-authoritative
//! (a PC, a cloud resource) a person cannot create the CI; only an observation can.

use super::Kind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Authority {
    /// Census is the truth; only people write it.
    Ledger,
    /// The device (an observation source) is the truth; people never write it.
    Device,
    /// Both sides keep their own value; a difference goes to the review queue.
    Reconciled,
}

impl Authority {
    /// Whether a person may write the ledger side of the field.
    pub(crate) const fn is_writable(self) -> bool {
        match self {
            Authority::Ledger | Authority::Reconciled => true,
            Authority::Device => false,
        }
    }
}

use Authority::{Device, Ledger, Reconciled};
use Kind::{
    Certificate, Circuit, CloudResource, DeviceStack, Domain, Hostname, NetworkDevice, Pc, Server,
    Vm,
};

/// The fields every kind lists. The table must cover each of them for each kind.
#[cfg(test)]
pub(crate) const COMMON_FIELDS: [&str; 5] = [
    "existence",
    "name",
    "lifecycle",
    "place_id",
    "owner_team_id",
];

/// (kind, field, authority). Source: `.claude/docs/scope.md`, "管理する項目の正本".
const RULES: &[(Kind, &str, Authority)] = &[
    // Network devices: existence and name are compared with what is observed.
    (NetworkDevice, "existence", Reconciled),
    (NetworkDevice, "name", Reconciled),
    (NetworkDevice, "lifecycle", Ledger),
    (NetworkDevice, "place_id", Ledger),
    (NetworkDevice, "owner_team_id", Ledger),
    (NetworkDevice, "role", Ledger),
    (NetworkDevice, "rack_id", Ledger),
    (NetworkDevice, "model", Device),
    (NetworkDevice, "serial", Device),
    (NetworkDevice, "os", Device),
    (NetworkDevice, "os_version", Device),
    (NetworkDevice, "mgmt_ip", Device),
    (NetworkDevice, "interfaces", Device),
    // A stack is seen as one node by a monitoring tool, so it is reconciled like a device.
    (DeviceStack, "existence", Reconciled),
    (DeviceStack, "name", Reconciled),
    (DeviceStack, "lifecycle", Ledger),
    (DeviceStack, "place_id", Ledger),
    (DeviceStack, "owner_team_id", Ledger),
    (DeviceStack, "role", Ledger),
    // Servers: as network devices.
    (Server, "existence", Reconciled),
    (Server, "name", Reconciled),
    (Server, "lifecycle", Ledger),
    (Server, "place_id", Ledger),
    (Server, "owner_team_id", Ledger),
    (Server, "rack_id", Ledger),
    (Server, "model", Device),
    (Server, "serial", Device),
    (Server, "os", Device),
    (Server, "os_version", Device),
    (Server, "mgmt_ip", Device),
    // VMs: everything but meaning is observed; where a VM is follows its host.
    (Vm, "existence", Reconciled),
    (Vm, "name", Reconciled),
    (Vm, "lifecycle", Ledger),
    (Vm, "place_id", Device),
    (Vm, "owner_team_id", Ledger),
    (Vm, "os", Device),
    (Vm, "os_version", Device),
    (Vm, "mgmt_ip", Device),
    // Cloud resources and PCs: everything is observed. People add only the owner.
    (CloudResource, "existence", Device),
    (CloudResource, "name", Device),
    (CloudResource, "lifecycle", Device),
    (CloudResource, "place_id", Device),
    (CloudResource, "owner_team_id", Ledger),
    (Pc, "existence", Device),
    (Pc, "name", Device),
    (Pc, "lifecycle", Device),
    (Pc, "place_id", Device),
    (Pc, "owner_team_id", Ledger),
    (Pc, "serial", Device),
    (Pc, "os", Device),
    (Pc, "os_version", Device),
    // Circuits, certificates and domains are ledger records.
    (Circuit, "existence", Ledger),
    (Circuit, "name", Ledger),
    (Circuit, "lifecycle", Ledger),
    (Circuit, "place_id", Ledger),
    (Circuit, "owner_team_id", Ledger),
    (Certificate, "existence", Ledger),
    (Certificate, "name", Ledger),
    (Certificate, "lifecycle", Ledger),
    (Certificate, "place_id", Ledger),
    (Certificate, "owner_team_id", Ledger),
    // Observed when a source reports it, else entered: compared when both exist.
    (Certificate, "expires_at", Reconciled),
    (Domain, "existence", Ledger),
    (Domain, "name", Ledger),
    (Domain, "lifecycle", Ledger),
    (Domain, "place_id", Ledger),
    (Domain, "owner_team_id", Ledger),
    (Domain, "expires_at", Reconciled),
    // Published host names: a WAF or CDN says which exist (ADR-026). People add only the owner.
    (Hostname, "existence", Device),
    (Hostname, "name", Device),
    (Hostname, "lifecycle", Device),
    (Hostname, "place_id", Device),
    (Hostname, "owner_team_id", Ledger),
];

/// The authority of `field` for `kind`, or `None` if the kind has no such field.
pub(crate) fn authority(kind: Kind, field: &str) -> Option<Authority> {
    RULES
        .iter()
        .find(|(k, f, _)| *k == kind && *f == field)
        .map(|(_, _, a)| *a)
}

/// Whether `field` is device-authoritative for some kind: a field no person writes anywhere.
pub(crate) fn is_device_field(field: &str) -> bool {
    RULES.iter().any(|(_, f, a)| *f == field && *a == Device)
        && !RULES.iter().any(|(_, f, a)| *f == field && a.is_writable())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_kind_states_the_authority_of_every_common_field() {
        for k in Kind::ALL {
            for f in COMMON_FIELDS {
                assert!(
                    authority(k, f).is_some(),
                    "{} has no authority for {f}",
                    k.as_str()
                );
            }
        }
    }

    #[test]
    fn no_field_is_listed_twice_for_a_kind() {
        let mut seen = HashSet::new();
        for (k, f, _) in RULES {
            assert!(seen.insert((*k, *f)), "{} {f} listed twice", k.as_str());
        }
    }

    #[test]
    fn observed_kinds_cannot_be_created_by_hand_and_ledger_kinds_can() {
        let observed: Vec<_> = Kind::ALL
            .into_iter()
            .filter(|k| authority(*k, "existence") == Some(Device))
            .collect();
        assert_eq!(observed, vec![CloudResource, Pc, Hostname]);
        assert_eq!(authority(Circuit, "existence"), Some(Ledger));
        assert_eq!(authority(NetworkDevice, "existence"), Some(Reconciled));
    }

    #[test]
    fn a_serial_is_never_written_by_a_person() {
        assert!(is_device_field("serial"));
        assert!(is_device_field("model"));
        // `name` is device-owned for a PC but written for a circuit, so it is not device-only.
        assert!(!is_device_field("name"));
        assert!(!is_device_field("no_such_field"));
    }
}
