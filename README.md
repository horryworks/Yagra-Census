# Yagra Census

The CMDB of the Yagra Suite — sites, devices, IPAM, circuits, services and licences,
built on observed facts. *Census reflects reality. You add meaning.*

> Status: v0.1.2 — Sign-in hardening, public images with a signed build record

## Installation

Requirements: Docker with Compose, on x86-64. From a release, take `docker-compose.deploy.yml` and
`census.env.example` into an empty directory. The images are public: no sign-in is needed.

```sh
cp census.env.example .env && chmod 600 .env     # set CENSUS_IMAGE_TAG and CENSUS_DB_PASSWORD
docker compose -f docker-compose.deploy.yml up -d
```

The WebUI is on http://localhost:8280. Census has no HTTPS yet: to reach it from a network, put a
reverse proxy with a certificate in front rather than opening the port (`CENSUS_WEB_BIND`), and name the
proxy in `CENSUS_TRUSTED_PROXIES` so that one person's failed sign-ins do not hold up the others. Keep your own
changes in `.env` and `docker-compose.local.yml`; `docker-compose.deploy.yml` belongs to the release.

## AI clients (MCP) and the API

Census has an [MCP](https://modelcontextprotocol.io/) server at `/mcp`, on the WebUI's own address. An AI
client can look things up in the ledger; it cannot change anything.

1. In **Settings › API tokens**, make a token with **MCP (AI clients)** ticked and **Read only** access.
2. Give the client the address and the token. For Claude Code:

   ```sh
   claude mcp add --transport http yagra-census http://localhost:8280/mcp \
     --header "Authorization: Bearer <token>"
   ```

- What a tool returns goes to the provider of the AI you connect. That includes names, addresses and
  people's email addresses.
- Census has no HTTPS yet, so away from this machine the token crosses the network in the clear unless a
  reverse proxy with a certificate is in front.
- The audit log, users, tokens and sign-in settings are not available through MCP.
- `CENSUS_ENABLE_MCP=false` in `.env` switches it off. `CENSUS_MCP_ALLOWED_HOSTS` limits the host names it
  answers to.

The REST API is under `/api/v1`, and describes itself (OpenAPI 3.1) at `/api/v1/openapi.json`.

## Development

Requirements: Rust (1.90+), Node.js 24, Docker (Docker Desktop or Docker in WSL).

Run everything in containers:

```sh
docker compose up -d --build         # WebUI on http://localhost:8280
```

Or work from the checkout:

```sh
docker compose up -d postgres        # PostgreSQL on localhost:55433
cargo run --bin census-core          # API on :8180
cd web && npm ci && npm run dev      # WebUI on http://localhost:5180
```

The first start creates the account `admin`: its password is `CENSUS_ADMIN_PASSWORD`, or a random one
written once to census-core's log. All ports are published on 127.0.0.1 only.

## Contributing

Bug reports, feature requests and questions are welcome as
[GitHub Issues](https://github.com/horryworks/Yagra-Census/issues). **Pull requests are not being
accepted at this time** — see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

AGPL-3.0-only. See [LICENSE](LICENSE).
