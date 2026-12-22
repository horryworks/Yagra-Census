// SPDX-License-Identifier: AGPL-3.0-only
//! The pull adapters and what each needs (ADR-024): the one place that names them. The API checks
//! a source against its adapter's entry here, the screen asks for the same fields, and Settings ›
//! Outbound connections lists the hosts each one reaches.
//!
//! A source keeps one secret (`token`) and its other settings in `options`, which are not secret
//! and are returned by the API.

use reqwest::Url;
use serde_json::{Map, Value};

/// What the one secret is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Secret {
    /// A token or key: printable, no spaces, at most 1000 characters.
    Token,
    /// A password: printable, spaces allowed, at most 1000 characters.
    Password,
    /// A Google service-account key, as the JSON file Google gives.
    ServiceAccountKey,
    /// An Akamai API client's `.edgerc` section, as Akamai gives it.
    EdgeRc,
}

/// What one option holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// One short value: printable, no spaces, at most 200 characters.
    Word,
    /// Host names or addresses (with an optional port), one per entry, at most `MAX_HOSTS`.
    Hosts,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Opt {
    pub(crate) key: &'static str,
    pub(crate) required: bool,
    pub(crate) shape: Shape,
    /// The secret is sent to what this names: changing it takes the secret again.
    pub(crate) target: bool,
    /// A further rule the value must meet, beyond its shape.
    pub(crate) check: Option<fn(&str) -> bool>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Spec {
    pub(crate) name: &'static str,
    /// Whether the source has a URL. Every adapter but Redfish does.
    pub(crate) url: bool,
    pub(crate) secret: Secret,
    pub(crate) options: &'static [Opt],
}

const fn word(key: &'static str) -> Opt {
    Opt {
        key,
        required: true,
        shape: Shape::Word,
        target: false,
        check: None,
    }
}

const fn checked(key: &'static str, check: fn(&str) -> bool) -> Opt {
    Opt {
        check: Some(check),
        ..word(key)
    }
}

/// A tenant or client id: letters, digits, dots and hyphens (a GUID or a domain).
pub(crate) fn plain_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

/// The most BMCs one Redfish source reads.
pub(crate) const MAX_HOSTS: usize = 500;

/// Every adapter Census has, in the order the screen offers them.
pub(crate) const SPECS: &[Spec] = &[
    Spec {
        name: "yagra",
        url: true,
        secret: Secret::Token,
        options: &[],
    },
    Spec {
        name: "netbox",
        url: true,
        secret: Secret::Token,
        options: &[],
    },
    Spec {
        name: "meraki",
        url: true,
        secret: Secret::Token,
        options: &[],
    },
    Spec {
        name: "msgraph",
        url: true,
        secret: Secret::Token,
        options: &[
            checked("tenant_id", plain_id),
            checked("client_id", plain_id),
        ],
    },
    Spec {
        name: "gcp",
        url: true,
        secret: Secret::ServiceAccountKey,
        options: &[checked("scope", super::gcp::valid_scope)],
    },
    Spec {
        name: "vcenter",
        url: true,
        secret: Secret::Password,
        options: &[word("username")],
    },
    Spec {
        name: "proxmox",
        url: true,
        secret: Secret::Token,
        options: &[checked("token_id", super::proxmox::valid_token_id)],
    },
    Spec {
        name: "aws",
        url: true,
        secret: Secret::Token,
        options: &[
            word("access_key_id"),
            checked("region", super::aws::valid_region),
            word("aggregator"),
        ],
    },
    Spec {
        name: "huawei",
        url: true,
        secret: Secret::Token,
        options: &[
            word("access_key"),
            checked("domain_id", super::huawei::valid_id),
            Opt {
                required: false,
                ..checked("aggregator_id", super::huawei::valid_id)
            },
        ],
    },
    Spec {
        name: "redfish",
        url: false,
        secret: Secret::Password,
        options: &[
            word("username"),
            Opt {
                shape: Shape::Hosts,
                target: true,
                ..word("hosts")
            },
        ],
    },
    Spec {
        name: "akamai",
        url: true,
        secret: Secret::EdgeRc,
        options: &[],
    },
];

pub(crate) fn spec(name: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.name == name)
}

/// Why an option was refused: the key, and `required` or `invalid_value`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct OptionError {
    pub(crate) key: String,
    pub(crate) code: &'static str,
}

fn refuse(key: &str, code: &'static str) -> OptionError {
    OptionError {
        key: key.to_owned(),
        code,
    }
}

/// Checks `raw` against the adapter's options and returns them in their stored form. A key the
/// adapter does not take is refused; an optional one left blank is dropped.
pub(crate) fn clean_options(spec: &Spec, raw: &Value) -> Result<Value, OptionError> {
    let empty = Map::new();
    let given = match raw {
        Value::Null => &empty,
        Value::Object(m) => m,
        _ => return Err(refuse("options", "invalid_value")),
    };
    if let Some(k) = given
        .keys()
        .find(|k| !spec.options.iter().any(|o| o.key == k.as_str()))
    {
        return Err(refuse(k, "unknown_field"));
    }
    let mut out = Map::new();
    for o in spec.options {
        let v = given.get(o.key).unwrap_or(&Value::Null);
        let cleaned = match o.shape {
            Shape::Word => clean_word(v)
                .map_err(|c| refuse(o.key, c))?
                .map(Value::String),
            Shape::Hosts => clean_hosts(v)
                .map_err(|c| refuse(o.key, c))?
                .map(|h| Value::Array(h.into_iter().map(Value::String).collect())),
        };
        if let (Some(check), Some(Value::String(v))) = (o.check, &cleaned) {
            if !check(v) {
                return Err(refuse(o.key, "invalid_value"));
            }
        }
        match cleaned {
            Some(c) => {
                out.insert(o.key.to_owned(), c);
            }
            None if o.required => return Err(refuse(o.key, "required")),
            None => {}
        }
    }
    Ok(Value::Object(out))
}

fn clean_word(v: &Value) -> Result<Option<String>, &'static str> {
    let s = match v {
        Value::Null => return Ok(None),
        Value::String(s) => s.trim(),
        _ => return Err("invalid_value"),
    };
    if s.is_empty() {
        return Ok(None);
    }
    if s.chars().count() > 200 || !s.chars().all(|c| c.is_ascii_graphic()) {
        return Err("invalid_value");
    }
    Ok(Some(s.to_owned()))
}

/// Hosts, from a list or from text with one per line. Each is a name or an address, with an
/// optional port; not a URL (the scheme is always https).
fn clean_hosts(v: &Value) -> Result<Option<Vec<String>>, &'static str> {
    let items: Vec<String> = match v {
        Value::Null => return Ok(None),
        Value::String(s) => s.lines().map(str::to_owned).collect(),
        Value::Array(a) => a
            .iter()
            .map(|x| x.as_str().map(str::to_owned).ok_or("invalid_value"))
            .collect::<Result<_, _>>()?,
        _ => return Err("invalid_value"),
    };
    let mut out: Vec<String> = Vec::new();
    for raw in items {
        let h = raw.trim().to_ascii_lowercase();
        if h.is_empty() {
            continue;
        }
        let ok = h.len() <= 260
            && Url::parse(&format!("https://{h}/")).ok().is_some_and(|u| {
                u.host_str().is_some() && u.path() == "/" && u.username().is_empty()
            });
        if !ok || h.contains('/') || h.contains('@') {
            return Err("invalid_value");
        }
        if !out.contains(&h) {
            out.push(h);
        }
    }
    if out.len() > MAX_HOSTS {
        return Err("invalid_value");
    }
    Ok((!out.is_empty()).then_some(out))
}

/// Checks the secret against what the adapter takes. Returns it as stored.
pub(crate) fn clean_secret(spec: &Spec, raw: &str) -> Option<String> {
    match spec.secret {
        Secret::Token => {
            let t = raw.trim();
            (!t.is_empty() && t.len() <= 1000 && t.chars().all(|c| c.is_ascii_graphic()))
                .then(|| t.to_owned())
        }
        Secret::Password => {
            let t = raw.trim_matches(|c| c == '\r' || c == '\n');
            (!t.is_empty() && t.len() <= 1000 && t.chars().all(|c| !c.is_control()))
                .then(|| t.to_owned())
        }
        Secret::ServiceAccountKey => {
            let t = raw.trim();
            if t.len() > 16_384 {
                return None;
            }
            let v: Value = serde_json::from_str(t).ok()?;
            let ok = v["type"] == "service_account"
                && v["client_email"].as_str().is_some_and(|e| e.contains('@'))
                && v["private_key"]
                    .as_str()
                    .is_some_and(|k| k.contains("PRIVATE KEY"));
            ok.then(|| t.to_owned())
        }
        Secret::EdgeRc => {
            let t = raw.trim();
            (t.len() <= 4096 && super::akamai::parse_edgerc(t).is_some()).then(|| t.to_owned())
        }
    }
}

/// Whether the secret is one for the server at `url`, where the secret itself names its server.
pub(crate) fn secret_fits(spec: &Spec, secret: &str, url: Option<&str>) -> bool {
    match spec.secret {
        Secret::EdgeRc => url.is_some_and(|u| super::akamai::fits(secret, u)),
        Secret::Token | Secret::Password | Secret::ServiceAccountKey => true,
    }
}

/// Whether a change from `before` to `after` options moves where the secret goes.
pub(crate) fn moves_target(spec: &Spec, before: &Value, after: &Value) -> bool {
    spec.options
        .iter()
        .filter(|o| o.target)
        .any(|o| before.get(o.key) != after.get(o.key))
}

/// Every URL a source reaches: its own, and those its adapter derives from it (ADR-024), for
/// Settings › Outbound connections.
pub(crate) fn destinations(adapter: &str, url: Option<&str>, options: &Value) -> Vec<String> {
    let urls = |hosts: fn(&str) -> Vec<Url>| -> Vec<String> {
        url.map(|u| hosts(u).into_iter().map(|h| h.to_string()).collect())
            .unwrap_or_default()
    };
    match adapter {
        "msgraph" => urls(super::msgraph::hosts),
        "gcp" => urls(super::gcp::hosts),
        "redfish" => super::redfish::hosts(options)
            .into_iter()
            .map(|h| h.to_string())
            .collect(),
        _ => url.map(|u| vec![u.to_owned()]).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_adapter_is_named_once() {
        for (i, s) in SPECS.iter().enumerate() {
            assert!(
                SPECS[i + 1..].iter().all(|o| o.name != s.name),
                "{}",
                s.name
            );
            assert_eq!(spec(s.name).map(|x| x.name), Some(s.name));
        }
        assert!(spec("nothing").is_none());
    }

    #[test]
    fn options_are_checked_against_the_adapter() {
        let graph = spec("msgraph").unwrap();
        let ok = clean_options(
            graph,
            &json!({"tenant_id": " contoso.onmicrosoft.com ", "client_id": "00000000-0000-0000-0000-000000000001"}),
        )
        .unwrap();
        assert_eq!(ok["tenant_id"], "contoso.onmicrosoft.com");
        assert_eq!(
            clean_options(graph, &json!({"tenant_id": "x"})).unwrap_err(),
            refuse("client_id", "required")
        );
        assert_eq!(
            clean_options(
                graph,
                &json!({"tenant_id": "x", "client_id": "y", "other": 1})
            )
            .unwrap_err(),
            refuse("other", "unknown_field")
        );
        assert_eq!(
            clean_options(graph, &json!({"tenant_id": "a b", "client_id": "y"})).unwrap_err(),
            refuse("tenant_id", "invalid_value")
        );
        let yagra = spec("yagra").unwrap();
        assert_eq!(clean_options(yagra, &Value::Null).unwrap(), json!({}));
    }

    #[test]
    fn hosts_are_names_or_addresses_with_a_port() {
        assert_eq!(
            clean_hosts(&json!(
                "bmc-01.example.com\n\n192.0.2.10:8443\nBMC-01.example.com"
            ))
            .unwrap(),
            Some(vec![
                "bmc-01.example.com".to_owned(),
                "192.0.2.10:8443".to_owned()
            ])
        );
        assert_eq!(
            clean_hosts(&json!("[2001:db8::1]")).unwrap(),
            Some(vec!["[2001:db8::1]".to_owned()])
        );
        for bad in ["https://bmc-01", "bmc/redfish", "user@bmc", "a b"] {
            assert_eq!(clean_hosts(&json!(bad)), Err("invalid_value"), "{bad}");
        }
        assert_eq!(clean_hosts(&json!("  ")).unwrap(), None);
    }

    #[test]
    fn each_secret_holds_its_shape() {
        let s = |secret| Spec {
            name: "x",
            url: true,
            secret,
            options: &[],
        };
        assert_eq!(clean_secret(&s(Secret::Token), " abc "), Some("abc".into()));
        assert_eq!(clean_secret(&s(Secret::Token), "a b"), None);
        assert_eq!(
            clean_secret(&s(Secret::Password), "pass word"),
            Some("pass word".into())
        );
        let key = json!({"type": "service_account", "client_email": "c@p.iam.gserviceaccount.com",
                          "private_key": "-----BEGIN PRIVATE KEY-----\nAA\n-----END PRIVATE KEY-----\n"})
        .to_string();
        assert!(clean_secret(&s(Secret::ServiceAccountKey), &key).is_some());
        assert_eq!(clean_secret(&s(Secret::ServiceAccountKey), "{}"), None);
    }
}
