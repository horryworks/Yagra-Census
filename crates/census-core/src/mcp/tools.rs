// SPDX-License-Identifier: AGPL-3.0-only
//! The tools (ADR-029). Each reads one or a few REST routes as its caller and folds the answers.
//! `api/route_table.rs` says which routes each one stands for; a test holds the two together.
//!
//! The REST lists come whole, for screens that filter as you type. A model pays for every row, so
//! here they are filtered and cut into pages first ([`Paged`]).
//!
//! A `description` is the only thing a model reads before it picks a tool: say what the answer
//! holds and what it does not.

use axum::http::request::Parts;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{tool, tool_router, ErrorData};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{CensusMcp, Refused};
use crate::auth::Caller;
use crate::domain::{CloudProvider, ContractKind, Decision, Kind, PrefixStatus};

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 500;
/// How many of an item's audit entries `get_ci` gives.
const HISTORY_ENTRIES: usize = 20;

type Answer = Result<CallToolResult, ErrorData>;

/// The caller `/mcp`'s bearer check found. Without one nothing is read.
fn caller(ctx: &RequestContext<RoleServer>) -> Result<Caller, ErrorData> {
    ctx.extensions
        .get::<Parts>()
        .and_then(|p| p.extensions.get::<Caller>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("no caller", None))
}

/// A read's outcome as a tool result. A refusal is a result too, marked as an error, so the model
/// sees the code (`not_found`, `invalid_value` with its field) and can correct itself.
fn answer(r: Result<Value, Refused>) -> Answer {
    Ok(match r {
        Ok(v) => CallToolResult::success(vec![ContentBlock::text(v.to_string())]),
        Err(Refused(body)) => CallToolResult::error(vec![ContentBlock::text(body.to_string())]),
    })
}

fn not_found() -> Refused {
    Refused(json!({ "error": "not_found" }))
}

fn refused_field(field: &str) -> Refused {
    Refused(json!({ "error": "invalid_value", "field": field }))
}

/// The page size asked for.
fn page_size(limit: Option<usize>) -> Result<usize, Refused> {
    match limit.unwrap_or(DEFAULT_LIMIT) {
        n if (1..=MAX_LIMIT).contains(&n) => Ok(n),
        _ => Err(refused_field("limit")),
    }
}

/// Which rows of a list, and how many.
#[derive(Debug, Default, Deserialize, JsonSchema)]
struct Paged {
    /// Only rows with this text in them, any case; the tool's description says in which fields.
    q: Option<String>,
    /// The most rows to return, 1 to 500 (50 when absent).
    limit: Option<usize>,
    /// Rows to skip: `next_offset` of the page before.
    offset: Option<usize>,
}

fn rows(v: Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a,
        _ => Vec::new(),
    }
}

/// Whether a field holds `needle` (lower case): a string, or a list with such a string in it.
fn holds(v: &Value, needle: &str) -> bool {
    match v {
        Value::String(s) => s.to_lowercase().contains(needle),
        Value::Array(a) => a.iter().any(|x| holds(x, needle)),
        _ => false,
    }
}

/// `row[field] == want`, and any row when nothing is wanted.
fn is(row: &Value, field: &str, want: Option<&str>) -> bool {
    want.is_none_or(|w| row[field].as_str() == Some(w))
}

fn wants_id(id: Option<Uuid>) -> Option<String> {
    id.map(|id| id.to_string())
}

impl Paged {
    /// The rows with `q` in one of `fields`, cut to the page.
    fn cut(&self, all: Vec<Value>, fields: &[&str]) -> Result<Value, Refused> {
        let limit = page_size(self.limit)?;
        let offset = self.offset.unwrap_or(0);
        let needle = self.q.as_deref().unwrap_or("").trim().to_lowercase();
        let hits: Vec<Value> = all
            .into_iter()
            .filter(|r| needle.is_empty() || fields.iter().any(|f| holds(&r[*f], &needle)))
            .collect();
        let total = hits.len();
        let items: Vec<Value> = hits.into_iter().skip(offset).take(limit).collect();
        let end = offset.saturating_add(items.len());
        let mut out = json!({ "total": total, "items": items });
        if !items.is_empty() && end < total {
            out["next_offset"] = json!(end);
        }
        Ok(out)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListCis {
    kind: Option<Kind>,
    /// Part of the item's name, any case.
    q: Option<String>,
    /// Only items placed directly in this place (list_places), not in the places under it.
    place_id: Option<Uuid>,
    /// Only items this team owns (list_teams).
    owner_team_id: Option<Uuid>,
    /// The most items to return, 1 to 500 (50 when absent).
    limit: Option<usize>,
    /// `next_after` of the page before.
    after: Option<Uuid>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ById {
    id: Uuid,
}

// Enumerated, not free text: a value that does not exist is then refused, where a filter would
// answer "none".

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Level {
    Region,
    Country,
    State,
    Site,
    Building,
    Room,
    Cloud,
    CloudRegion,
    CloudZone,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Level::Region => "region",
            Level::Country => "country",
            Level::State => "state",
            Level::Site => "site",
            Level::Building => "building",
            Level::Room => "room",
            Level::Cloud => "cloud",
            Level::CloudRegion => "cloud_region",
            Level::CloudZone => "cloud_zone",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Tier {
    Business,
    Application,
    /// Shown as "Platform" in the WebUI.
    Technical,
}

impl Tier {
    fn as_str(self) -> &'static str {
        match self {
            Tier::Business => "business",
            Tier::Application => "application",
            Tier::Technical => "technical",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListPlaces {
    /// One level of the tree.
    level: Option<Level>,
    /// Only the places directly under this one.
    parent_id: Option<Uuid>,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListPeople {
    /// Only the members of this team (list_teams).
    team_id: Option<Uuid>,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListServices {
    tier: Option<Tier>,
    /// Only services this team owns (list_teams).
    owner_team_id: Option<Uuid>,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListPrefixes {
    status: Option<PrefixStatus>,
    /// Only prefixes of this site (list_places).
    site_id: Option<Uuid>,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListAddresses {
    /// A prefix in CIDR form (`192.0.2.0/24`): only the addresses inside it. One address with
    /// its whole length (`192.0.2.10/32`) finds that address.
    within: Option<String>,
    /// With `within`: the VRF to look in. Absent is the table without a name.
    vrf: Option<String>,
    /// Only the addresses of this item.
    ci_id: Option<Uuid>,
    /// The most addresses to return, 1 to 500 (50 when absent).
    limit: Option<usize>,
    /// Rows to skip: `next_offset` of the page before.
    offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListContracts {
    kind: Option<ContractKind>,
    decision: Option<Decision>,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListRenewals {
    /// How far ahead to look: 3 (when absent), 6 or 12.
    months: Option<u8>,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListReview {
    /// `open` (when absent) or `resolved`.
    status: Option<String>,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListCloud {
    provider: CloudProvider,
    #[serde(flatten)]
    page: Paged,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ConfigSection {
    /// Item kinds, lifecycles, and which fields a person may write for each kind.
    CiVocabulary,
    /// The fields this deployment added to items.
    CustomFields,
    /// What each role may do.
    Roles,
    /// Days until an unseen item becomes a retire candidate, per kind, and when a value is stale.
    Intake,
    /// The proxy, and whether all sources are paused.
    Outbound,
    /// Every destination Census connects to.
    Destinations,
}

impl ConfigSection {
    fn path(self) -> &'static str {
        match self {
            ConfigSection::CiVocabulary => "/ci-vocabulary",
            ConfigSection::CustomFields => "/custom-fields",
            ConfigSection::Roles => "/roles",
            ConfigSection::Intake => "/settings/intake",
            ConfigSection::Outbound => "/settings/outbound",
            ConfigSection::Destinations => "/outbound",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
struct GetConfig {
    section: ConfigSection,
}

/// The bodies, apart from rmcp: a test can call these as any caller.
impl CensusMcp {
    async fn list(&self, c: &Caller, path: &str) -> Result<Vec<Value>, Refused> {
        self.get(c, path, &[]).await.map(rows)
    }

    async fn cis(&self, c: &Caller, p: ListCis) -> Result<Value, Refused> {
        let mut q = vec![("limit", page_size(p.limit)?.to_string())];
        if let Some(k) = p.kind {
            q.push(("kind", k.as_str().to_owned()));
        }
        q.extend(p.q.map(|t| ("q", t)));
        q.extend(wants_id(p.place_id).map(|v| ("place_id", v)));
        q.extend(wants_id(p.owner_team_id).map(|v| ("owner_team_id", v)));
        q.extend(wants_id(p.after).map(|v| ("after", v)));
        self.get(c, "/cis", &q).await
    }

    async fn ci(&self, c: &Caller, id: Uuid) -> Result<Value, Refused> {
        // The item first: an id that is not one is then a single `not_found`.
        let item = self.get(c, &format!("/cis/{id}"), &[]).await?;
        // One more than is given tells whether the list was cut.
        let of_item = [
            ("ci_id", id.to_string()),
            ("limit", (MAX_LIMIT + 1).to_string()),
        ];
        let (services, observations, history) = (
            format!("/cis/{id}/services"),
            format!("/cis/{id}/observations"),
            format!("/cis/{id}/history"),
        );
        let (services, observations, history, addresses) = tokio::try_join!(
            self.get(c, &services, &[]),
            self.get(c, &observations, &[]),
            self.list(c, &history),
            self.get(c, "/ip-addresses", &of_item),
        )?;
        let mut addresses = rows(addresses);
        let more_addresses = addresses.len() > MAX_LIMIT;
        addresses.truncate(MAX_LIMIT);
        Ok(json!({
            "item": item,
            "services": services,
            "observations": observations,
            "ip_addresses": addresses,
            "more_ip_addresses": more_addresses,
            "history_total": history.len(),
            "history": history.into_iter().take(HISTORY_ENTRIES).collect::<Vec<_>>(),
        }))
    }

    async fn places(&self, c: &Caller, p: ListPlaces) -> Result<Value, Refused> {
        let parent = wants_id(p.parent_id);
        let mut all = self.list(c, "/places").await?;
        all.retain(|r| {
            is(r, "level", p.level.map(Level::as_str)) && is(r, "parent_id", parent.as_deref())
        });
        let fields = [
            "name",
            "name_local",
            "code",
            "site_code",
            "address",
            "address_local",
        ];
        p.page.cut(all, &fields)
    }

    async fn place(&self, c: &Caller, id: Uuid) -> Result<Value, Refused> {
        let all = self.list(c, "/places").await?;
        let by_id = |id: &str| all.iter().find(|r| r["id"].as_str() == Some(id));
        let id = id.to_string();
        let place = by_id(&id).ok_or_else(not_found)?;
        // From the top down. The tree has no loops, and the count ends the walk if it ever had.
        let mut path = Vec::new();
        let mut at = place;
        while let Some(up) = at["parent_id"].as_str().and_then(by_id) {
            path.insert(
                0,
                json!({ "id": up["id"], "level": up["level"], "name": up["name"] }),
            );
            at = up;
            if path.len() > all.len() {
                break;
            }
        }
        let children: Vec<Value> = all
            .iter()
            .filter(|r| r["parent_id"].as_str() == Some(&id))
            .map(|r| {
                json!({ "id": r["id"], "level": r["level"], "name": r["name"],
                        "ci_count": r["ci_count"] })
            })
            .collect();
        let aliases = format!("/places/{id}/aliases");
        let (aliases, mut racks) =
            tokio::try_join!(self.get(c, &aliases, &[]), self.list(c, "/racks"))?;
        racks.retain(|r| r["place_id"].as_str() == Some(&id));
        Ok(
            json!({ "place": place, "path": path, "children": children, "aliases": aliases,
                   "racks": racks }),
        )
    }

    async fn people(&self, c: &Caller, p: ListPeople) -> Result<Value, Refused> {
        let mut all = self.list(c, "/people").await?;
        if let Some(t) = wants_id(p.team_id) {
            all.retain(|r| holds(&r["team_ids"], &t));
        }
        p.page.cut(all, &["name", "name_local", "email"])
    }

    async fn services(&self, c: &Caller, p: ListServices) -> Result<Value, Refused> {
        let team = wants_id(p.owner_team_id);
        let mut all = self.list(c, "/services").await?;
        all.retain(|r| {
            is(r, "tier", p.tier.map(Tier::as_str)) && is(r, "owner_team_id", team.as_deref())
        });
        p.page.cut(all, &["name", "owner_team_name"])
    }

    async fn service(&self, c: &Caller, id: Uuid) -> Result<Value, Refused> {
        let all = self.list(c, "/services").await?;
        let id = id.to_string();
        let service = all
            .iter()
            .find(|r| r["id"].as_str() == Some(&id))
            .ok_or_else(not_found)?;
        let named = |field: &str| -> Vec<Value> {
            all.iter()
                .filter(|r| r["id"].as_str().is_some_and(|x| holds(&service[field], x)))
                .map(|r| json!({ "id": r["id"], "tier": r["tier"], "name": r["name"] }))
                .collect()
        };
        let mut out = service.clone();
        out["supported_by"] = json!(named("supported_by"));
        out["supports"] = json!(named("supports"));
        let members = self.list(c, &format!("/services/{id}/members")).await?;
        Ok(json!({
            "service": out,
            "members_total": members.len(),
            "members": members.into_iter().take(MAX_LIMIT).collect::<Vec<_>>(),
        }))
    }

    async fn prefixes(&self, c: &Caller, p: ListPrefixes) -> Result<Value, Refused> {
        let q: Vec<_> = p
            .status
            .map(|s| ("status", s.as_str().to_owned()))
            .into_iter()
            .collect();
        let site = wants_id(p.site_id);
        let mut all = rows(self.get(c, "/prefixes", &q).await?);
        all.retain(|r| is(r, "site_id", site.as_deref()));
        p.page
            .cut(all, &["cidr", "vrf", "description", "site_name"])
    }

    async fn addresses(&self, c: &Caller, p: ListAddresses) -> Result<Value, Refused> {
        let limit = page_size(p.limit)?;
        let offset = p.offset.unwrap_or(0);
        // One more than asked for tells whether another page follows.
        let mut q = vec![
            ("limit", (limit + 1).to_string()),
            ("offset", offset.to_string()),
        ];
        q.extend(p.within.map(|v| ("within", v)));
        q.extend(p.vrf.map(|v| ("vrf", v)));
        q.extend(wants_id(p.ci_id).map(|v| ("ci_id", v)));
        let mut items = rows(self.get(c, "/ip-addresses", &q).await?);
        let more = items.len() > limit;
        items.truncate(limit);
        let mut out = json!({ "items": items });
        if more {
            out["next_offset"] = json!(offset + limit);
        }
        Ok(out)
    }

    async fn contracts(&self, c: &Caller, p: ListContracts) -> Result<Value, Refused> {
        let mut all = self.list(c, "/contracts").await?;
        all.retain(|r| {
            is(r, "kind", p.kind.map(ContractKind::as_str))
                && is(r, "decision", p.decision.map(Decision::as_str))
        });
        p.page.cut(all, &CONTRACT_FIELDS)
    }

    async fn renewals(&self, c: &Caller, p: ListRenewals) -> Result<Value, Refused> {
        let q = [("months", p.months.unwrap_or(3).to_string())];
        let all = rows(self.get(c, "/renewals", &q).await?);
        p.page.cut(all, &CONTRACT_FIELDS)
    }

    async fn review(&self, c: &Caller, p: ListReview) -> Result<Value, Refused> {
        let q: Vec<_> = p.status.map(|s| ("status", s)).into_iter().collect();
        let all = rows(self.get(c, "/review-items", &q).await?);
        p.page.cut(all, &["kind", "ci_name", "field"])
    }

    async fn sources(&self, c: &Caller) -> Result<Value, Refused> {
        let mut all = self.list(c, "/sources").await?;
        for r in &mut all {
            // A certificate in PEM is a page of noise; whether there is one is enough.
            if let Some(o) = r.as_object_mut() {
                let pinned = o.remove("ca_cert").is_some_and(|v| !v.is_null());
                o.insert("has_ca_cert".into(), json!(pinned));
            }
        }
        Ok(json!({ "total": all.len(), "items": all }))
    }

    async fn cloud(&self, c: &Caller, p: ListCloud, what: &str) -> Result<Value, Refused> {
        let path = format!("/cloud/{}/{what}", p.provider.as_str());
        let all = self.list(c, &path).await?;
        let fields = [
            "name",
            "resource_type",
            "account",
            "account_name",
            "region",
            "zone",
        ];
        p.page.cut(all, &fields)
    }

    async fn system_health(&self, c: &Caller) -> Result<Value, Refused> {
        let (mut health, build) = tokio::try_join!(
            self.get(c, "/health", &[]),
            self.get(c, "/about/build", &[])
        )?;
        health["build"] = build;
        Ok(health)
    }
}

const CONTRACT_FIELDS: [&str; 5] = [
    "name",
    "party_name",
    "reference",
    "owner_team_name",
    "notes",
];

#[tool_router(router = ledger_router, vis = "pub(super)")]
impl CensusMcp {
    #[tool(
        description = "Counts to start from: items of each kind, open review items, sources, and how \
                       many devices have both an owner team and a service."
    )]
    async fn get_overview(&self, ctx: RequestContext<RoleServer>) -> Answer {
        answer(self.get(&caller(&ctx)?, "/overview", &[]).await)
    }

    #[tool(
        description = "Find configuration items (network devices, servers, VMs, PCs, cloud resources, \
                       circuits, certificates, domains, published host names) by kind, name, place or \
                       owner team, in the order they were created. Each has its ledger fields and the \
                       observed vendor, model and OS. Retired items are included; see `lifecycle`. To \
                       find an item by IP address use list_ip_addresses."
    )]
    async fn list_cis(
        &self,
        Parameters(p): Parameters<ListCis>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.cis(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "Everything about one item: its ledger fields, what each source observes of it \
                       (serials, model, OS, when last seen, gone or not), its IP addresses (at most \
                       500; when `more_ip_addresses` is true, list_ip_addresses with `ci_id` gives \
                       all), the services it is in (`member`) and those they support (`through`), \
                       and its 20 newest changes."
    )]
    async fn get_ci(
        &self,
        Parameters(p): Parameters<ById>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.ci(&caller(&ctx)?, p.id).await)
    }

    #[tool(
        description = "Places: regions, countries, states, sites, buildings and rooms. `q` looks in the \
                       names, codes and addresses. `ci_count` counts only the items placed directly \
                       there."
    )]
    async fn list_places(
        &self,
        Parameters(p): Parameters<ListPlaces>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.places(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "One place: its details, the places above it (`path`, from the top) and directly \
                       under it, its other names and its racks. Its items come from list_cis with \
                       `place_id`."
    )]
    async fn get_place(
        &self,
        Parameters(p): Parameters<ById>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.place(&caller(&ctx)?, p.id).await)
    }

    #[tool(
        description = "Teams, with how many items and services each owns and how many members it has. \
                       `q` looks in the name."
    )]
    async fn list_teams(
        &self,
        Parameters(p): Parameters<Paged>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        let r = self.list(&caller(&ctx)?, "/teams").await;
        answer(r.and_then(|all| p.cut(all, &["name"])))
    }

    #[tool(
        description = "People with their address and the ids of their teams. `q` looks in the names and \
                       the address."
    )]
    async fn list_people(
        &self,
        Parameters(p): Parameters<ListPeople>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.people(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "Vendors, carriers, resellers and makers, with the support contact. `q` looks in \
                       both."
    )]
    async fn list_vendors(
        &self,
        Parameters(p): Parameters<Paged>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        let r = self.list(&caller(&ctx)?, "/parties").await;
        answer(r.and_then(|all| p.cut(all, &["name", "support"])))
    }

    #[tool(
        description = "Services. Platforms (tier `technical`) support applications, and applications support business \
                       services. Criticality 1 is the most critical. `q` looks in the name and the \
                       owner team."
    )]
    async fn list_services(
        &self,
        Parameters(p): Parameters<ListServices>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.services(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "One service: the services that support it and that it supports, one tier away, by \
                       name, and the items it runs on (at most 500; `members_total` counts all)."
    )]
    async fn get_service(
        &self,
        Parameters(p): Parameters<ById>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.service(&caller(&ctx)?, p.id).await)
    }

    #[tool(
        description = "IP prefixes with their VRF, site and status, and how many recorded addresses \
                       each holds. `q` looks in the CIDR, VRF, description and site."
    )]
    async fn list_prefixes(
        &self,
        Parameters(p): Parameters<ListPrefixes>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.prefixes(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "Recorded IP addresses, with the item each belongs to: those inside a prefix, \
                       those of one item, or all. An address that is not listed is not recorded, \
                       which does not prove it is free. The answer has no `total`."
    )]
    async fn list_ip_addresses(
        &self,
        Parameters(p): Parameters<ListAddresses>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.addresses(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "Contracts, licences and subscriptions, soonest to end first, with the decision \
                       on renewal and the notice period. `q` looks in the name, vendor, reference, \
                       owner team and notes. Amounts are not kept."
    )]
    async fn list_contracts(
        &self,
        Parameters(p): Parameters<ListContracts>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.contracts(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "One contract with what it entitles: each product, how many, and how many are in \
                       use."
    )]
    async fn get_contract(
        &self,
        Parameters(p): Parameters<ById>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        let path = format!("/contracts/{}", p.id);
        answer(self.get(&caller(&ctx)?, &path, &[]).await)
    }

    #[tool(
        description = "Contracts that end within 3, 6 or 12 months, and those already past their end \
                       that nobody marked as cancelled, soonest first. `q` works as in list_contracts."
    )]
    async fn list_renewals(
        &self,
        Parameters(p): Parameters<ListRenewals>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.renewals(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "The review queue, newest first: new items nobody has confirmed, possible matches \
                       between a device and an item, and items their source no longer shows. `q` looks \
                       in the kind of question, the item's name and the field."
    )]
    async fn list_review_items(
        &self,
        Parameters(p): Parameters<ListReview>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.review(&caller(&ctx)?, p).await)
    }

    #[tool(
        description = "The sources Census reads (Yagra, NetBox, clouds, MDM and others), with each \
                       one's schedule, its counts and its last run. A failed or old last run means \
                       that what it observes may be out of date. Credentials are never returned."
    )]
    async fn list_sources(&self, ctx: RequestContext<RoleServer>) -> Answer {
        answer(self.sources(&caller(&ctx)?).await)
    }

    #[tool(
        description = "The 20 newest runs of one source: result, error code and what each changed."
    )]
    async fn get_source_runs(
        &self,
        Parameters(p): Parameters<ById>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        let path = format!("/sources/{}/runs", p.id);
        answer(self.get(&caller(&ctx)?, &path, &[]).await)
    }

    #[tool(
        description = "One cloud provider's resources as its sources see them now, with tags and the \
                       services they are in. `ci_id` is null until the resource is linked to an item. \
                       `q` looks in the name, type, account, region and zone."
    )]
    async fn list_cloud_resources(
        &self,
        Parameters(p): Parameters<ListCloud>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.cloud(&caller(&ctx)?, p, "resources").await)
    }

    #[tool(
        description = "One cloud provider's accounts, projects or subscriptions, with how many \
                       resources each holds. `q` looks in the id and the name."
    )]
    async fn list_cloud_accounts(
        &self,
        Parameters(p): Parameters<ListCloud>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.cloud(&caller(&ctx)?, p, "accounts").await)
    }

    #[tool(
        description = "How this deployment is set up, one section at a time. Secrets are left out."
    )]
    async fn get_config(
        &self,
        Parameters(p): Parameters<GetConfig>,
        ctx: RequestContext<RoleServer>,
    ) -> Answer {
        answer(self.get(&caller(&ctx)?, p.section.path(), &[]).await)
    }

    #[tool(
        description = "Census itself: its version, the database, the background jobs and when they last \
                       ran, failing sources, and storage."
    )]
    async fn get_system_health(&self, ctx: RequestContext<RoleServer>) -> Answer {
        answer(self.system_health(&caller(&ctx)?).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paged(q: &str, limit: Option<usize>, offset: Option<usize>) -> Paged {
        Paged {
            q: Some(q.to_owned()),
            limit,
            offset,
        }
    }

    #[test]
    fn a_page_counts_every_hit_and_points_to_the_next() {
        let all: Vec<Value> = (0..5)
            .map(|i| json!({ "name": format!("SW-{i}"), "id": "sw" }))
            .collect();
        let v = paged("sw-", Some(2), None)
            .cut(all.clone(), &["name"])
            .unwrap();
        assert_eq!((&v["total"], &v["next_offset"]), (&json!(5), &json!(2)));
        let v = paged("sw-", Some(2), Some(4))
            .cut(all.clone(), &["name"])
            .unwrap();
        assert_eq!(v["items"].as_array().unwrap().len(), 1);
        assert!(v.get("next_offset").is_none());
        // Past the end, and text that is only in a field the tool does not search.
        let v = paged("", None, Some(usize::MAX))
            .cut(all.clone(), &["name"])
            .unwrap();
        assert!(v.get("next_offset").is_none());
        let v = paged("sw", None, None)
            .cut(all.clone(), &["other"])
            .unwrap();
        assert_eq!(v["total"], json!(0));
        assert!(paged("", Some(0), None)
            .cut(all.clone(), &["name"])
            .is_err());
        assert!(paged("", Some(501), None).cut(all, &["name"]).is_err());
    }
}
