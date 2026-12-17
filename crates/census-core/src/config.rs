// SPDX-License-Identifier: AGPL-3.0-only
//! Process configuration, read once from the environment at start-up.

use std::net::SocketAddr;

use anyhow::Context;

/// The API listens here unless `CENSUS_API_ADDR` says otherwise. 8180 keeps clear of Yagra's
/// 8080/8090 so both cores can run on one development machine.
pub(crate) const DEFAULT_API_ADDR: &str = "0.0.0.0:8180";
const DEFAULT_PG_MAX_CONNECTIONS: u32 = 10;

pub(crate) struct Config {
    pub(crate) database_url: String,
    pub(crate) api_addr: SocketAddr,
    pub(crate) pg_max_connections: u32,
}

/// The API address alone. The healthcheck needs it without a database URL.
pub(crate) fn api_addr_from_env() -> anyhow::Result<SocketAddr> {
    std::env::var("CENSUS_API_ADDR")
        .unwrap_or_else(|_| DEFAULT_API_ADDR.to_owned())
        .parse()
        .context("CENSUS_API_ADDR is not a socket address")
}

impl Config {
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let database_url =
            std::env::var("CENSUS_DATABASE_URL").context("CENSUS_DATABASE_URL is not set")?;
        let api_addr = api_addr_from_env()?;
        let pg_max_connections = match std::env::var("CENSUS_PG_MAX_CONNECTIONS") {
            Ok(v) => v
                .parse()
                .context("CENSUS_PG_MAX_CONNECTIONS is not a number")?,
            Err(_) => DEFAULT_PG_MAX_CONNECTIONS,
        };
        Ok(Self {
            database_url,
            api_addr,
            pg_max_connections,
        })
    }
}
