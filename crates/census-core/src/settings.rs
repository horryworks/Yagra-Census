// SPDX-License-Identifier: AGPL-3.0-only
//! The deployment's settings (ADR-022): one JSON document per group in the `settings` table,
//! read with its defaults filled in. A group nobody has saved yet is its defaults.
//!
//! Every value here is a ledger value set by people; no observation writes a setting.

use std::collections::BTreeMap;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::auth::oidc::RoleMapping;
use crate::auth::Role;
use crate::domain::Kind;

/// A settings group: its key in the table and its defaults.
pub(crate) trait Group: Serialize + DeserializeOwned + Default {
    const KEY: &'static str;
}

// --- Authentication ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AuthSettings {
    /// Local passwords. The first admin is local, so this stays on until SSO works.
    pub(crate) local_enabled: bool,
    /// A session ends after this many hours without a request.
    pub(crate) idle_hours: u32,
    pub(crate) oidc: OidcSettings,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            local_enabled: true,
            idle_hours: 8,
            oidc: OidcSettings::default(),
        }
    }
}

impl Group for AuthSettings {
    const KEY: &'static str = "authentication";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct OidcSettings {
    pub(crate) enabled: bool,
    pub(crate) issuer: String,
    pub(crate) client_id: String,
    /// Never sent to a client (`has_client_secret` is). Plain text for now, as source tokens are
    /// (ADR-017); encrypted with them later.
    pub(crate) client_secret: String,
    pub(crate) redirect_uri: String,
    pub(crate) scopes: String,
    pub(crate) groups_claim: String,
    pub(crate) role_map: Vec<RoleMapping>,
    /// The role of someone in no mapped group; `None` keeps them out.
    pub(crate) default_role: Option<Role>,
}

impl Default for OidcSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            issuer: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            redirect_uri: String::new(),
            scopes: "openid profile email groups".to_owned(),
            groups_claim: "groups".to_owned(),
            role_map: Vec::new(),
            default_role: Some(Role::Viewer),
        }
    }
}

impl OidcSettings {
    /// Whether a sign-in can be attempted: switched on and every needed field filled.
    pub(crate) fn usable(&self) -> bool {
        self.enabled
            && !self.issuer.is_empty()
            && !self.client_id.is_empty()
            && !self.redirect_uri.is_empty()
    }

    pub(crate) fn provider(&self, outbound: OutboundSettings) -> crate::auth::oidc::Provider {
        crate::auth::oidc::Provider {
            issuer: self.issuer.clone(),
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            redirect_uri: self.redirect_uri.clone(),
            scopes: self.scopes.split_whitespace().map(str::to_owned).collect(),
            groups_claim: self.groups_claim.clone(),
            role_map: self.role_map.clone(),
            default_role: self.default_role,
            outbound,
        }
    }
}

// --- Intake defaults ---

/// The kinds a source observes, so the ones that can stop being seen.
pub(crate) const OBSERVED_KINDS: [Kind; 7] = [
    Kind::NetworkDevice,
    Kind::DeviceStack,
    Kind::Server,
    Kind::Vm,
    Kind::CloudResource,
    Kind::Pc,
    Kind::Hostname,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct IntakeSettings {
    /// Days a CI may go unseen by every source before it is put up as a retire candidate, per kind.
    pub(crate) retire_days: BTreeMap<String, u32>,
    /// Days after which an observed value is shown as stale.
    pub(crate) stale_days: u32,
}

impl Default for IntakeSettings {
    fn default() -> Self {
        let days = |k: Kind| match k {
            Kind::NetworkDevice | Kind::DeviceStack => 30,
            Kind::Server => 14,
            Kind::Vm => 3,
            Kind::CloudResource => 1,
            Kind::Hostname => 7,
            Kind::Pc | Kind::Circuit | Kind::Certificate | Kind::Domain => 60,
        };
        Self {
            retire_days: OBSERVED_KINDS
                .iter()
                .map(|k| (k.as_str().to_owned(), days(*k)))
                .collect(),
            stale_days: 7,
        }
    }
}

impl IntakeSettings {
    pub(crate) fn retire_days_for(&self, kind: Kind) -> Option<u32> {
        if !OBSERVED_KINDS.contains(&kind) {
            return None;
        }
        self.retire_days
            .get(kind.as_str())
            .copied()
            .or_else(|| Self::default().retire_days.get(kind.as_str()).copied())
    }
}

impl Group for IntakeSettings {
    const KEY: &'static str = "intake";
}

// --- Outbound connections ---

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct OutboundSettings {
    /// No source is read and no release list fetched while this is on, by schedule or by hand.
    pub(crate) sources_paused: bool,
    /// The proxy for outbound HTTPS; empty = the process's HTTP(S)_PROXY, if any.
    pub(crate) proxy: String,
    /// Hosts and ranges reached without the proxy (NO_PROXY's form).
    pub(crate) no_proxy: String,
}

impl Group for OutboundSettings {
    const KEY: &'static str = "outbound";
}

impl OutboundSettings {
    /// Points an HTTP client at the configured proxy. With none set, the client keeps
    /// reqwest's default: HTTP(S)_PROXY and NO_PROXY from the environment.
    pub(crate) fn apply(&self, builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
        if self.proxy.is_empty() {
            return builder;
        }
        match reqwest::Proxy::all(&self.proxy) {
            Ok(p) => builder
                .no_proxy()
                .proxy(p.no_proxy(reqwest::NoProxy::from_string(&self.no_proxy))),
            // Checked when saved; one that no longer parses falls back to the environment.
            Err(_) => builder,
        }
    }
}

// --- Upgrade ---

/// ADR-025: a person can switch upgrading off and on, within what the host set up.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub(crate) struct UpgradeSettings {
    pub(crate) enabled: bool,
    /// Ask the registry for new releases once a day. Off until someone wants it: every outbound
    /// connection is opt-in.
    pub(crate) daily_check: bool,
}

impl Default for UpgradeSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            daily_check: false,
        }
    }
}

impl Group for UpgradeSettings {
    const KEY: &'static str = "upgrade";
}

/// The upgrade switch, read closed: a stored value that no longer reads is "off", where `load`
/// would fall back to the default and quietly switch it on again.
pub(crate) async fn load_upgrade(pool: &PgPool) -> Result<UpgradeSettings, sqlx::Error> {
    let v: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
            .bind(UpgradeSettings::KEY)
            .fetch_optional(pool)
            .await?;
    Ok(match v {
        None => UpgradeSettings::default(),
        Some(v) => serde_json::from_value(v).unwrap_or(UpgradeSettings {
            enabled: false,
            daily_check: false,
        }),
    })
}

// --- Reading and writing ---

/// The group's current value; its defaults where nobody saved one, or where the stored one
/// no longer reads (a field renamed in a later release).
pub(crate) async fn load<G: Group>(pool: &PgPool) -> Result<G, sqlx::Error> {
    let v: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
            .bind(G::KEY)
            .fetch_optional(pool)
            .await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

/// Saves the group and returns the row's id (for the audit entry).
pub(crate) async fn save<G: Group>(
    tx: &mut Transaction<'_, Postgres>,
    value: &G,
) -> Result<Uuid, sqlx::Error> {
    let v = serde_json::to_value(value).unwrap_or(serde_json::Value::Null);
    sqlx::query_scalar(
        "INSERT INTO settings (key, id, value) VALUES ($1, $2, $3) \
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now() \
         RETURNING id",
    )
    .bind(G::KEY)
    .bind(Uuid::now_v7())
    .bind(v)
    .fetch_one(&mut **tx)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partly_stored_group_keeps_its_other_defaults() {
        let s: IntakeSettings =
            serde_json::from_value(serde_json::json!({"stale_days": 3})).unwrap();
        assert_eq!(s.stale_days, 3);
        assert_eq!(s.retire_days_for(Kind::Vm), Some(3));
        assert_eq!(s.retire_days_for(Kind::Circuit), None);
        let a: AuthSettings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(a.local_enabled);
        assert_eq!(a.oidc.default_role, Some(Role::Viewer));
        assert!(!a.oidc.usable());
    }
}
