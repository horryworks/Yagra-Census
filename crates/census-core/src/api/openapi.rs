// SPDX-License-Identifier: AGPL-3.0-only
//! The API's OpenAPI document (ADR-029, from Yagra ADR-035), generated from the handlers and their
//! types. Each domain module declares its part next to its handlers (`Doc`); [`document`] merges
//! them. It is committed as `web/src/api/openapi.json`, and `schema.d.ts` is generated from that.
//!
//! Nothing in the language ties a registered route to its `#[utoipa::path]`: `super::route_table` does.

use axum::{routing::get, Json, Router};
use utoipa::openapi::path::{Operation, PathItem};
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

use super::AppState;

/// The bearer scheme, which a derive cannot express.
struct Bearer;

impl Modify for Bearer {
    fn modify(&self, doc: &mut utoipa::openapi::OpenApi) {
        doc.components
            .get_or_insert_with(Default::default)
            .add_security_scheme(
                "bearer",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .description(Some(
                            "A session token from `POST /api/v1/session`, or an API token \
                             (`cat_…`, Settings › API tokens) whose surfaces include `rest`. An \
                             API token never does more than its owner may, and never manages \
                             sources, settings, users or tokens.",
                        ))
                        .build(),
                ),
            );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Yagra Census API",
        description = "The REST API of Yagra Census, the one its own screens use.",
        license(name = "AGPL-3.0-only", identifier = "AGPL-3.0-only"),
    ),
    modifiers(&Bearer),
    security(("bearer" = [])),
)]
struct Root;

/// The endpoints of no domain: this document and the two probes.
#[derive(OpenApi)]
#[openapi(paths(serve, super::healthz, super::readyz))]
struct Doc;

/// Every domain's part, by the file it comes from, in the router's order.
fn parts() -> Vec<(&'static str, utoipa::openapi::OpenApi)> {
    vec![
        ("openapi", Doc::openapi()),
        ("about", super::about::Doc::openapi()),
        ("cis", super::cis::Doc::openapi()),
        ("cloud", super::cloud::Doc::openapi()),
        ("places", super::places::Doc::openapi()),
        ("org", super::org::Doc::openapi()),
        ("services", super::services::Doc::openapi()),
        ("overview", super::overview::Doc::openapi()),
        ("sources", super::sources::Doc::openapi()),
        ("ipam", super::ipam::Doc::openapi()),
        ("contracts", super::contracts::Doc::openapi()),
        ("session", super::session::Doc::openapi()),
        ("access", super::access::Doc::openapi()),
        ("system", super::system::Doc::openapi()),
        ("upgrade", super::upgrade::Doc::openapi()),
        ("fields", super::fields::Doc::openapi()),
        ("audit", super::audit::Doc::openapi()),
    ]
}

/// The whole document. A merge keeps one schema per name without a word, so two types of one name
/// are caught by a test.
pub(crate) fn document() -> utoipa::openapi::OpenApi {
    let mut doc = Root::openapi();
    for (_, part) in parts() {
        doc.merge(part);
    }
    for item in doc.paths.paths.values_mut() {
        for op in operations_mut(item) {
            name_with_tag(op);
        }
    }
    doc
}

/// `<tag>_<handler>`, as in `cis_list`. utoipa names an operation after its handler alone, and the
/// domains share names (`list`, `create`), while OpenAPI wants every `operationId` to be unique.
fn name_with_tag(op: &mut Operation) {
    let tag = op.tags.as_ref().and_then(|t| t.first());
    if let (Some(tag), Some(id)) = (tag, &op.operation_id) {
        op.operation_id = Some(format!("{tag}_{id}"));
    }
}

fn operations_mut(item: &mut PathItem) -> impl Iterator<Item = &mut Operation> {
    [
        &mut item.get,
        &mut item.put,
        &mut item.post,
        &mut item.delete,
        &mut item.options,
        &mut item.head,
        &mut item.patch,
        &mut item.trace,
    ]
    .into_iter()
    .flatten()
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/openapi.json", get(serve))
}

/// Open without signing in: it describes the product, the same on every deployment.
#[utoipa::path(
    get, path = "/api/v1/openapi.json", tag = "meta",
    summary = "This document",
    responses((status = 200, description = "OK", body = Object)),
    security(()),
)]
async fn serve() -> Json<utoipa::openapi::OpenApi> {
    Json(document())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn no_two_domains_give_one_schema_name_two_shapes() {
        let mut seen: BTreeMap<String, (&'static str, serde_json::Value)> = BTreeMap::new();
        let mut clashes = Vec::new();
        for (part, doc) in parts() {
            for (name, schema) in doc.components.map(|c| c.schemas).unwrap_or_default() {
                let shape = serde_json::to_value(&schema).unwrap();
                match seen.get(&name) {
                    Some((first, s)) if *s != shape => {
                        clashes.push(format!("{name}: {first} and {part}"));
                    }
                    Some(_) => {}
                    None => {
                        seen.insert(name, (part, shape));
                    }
                }
            }
        }
        assert!(seen.len() > 60, "only {} schemas were read", seen.len());
        assert!(clashes.is_empty(), "rename one of each: {clashes:?}");
    }

    /// Client generators and docs tools drop or rename an operation whose id is taken.
    #[test]
    fn every_operation_has_an_id_of_its_own() {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        let mut wrong = Vec::new();
        for (path, mut item) in document().paths.paths {
            for op in operations_mut(&mut item) {
                let tag = op.tags.as_ref().and_then(|t| t.first());
                let id = op.operation_id.clone().unwrap_or_default();
                if !tag.is_some_and(|t| id.starts_with(&format!("{t}_"))) {
                    wrong.push(format!("{path}: `{id}` is not `<tag>_<handler>`"));
                }
                if let Some(first) = seen.insert(id.clone(), path.clone()) {
                    wrong.push(format!("`{id}`: {first} and {path}"));
                }
            }
        }
        assert!(seen.len() > 90, "only {} operations were read", seen.len());
        assert!(wrong.is_empty(), "rename a handler or its tag: {wrong:#?}");
    }

    /// Set `UPDATE_OPENAPI=1` to write the file instead.
    #[test]
    fn the_committed_document_is_current() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/api/openapi.json");
        let mut now = document().to_pretty_json().unwrap();
        now.push('\n');
        if std::env::var_os("UPDATE_OPENAPI").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &now).unwrap();
            return;
        }
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            committed == now,
            "web/src/api/openapi.json is stale. Run\n  UPDATE_OPENAPI=1 cargo test \
             the_committed_document_is_current\nand then `npm run generate:api` in web/."
        );
    }

    /// The one thing utoipa does not check: that `body =` names the type the handler returns.
    /// Handlers whose answer is not a plain `Json<T>` are skipped, and the floor says how many
    /// were compared.
    #[test]
    fn every_documented_body_is_the_type_its_handler_returns() {
        let squeeze = |s: &str| s.split_whitespace().collect::<String>();
        let mut compared = 0;
        let mut wrong = Vec::new();
        for (file, src) in crate::api::route_table::api_sources() {
            for chunk in src.split("#[utoipa::path(").skip(1) {
                let (attr, after) = chunk.split_once("\n)]").expect("a closed attribute");
                let sig = after.split_once('{').map_or("", |(s, _)| s);
                let Some(ret) = sig.split_once("->").map(|(_, r)| squeeze(r)) else {
                    continue;
                };
                let Some(ret) = ret.split_once("Json<").and_then(|(_, r)| {
                    let r = r.strip_suffix(",ApiError>").unwrap_or(r);
                    let r = r.strip_suffix(")").unwrap_or(r);
                    r.strip_suffix('>').map(str::to_owned)
                }) else {
                    continue;
                };
                let ret = match ret.strip_prefix("&'static[") {
                    Some(r) => format!("Vec<{}>", r.trim_end_matches(']')),
                    None => ret,
                };
                let Some(doc) = attr
                    .lines()
                    .find(|l| l.contains("(status = 20"))
                    .and_then(|l| l.split_once("body = "))
                    .map(|(_, b)| squeeze(b.trim_end_matches([',', ')'])))
                else {
                    continue;
                };
                compared += 1;
                let untyped = doc == "Object" && (ret == "Value" || ret.contains("OpenApi"));
                if !untyped && doc != ret {
                    wrong.push(format!("{file}: documents {doc}, returns {ret}"));
                }
            }
        }
        assert!(compared > 65, "only {compared} handlers were compared");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
    /// A handler that names its status answers with the one documented.
    #[test]
    fn every_documented_status_is_the_one_its_handler_answers() {
        let mut compared = 0;
        let mut wrong = Vec::new();
        for (file, src) in crate::api::route_table::api_sources() {
            for chunk in src.split("#[utoipa::path(").skip(1) {
                let (attr, after) = chunk.split_once("\n)]").expect("a closed attribute");
                let handler = after.split("\n}\n").next().unwrap_or_default();
                let Some(name) = handler
                    .split_once("Ok((StatusCode::")
                    .and_then(|(_, r)| r.split_once(','))
                    .map(|(n, _)| n)
                else {
                    continue;
                };
                let code = match name {
                    "OK" => 200,
                    "CREATED" => 201,
                    "ACCEPTED" => 202,
                    other => panic!("{file}: teach this test {other}"),
                };
                compared += 1;
                if !attr.contains(&format!("(status = {code},")) {
                    wrong.push(format!("{file}: answers {code}: {}", attr.trim()));
                }
            }
        }
        assert!(compared > 12, "only {compared} handlers were compared");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
