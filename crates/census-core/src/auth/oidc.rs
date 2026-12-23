// SPDX-License-Identifier: AGPL-3.0-only
//! Sign-in through the organisation's IdP: OIDC authorization code with PKCE (ADR-022, the shape
//! of Yagra's `yagra-auth/src/oidc.rs`). The browser is sent to the IdP; the IdP sends it back to
//! the WebUI with `code` and `state`, which the WebUI posts to `/session/oidc/callback`.
//!
//! The state, nonce and PKCE verifier stay in memory for ten minutes and are used once. HTTP
//! redirects are not followed (openidconnect asks for that, against SSRF through a redirect).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use openidconnect::core::{
    CoreAuthDisplay, CoreAuthPrompt, CoreErrorResponseType, CoreGenderClaim, CoreJsonWebKey,
    CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm, CoreProviderMetadata,
    CoreResponseType, CoreRevocableToken, CoreRevocationErrorResponse,
    CoreTokenIntrospectionResponse, CoreTokenType,
};
use openidconnect::{
    AdditionalClaims, AuthenticationFlow, AuthorizationCode, ClaimsVerificationError, Client,
    ClientId, ClientSecret, CsrfToken, DiscoveryError, EmptyExtraTokenFields, EndpointNotSet,
    IdTokenFields, IssuerUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope,
    StandardErrorResponse, StandardTokenResponse,
};
use serde::{Deserialize, Serialize};

use super::Role;

const FLIGHT_TTL: Duration = Duration::from_secs(600);
/// The most sign-ins under way at once. Anyone can begin one, so the address with the most makes
/// room, its oldest first: a flood from one machine ends only its own (ADR-030).
const MAX_FLIGHTS: usize = 10_000;
/// How long the IdP's own description (its endpoints and keys) is reused, and how long a failure
/// to read it is, so that beginning sign-ins does not turn into a stream of requests to the IdP.
const METADATA_TTL: Duration = Duration::from_secs(300);
const FAILURE_TTL: Duration = Duration::from_secs(10);

/// The non-standard claims of an ID token, so the configured groups claim survives.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub(crate) struct GroupsClaims {
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}
impl AdditionalClaims for GroupsClaims {}

impl GroupsClaims {
    fn groups(&self, claim: &str) -> Vec<String> {
        match self.extra.get(claim) {
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            Some(serde_json::Value::String(s)) => vec![s.clone()],
            _ => Vec::new(),
        }
    }

    /// The groups exist but were left out of the token (Entra's `hasgroups`, or a distributed
    /// claim): falling back to the default role would be a guess, so the sign-in is refused.
    fn groups_left_out(&self, claim: &str) -> bool {
        if matches!(
            self.extra.get(claim),
            Some(serde_json::Value::Array(_) | serde_json::Value::String(_))
        ) {
            return false;
        }
        let named = self
            .extra
            .get("_claim_names")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|n| n.contains_key(claim));
        let has_groups = claim == "groups"
            && self
                .extra
                .get("hasgroups")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
        named || has_groups
    }
}

type GroupsIdTokenFields = IdTokenFields<
    GroupsClaims,
    EmptyExtraTokenFields,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm,
>;
type GroupsTokenResponse = StandardTokenResponse<GroupsIdTokenFields, CoreTokenType>;
type GroupsClient<
    HasAuthUrl = EndpointNotSet,
    HasDeviceAuthUrl = EndpointNotSet,
    HasIntrospectionUrl = EndpointNotSet,
    HasRevocationUrl = EndpointNotSet,
    HasTokenUrl = EndpointNotSet,
    HasUserInfoUrl = EndpointNotSet,
> = Client<
    GroupsClaims,
    CoreAuthDisplay,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJsonWebKey,
    CoreAuthPrompt,
    StandardErrorResponse<CoreErrorResponseType>,
    GroupsTokenResponse,
    CoreTokenIntrospectionResponse,
    CoreRevocableToken,
    CoreRevocationErrorResponse,
    HasAuthUrl,
    HasDeviceAuthUrl,
    HasIntrospectionUrl,
    HasRevocationUrl,
    HasTokenUrl,
    HasUserInfoUrl,
>;

/// One IdP group and the role it gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RoleMapping {
    pub(crate) group: String,
    pub(crate) role: Role,
}

/// What a sign-in needs from the Authentication settings.
#[derive(Debug, Clone)]
pub(crate) struct Provider {
    pub(crate) issuer: String,
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) redirect_uri: String,
    pub(crate) scopes: Vec<String>,
    pub(crate) groups_claim: String,
    pub(crate) role_map: Vec<RoleMapping>,
    /// The role of someone in no mapped group; `None` keeps them out.
    pub(crate) default_role: Option<Role>,
    /// The proxy every outbound connection takes (Settings › Outbound connections).
    pub(crate) outbound: crate::settings::OutboundSettings,
}

/// The strongest role among the groups, else the default.
pub(crate) fn resolve_role(
    groups: &[String],
    map: &[RoleMapping],
    default_role: Option<Role>,
) -> Option<Role> {
    map.iter()
        .filter(|m| groups.contains(&m.group))
        .map(|m| m.role)
        .max()
        .or(default_role)
}

struct Pending {
    nonce: Nonce,
    verifier: PkceCodeVerifier,
    issuer: String,
    created: Instant,
    /// Who began it, as `net::client_key` has it.
    client: String,
}

/// The sign-ins between "sent to the IdP" and "came back".
#[derive(Default)]
pub(crate) struct Flights {
    inner: Mutex<HashMap<String, Pending>>,
    /// Held while the IdP is asked, so that only one request asks and the others use its answer.
    metadata: tokio::sync::Mutex<Option<Described>>,
}

/// What the IdP last said of itself, or why it did not.
struct Described {
    /// The issuer, and the proxy settings it was reached with.
    of: [String; 3],
    at: Instant,
    found: Result<CoreProviderMetadata, String>,
}

impl Flights {
    fn insert(&self, state: String, p: Pending) {
        let mut map = self.inner.lock().expect("oidc flights mutex");
        let now = Instant::now();
        map.retain(|_, v| now.duration_since(v.created) < FLIGHT_TTL);
        if map.len() >= MAX_FLIGHTS {
            make_room(&mut map);
        }
        map.insert(state, p);
    }

    /// The IdP's description, from memory when it is recent. `not_from` is one that turned out to
    /// be out of date (the IdP has changed its keys); it is read again unless someone already has.
    async fn metadata(
        &self,
        p: &Provider,
        not_from: Option<Instant>,
    ) -> anyhow::Result<(CoreProviderMetadata, Instant)> {
        let of = [
            p.issuer.clone(),
            p.outbound.proxy.clone(),
            p.outbound.no_proxy.clone(),
        ];
        let mut kept = self.metadata.lock().await;
        let usable = kept.as_ref().is_some_and(|d| {
            let ttl = if d.found.is_ok() {
                METADATA_TTL
            } else {
                FAILURE_TTL
            };
            d.of == of && d.at.elapsed() < ttl && Some(d.at) != not_from
        });
        if !usable {
            let found = discover(p).await.map_err(|e| format!("{e:#}"));
            *kept = Some(Described {
                of,
                at: Instant::now(),
                found,
            });
        }
        match kept.as_ref().map(|d| (&d.found, d.at)) {
            Some((Ok(m), at)) => Ok((m.clone(), at)),
            Some((Err(e), _)) => Err(anyhow::anyhow!("reading the IdP's description: {e}")),
            None => Err(anyhow::anyhow!("no description of the IdP")),
        }
    }

    fn take(&self, state: &str) -> Option<Pending> {
        let p = self
            .inner
            .lock()
            .expect("oidc flights mutex")
            .remove(state)?;
        (p.created.elapsed() < FLIGHT_TTL).then_some(p)
    }
}

/// Ends the oldest tenth of the sign-ins of the address that has the most.
fn make_room(map: &mut HashMap<String, Pending>) {
    let mut each: HashMap<&str, usize> = HashMap::new();
    for p in map.values() {
        *each.entry(&p.client).or_default() += 1;
    }
    let Some((most, n)) = each.into_iter().max_by_key(|(_, n)| *n) else {
        return;
    };
    let mut theirs: Vec<_> = map
        .iter()
        .filter(|(_, p)| p.client == most)
        .map(|(k, p)| (p.created, k.clone()))
        .collect();
    theirs.sort();
    for (_, k) in theirs.into_iter().take((n / 10).max(1)) {
        map.remove(&k);
    }
}

/// Who the IdP says signed in.
#[derive(Debug)]
pub(crate) struct Identity {
    pub(crate) issuer: String,
    pub(crate) subject: String,
    pub(crate) username: String,
    pub(crate) display_name: String,
    pub(crate) email: Option<String>,
    pub(crate) role: Role,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum OidcError {
    /// No group maps to a role and there is no default role.
    #[error("no role for this account")]
    NoRole,
    #[error("the IdP left the groups out of the token")]
    GroupsLeftOut,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

fn http_client(p: &Provider) -> anyhow::Result<reqwest::Client> {
    p.outbound
        .apply(reqwest::Client::builder())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| anyhow::anyhow!("building the OIDC client: {e}"))
}

async fn discover(p: &Provider) -> anyhow::Result<CoreProviderMetadata> {
    let http = &http_client(p)?;
    let found = CoreProviderMetadata::discover_async(IssuerUrl::new(p.issuer.clone())?, http).await;
    Ok(match found {
        // Some providers (Auth0 for one) end their issuer with a slash, which the settings leave
        // out. The names must match to the letter, so it is asked for by that name as well.
        Err(DiscoveryError::Validation(_)) if !p.issuer.ends_with('/') => {
            let slashed = IssuerUrl::new(format!("{}/", p.issuer))?;
            CoreProviderMetadata::discover_async(slashed, http).await?
        }
        other => other?,
    })
}

fn client_for(
    p: &Provider,
    metadata: CoreProviderMetadata,
) -> anyhow::Result<
    GroupsClient<
        openidconnect::EndpointSet,
        EndpointNotSet,
        EndpointNotSet,
        EndpointNotSet,
        openidconnect::EndpointMaybeSet,
        openidconnect::EndpointMaybeSet,
    >,
> {
    Ok(GroupsClient::from_provider_metadata(
        metadata,
        ClientId::new(p.client_id.clone()),
        Some(ClientSecret::new(p.client_secret.clone())),
    )
    .set_redirect_uri(RedirectUrl::new(p.redirect_uri.clone())?))
}

/// The IdP's sign-in URL for a new attempt.
pub(crate) async fn begin(
    p: &Provider,
    flights: &Flights,
    client_address: &str,
) -> anyhow::Result<String> {
    let client = client_for(p, flights.metadata(p, None).await?.0)?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let mut req = client
        .authorize_url(
            AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .set_pkce_challenge(challenge);
    for s in &p.scopes {
        req = req.add_scope(Scope::new(s.clone()));
    }
    let (url, state, nonce) = req.url();
    flights.insert(
        state.secret().clone(),
        Pending {
            nonce,
            verifier,
            issuer: p.issuer.clone(),
            created: Instant::now(),
            client: crate::net::client_key(client_address),
        },
    );
    Ok(url.to_string())
}

/// Finishes an attempt: checks `state`, trades `code` for an ID token (signature, issuer,
/// audience, expiry and nonce are checked by the crate) and decides the role.
pub(crate) async fn complete(
    p: &Provider,
    flights: &Flights,
    code: &str,
    state: &str,
) -> Result<Identity, OidcError> {
    let pending = flights
        .take(state)
        .ok_or_else(|| anyhow::anyhow!("unknown or expired sign-in state"))?;
    if pending.issuer != p.issuer {
        return Err(anyhow::anyhow!("the sign-in began with another issuer").into());
    }
    let http = http_client(p)?;
    let (metadata, read_at) = flights.metadata(p, None).await?;
    let client = client_for(p, metadata)?;
    let response = client
        .exchange_code(AuthorizationCode::new(code.to_owned()))
        .map_err(anyhow::Error::from)?
        .set_pkce_verifier(pending.verifier)
        .request_async(&http)
        .await
        .map_err(|e| anyhow::anyhow!("code exchange: {e}"))?;
    let id_token = response
        .extra_fields()
        .id_token()
        .ok_or_else(|| anyhow::anyhow!("the IdP returned no ID token"))?;
    let fresh;
    let claims = match id_token.claims(&client.id_token_verifier(), &pending.nonce) {
        // Signed with a key we do not know: the IdP may have changed its keys since we read them.
        Err(ClaimsVerificationError::SignatureVerification(_)) => {
            fresh = client_for(p, flights.metadata(p, Some(read_at)).await?.0)?;
            id_token.claims(&fresh.id_token_verifier(), &pending.nonce)
        }
        other => other,
    }
    .map_err(|e| anyhow::anyhow!("ID token: {e}"))?;
    let extra = claims.additional_claims();
    if extra.groups_left_out(&p.groups_claim) {
        return Err(OidcError::GroupsLeftOut);
    }
    let role = resolve_role(&extra.groups(&p.groups_claim), &p.role_map, p.default_role)
        .ok_or(OidcError::NoRole)?;
    let subject = claims.subject().as_str().to_owned();
    let email = claims.email().map(|e| e.as_str().to_owned());
    let username = claims
        .preferred_username()
        .map(|u| u.as_str().to_owned())
        .or_else(|| email.clone())
        .unwrap_or_else(|| subject.clone());
    let display_name = claims
        .name()
        .and_then(|n| n.get(None))
        .map(|n| n.as_str().to_owned())
        .unwrap_or_else(|| username.clone());
    Ok(Identity {
        issuer: p.issuer.clone(),
        subject,
        username,
        display_name,
        email,
        role,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn map() -> Vec<RoleMapping> {
        vec![
            RoleMapping {
                group: "it-staff".into(),
                role: Role::Editor,
            },
            RoleMapping {
                group: "census-admins".into(),
                role: Role::Admin,
            },
            RoleMapping {
                group: "finance".into(),
                role: Role::Finance,
            },
        ]
    }

    #[test]
    fn the_strongest_group_wins_and_no_group_takes_the_default() {
        let g = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            resolve_role(&g(&["finance", "census-admins"]), &map(), None),
            Some(Role::Admin)
        );
        assert_eq!(
            resolve_role(&g(&["finance", "it-staff"]), &map(), None),
            Some(Role::Editor)
        );
        assert_eq!(resolve_role(&g(&["sales"]), &map(), None), None);
        assert_eq!(
            resolve_role(&g(&[]), &map(), Some(Role::Viewer)),
            Some(Role::Viewer)
        );
    }

    /// A provider that calls itself `<its address><suffix>`; the address.
    async fn idp(suffix: &'static str) -> String {
        counted_idp(suffix).await.0
    }

    /// As `idp`, with how many times it has been asked to describe itself.
    async fn counted_idp(suffix: &'static str) -> (String, std::sync::Arc<AtomicUsize>) {
        let asked = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = asked.clone();
        use axum::{routing::get, Json, Router};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let doc = serde_json::json!({
            "issuer": format!("{base}{suffix}"),
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "jwks_uri": format!("{base}/jwks"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256"],
        });
        let app = Router::new()
            .route(
                "/.well-known/openid-configuration",
                get(move || async move {
                    seen.fetch_add(1, Ordering::SeqCst);
                    Json(doc)
                }),
            )
            .route(
                "/jwks",
                get(|| async { Json(serde_json::json!({"keys": []})) }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await });
        (base, asked)
    }

    fn provider(issuer: String) -> Provider {
        Provider {
            issuer,
            client_id: "census-web".into(),
            client_secret: "s3cret-value".into(),
            redirect_uri: "https://census.example.com/sign-in/callback".into(),
            scopes: vec!["openid".into()],
            groups_claim: "groups".into(),
            role_map: map(),
            default_role: None,
            outbound: crate::settings::OutboundSettings::default(),
        }
    }

    #[tokio::test]
    async fn many_sign_ins_ask_the_idp_once_until_its_keys_change() {
        let (base, asked) = counted_idp("").await;
        let (p, flights) = (provider(base), Flights::default());
        let (a, b, c) = tokio::join!(
            begin(&p, &flights, "192.0.2.7"),
            begin(&p, &flights, "192.0.2.7"),
            begin(&p, &flights, "192.0.2.7")
        );
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(flights.inner.lock().unwrap().len(), 3);
        // A description found out of date is read again, once however many find it so.
        let (_, read_at) = flights.metadata(&p, None).await.unwrap();
        for _ in 0..3 {
            flights.metadata(&p, Some(read_at)).await.unwrap();
        }
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // Another issuer is another description, and a failure is remembered too.
        let (other, asked) = counted_idp("/other").await;
        let p = provider(other);
        assert!(begin(&p, &flights, "192.0.2.7").await.is_err());
        let after_one = asked.load(Ordering::SeqCst);
        assert!(begin(&p, &flights, "192.0.2.7").await.is_err());
        assert_eq!(asked.load(Ordering::SeqCst), after_one);
    }

    #[test]
    fn a_flood_of_sign_ins_is_bounded_and_ends_only_its_own() {
        let flights = Flights::default();
        let add = |state: String, client: &str| {
            let p = Pending {
                nonce: Nonce::new("n".into()),
                verifier: PkceCodeVerifier::new("v".into()),
                issuer: String::new(),
                created: Instant::now(),
                client: client.into(),
            };
            flights.insert(state, p);
        };
        add("someone".into(), "192.0.2.7");
        for i in 0..=MAX_FLIGHTS {
            add(i.to_string(), "192.0.2.66");
        }
        assert!(flights.inner.lock().unwrap().len() <= MAX_FLIGHTS);
        assert!(flights.take(&MAX_FLIGHTS.to_string()).is_some());
        // The oldest of all, but not of the address that filled the room.
        assert!(flights.take("someone").is_some());
    }

    #[tokio::test]
    async fn an_issuer_that_ends_with_a_slash_is_found_and_another_name_is_not() {
        for (suffix, ok) in [("", true), ("/", true), ("/other", false)] {
            let p = provider(idp(suffix).await);
            let url = begin(&p, &Flights::default(), "192.0.2.7").await;
            assert_eq!(url.is_ok(), ok, "{suffix:?}: {url:?}");
        }
    }

    #[test]
    fn groups_left_out_of_the_token_are_told_apart_from_no_groups() {
        let c = |v: serde_json::Value| GroupsClaims {
            extra: serde_json::from_value(v).unwrap(),
        };
        assert!(c(serde_json::json!({"hasgroups": true})).groups_left_out("groups"));
        assert!(
            c(serde_json::json!({"_claim_names": {"groups": "src1"}})).groups_left_out("groups")
        );
        assert!(!c(serde_json::json!({"groups": []})).groups_left_out("groups"));
        assert!(!c(serde_json::json!({})).groups_left_out("groups"));
        assert!(!c(serde_json::json!({"hasgroups": true})).groups_left_out("roles"));
    }
}
