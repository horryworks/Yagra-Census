// SPDX-License-Identifier: AGPL-3.0-only
//! The one HTTP client the pull adapters share: a base URL, the token in the header the tool
//! expects, short timeouts, and no redirects (a redirect could carry the token to another host).
//! It takes the proxy of Settings › Outbound connections, else HTTP(S)_PROXY and NO_PROXY from
//! the environment (Suite principle: proxy-able).

use std::error::Error as _;
use std::time::Duration;

use reqwest::{header, redirect, StatusCode, Url};
use rustls::CertificateError;
use serde_json::Value;

use super::{tls, FetchError};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// A 503 or 429 is retried this many times, waiting longer each time (Yagra answers 503 when its
/// list seats are taken; Meraki answers 429 past ten calls a second).
const RETRIES: u32 = 3;
/// The longest a `Retry-After` is waited for; a longer one ends the read as busy.
const MAX_RETRY_AFTER: u64 = 30;
/// The most one answer may hold. A page of 1000 devices is a few MB; anything far past that is
/// not an inventory page, and reading it would only fill memory.
const MAX_BODY: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Client {
    http: reqwest::Client,
    base: Url,
    /// The header that carries the credential, if this client sends one.
    auth: Option<(header::HeaderName, header::HeaderValue)>,
}

/// A request to send: a method, a path under the base URL, a query, extra headers and a body.
/// The signing adapters (AWS, Huawei) see it whole before it goes, through `Client::url_of`.
pub(crate) struct Request<'a> {
    pub(super) method: reqwest::Method,
    pub(super) path: &'a str,
    pub(super) query: &'a [(&'a str, String)],
    pub(super) headers: Vec<(header::HeaderName, header::HeaderValue)>,
    pub(super) body: Option<Vec<u8>>,
    /// Whether a busy answer (503, 429) is waited out and tried again.
    pub(super) retry: bool,
}

impl<'a> Request<'a> {
    pub(crate) fn get(path: &'a str, query: &'a [(&'a str, String)]) -> Self {
        Self {
            method: reqwest::Method::GET,
            path,
            query,
            headers: Vec::new(),
            body: None,
            retry: true,
        }
    }

    pub(super) fn post_json(path: &'a str, query: &'a [(&'a str, String)], body: &Value) -> Self {
        Self {
            method: reqwest::Method::POST,
            path,
            query,
            headers: vec![(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/json"),
            )],
            body: Some(serde_json::to_vec(body).unwrap_or_default()),
            retry: true,
        }
    }

    pub(super) fn post_form(path: &'a str, form: &[(&str, &str)]) -> Self {
        let body = form
            .iter()
            .map(|(k, v)| format!("{}={}", form_escape(k), form_escape(v)))
            .collect::<Vec<_>>()
            .join("&");
        Self {
            method: reqwest::Method::POST,
            path,
            query: &[],
            headers: vec![(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/x-www-form-urlencoded"),
            )],
            body: Some(body.into_bytes()),
            retry: true,
        }
    }

    /// Adds a header; a value that is not a valid header is a bad credential, not a panic.
    pub(crate) fn header(mut self, name: &'static str, value: &str) -> Result<Self, FetchError> {
        let mut v = header::HeaderValue::from_str(value).map_err(|_| FetchError::Auth(401))?;
        if name.eq_ignore_ascii_case("authorization") {
            v.set_sensitive(true);
        }
        self.headers
            .push((header::HeaderName::from_static(name), v));
        Ok(self)
    }
}

/// `application/x-www-form-urlencoded` escaping: everything but unreserved characters.
fn form_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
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
        outbound: &crate::settings::OutboundSettings,
    ) -> Result<Self, FetchError> {
        let mut auth = header::HeaderValue::from_str(&auth_header(adapter, token))
            .map_err(|_| FetchError::Auth(401))?;
        auth.set_sensitive(true);
        let mut client = Self::bare(base, ca_cert, outbound)?;
        client.auth = Some((header::AUTHORIZATION, auth));
        Ok(client)
    }

    /// A client with no credential of its own: an adapter that signs each request, or one that
    /// first trades its secret for a token, adds what it needs per request or with `with_auth`.
    pub(crate) fn bare(
        base: &str,
        ca_cert: Option<&str>,
        outbound: &crate::settings::OutboundSettings,
    ) -> Result<Self, FetchError> {
        // A URL is checked when it is saved; one that no longer parses reads as unreachable.
        let mut base = Url::parse(base).map_err(|_| FetchError::Unreachable)?;
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let mut builder = outbound
            .apply(reqwest::Client::builder())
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
        Ok(Self {
            http,
            base,
            auth: None,
        })
    }

    /// The same connection settings (proxy, trusted certificates) at another base URL, with a
    /// credential in `name`. The base is one the adapter derived from the URL a person entered
    /// (ADR-024), never one a remote answer named.
    pub(crate) fn with_auth(
        &self,
        base: &Url,
        name: &'static str,
        value: &str,
    ) -> Result<Self, FetchError> {
        let mut base = base.clone();
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let mut v = header::HeaderValue::from_str(value).map_err(|_| FetchError::Auth(401))?;
        v.set_sensitive(true);
        Ok(Self {
            http: self.http.clone(),
            base,
            auth: Some((header::HeaderName::from_static(name), v)),
        })
    }

    /// The same connection settings at another base URL, with no credential.
    pub(super) fn at(&self, base: &Url) -> Self {
        let mut base = base.clone();
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Self {
            http: self.http.clone(),
            base,
            auth: None,
        }
    }

    pub(crate) fn base(&self) -> &Url {
        &self.base
    }

    /// The full URL a request goes to, query included, as the signing adapters sign it.
    pub(super) fn url_of(&self, path: &str, query: &[(&str, String)]) -> Result<Url, FetchError> {
        let mut url = self.base.join(path).map_err(|_| FetchError::BadResponse)?;
        if !query.is_empty() {
            url.query_pairs_mut()
                .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        Ok(url)
    }

    /// Sends `req`, and reads a 2xx answer as JSON.
    pub(crate) async fn json(&self, req: Request<'_>) -> Result<Value, FetchError> {
        let url = self.url_of(req.path, req.query)?;
        let res = self
            .send_url(req.method, url, req.headers, req.body, req.retry)
            .await?;
        check(res.status())?;
        read_json(res).await
    }

    /// As `json`, but 400, 403 and 404 are `None` (a part this account may not read).
    pub(super) async fn json_if_any(&self, req: Request<'_>) -> Result<Option<Value>, FetchError> {
        let url = self.url_of(req.path, req.query)?;
        let res = self
            .send_url(req.method, url, req.headers, req.body, req.retry)
            .await?;
        if matches!(res.status().as_u16(), 400 | 403 | 404) {
            return Ok(None);
        }
        check(res.status())?;
        read_json(res).await.map(Some)
    }

    /// As `json`, but any refusal from the tool (a non-2xx answer, or one that is not JSON) is
    /// `None`: a detail that may be missing (a VM without guest tools, a node that is down) or
    /// that this account may not read (403). A credential refused outright (401) and a lost
    /// connection still end the read.
    pub(super) async fn json_or_none(
        &self,
        mut req: Request<'_>,
    ) -> Result<Option<Value>, FetchError> {
        // A missing detail is not waited for: a guest without its tools answers 503 at once.
        req.retry = false;
        match self.json(req).await {
            Ok(v) => Ok(Some(v)),
            Err(FetchError::Http(_) | FetchError::Auth(403) | FetchError::BadResponse) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// GETs a next-page link a remote answer gave, only when it is on this client's own scheme,
    /// host and port: the credential never goes where a remote answer points (ADR-024).
    pub(super) async fn get_next(&self, link: &str) -> Result<Value, FetchError> {
        let url = Url::parse(link).map_err(|_| FetchError::BadResponse)?;
        if !same_origin(&url, &self.base) {
            return Err(FetchError::BadResponse);
        }
        let res = self
            .send_url(reqwest::Method::GET, url, Vec::new(), None, true)
            .await?;
        check(res.status())?;
        read_json(res).await
    }

    /// GETs `path` (relative to the base URL, no leading slash) with `query`, as JSON.
    pub(super) async fn get_json(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Value, FetchError> {
        let res = self.send(path, query).await?;
        check(res.status())?;
        read_json(res).await
    }

    /// As `get_json`, but an answer of 400, 403 or 404 is `None`: what this account may not read,
    /// or what this kind of account does not have (Meraki answers so for an organisation whose
    /// licences are of another model).
    pub(super) async fn get_json_if_any(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Option<Value>, FetchError> {
        let res = self.send(path, query).await?;
        if matches!(res.status().as_u16(), 400 | 403 | 404) {
            return Ok(None);
        }
        check(res.status())?;
        read_json(res).await.map(Some)
    }

    /// As `get_json`, with where the next page starts: the `startingAfter` of the `Link` header's
    /// `rel=next`. Only that value is taken; the link's own URL is not followed, so the token goes
    /// only to the URL a person entered.
    pub(super) async fn get_page(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<(Value, Option<String>), FetchError> {
        let res = self.send(path, query).await?;
        check(res.status())?;
        let next = res
            .headers()
            .get(header::LINK)
            .and_then(|v| v.to_str().ok())
            .and_then(next_page);
        Ok((read_json(res).await?, next))
    }

    /// One GET, retried while the tool is busy: a 503, or a 429 after the wait it names.
    async fn send(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<reqwest::Response, FetchError> {
        let url = self.url_of(path, query)?;
        self.send_url(reqwest::Method::GET, url, Vec::new(), None, true)
            .await
    }

    /// One request, retried while the tool is busy.
    async fn send_url(
        &self,
        method: reqwest::Method,
        url: Url,
        headers: Vec<(header::HeaderName, header::HeaderValue)>,
        body: Option<Vec<u8>>,
        retry: bool,
    ) -> Result<reqwest::Response, FetchError> {
        let retries = if retry { RETRIES } else { 0 };
        let mut wait = Duration::from_secs(1);
        for attempt in 0..=retries {
            let mut req = self
                .http
                .request(method.clone(), url.clone())
                .header(header::ACCEPT, "application/json");
            if let Some((name, value)) = &self.auth {
                req = req.header(name.clone(), value.clone());
            }
            for (name, value) in &headers {
                req = req.header(name.clone(), value.clone());
            }
            if let Some(b) = &body {
                req = req.body(b.clone());
            }
            let res = req.send().await.map_err(|e| classify(&e))?;
            let status = res.status();
            let busy = status == StatusCode::SERVICE_UNAVAILABLE
                || status == StatusCode::TOO_MANY_REQUESTS;
            if busy && attempt < retries {
                let asked = res
                    .headers()
                    .get(header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .map(|s| Duration::from_secs(s.min(MAX_RETRY_AFTER)));
                tokio::time::sleep(asked.unwrap_or(wait)).await;
                wait *= 2;
                continue;
            }
            return Ok(res);
        }
        Err(FetchError::Http(StatusCode::SERVICE_UNAVAILABLE.as_u16()))
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// A status that ends the read: 401 and 403 are the token's; any other non-2xx is the tool's.
fn check(status: StatusCode) -> Result<(), FetchError> {
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(FetchError::Auth(status.as_u16()));
    }
    if !status.is_success() {
        return Err(FetchError::Http(status.as_u16()));
    }
    Ok(())
}

/// The `startingAfter` of a `Link` header's `rel=next`, if it has one.
fn next_page(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (target, params) = part.split_once(';')?;
        let next = params
            .split(';')
            .any(|p| matches!(p.trim().replace('"', "").as_str(), "rel=next"));
        if !next {
            return None;
        }
        let url = Url::parse(target.trim().trim_start_matches('<').trim_end_matches('>')).ok()?;
        url.query_pairs()
            .find(|(k, _)| k == "startingAfter")
            .map(|(_, v)| v.into_owned())
    })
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
    parse_json(&body)
}

/// Reads JSON without its NUL characters. PostgreSQL cannot store one, and a single name holding
/// it would otherwise fail the whole read.
pub(super) fn parse_json(body: &[u8]) -> Result<Value, FetchError> {
    let mut v = serde_json::from_slice(body).map_err(|_| FetchError::BadResponse)?;
    strip_nul(&mut v);
    Ok(v)
}

fn strip_nul(v: &mut Value) {
    match v {
        Value::String(s) if s.contains('\0') => s.retain(|c| c != '\0'),
        Value::Array(a) => a.iter_mut().for_each(strip_nul),
        Value::Object(m) => {
            if m.keys().any(|k| k.contains('\0')) {
                *m = std::mem::take(m)
                    .into_iter()
                    .map(|(k, v)| (k.replace('\0', ""), v))
                    .collect();
            }
            m.values_mut().for_each(strip_nul);
        }
        _ => {}
    }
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
    fn a_next_link_is_followed_only_on_the_same_origin() {
        let base = Url::parse("https://graph.microsoft.com/v1.0/").unwrap();
        let same = Url::parse("https://graph.microsoft.com/v1.0/users?$skiptoken=x").unwrap();
        let other = Url::parse("https://evil.example.com/v1.0/users").unwrap();
        let port = Url::parse("https://graph.microsoft.com:8443/v1.0/users").unwrap();
        assert!(same_origin(&same, &base));
        assert!(!same_origin(&other, &base));
        assert!(!same_origin(&port, &base));
        assert_eq!(form_escape("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }

    #[test]
    fn a_nul_character_is_left_out_of_an_answer() {
        let v = parse_json(br#"{"na\u0000me": "vm\u0000-01", "tags": ["a\u0000", 1]}"#).unwrap();
        assert_eq!(v, serde_json::json!({"name": "vm-01", "tags": ["a", 1]}));
        assert_eq!(parse_json(b"<html>"), Err(FetchError::BadResponse));
    }

    #[test]
    fn a_base_url_keeps_its_path() {
        let c = Client::new(
            "https://nms.example.com/yagra",
            "t",
            "yagra",
            None,
            &crate::settings::OutboundSettings::default(),
        )
        .unwrap();
        assert_eq!(
            c.base.join("api/v1/nodes/inventory").unwrap().as_str(),
            "https://nms.example.com/yagra/api/v1/nodes/inventory"
        );
    }
}
