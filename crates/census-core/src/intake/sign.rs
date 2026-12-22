// SPDX-License-Identifier: AGPL-3.0-only
//! Request signing for the sources that sign each call (ADR-024, ADR-026): AWS Signature Version 4,
//! Akamai's EdgeGrid,
//! and Huawei Cloud's SDK-HMAC-SHA256, which is SigV4's canonical request with a simpler string to
//! sign. HMAC and SHA-256 come from `ring`.

use reqwest::Url;
use ring::{digest, hmac};

pub(super) fn sha256_hex(data: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, data).as_ref())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), data)
        .as_ref()
        .to_vec()
}

fn hex(b: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(b)
}

/// RFC 3986 encoding: everything but unreserved characters, upper-case hex.
fn encode(s: &str) -> String {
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

/// The query as both schemes sign it: each name and value encoded, sorted.
fn canonical_query(url: &Url) -> String {
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (encode(&k), encode(&v)))
        .collect();
    pairs.sort();
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// `host` as the request sends it: with the port when it is not the scheme's own.
pub(super) fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_owned(),
    }
}

/// The canonical request: method, path, query, the signed headers (lower-case names, sorted by the
/// caller), and the body's hash.
fn canonical_request(
    method: &str,
    path: &str,
    url: &Url,
    headers: &[(&str, String)],
    body: &[u8],
) -> (String, String) {
    let canonical_headers: String = headers
        .iter()
        .map(|(k, v)| format!("{k}:{}\n", v.trim()))
        .collect();
    let signed = headers
        .iter()
        .map(|(k, _)| *k)
        .collect::<Vec<_>>()
        .join(";");
    let req = format!(
        "{method}\n{path}\n{}\n{canonical_headers}\n{signed}\n{}",
        canonical_query(url),
        sha256_hex(body)
    );
    (req, signed)
}

/// What a signed request carries: the headers it signed (already in `headers`) and
/// `Authorization`.
pub(super) struct Signed {
    pub(super) authorization: String,
}

/// AWS SigV4. `headers` are the ones to sign, lower-case, sorted, `host` and `x-amz-date` among
/// them; `amz_date` is `YYYYMMDDTHHMMSSZ`.
#[allow(clippy::too_many_arguments)]
pub(super) fn aws_v4(
    method: &str,
    url: &Url,
    headers: &[(&str, String)],
    body: &[u8],
    amz_date: &str,
    region: &str,
    service: &str,
    access_key: &str,
    secret: &str,
) -> Signed {
    let (req, signed) = canonical_request(method, url.path(), url, headers, body);
    let day = &amz_date[..8];
    let scope = format!("{day}/{region}/{service}/aws4_request");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(req.as_bytes())
    );
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), day.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex(&hmac_sha256(&k_signing, to_sign.as_bytes()));
    Signed {
        authorization: format!(
            "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed}, \
             Signature={signature}"
        ),
    }
}

/// Huawei Cloud SDK-HMAC-SHA256. The canonical path ends with `/`, as Huawei's own SDKs make it;
/// `sdk_date` is `YYYYMMDDTHHMMSSZ` and sent as `X-Sdk-Date`.
pub(super) fn huawei(
    method: &str,
    url: &Url,
    headers: &[(&str, String)],
    body: &[u8],
    sdk_date: &str,
    access_key: &str,
    secret: &str,
) -> Signed {
    let mut path = url.path().to_owned();
    if !path.ends_with('/') {
        path.push('/');
    }
    let (req, signed) = canonical_request(method, &path, url, headers, body);
    let to_sign = format!(
        "SDK-HMAC-SHA256\n{sdk_date}\n{}",
        sha256_hex(req.as_bytes())
    );
    let signature = hex(&hmac_sha256(secret.as_bytes(), to_sign.as_bytes()));
    Signed {
        authorization: format!(
            "SDK-HMAC-SHA256 Access={access_key}, SignedHeaders={signed}, Signature={signature}"
        ),
    }
}

/// Akamai's EdgeGrid (EG1-HMAC-SHA256), for a request with no body and no signed headers. The
/// signing key is the timestamp under the client secret; path and query are signed as sent.
/// `stamp` is `edgegrid_stamp`'s; Akamai takes it within 30 seconds of its own clock.
pub(super) fn edgegrid(
    method: &str,
    url: &Url,
    client_token: &str,
    client_secret: &str,
    access_token: &str,
    stamp: &str,
    nonce: &str,
) -> String {
    let b64 = |b: &[u8]| data_encoding::BASE64.encode(b);
    let unsigned = format!(
        "EG1-HMAC-SHA256 client_token={client_token};access_token={access_token};\
         timestamp={stamp};nonce={nonce};"
    );
    let path = match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_owned(),
    };
    // The two empty fields are the signed headers and the body's hash.
    let to_sign = [
        method,
        url.scheme(),
        &host_header(url),
        &path,
        "",
        "",
        &unsigned,
    ]
    .join("\t");
    let key = b64(&hmac_sha256(client_secret.as_bytes(), stamp.as_bytes()));
    let signature = b64(&hmac_sha256(key.as_bytes(), to_sign.as_bytes()));
    format!("{unsigned}signature={signature}")
}

/// Now, as EdgeGrid writes it: `20261222T01:02:03+0000`.
pub(super) fn edgegrid_stamp(now: time::OffsetDateTime) -> String {
    format!(
        "{:04}{:02}{:02}T{:02}:{:02}:{:02}+0000",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// Now, as AWS and Huawei write it.
pub(super) fn stamp(now: time::OffsetDateTime) -> String {
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worked example in AWS's SigV4 documentation (IAM ListUsers, 2015-08-30), with its
    /// published signature.
    #[test]
    fn sigv4_matches_the_aws_documentation() {
        let url =
            Url::parse("https://iam.amazonaws.com/?Action=ListUsers&Version=2010-05-08").unwrap();
        let headers = [
            (
                "content-type",
                "application/x-www-form-urlencoded; charset=utf-8".to_owned(),
            ),
            ("host", "iam.amazonaws.com".to_owned()),
            ("x-amz-date", "20150830T123600Z".to_owned()),
        ];
        let s = aws_v4(
            "GET",
            &url,
            &headers,
            b"",
            "20150830T123600Z",
            "us-east-1",
            "iam",
            "AKIDEXAMPLE",
            "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
        );
        assert_eq!(
            s.authorization,
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/iam/aws4_request, \
             SignedHeaders=content-type;host;x-amz-date, \
             Signature=5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7"
        );
    }

    #[test]
    fn huawei_signs_a_slash_ended_path_and_sorted_query() {
        let url = Url::parse("https://rms.example.com/v1/x?marker=b&limit=200").unwrap();
        let headers = [
            ("host", "rms.example.com".to_owned()),
            ("x-sdk-date", "20261222T000000Z".to_owned()),
        ];
        let (req, signed) = canonical_request("GET", "/v1/x/", &url, &headers, b"");
        assert!(req.starts_with("GET\n/v1/x/\nlimit=200&marker=b\nhost:rms.example.com\n"));
        assert_eq!(signed, "host;x-sdk-date");
        let s = huawei("GET", &url, &headers, b"", "20261222T000000Z", "AK", "SK");
        assert!(s
            .authorization
            .starts_with("SDK-HMAC-SHA256 Access=AK, SignedHeaders=host;x-sdk-date, Signature="));
        assert_eq!(encode("a b/é"), "a%20b%2F%C3%A9");
        let t = time::PrimitiveDateTime::new(
            time::Date::from_calendar_date(2026, time::Month::December, 22).unwrap(),
            time::Time::from_hms(1, 2, 3).unwrap(),
        )
        .assume_utc();
        assert_eq!(stamp(t), "20261222T010203Z");
        assert_eq!(edgegrid_stamp(t), "20261222T01:02:03+0000");
    }

    /// The signatures are what Akamai's own signer (AkamaiOPEN-edgegrid-python) gives for the
    /// same made-up credential; Akamai publishes no worked example.
    #[test]
    fn edgegrid_matches_akamais_own_signer() {
        for (query, want) in [
            ("", "jxm2XIevQiKz5x+SvGN9+OTtbxMdxX3CNLUNA/l7Eho="),
            (
                "?accountSwitchKey=1-ABCD%3A1-2RBL",
                "4L9l3deqnv9BxdRA7kJW23A1iN2Q/thRXBNE34X3lgs=",
            ),
        ] {
            let url = Url::parse(&format!(
                "https://akab-example.luna.akamaiapis.net/appsec/v1/hostname-coverage{query}"
            ))
            .unwrap();
            let got = edgegrid(
                "GET",
                &url,
                "akab-client-token-example",
                "c2VjcmV0LWV4YW1wbGU=",
                "akab-access-token-example",
                "20261222T01:02:03+0000",
                "nonce-example",
            );
            assert_eq!(got.split_once("signature=").unwrap().1, want);
        }
    }
}
