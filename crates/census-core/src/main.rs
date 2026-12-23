// SPDX-License-Identifier: AGPL-3.0-only
//! Yagra Census core. `main` is start-up only: read the config, open the database, apply the
//! migrations, serve the API until a shutdown signal arrives. `census-core healthcheck` probes a
//! running core instead (the container HEALTHCHECK), and `census-core migrations` prints the
//! embedded migrations as JSON with no database (ADR-025, for planning an upgrade).

mod api;
mod auth;
mod config;
mod domain;
mod geo;
mod healthcheck;
mod intake;
mod mcp;
mod migrate;
mod net;
mod settings;
mod upgrade;
mod upgrade_run;

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        std::process::exit(healthcheck::run(config::api_addr_from_env()?));
    }
    if std::env::args().nth(1).as_deref() == Some("migrations") {
        return migrate::print_embedded();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cfg = config::Config::from_env()?;

    let pool = PgPoolOptions::new()
        .max_connections(cfg.pg_max_connections)
        .connect(&cfg.database_url)
        .await
        .context("connecting to PostgreSQL (CENSUS_DATABASE_URL)")?;
    migrate::run(&pool).await.context("applying migrations")?;

    auth::ensure_first_admin(&pool)
        .await
        .context("creating the first account")?;
    tokio::spawn(intake::schedule(pool.clone()));
    let upgrade = std::sync::Arc::new(upgrade::Host::from_env());
    tokio::spawn(upgrade::schedule(pool.clone(), upgrade.clone()));
    tokio::spawn(upgrade_run::record_results(pool.clone(), upgrade.clone()));
    let state = api::AppState::new(pool)
        .with_upgrade(upgrade)
        .with_trusted_proxies(cfg.trusted_proxies);
    let mut app = api::router(state.clone());
    if cfg.enable_mcp {
        app = app.merge(mcp::router(state, cfg.mcp_allowed_hosts));
    }
    let listener = tokio::net::TcpListener::bind(cfg.api_addr)
        .await
        .with_context(|| format!("binding {}", cfg.api_addr))?;
    tracing::info!(addr = %cfg.api_addr, mcp = cfg.enable_mcp, version = env!("CARGO_PKG_VERSION"), "census-core listening");
    // The peer address feeds the sign-in throttle when no proxy names the client.
    let app = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
