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
