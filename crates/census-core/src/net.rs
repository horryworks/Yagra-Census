// SPDX-License-Identifier: AGPL-3.0-only
//! Reading prefixes and addresses as people and sources write them (ADR-019). Both IPv4 and IPv6.

use std::net::IpAddr;

/// How many bits an address of this family has.
pub(crate) const fn bits(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(_) => 32,
        IpAddr::V6(_) => 128,
    }
}

/// `addr` with every bit past `len` cleared.
fn network(addr: IpAddr, len: u8) -> IpAddr {
    match addr {
        IpAddr::V4(a) => {
            let mask = if len == 0 {
                0
            } else {
                u32::MAX << (32 - u32::from(len))
            };
            IpAddr::V4((u32::from(a) & mask).into())
        }
        IpAddr::V6(a) => {
            let mask = if len == 0 {
                0
            } else {
                u128::MAX << (128 - u32::from(len))
            };
            IpAddr::V6((u128::from(a) & mask).into())
        }
    }
}

/// Whether both addresses are in the same `/len` network of one family.
pub(crate) fn same_network(a: IpAddr, b: IpAddr, len: u8) -> bool {
    bits(a) == bits(b) && network(a, len) == network(b, len)
}

/// A prefix such as `192.0.2.0/24` or `2001:db8::/32`, in the form PostgreSQL prints it. `None`
/// for anything else, a prefix with host bits set (`192.0.2.1/24`) included: that is an address,
/// and taking it as its network would hide a typing mistake.
pub(crate) fn parse_cidr(raw: &str) -> Option<String> {
    let (addr, len) = raw.trim().split_once('/')?;
    let addr: IpAddr = addr.parse().ok()?;
    let len: u8 = len.parse().ok()?;
    if len > bits(addr) || network(addr, len) != addr {
        return None;
    }
    Some(format!("{addr}/{len}"))
}

/// An address with an optional prefix length (`192.0.2.10` or `192.0.2.10/24`). Without one, the
/// length is the whole address (`/32`, `/128`).
pub(crate) fn parse_address(raw: &str) -> Option<(IpAddr, u8)> {
    let raw = raw.trim();
    let (addr, len) = match raw.split_once('/') {
        Some((a, l)) => (a.parse::<IpAddr>().ok()?, Some(l.parse::<u8>().ok()?)),
        None => (raw.parse::<IpAddr>().ok()?, None),
    };
    let len = len.unwrap_or(bits(addr));
    (len <= bits(addr)).then_some((addr, len))
}

/// What counts as one client when the server's room is shared out. One IPv6 customer has a whole
/// /64 to take addresses from, so that is one client.
pub(crate) fn client_key(address: &str) -> String {
    match address.parse::<IpAddr>() {
        Ok(ip @ IpAddr::V6(_)) => format!("{}/64", network(ip, 64)),
        _ => address.to_owned(),
    }
}

/// The reverse proxies in front of Census, as addresses and ranges (`CENSUS_TRUSTED_PROXIES`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct TrustedProxies(Vec<(IpAddr, u8)>);

impl TrustedProxies {
    /// A comma-separated list; the entry at fault if one is neither an address nor a range.
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        raw.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| parse_address(s).ok_or_else(|| s.to_owned()))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub(crate) fn contains(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|(net, len)| same_network(*net, ip, *len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_is_a_network_of_its_family() {
        assert_eq!(
            parse_cidr(" 192.0.2.0/24 ").as_deref(),
            Some("192.0.2.0/24")
        );
        assert_eq!(
            parse_cidr("2001:db8::/32").as_deref(),
            Some("2001:db8::/32")
        );
        assert_eq!(parse_cidr("0.0.0.0/0").as_deref(), Some("0.0.0.0/0"));
        assert_eq!(parse_cidr("192.0.2.1/24"), None);
        assert_eq!(parse_cidr("192.0.2.0/33"), None);
        assert_eq!(parse_cidr("192.0.2.0"), None);
        assert_eq!(parse_cidr("2001:db8::1/32"), None);
    }

    #[test]
    fn an_address_takes_its_length_or_the_whole_address() {
        assert_eq!(
            parse_address("192.0.2.10/24"),
            Some(("192.0.2.10".parse().unwrap(), 24))
        );
        assert_eq!(
            parse_address("192.0.2.10"),
            Some(("192.0.2.10".parse().unwrap(), 32))
        );
        assert_eq!(
            parse_address("2001:db8::10"),
            Some(("2001:db8::10".parse().unwrap(), 128))
        );
        assert_eq!(parse_address("192.0.2.10/40"), None);
        assert_eq!(parse_address("sw-01"), None);
    }
}
