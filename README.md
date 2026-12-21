# Yagra Census

The CMDB of the Yagra Suite — sites, devices, IPAM, circuits, services and licences,
built on observed facts. *Census reflects reality. You add meaning.*

> Status: early development. Nothing here is usable yet.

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
written once to census-core's log. All ports are published on 127.0.0.1 only: there is no HTTPS yet.

## License

AGPL-3.0-only. See [LICENSE](LICENSE).
