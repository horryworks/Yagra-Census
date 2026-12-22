# Yagra Census

The CMDB of the Yagra Suite — sites, devices, IPAM, circuits, services and licences,
built on observed facts. *Census reflects reality. You add meaning.*

> Status: early development. Nothing here is usable yet.

## Installation

Requirements: Docker with Compose, on x86-64. From a release, take `docker-compose.deploy.yml` and
`census.env.example` into an empty directory. While the images are private, sign in once with a GitHub
token that has `read:packages`: `docker login ghcr.io`.

```sh
cp census.env.example .env && chmod 600 .env     # set CENSUS_IMAGE_TAG and CENSUS_DB_PASSWORD
docker compose -f docker-compose.deploy.yml up -d
```

The WebUI is on http://localhost:8280. Census has no HTTPS yet: to reach it from a network, put a
reverse proxy with a certificate in front rather than opening the port (`CENSUS_WEB_BIND`). Keep your own
changes in `.env` and `docker-compose.local.yml`; `docker-compose.deploy.yml` belongs to the release.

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

## License

AGPL-3.0-only. See [LICENSE](LICENSE).
