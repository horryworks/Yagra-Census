// SPDX-License-Identifier: AGPL-3.0-only
//! The ledger's vocabulary (ADR-005). Each enum here is canonical; the CHECK constraints in
//! `migrations/` copy it, and a database test inserts every value to keep the two in step.

pub(crate) mod authority;

use serde::{Deserialize, Serialize};

/// What a configuration item is. A kind with ledger-only fields has a table of its own.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    utoipa::ToSchema,
    schemars::JsonSchema,
)]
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
    /// A registered domain name (`example.com`): it has a registrar and an expiry date.
    Domain,
    /// A host name published on the internet (`www.example.com`), as a WAF or CDN sees it.
    Hostname,
}

impl Kind {
    pub(crate) const ALL: [Kind; 10] = [
        Kind::NetworkDevice,
        Kind::DeviceStack,
        Kind::Server,
        Kind::Vm,
        Kind::CloudResource,
        Kind::Pc,
        Kind::Circuit,
        Kind::Certificate,
        Kind::Domain,
        Kind::Hostname,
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
            Kind::Hostname => "hostname",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The table holding this kind's ledger-only fields, if it has any. A kind whose every field
    /// is observed (a VM, a PC, a cloud resource) has none.
    pub(crate) const fn detail_table(self) -> Option<&'static str> {
        match self {
            Kind::NetworkDevice => Some("network_devices"),
            Kind::DeviceStack => Some("device_stacks"),
            Kind::Server => Some("servers"),
            Kind::Circuit => Some("circuits"),
            Kind::Certificate => Some("certificates"),
            Kind::Domain => Some("domains"),
            Kind::Vm | Kind::CloudResource | Kind::Pc | Kind::Hostname => None,
        }
    }
}

/// Where a CI is in its life. A retired CI is kept, never deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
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

/// A status: a closed list of words the database's CHECK copies (migration 0011, ADR-019).
macro_rules! status_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub(crate) enum $name {
            $($variant),+
        }

        impl $name {
            // Not every vocabulary is parsed or listed outside the tests yet (a source may only
            // write it); the tests use both to keep the database's CHECK in step.
            #[allow(dead_code)]
            pub(crate) const ALL: &'static [$name] = &[$($name::$variant),+];

            pub(crate) const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            #[allow(dead_code)]
            pub(crate) fn parse(s: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|v| v.as_str() == s)
            }
        }
    };
}

status_enum! {
    /// Whether a site is in use.
    PlaceStatus { Planned => "planned", Active => "active", Retired => "retired" }
}

status_enum! {
    /// What a prefix is for: a container holds other prefixes; the rest hold addresses.
    PrefixStatus {
        Container => "container",
        Active => "active",
        Reserved => "reserved",
        Deprecated => "deprecated",
    }
}

status_enum! {
    /// How an address is used. `dhcp` and `slaac` are handed out by the network itself.
    AddressStatus {
        Active => "active",
        Reserved => "reserved",
        Deprecated => "deprecated",
        Dhcp => "dhcp",
        Slaac => "slaac",
    }
}

status_enum! {
    /// What a contract is for (ADR-021).
    ContractKind {
        License => "license",
        Subscription => "subscription",
        Maintenance => "maintenance",
        Support => "support",
        Circuit => "circuit",
        Certificate => "certificate",
        Domain => "domain",
    }
}

status_enum! {
    /// What is to happen at renewal: not looked at yet, being weighed, or decided.
    Decision {
        Undecided => "undecided",
        Considering => "considering",
        Renew => "renew",
        Reduce => "reduce",
        Cancel => "cancel",
    }
}

status_enum! {
    /// Whom an entitlement is given to; a pool is given to nobody in particular.
    BindsTo { Person => "person", Ci => "ci", Pool => "pool" }
}

status_enum! {
    /// What an entitlement is counted on.
    Metric {
        Users => "users",
        Devices => "devices",
        Cores => "cores",
        Sockets => "sockets",
        Vms => "vms",
        Concurrent => "concurrent",
        Capacity => "capacity",
        Flat => "flat",
    }
}

status_enum! {
    /// Which public cloud a cloud resource is in (ADR-024).
    CloudProvider { Aws => "aws", Gcp => "gcp", Azure => "azure", Huawei => "huawei" }
}

status_enum! {
    /// Whether a WAF protects a published host name (ADR-026). `NoMatchTarget`: a WAF
    /// configuration names it, but nothing sends its traffic to a policy.
    Protection {
        Protected => "protected",
        NoMatchTarget => "no_match_target",
        Unprotected => "unprotected",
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
        for s in PlaceStatus::ALL {
            assert_eq!(PlaceStatus::parse(s.as_str()), Some(*s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in PrefixStatus::ALL {
            assert_eq!(PrefixStatus::parse(s.as_str()), Some(*s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in ContractKind::ALL {
            assert_eq!(ContractKind::parse(s.as_str()), Some(*s));
        }
        for s in Decision::ALL {
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in BindsTo::ALL {
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in Metric::ALL {
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in AddressStatus::ALL {
            assert_eq!(AddressStatus::parse(s.as_str()), Some(*s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in CloudProvider::ALL {
            assert_eq!(CloudProvider::parse(s.as_str()), Some(*s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        assert_eq!(Kind::parse("interface"), None);
        assert_eq!(Lifecycle::parse("Active"), None);
    }
}
