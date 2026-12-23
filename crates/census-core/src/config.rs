// SPDX-License-Identifier: AGPL-3.0-only
//! Process configuration, read once from the environment at start-up.
//!
//! The parsing takes a lookup function rather than reading `std::env` itself, so tests can feed
//! it values without touching the process environment (which parallel tests would share).

use std::net::SocketAddr;

use anyhow::Context;

use crate::net::TrustedProxies;

/// The API listens here unless `CENSUS_API_ADDR` says otherwise. 8180 keeps clear of Yagra's
/// 8080/8090 so both cores can run on one development machine.
pub(crate) const DEFAULT_API_ADDR: &str = "0.0.0.0:8180";
const DEFAULT_PG_MAX_CONNECTIONS: u32 = 10;

pub(crate) struct Config {
    pub(crate) database_url: String,
    pub(crate) api_addr: SocketAddr,
    pub(crate) pg_max_connections: u32,
    /// Whether `/mcp` is served (`CENSUS_ENABLE_MCP`, on unless it says otherwise; ADR-029).
    pub(crate) enable_mcp: bool,
    /// The reverse proxies whose word on the client's address is taken (`CENSUS_TRUSTED_PROXIES`).
    pub(crate) trusted_proxies: TrustedProxies,
    /// The `Host` values `/mcp` answers to (`CENSUS_MCP_ALLOWED_HOSTS`); empty is any.
    pub(crate) mcp_allowed_hosts: Vec<String>,
}

/// Read a variable from the process environment; unset and non-UTF-8 both count as absent.
fn from_process(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The API address alone. The healthcheck needs it without a database URL.
pub(crate) fn api_addr_from_env() -> anyhow::Result<SocketAddr> {
    api_addr_from(from_process)
}

fn api_addr_from(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<SocketAddr> {
    get("CENSUS_API_ADDR")
        .unwrap_or_else(|| DEFAULT_API_ADDR.to_owned())
        .parse()
        .context("CENSUS_API_ADDR is not a socket address")
}

impl Config {
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        Self::from_lookup(from_process)
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let database_url = get("CENSUS_DATABASE_URL").context("CENSUS_DATABASE_URL is not set")?;
        let api_addr = api_addr_from(&get)?;
        let pg_max_connections = match get("CENSUS_PG_MAX_CONNECTIONS") {
            Some(v) => v
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .context("CENSUS_PG_MAX_CONNECTIONS must be a whole number of at least 1")?,
            None => DEFAULT_PG_MAX_CONNECTIONS,
        };
        // Compose passes an unset variable as an empty one.
        let enable_mcp = match get("CENSUS_ENABLE_MCP").as_deref().map(str::trim) {
            None | Some("" | "true" | "1") => true,
            Some("false" | "0") => false,
            Some(_) => anyhow::bail!("CENSUS_ENABLE_MCP must be true or false"),
        };
        let mcp_allowed_hosts = get("CENSUS_MCP_ALLOWED_HOSTS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(str::to_owned)
            .collect();
        let trusted_proxies = get("CENSUS_TRUSTED_PROXIES").unwrap_or_default();
        let trusted_proxies = TrustedProxies::parse(&trusted_proxies).map_err(|bad| {
            anyhow::anyhow!("CENSUS_TRUSTED_PROXIES: {bad:?} is not an address or a range")
        })?;
        Ok(Self {
            database_url,
            api_addr,
            pg_max_connections,
            enable_mcp,
            mcp_allowed_hosts,
            trusted_proxies,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    const DB: (&str, &str) = ("CENSUS_DATABASE_URL", "postgres://u:p@db:5432/census");

    #[test]
    fn only_the_database_url_is_required_and_the_rest_default() {
        let cfg = Config::from_lookup(lookup(&[DB])).unwrap();
        assert_eq!(cfg.database_url, DB.1);
        assert_eq!(cfg.api_addr, DEFAULT_API_ADDR.parse().unwrap());
        assert_eq!(cfg.pg_max_connections, DEFAULT_PG_MAX_CONNECTIONS);
    }

    #[test]
    fn a_missing_database_url_is_refused_by_name() {
        let err = Config::from_lookup(lookup(&[])).err().unwrap();
        assert!(err.to_string().contains("CENSUS_DATABASE_URL"), "{err}");
    }

    #[test]
    fn explicit_values_are_taken_and_ipv6_works() {
        let cfg = Config::from_lookup(lookup(&[
            DB,
            ("CENSUS_API_ADDR", "[::]:9000"),
            ("CENSUS_PG_MAX_CONNECTIONS", "3"),
        ]))
        .unwrap();
        assert_eq!(cfg.api_addr, "[::]:9000".parse().unwrap());
        assert_eq!(cfg.pg_max_connections, 3);
    }

    #[test]
    fn mcp_is_on_unless_switched_off_and_a_typo_is_refused() {
        let on = |v: &str| Config::from_lookup(lookup(&[DB, ("CENSUS_ENABLE_MCP", v)]));
        assert!(Config::from_lookup(lookup(&[DB])).unwrap().enable_mcp);
        assert!(on("").unwrap().enable_mcp);
        assert!(!on("false").unwrap().enable_mcp);
        assert!(on("off").is_err());
        let hosts = Config::from_lookup(lookup(&[
            DB,
            (
                "CENSUS_MCP_ALLOWED_HOSTS",
                "census.example.com, 192.0.2.10:8280,",
            ),
        ]))
        .unwrap()
        .mcp_allowed_hosts;
        assert_eq!(hosts, ["census.example.com", "192.0.2.10:8280"]);
    }

    #[test]
    fn trusted_proxies_are_none_by_default_and_a_typo_is_refused() {
        let given = |v: &str| Config::from_lookup(lookup(&[DB, ("CENSUS_TRUSTED_PROXIES", v)]));
        let none = TrustedProxies::default();
        assert_eq!(
            Config::from_lookup(lookup(&[DB])).unwrap().trusted_proxies,
            none
        );
        assert_eq!(given("").unwrap().trusted_proxies, none);
        let some = given("192.0.2.10, 2001:db8::/32,").unwrap().trusted_proxies;
        assert!(some.contains("192.0.2.10".parse().unwrap()));
        assert!(!some.contains("192.0.2.11".parse().unwrap()));
        assert!(some.contains("2001:db8::7".parse().unwrap()));
        let err = given("192.0.2.10, proxy.example.com").err().unwrap();
        assert!(err.to_string().contains("proxy.example.com"), "{err}");
    }

    #[test]
    fn a_malformed_address_is_refused_by_name() {
        let err = Config::from_lookup(lookup(&[DB, ("CENSUS_API_ADDR", "localhost")]))
            .err()
            .unwrap();
        assert!(err.to_string().contains("CENSUS_API_ADDR"), "{err}");
    }

    #[test]
    fn a_pool_size_that_is_not_a_positive_number_is_refused() {
        for bad in ["0", "-1", "ten", ""] {
            let err = Config::from_lookup(lookup(&[DB, ("CENSUS_PG_MAX_CONNECTIONS", bad)]))
                .err()
                .unwrap_or_else(|| panic!("{bad:?} was accepted"));
            assert!(
                err.to_string().contains("CENSUS_PG_MAX_CONNECTIONS"),
                "{bad:?}: {err}"
            );
        }
    }
}
