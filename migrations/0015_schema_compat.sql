-- 0015_schema_compat: how far back this schema can still be run (ADR-025 decision 9).
--
-- Migrations are expand-contract, so an older census-core reads a newer schema; the start-up
-- check that refused it is relaxed narrowly in `migrate.rs`. This table answers the other half:
-- whether a migration narrowed the schema in a way an older core cannot survive.
--
-- EMPTY MEANS REVERSIBLE. A migration that only adds things inserts nothing. One that drops or
-- retypes something an older core still reads, or rewrites values in place, inserts ONE row naming
-- the oldest census-core that can still run afterwards. The floor for a database is the highest
-- `min_core` among the rows whose migration has been applied there. `min_core` is a bare
-- MAJOR.MINOR.PATCH, compared as numbers in Rust (as text, 0.1.10 sorts before 0.1.9).
--
-- This migration declares no floor of its own: it arrives before Census's first release, so there
-- is no older release a rollback could reach.
--
-- Additive ⇒ an older core is unaffected.

CREATE TABLE schema_compat (
    migration_version BIGINT PRIMARY KEY,
    min_core          TEXT        NOT NULL,
    reason            TEXT        NOT NULL,
    declared_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
