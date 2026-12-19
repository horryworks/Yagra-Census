// SPDX-License-Identifier: AGPL-3.0-only
//! The one HTTP client the pull adapters share: a base URL, the token in the header the tool
//! expects, short timeouts, and no redirects (a redirect could carry the token to another host).
//! It honours HTTP(S)_PROXY and NO_PROXY from the environment (Suite principle: proxy-able).

use std::error::Error as _;
use std::time::Duration;

use reqwest::{header, redirect, StatusCode, Url};
use rustls::CertificateError;
use serde_json::Value;

use super::{tls, FetchError};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// A 503 is retried this many times, waiting longer each time (Yagra answers 503 when its list
/// seats are taken).
const RETRIES: u32 = 3;
/// The most one answer may hold. A page of 1000 devices is a few MB; anything far past that is
/// not an inventory page, and reading it would only fill memory.
const MAX_BODY: usize = 64 * 1024 * 1024;

pub(super) struct Client {
    http: reqwest::Client,
    base: Url,
    auth: header::HeaderValue,
}

/// How the tool wants its token: Yagra takes a bearer; NetBox a `Token` key, or a bearer for its
/// v2 tokens (`nbt_…`).
fn auth_header(adapter: &str, token: &str) -> String {
    if adapter == "netbox" && !token.starts_with("nbt_") {
        format!("Token {token}")
    } else {
        format!("Bearer {token}")
    }
}

impl Client {
    pub(super) fn new(
        base: &str,
        token: &str,
        adapter: &str,
        ca_cert: Option<&str>,
    ) -> Result<Self, FetchError> {
        // A URL is checked when it is saved; one that no longer parses reads as unreachable.
        let mut base = Url::parse(base).map_err(|_| FetchError::Unreachable)?;
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let mut auth = header::HeaderValue::from_str(&auth_header(adapter, token))
            .map_err(|_| FetchError::Auth(401))?;
        auth.set_sensitive(true);
        let mut builder = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .redirect(redirect::Policy::none())
            .user_agent(concat!("yagra-census/", env!("CARGO_PKG_VERSION")));
        if let Some(pem) = ca_cert {
            // Checked when it was saved; one that no longer parses is a certificate problem.
            let config = tls::client_config(pem).ok_or(FetchError::Certificate)?;
            builder = builder.use_preconfigured_tls(config);
        }
        let http = builder.build().map_err(|_| FetchError::Unreachable)?;
        Ok(Self { http, base, auth })
    }

    /// GETs `path` (relative to the base URL, no leading slash) with `query`, as JSON.
    pub(super) async fn get_json(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Value, FetchError> {
        let url = self.base.join(path).map_err(|_| FetchError::BadResponse)?;
        let mut wait = Duration::from_secs(1);
        for attempt in 0..=RETRIES {
            let res = self
                .http
                .get(url.clone())
                .query(query)
                .header(header::AUTHORIZATION, self.auth.clone())
                .header(header::ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| classify(&e))?;
            let status = res.status();
            if status == StatusCode::SERVICE_UNAVAILABLE && attempt < RETRIES {
                tokio::time::sleep(wait).await;
                wait *= 2;
                continue;
            }
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(FetchError::Auth(status.as_u16()));
            }
            if !status.is_success() {
                return Err(FetchError::Http(status.as_u16()));
            }
            return read_json(res).await;
        }
        Err(FetchError::Http(StatusCode::SERVICE_UNAVAILABLE.as_u16()))
    }
}

/// Why a request got no answer, as precisely as the error chain tells: a person can act on "the
/// name does not resolve" or "the certificate is self-signed", not on "unreachable".
fn classify(e: &reqwest::Error) -> FetchError {
    if e.is_timeout() {
        return FetchError::Timeout;
    }
    let mut at: Option<&(dyn std::error::Error + 'static)> = e.source();
    while let Some(err) = at {
        if let Some(found) = reason(err) {
            return found;
        }
        at = err.source();
    }
    FetchError::Unreachable
}

/// One link of the chain. An io::Error hides what it wraps from `source()` (and hyper wraps a
/// TLS failure in two of them), so it is opened and looked into.
fn reason(err: &(dyn std::error::Error + 'static)) -> Option<FetchError> {
    if let Some(found) = tls_reason(err) {
        return Some(found);
    }
    if let Some(io) = err.downcast_ref::<std::io::Error>() {
        if let Some(found) = io.get_ref().and_then(|inner| reason(inner)) {
            return Some(found);
        }
        return match io.kind() {
            std::io::ErrorKind::ConnectionRefused => Some(FetchError::Refused),
            std::io::ErrorKind::TimedOut => Some(FetchError::Timeout),
            _ => None,
        };
    }
    // hyper's connector names a failed lookup in its message and nowhere else.
    err.to_string()
        .starts_with("dns error")
        .then_some(FetchError::Dns)
}

fn tls_reason(err: &(dyn std::error::Error + 'static)) -> Option<FetchError> {
    let rustls::Error::InvalidCertificate(cert) = err.downcast_ref::<rustls::Error>()? else {
        return Some(FetchError::Tls);
    };
    Some(match cert {
        CertificateError::UnknownIssuer | CertificateError::BadSignature => {
            FetchError::TlsUntrusted
        }
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            FetchError::TlsName
        }
        CertificateError::Expired
        | CertificateError::ExpiredContext { .. }
        | CertificateError::NotValidYet
        | CertificateError::NotValidYetContext { .. } => FetchError::TlsExpired,
        _ => FetchError::Tls,
    })
}

/// Reads the body a chunk at a time and gives up past `MAX_BODY`, whatever the answer claims.
async fn read_json(mut res: reqwest::Response) -> Result<Value, FetchError> {
    if res.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return Err(FetchError::BadResponse);
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| FetchError::Unreachable)? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(FetchError::BadResponse);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| FetchError::BadResponse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_gets_its_token_in_its_own_scheme() {
        assert_eq!(auth_header("yagra", "yat_x"), "Bearer yat_x");
        assert_eq!(auth_header("netbox", "0123abcd"), "Token 0123abcd");
        assert_eq!(auth_header("netbox", "nbt_k.s"), "Bearer nbt_k.s");
    }

    #[test]
    fn a_base_url_keeps_its_path() {
        let c = Client::new("https://nms.example.com/yagra", "t", "yagra", None).unwrap();
        assert_eq!(
            c.base.join("api/v1/nodes/inventory").unwrap().as_str(),
            "https://nms.example.com/yagra/api/v1/nodes/inventory"
        );
    }
}
