// SPDX-License-Identifier: AGPL-3.0-only
//! The ledger's vocabulary (ADR-005). Each enum here is canonical; the CHECK constraints in
//! `migrations/` copy it, and a database test inserts every value to keep the two in step.

pub(crate) mod authority;

use serde::{Deserialize, Serialize};

/// What a configuration item is. A kind with ledger-only fields has a table of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    NetworkDevice,
    DeviceStack,
    Server,
    Vm,
    CloudResource,
    Pc,
    Circuit,
    Certificate,
    Domain,
}

impl Kind {
    pub(crate) const ALL: [Kind; 9] = [
        Kind::NetworkDevice,
        Kind::DeviceStack,
        Kind::Server,
        Kind::Vm,
        Kind::CloudResource,
        Kind::Pc,
        Kind::Circuit,
        Kind::Certificate,
        Kind::Domain,
    ];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Kind::NetworkDevice => "network_device",
            Kind::DeviceStack => "device_stack",
            Kind::Server => "server",
            Kind::Vm => "vm",
            Kind::CloudResource => "cloud_resource",
            Kind::Pc => "pc",
            Kind::Circuit => "circuit",
            Kind::Certificate => "certificate",
            Kind::Domain => "domain",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The table holding this kind's ledger-only fields, if it has any. A kind whose every field
    /// is observed (a VM, a PC) has none. Cloud resources get theirs in phase B.
    pub(crate) const fn detail_table(self) -> Option<&'static str> {
        match self {
            Kind::NetworkDevice => Some("network_devices"),
            Kind::DeviceStack => Some("device_stacks"),
            Kind::Server => Some("servers"),
            Kind::Circuit => Some("circuits"),
            Kind::Certificate => Some("certificates"),
            Kind::Domain => Some("domains"),
            Kind::Vm | Kind::CloudResource | Kind::Pc => None,
        }
    }
}

/// Where a CI is in its life. A retired CI is kept, never deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Lifecycle {
    Planned,
    Active,
    Spare,
    Retired,
}

impl Lifecycle {
    pub(crate) const ALL: [Lifecycle; 4] = [
        Lifecycle::Planned,
        Lifecycle::Active,
        Lifecycle::Spare,
        Lifecycle::Retired,
    ];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Lifecycle::Planned => "planned",
            Lifecycle::Active => "active",
            Lifecycle::Spare => "spare",
            Lifecycle::Retired => "retired",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Lifecycle> {
        Lifecycle::ALL.into_iter().find(|l| l.as_str() == s)
    }
}

/// Whether a person has looked at a CI. Matching creates `Unclassified` ones; a CI a person
/// entered is `Confirmed` from the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Review {
    Confirmed,
    Unclassified,
}

impl Review {
    #[cfg(test)]
    pub(crate) const ALL: [Review; 2] = [Review::Confirmed, Review::Unclassified];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Review::Confirmed => "confirmed",
            Review::Unclassified => "unclassified",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_and_lifecycle_round_trips_through_its_text() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.as_str()), Some(k));
            // The serde name and the database text are the same string.
            assert_eq!(serde_json::to_value(k).unwrap(), k.as_str());
        }
        for l in Lifecycle::ALL {
            assert_eq!(Lifecycle::parse(l.as_str()), Some(l));
            assert_eq!(serde_json::to_value(l).unwrap(), l.as_str());
        }
        for r in Review::ALL {
            assert_eq!(serde_json::to_value(r).unwrap(), r.as_str());
        }
        assert_eq!(Kind::parse("interface"), None);
        assert_eq!(Lifecycle::parse("Active"), None);
    }
}
