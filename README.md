# Yagra Census

The CMDB of the Yagra Suite — sites, devices, IPAM, circuits, services and licences,
built on observed facts. *Census reflects reality. You add meaning.*

> Status: early development. Nothing here is usable yet.

## Development

Requirements: Rust (1.90+), Node.js 24, Docker (Docker Desktop or Docker in WSL).

```sh
docker compose up -d                 # PostgreSQL on localhost:55433
cargo run --bin census-core          # API on :8180
cd web && npm ci && npm run dev      # WebUI on http://localhost:5180
```

## License

AGPL-3.0-only. See [LICENSE](LICENSE).
