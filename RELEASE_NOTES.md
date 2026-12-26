# Release Notes

<!-- ## Unreleased is where a shipped behaviour change waits for a version.
     /flashdeploy ships every push to main to the lab VM, so changes go live long before a release
     is tagged. Add a bullet here in the SAME commit that ships the change — anything a user or an
     API client could notice: response shapes, status codes, defaults, the meaning of a query,
     removed behaviour. At release time `/docs` folds this section into the new `## v<x>` heading
     and leaves an empty one behind. An empty Unreleased is the normal resting state; a missing one
     means someone deleted the mechanism. -->

## Unreleased

### Improvements

- **Every operation in the OpenAPI document has an `operationId` of its own,** as `<tag>_<name>`: `list` is now `cis_list`, `places_list` and so on. Client generators no longer drop or rename the ones that clashed. A client generated before gets new method names when it is generated again; paths and answers are unchanged.
- **The left menu shows its groups more clearly.** Headings are now bold and as large as the items, and the items sit indented under them.

## v0.1.2 — Sign-in hardening, public images with a signed build record

### Improvements

- **The images are public.** Installing and upgrading need no sign-in to the registry, and `CENSUS_REGISTRY_TOKEN` can stay empty.
- **The images are built by GitHub Actions from the release's tag,** with a signed record of the commit they came from: `gh attestation verify oci://ghcr.io/horryworks/census-core:<tag> --repo horryworks/Yagra-Census`.

### Security

- **Failed sign-ins can no longer fill the memory or slow the rest down.** What is remembered of them is limited, and passwords are checked a few at a time; when too many wait, a sign-in gets a 429.
- **Starting a single sign-on no longer asks the identity provider each time.** Its description is kept for 5 minutes.
- **Behind a reverse proxy, one person's failed sign-ins no longer make the others wait,** once `.env` names the proxy in `CENSUS_TRUSTED_PROXIES`. If it does not, census-core's log says which address it sees.

## v0.1.1 — MCP server for AI clients, token surfaces, OpenAPI

### New Features

- **An MCP server for AI clients, at `/mcp`.** 22 read-only tools look up items, places, services, addresses, contracts, renewals, the review queue and the sources. It is on after the upgrade and always asks for a token; `CENSUS_ENABLE_MCP=false` switches it off. What a tool returns goes to the provider of the AI you connect.
- **An API token says where it may be used:** the REST API, MCP, or both. Tokens made before keep the REST API only, and `POST /api/v1/api-tokens` without `surfaces` makes such a token. A token used elsewhere gets a 401.
- **The REST API describes itself** (OpenAPI 3.1) at `/api/v1/openapi.json`, without signing in.

## v0.1.0 — First release

### New Features

**The ledger**

- **Configuration items.** Network devices, stacks, servers, virtual machines, PCs, cloud resources, circuits, certificates, domains and published host names, each with a list and a page of its own. People enter what a tool cannot know (site, owner team, lifecycle, services); what a source observes is shown beside it and cannot be typed over. An item is retired, never deleted.
- **Sites.** One tree: Region → Country → State → Site → Building → Room, with countries and states from the ISO 3166 list Census carries. A site has a site ID, a status, a time zone, a position and an address; places have aliases, a name in the local language, and racks. A place or a rack with nothing in it can be deleted.
- **Services in three tiers.** Business services are supported by applications, and applications by platforms. A platform or an application lists the items it runs on, and each item shows the business services that depend on it.
- **IP address management.** Prefixes as a tree (IPv4 and IPv6, by VRF) with the addresses each holds, and a list of every address.
- **Contracts, licences and renewals.** What each contract entitles and how much is used, and what ends within 3, 6 or 12 months. People record the decision, the owner, the notice period and a note. Amounts are not kept yet.
- **Teams, people and vendors.** A person can be in several teams, and has an English and a local name.
- **Custom fields** (text, number, date or a list) for every kind of item or some of them.

**Reading other tools**

- **Sources:** Yagra, NetBox, Cisco Meraki, Microsoft Graph (Entra ID, Intune, Defender, Microsoft 365, Azure), Google Cloud, AWS, Huawei Cloud, VMware vCenter, Proxmox VE, Redfish (iDRAC, iLO, XClarity and others) and Akamai. Each is read with read-only credentials, by hand or every N hours. Census works without any of them.
- **What has been tried on the real thing:** Yagra and Proxmox VE 9.2. The others were tested only against stand-ins that answer as their documentation says.
- **One item for one device.** A device two sources see joins one item by serial number. One that only shares a name with an item waits in the review queue. A machine without a real serial is never merged by it.
- **Records follow their source.** A site, prefix, address, contract or person that a source fills is read-only while the source keeps sending it, and can be edited again after that.
- **Review queue.** New devices nobody has confirmed, possible matches, and items their source no longer shows (retire candidates, after a number of days you set for each kind). A source that is stopped or cannot be reached puts nothing there.
- **A failed read says why:** the name does not resolve, nothing answers, the certificate is not trusted, or the credential was refused. A self-signed certificate can be pasted as trusted. A part that cannot be read keeps what it showed before.

**Screens**

- **English and Japanese, light and dark.** Kept with your account, like the choice between English and local place names.
- **Lists show everything, and narrow by any column.** A search box, a filter on each column (contains, or excludes) and sorting by a click. Search across all items is in the top bar.
- **Overview** shows how many devices have both an owner and a service, what waits for review, and the state of the sources.

**Access**

- **Sign-in and four roles:** Admin, Editor, Finance and Viewer. Use local passwords, or your identity provider (OpenID Connect) with its groups mapped to roles. The first start creates `admin` with the password in `CENSUS_ADMIN_PASSWORD`, or a random one written once to the log.
- **An audit log of every change:** who, when, from where, and what it was before. It can be searched and exported as CSV.
- **A REST API** under `/api/v1`, the one the screens use, with API tokens (read-only, or read-write for the ledger) that can expire and be revoked. The whole ledger exports as one JSON file, without secrets.

**Running it**

- **Runs in your own network with Docker Compose.** `docker-compose.deploy.yml` and `.env` (from `census.env.example`) start it on x86-64. Only the WebUI has a port, on 127.0.0.1 until you open it. There is no telemetry and no licence check, and it works with no internet connection.
- **Every outbound connection is listed** under Settings, with a proxy setting and one switch that pauses all sources.
- **Upgrades from the WebUI.** Settings › Upgrade lists the releases, says what a move would change, backs the database up and moves. If the new version does not start, the one before is put back. The images are private for now, so this needs `CENSUS_REGISTRY_TOKEN` in `.env`.
- **The upgrade container (`census-updater`) holds the host's Docker socket,** so an Admin can act as root on that host. To leave it out, set `profiles: ["never"]` for it in `docker-compose.local.yml`; everything else still works.
- **Census serves HTTP, not HTTPS.** Put a reverse proxy with a certificate in front of it before opening it to others.
