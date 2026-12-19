# Release Notes

<!-- ## Unreleased is where a shipped behaviour change waits for a version.
     /flashdeploy ships every push to main to the lab VM, so changes go live long before a release
     is tagged. Add a bullet here in the SAME commit that ships the change — anything a user or an
     API client could notice: response shapes, status codes, defaults, the meaning of a query,
     removed behaviour. At release time `/docs` folds this section into the new `## v<x>` heading
     and leaves an empty one behind. An empty Unreleased is the normal resting state; a missing one
     means someone deleted the mechanism. -->

## Unreleased

### Breaking changes

- **The Sites tree is Region → Country → State → Site → Building → Room.** Countries and states are chosen from the ISO 3166 list bundled with Census (Debian iso-codes, LGPL-2.1-or-later; nothing is fetched): `POST /api/v1/places` takes `code` (`JP`, `JP-13`) for them, names them from the list, and refuses a duplicate, an unknown code or a state outside its parent country. A state may be skipped, but a site now sits under a country or a state, no longer straight under a region (`422 invalid_value` on `parent_id`); sites already under a region stay where they are. Places return `code` and, for countries and states, `names` (`{"ja": "東京都"}`). `GET /api/v1/geo/countries` and `GET /api/v1/geo/countries/{code}/states` list what can be chosen.

- **Services are split into three tiers, linked only by "supports".** Business services are supported by applications, and applications by platforms (`tier: technical`). `PUT /api/v1/services/{id}/dependencies/{other}` accepts only a service one tier down (`422 wrong_tier` otherwise). The services API no longer takes or returns `parent_id`; a service's tier cannot change after creation (`422 field_not_writable`); a business service takes no configuration items (`422 tier_takes_no_members`). `GET /api/v1/services` returns `supported_by` and `supports` in place of `depends_on`, and `GET /api/v1/cis/{id}/services` adds `relation` (`member` or `through`), so a CI shows the business services it supports. The Services screen has one tab per tier.

### New Features

- **Places can be deleted.** `DELETE /api/v1/places/{id}` (and "Delete" on the Sites screen, after a confirmation) removes a place with nothing in it; its aliases go with it and the audit log keeps what it was. A place that still holds places, racks or configuration items is refused with `422 place_not_empty`, naming which in `field`; an observed cloud place answers `422 place_is_observed`.

- **First runnable skeleton.** census-core answers `GET /healthz`, `GET /readyz` and `GET /api/v1/about`; the WebUI shows whether the server and its database answer.
- **Runs as three containers** (postgres, core, web). `docker compose up -d --build` starts the whole stack with the WebUI on port 8280.
- **Configuration items API.** `GET`/`POST /api/v1/cis` and `GET`/`PATCH /api/v1/cis/{id}` list, create and change a CI's common fields (name, lifecycle, place, owning team). A field whose source of truth is the device (a serial, a PC's name) is refused with `422 field_not_writable`; PCs and cloud resources cannot be created by hand. A CI is retired, never deleted, and every change is written to the audit log. The database now holds the whole data-model foundation (places, teams, observations, links, review queue, services). `GET /api/v1/ci-vocabulary` lists the kinds, which of them a person may create and which fields a person may write.
- **Configuration items screen.** The WebUI lists CIs, narrowed by kind and read 100 at a time, and adds one through a dialog that offers only the kinds a person may create. Each CI opens its own page with its ledger fields; "Edit" changes the fields its kind lets a person write (name, lifecycle) and is not shown for a kind with none.
- **The WebUI takes the mock's shape.** A left menu (Overview; Ledger: Configuration items, Services, Sites; Operations: Review queue; Intake: Sources; Settings) and a search box that finds configuration items by name.
  - **Overview** shows how many devices have both an owner and a service, the open review items, the sources, and the configuration items by kind.
  - **Configuration items** can be narrowed by kind, name, site and owner team; each CI's page is split into Overview, Ledger & observed, Services, Sources and History, and its edit dialog sets the site and the owner team.
  - **Sites** (regions, sites, buildings, rooms, with aliases and racks; at `/sites`), **Services** (business services, applications and platforms on their own tabs, with criticality, owner, what supports what, and member CIs) and **Settings** (teams and vendors) are new. **Review queue** and **Sources** list what the observation intake will fill.
- **API:** `/api/v1/places`, `/places/{id}/aliases`, `/place-aliases/{id}`, `/racks`, `/teams`, `/parties`, `/services` (with `/dependencies/{other}` and `/members/{ci_id}`), `/cis/{id}/services`, `/cis/{id}/history`, `/overview`, `/review-items` and `/sources`. `GET /api/v1/cis` takes `q`, `place_id` and `owner_team_id` and returns `place_name` and `owner_team_name`. Every ledger write, removals included, is in the audit log.
- **Site IDs.** A site can carry a site ID (letters, digits, `-`, `_`, `.`; up to 32). No two sites share one, whatever its case. Set it when adding or editing a site; it shows in the site tree and the site's details. The API takes it as `site_code` on `POST /places` and `PATCH /places/{id}`. In the site tree a site reads as its ID, then its name, and the dialogs ask for the ID first.
- **Resizable tree pane.** On Sites and Services, drag the handle between the tree and the details (or focus it and use the arrow keys) to set the tree's width; double-click puts it back. Each screen remembers its width in this browser. A long name in the tree now stays on one line, cut short with an ellipsis; hover it for the whole name.
- **Folding the site tree.** A place with places under it has a ▶ that folds them away and back (→ and ← do the same on the focused row). Everything starts open; the folded branches are remembered in this browser, and opening a place from a link unfolds the branches above it.
- **Where a site is.** A site now carries a time zone (chosen from the IANA list, its own country's zones first, each with its current offset from UTC, shown with the local time), latitude and longitude (a link opens them on Google Maps), a postal code, and an address. The API takes `time_zone`, `latitude`, `longitude`, `postal_code` and `address` on `POST /places` and `PATCH /places/{id}`, and lists the zones at `GET /api/v1/geo/time-zones`.
- **English and local names.** A site, building or room can carry a name in the local language beside its English one (`name_local`), and a site an address in the local language (`address_local`). An **English / Local** switch on the site tree chooses which name the WebUI shows, in the tree, the CI list and the CI pages; a place with no local name shows its English one. The CI list and service members now return `place_name_local`.
- **People and team members.** A person can be added by hand, with an English name, a local name and an email address (one person per address). A person can be in several teams; on **Teams**, choosing a team shows its members, and people join or leave it there. New API: `GET|POST /people`, `PATCH /people/{id}`, `PUT|DELETE /teams/{id}/members/{person_id}`; `GET /teams` returns `member_count`.

- **Read Yagra and NetBox (prototype).** On **Sources**, add a Yagra or NetBox source with its URL and a read-only API token, then read it with **Run now** or every N hours (1–168; blank is by hand only). Each read takes everything: a device whose serial number another source already linked joins that configuration item, one only named like an existing item waits in the review queue, and anything else becomes a new unclassified item there. A read that fails says why and what to check: the name does not resolve, nothing answers on the port, no answer in time, the certificate is untrusted, names another host or has expired, the token was refused, or the HTTP status. A source can carry a **Trusted certificate** (PEM): a server presenting exactly that certificate is accepted whatever name it carries, which is how a self-signed tool is read; a CA pasted there is trusted with the usual name check. A configuration item's **Sources** shows what each source sees of it, with the source and how long ago, and the configuration item list shows each item's **Model** and **OS** as its source reports them, their headers marked as observed. New API: `POST /sources`, `PATCH /sources/{id}`, `POST|GET /sources/{id}/runs`, `GET /cis/{id}/observations`; `GET /sources` adds the schedule and the last run, and never returns a token. Pointing a source at a new URL takes its token again.

### Improvements

- **Teams, People and Vendors are in the menu.** They moved out of Settings into the Ledger group of the left menu; Settings is gone, and old `/settings` links land on Teams or Vendors.
- **A way to add an owner.** When no team exists yet, the Owner field in the service and CI dialogs links to **Teams**.

### Security

- **The place and service trees cannot be made to loop, and a loop cannot stall the server.** Moves within a tree now run one at a time, the check for "would this move create a loop" ends even if a loop exists, and a service can have only one parent.
- **Observed cloud regions and zones cannot be changed by hand.** `PATCH /api/v1/places/{id}` on one, and `POST /api/v1/racks` into one, answer `422 place_is_observed`.
