# Release Notes

<!-- ## Unreleased is where a shipped behaviour change waits for a version.
     /flashdeploy ships every push to main to the lab VM, so changes go live long before a release
     is tagged. Add a bullet here in the SAME commit that ships the change — anything a user or an
     API client could notice: response shapes, status codes, defaults, the meaning of a query,
     removed behaviour. At release time `/docs` folds this section into the new `## v<x>` heading
     and leaves an empty one behind. An empty Unreleased is the normal resting state; a missing one
     means someone deleted the mechanism. -->

## Unreleased

### New Features

- **First runnable skeleton.** census-core answers `GET /healthz`, `GET /readyz` and `GET /api/v1/about`; the WebUI shows whether the server and its database answer.
- **Runs as three containers** (postgres, core, web). `docker compose up -d --build` starts the whole stack with the WebUI on port 8280.
- **Configuration items API.** `GET`/`POST /api/v1/cis` and `GET`/`PATCH /api/v1/cis/{id}` list, create and change a CI's common fields (name, lifecycle, place, owning team). A field whose source of truth is the device (a serial, a PC's name) is refused with `422 field_not_writable`; PCs and cloud resources cannot be created by hand. A CI is retired, never deleted, and every change is written to the audit log. The database now holds the whole data-model foundation (places, teams, observations, links, review queue, services). `GET /api/v1/ci-vocabulary` lists the kinds, which of them a person may create and which fields a person may write.
- **Configuration items screen.** The WebUI lists CIs, narrowed by kind and read 100 at a time, and adds one through a dialog that offers only the kinds a person may create. Each CI opens its own page with its ledger fields; "Edit" changes the fields its kind lets a person write (name, lifecycle) and is not shown for a kind with none.
