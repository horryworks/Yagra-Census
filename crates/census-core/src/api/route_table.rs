// SPDX-License-Identifier: AGPL-3.0-only
//! The ledger of the API's routes (ADR-029, from Yagra ADR-035 and ADR-042): method, path, and
//! whether the MCP server answers the same question. Test-only; tests hold it against the router,
//! the OpenAPI document and the tools, so a route lost in a move, one nobody described, or a read
//! no assistant can make fails here instead of in front of someone.
//!
//! **The rule is read parity:** what the WebUI can show, `/mcp` can answer. A new `GET` gets a tool
//! in the same commit, or a reason here. Writes have no tool: MCP is read-only.
#![cfg(test)]

use super::guard::{required, Need};
use crate::auth::{Privilege, TokenAccess};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mcp {
    /// The tool that answers it. One tool may answer several routes.
    Tool(&'static str),
    /// None, and why.
    Exempt(&'static str),
}
use Mcp::{Exempt, Tool};

const NO_MCP_WRITE: Mcp = Exempt("a write; the MCP server is read-only (ADR-029)");
/// Checked against the guard: such a route is really closed to every token.
const NOT_FOR_TOKENS: Mcp =
    Exempt("no API token may read it (ADR-022), so a tool would only ever refuse");
const GEO: Mcp = Exempt("a bundled public list the forms choose from; not this deployment's data");
const PROBE: Mcp = Exempt("a probe for the container's health check");

pub(crate) const ROUTES: &[(&str, &str, Mcp)] = &[
    ("GET", "/api/v1/about", Tool("get_system_health")),
    ("GET", "/api/v1/about/build", Tool("get_system_health")),
    ("GET", "/api/v1/api-tokens", NOT_FOR_TOKENS),
    ("POST", "/api/v1/api-tokens", NO_MCP_WRITE),
    ("DELETE", "/api/v1/api-tokens/:id", NO_MCP_WRITE),
    ("POST", "/api/v1/api-tokens/:id/revoke", NO_MCP_WRITE),
    ("GET", "/api/v1/audit", NOT_FOR_TOKENS),
    ("GET", "/api/v1/audit.csv", NOT_FOR_TOKENS),
    ("GET", "/api/v1/ci-vocabulary", Tool("get_config")),
    ("GET", "/api/v1/cis", Tool("list_cis")),
    ("POST", "/api/v1/cis", NO_MCP_WRITE),
    ("GET", "/api/v1/cis/:id", Tool("get_ci")),
    ("PATCH", "/api/v1/cis/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/cis/:id/history", Tool("get_ci")),
    ("GET", "/api/v1/cis/:id/observations", Tool("get_ci")),
    ("GET", "/api/v1/cis/:id/services", Tool("get_ci")),
    ("GET", "/api/v1/cloud/:provider/accounts", Tool("list_cloud_accounts")),
    ("GET", "/api/v1/cloud/:provider/resources", Tool("list_cloud_resources")),
    ("GET", "/api/v1/contracts", Tool("list_contracts")),
    ("GET", "/api/v1/contracts/:id", Tool("get_contract")),
    ("PATCH", "/api/v1/contracts/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/custom-fields", Tool("get_config")),
    ("POST", "/api/v1/custom-fields", NO_MCP_WRITE),
    ("DELETE", "/api/v1/custom-fields/:id", NO_MCP_WRITE),
    ("PATCH", "/api/v1/custom-fields/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/export/ledger", NOT_FOR_TOKENS),
    ("GET", "/api/v1/geo/countries", GEO),
    ("GET", "/api/v1/geo/countries/:code/states", GEO),
    ("GET", "/api/v1/geo/time-zones", GEO),
    ("GET", "/api/v1/health", Tool("get_system_health")),
    ("GET", "/api/v1/ip-addresses", Tool("list_ip_addresses")),
    ("POST", "/api/v1/ip-addresses", NO_MCP_WRITE),
    ("DELETE", "/api/v1/ip-addresses/:id", NO_MCP_WRITE),
    ("PATCH", "/api/v1/ip-addresses/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/openapi.json", Exempt("the REST contract; an MCP client reads tools/list instead")),
    ("GET", "/api/v1/outbound", Tool("get_config")),
    ("GET", "/api/v1/overview", Tool("get_overview")),
    ("GET", "/api/v1/parties", Tool("list_vendors")),
    ("POST", "/api/v1/parties", NO_MCP_WRITE),
    ("PATCH", "/api/v1/parties/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/people", Tool("list_people")),
    ("POST", "/api/v1/people", NO_MCP_WRITE),
    ("PATCH", "/api/v1/people/:id", NO_MCP_WRITE),
    ("DELETE", "/api/v1/place-aliases/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/places", Tool("list_places")),
    ("POST", "/api/v1/places", NO_MCP_WRITE),
    ("DELETE", "/api/v1/places/:id", NO_MCP_WRITE),
    ("PATCH", "/api/v1/places/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/places/:id/aliases", Tool("get_place")),
    ("POST", "/api/v1/places/:id/aliases", NO_MCP_WRITE),
    ("GET", "/api/v1/prefixes", Tool("list_prefixes")),
    ("POST", "/api/v1/prefixes", NO_MCP_WRITE),
    ("DELETE", "/api/v1/prefixes/:id", NO_MCP_WRITE),
    ("PATCH", "/api/v1/prefixes/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/racks", Tool("get_place")),
    ("POST", "/api/v1/racks", NO_MCP_WRITE),
    ("DELETE", "/api/v1/racks/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/renewals", Tool("list_renewals")),
    ("GET", "/api/v1/review-items", Tool("list_review_items")),
    ("GET", "/api/v1/roles", Tool("get_config")),
    ("GET", "/api/v1/services", Tool("list_services")),
    ("POST", "/api/v1/services", NO_MCP_WRITE),
    ("PATCH", "/api/v1/services/:id", NO_MCP_WRITE),
    ("DELETE", "/api/v1/services/:id/dependencies/:other", NO_MCP_WRITE),
    ("PUT", "/api/v1/services/:id/dependencies/:other", NO_MCP_WRITE),
    ("GET", "/api/v1/services/:id/members", Tool("get_service")),
    ("DELETE", "/api/v1/services/:id/members/:ci_id", NO_MCP_WRITE),
    ("PUT", "/api/v1/services/:id/members/:ci_id", NO_MCP_WRITE),
    ("DELETE", "/api/v1/session", NO_MCP_WRITE),
    ("GET", "/api/v1/session", Exempt("who the caller is and how they want the screen: an MCP client arrives signed in by its token")),
    ("POST", "/api/v1/session", NO_MCP_WRITE),
    ("POST", "/api/v1/session/oidc/begin", NO_MCP_WRITE),
    ("POST", "/api/v1/session/oidc/callback", NO_MCP_WRITE),
    ("GET", "/api/v1/session/options", Exempt("what the sign-in screen draws before anyone is signed in")),
    ("PUT", "/api/v1/session/password", NO_MCP_WRITE),
    ("PATCH", "/api/v1/session/preferences", NO_MCP_WRITE),
    ("GET", "/api/v1/settings/authentication", NOT_FOR_TOKENS),
    ("PUT", "/api/v1/settings/authentication", NO_MCP_WRITE),
    ("GET", "/api/v1/settings/intake", Tool("get_config")),
    ("PUT", "/api/v1/settings/intake", NO_MCP_WRITE),
    ("GET", "/api/v1/settings/outbound", Tool("get_config")),
    ("PUT", "/api/v1/settings/outbound", NO_MCP_WRITE),
    ("GET", "/api/v1/sources", Tool("list_sources")),
    ("POST", "/api/v1/sources", NO_MCP_WRITE),
    ("PATCH", "/api/v1/sources/:id", NO_MCP_WRITE),
    ("GET", "/api/v1/sources/:id/runs", Tool("get_source_runs")),
    ("POST", "/api/v1/sources/:id/runs", NO_MCP_WRITE),
    ("GET", "/api/v1/system/upgrade", NOT_FOR_TOKENS),
    ("POST", "/api/v1/system/upgrade", NO_MCP_WRITE),
    ("POST", "/api/v1/system/upgrade/check", NO_MCP_WRITE),
    ("POST", "/api/v1/system/upgrade/plan", NO_MCP_WRITE),
    ("PUT", "/api/v1/system/upgrade/settings", NO_MCP_WRITE),
    ("GET", "/api/v1/teams", Tool("list_teams")),
    ("POST", "/api/v1/teams", NO_MCP_WRITE),
    ("PATCH", "/api/v1/teams/:id", NO_MCP_WRITE),
    ("DELETE", "/api/v1/teams/:id/members/:person_id", NO_MCP_WRITE),
    ("PUT", "/api/v1/teams/:id/members/:person_id", NO_MCP_WRITE),
    ("GET", "/api/v1/users", NOT_FOR_TOKENS),
    ("POST", "/api/v1/users", NO_MCP_WRITE),
    ("PATCH", "/api/v1/users/:id", NO_MCP_WRITE),
    ("GET", "/healthz", PROBE),
    ("GET", "/readyz", PROBE),
];

/// Every production module of `src/api`, as (file name, text up to its tests).
pub(crate) fn api_sources() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api");
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (
                name,
                std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n"),
            )
        })
        .filter(|(n, _)| !n.ends_with("_test.rs") && n != "route_table.rs")
        .map(|(n, s)| {
            let code = s
                .split("\n#[cfg(test)]\nmod tests")
                .next()
                .unwrap_or(&s)
                .to_owned();
            (n, code)
        })
        .collect();
    out.sort();
    assert!(out.len() > 15, "only {} modules were read", out.len());
    out
}

mod tests {
    use super::*;
    use crate::api::{openapi, routes, tests::lazy_state};
    use axum::body::{to_bytes, Body};
    use axum::http::{Method, Request, StatusCode};
    use std::collections::BTreeSet;
    use tower::ServiceExt;

    fn listed() -> BTreeSet<(String, String)> {
        ROUTES
            .iter()
            .map(|(m, p, _)| ((*m).to_owned(), (*p).to_owned()))
            .collect()
    }

    #[test]
    fn the_ledger_lists_each_route_once() {
        assert_eq!(listed().len(), ROUTES.len());
    }

    /// An unknown path answers 404 with no body; a handler's own 404 has one. An empty body is
    /// sent, so that no handler gets as far as the database that is not there.
    #[tokio::test]
    async fn every_listed_route_is_served() {
        let st = lazy_state();
        let app = routes(&st).with_state(st);
        let mut missing = Vec::new();
        for (method, path, _) in ROUTES {
            // An unparsable id is refused by the extractor, before any query.
            let url: Vec<&str> = path
                .split('/')
                .map(|s| if s.starts_with(':') { "x" } else { s })
                .collect();
            let req = Request::builder()
                // OPTIONS reaches the path's method list without running the handler.
                .method(Method::OPTIONS)
                .uri(url.join("/"))
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            let allowed = res
                .headers()
                .get("allow")
                .map(|v| v.to_str().unwrap().to_owned())
                .unwrap_or_default();
            if res.status() == StatusCode::NOT_FOUND
                || !allowed.split(',').any(|m| m.trim() == *method)
            {
                missing.push(format!("{method} {path} (allows {allowed:?})"));
            }
            let _ = to_bytes(res.into_body(), 1 << 16).await;
        }
        assert!(missing.is_empty(), "not served: {missing:#?}");
    }

    /// Each `.route(` in the sources is in the ledger: the direction a request cannot show.
    #[test]
    fn every_registered_path_is_listed() {
        let paths: BTreeSet<&str> = ROUTES.iter().map(|(_, p, _)| *p).collect();
        let mut seen = 0;
        for (file, src) in api_sources() {
            for chunk in src.split(".route(").skip(1) {
                let path = chunk.split('"').nth(1).unwrap_or_default();
                let full = if path.starts_with("/healthz") || path.starts_with("/readyz") {
                    path.to_owned()
                } else {
                    format!("/api/v1{path}")
                };
                seen += 1;
                assert!(
                    paths.contains(full.as_str()),
                    "{file}: {full} is not listed"
                );
            }
        }
        assert!(seen > 60, "only {seen} registrations were read");
    }

    #[test]
    fn the_openapi_document_describes_exactly_the_listed_routes() {
        let mut described = BTreeSet::new();
        for (path, item) in &openapi::document().paths.paths {
            let path = path.replace('{', ":").replace('}', "");
            for (method, op) in [
                ("GET", &item.get),
                ("PUT", &item.put),
                ("POST", &item.post),
                ("DELETE", &item.delete),
                ("PATCH", &item.patch),
            ] {
                if op.is_some() {
                    described.insert((method.to_owned(), path.clone()));
                }
            }
        }
        let listed = listed();
        let missing: Vec<_> = listed.difference(&described).collect();
        let extra: Vec<_> = described.difference(&listed).collect();
        assert!(missing.is_empty(), "not described: {missing:#?}");
        assert!(extra.is_empty(), "described but not listed: {extra:#?}");
    }

    #[tokio::test]
    async fn every_tool_is_named_by_a_route_and_every_named_tool_exists() {
        let named: BTreeSet<String> = ROUTES
            .iter()
            .filter_map(|(_, _, m)| match m {
                Tool(t) => Some((*t).to_owned()),
                Exempt(_) => None,
            })
            .collect();
        let tools: BTreeSet<String> = crate::mcp::CensusMcp::new(lazy_state())
            .published_tools()
            .into_iter()
            .map(|t| t.name.into_owned())
            .collect();
        assert_eq!(named, tools);
    }

    /// The write exemption is for writes, and "not for tokens" is true of what carries it. A route
    /// with a tool is one a read-only token may call.
    #[test]
    fn every_exemption_is_what_it_says() {
        for (method, path, mcp) in ROUTES {
            let read = *method == "GET";
            assert_eq!(*mcp == NO_MCP_WRITE, !read, "{method} {path}");
            if !read || !path.starts_with("/api/v1") {
                continue;
            }
            let need = required(&Method::GET, &path["/api/v1".len()..]);
            let token_reads = match need {
                Need::Public => true,
                Need::Privilege(p) => TokenAccess::Read.allows(p) && p == Privilege::Read,
                Need::Both(..) | Need::Session => false,
            };
            match mcp {
                Tool(_) => assert!(token_reads, "{path} has a tool no token may use"),
                m if *m == NOT_FOR_TOKENS => assert!(!token_reads, "{path} is open to tokens"),
                Exempt(why) => assert!(why.len() > 20, "{path} does not say why"),
            }
        }
    }
}
