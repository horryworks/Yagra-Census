-- SPDX-License-Identifier: AGPL-3.0-only
-- The data-model foundation (ADR-005, first slice ADR-009).
--
-- Three layers: observations (sources, observed_objects) -> links (ci_links) -> ledger
-- (config_items and one table per kind). Only ci_links joins the two layers, and an id from
-- another system never becomes a Census key or a ledger column (ADR-004).
--
-- Every enum-like TEXT column carries a CHECK that copies a Rust enum in
-- `crates/census-core/src/domain`. The Rust enum is canonical; a test compares the two.
-- Census ids are UUIDv7, issued by census-core (PostgreSQL 17 has no uuidv7()).

-- ---------------------------------------------------------------------------------------------
-- Places
-- ---------------------------------------------------------------------------------------------

CREATE TABLE places (
    id          UUID PRIMARY KEY,
    parent_id   UUID REFERENCES places (id),
    level       TEXT NOT NULL CHECK (level IN ('region', 'site', 'building', 'room',
                                               'cloud', 'cloud_region', 'cloud_zone')),
    name        TEXT NOT NULL CHECK (length(btrim(name)) > 0),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX places_parent_idx ON places (parent_id);

-- Another name a place goes by (a Yagra folder, a NetBox site name, a cloud label).
-- `match_key` is the folded form (case and whitespace) that observations are matched on.
CREATE TABLE place_aliases (
    id          UUID PRIMARY KEY,
    place_id    UUID NOT NULL REFERENCES places (id) ON DELETE CASCADE,
    alias       TEXT NOT NULL CHECK (length(btrim(alias)) > 0),
    match_key   TEXT NOT NULL UNIQUE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A rack sits in a place. Census records which rack a device is in, not its U position.
CREATE TABLE racks (
    id          UUID PRIMARY KEY,
    place_id    UUID NOT NULL REFERENCES places (id),
    name        TEXT NOT NULL CHECK (length(btrim(name)) > 0),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (place_id, name)
);

-- ---------------------------------------------------------------------------------------------
-- Organisation (people and departments arrive with the IdP import)
-- ---------------------------------------------------------------------------------------------

CREATE TABLE teams (
    id          UUID PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE CHECK (length(btrim(name)) > 0),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Carriers, maintenance vendors, resellers and makers.
CREATE TABLE parties (
    id          UUID PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE CHECK (length(btrim(name)) > 0),
    contact     JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ---------------------------------------------------------------------------------------------
-- Ledger: the CI base type and one table per kind
-- ---------------------------------------------------------------------------------------------

CREATE TABLE config_items (
    id              UUID PRIMARY KEY,
    kind            TEXT NOT NULL CHECK (kind IN ('network_device', 'device_stack', 'server', 'vm',
                                                  'cloud_resource', 'pc', 'circuit',
                                                  'certificate', 'domain')),
    name            TEXT NOT NULL CHECK (length(btrim(name)) > 0),
    lifecycle       TEXT NOT NULL DEFAULT 'active'
                         CHECK (lifecycle IN ('planned', 'active', 'spare', 'retired')),
    review          TEXT NOT NULL DEFAULT 'confirmed'
                         CHECK (review IN ('confirmed', 'unclassified')),
    place_id        UUID REFERENCES places (id),
    owner_team_id   UUID REFERENCES teams (id),
    custom          JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    retired_at      TIMESTAMPTZ,
    -- A retired CI carries the time it was retired, and only a retired one does.
    CHECK ((lifecycle = 'retired') = (retired_at IS NOT NULL))
);
CREATE INDEX config_items_kind_idx ON config_items (kind, id);
CREATE INDEX config_items_place_idx ON config_items (place_id);
CREATE INDEX config_items_owner_team_idx ON config_items (owner_team_id);

CREATE TABLE device_stacks (
    ci_id   UUID PRIMARY KEY REFERENCES config_items (id) ON DELETE CASCADE,
    role    TEXT
);

-- Each physical box is its own CI; a stack member points at its stack.
CREATE TABLE network_devices (
    ci_id           UUID PRIMARY KEY REFERENCES config_items (id) ON DELETE CASCADE,
    role            TEXT,
    rack_id         UUID REFERENCES racks (id),
    stack_ci_id     UUID REFERENCES device_stacks (ci_id)
);
CREATE INDEX network_devices_stack_idx ON network_devices (stack_ci_id);

CREATE TABLE servers (
    ci_id   UUID PRIMARY KEY REFERENCES config_items (id) ON DELETE CASCADE,
    rack_id UUID REFERENCES racks (id)
);

CREATE TABLE circuits (
    ci_id           UUID PRIMARY KEY REFERENCES config_items (id) ON DELETE CASCADE,
    carrier_id      UUID REFERENCES parties (id),
    circuit_ref     TEXT,
    bandwidth_kbps  BIGINT CHECK (bandwidth_kbps > 0),
    a_end           TEXT,
    z_end           TEXT,
    sla             TEXT
);

CREATE TABLE certificates (
    ci_id       UUID PRIMARY KEY REFERENCES config_items (id) ON DELETE CASCADE,
    usage_note  TEXT
);

CREATE TABLE domains (
    ci_id       UUID PRIMARY KEY REFERENCES config_items (id) ON DELETE CASCADE,
    registrar_id UUID REFERENCES parties (id)
);

-- ---------------------------------------------------------------------------------------------
-- Observations
-- ---------------------------------------------------------------------------------------------

CREATE TABLE sources (
    id          UUID PRIMARY KEY,
    delivery    TEXT NOT NULL CHECK (delivery IN ('push', 'pull', 'manual', 'csv')),
    -- Which pull adapter reads it; only a pull source has one.
    adapter     TEXT CHECK ((delivery = 'pull') = (adapter IS NOT NULL)),
    -- What tool it is ("Zabbix"). Display only; processing never branches on it (ADR-005).
    tool_label  TEXT,
    name        TEXT NOT NULL UNIQUE CHECK (length(btrim(name)) > 0),
    -- Higher wins when two sources report the same field. Manual entry is the lowest.
    precedence  INTEGER NOT NULL DEFAULT 100,
    enabled     BOOLEAN NOT NULL DEFAULT TRUE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- The one manual source: in standalone use, people enter device-authoritative values through it,
-- so they land in the observation layer and never in the ledger (ADR-005).
INSERT INTO sources (id, delivery, name, precedence)
VALUES ('00000000-0000-7000-8000-000000000001', 'manual', 'Manual entry', 0);

CREATE TABLE observed_objects (
    id              UUID PRIMARY KEY,
    source_id       UUID NOT NULL REFERENCES sources (id),
    -- The id inside that source (a Yagra node id, an ARN). Never a Census key (ADR-004).
    external_id     TEXT NOT NULL,
    object_kind     TEXT NOT NULL,
    first_seen      TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen       TIMESTAMPTZ NOT NULL DEFAULT now(),
    gone_at         TIMESTAMPTZ,
    hostname        TEXT,
    vendor          TEXT,
    model           TEXT,
    serials         TEXT[] NOT NULL DEFAULT '{}',
    os              TEXT,
    os_version      TEXT,
    primary_ip      INET,
    macs            MACADDR[] NOT NULL DEFAULT '{}',
    place_hint      TEXT,
    raw             JSONB NOT NULL DEFAULT '{}'::jsonb,
    UNIQUE (source_id, external_id)
);
CREATE INDEX observed_objects_serials_idx ON observed_objects USING GIN (serials);
CREATE INDEX observed_objects_hostname_idx ON observed_objects (lower(hostname));
CREATE INDEX observed_objects_ip_idx ON observed_objects (primary_ip);

-- Joins an observed object (or one part of it: a stack member's serial) to a CI.
-- `part` is '' for the whole object so the pair can be a plain primary key.
CREATE TABLE ci_links (
    observed_object_id  UUID NOT NULL REFERENCES observed_objects (id) ON DELETE CASCADE,
    part                TEXT NOT NULL DEFAULT '',
    ci_id               UUID NOT NULL REFERENCES config_items (id),
    linked_by           TEXT NOT NULL CHECK (linked_by IN ('auto', 'person')),
    rule                TEXT,
    linked_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    linked_by_user      TEXT,
    PRIMARY KEY (observed_object_id, part),
    CHECK ((linked_by = 'auto') = (rule IS NOT NULL))
);
CREATE INDEX ci_links_ci_idx ON ci_links (ci_id);

-- ---------------------------------------------------------------------------------------------
-- Review queue
-- ---------------------------------------------------------------------------------------------

CREATE TABLE review_items (
    id                  UUID PRIMARY KEY,
    kind                TEXT NOT NULL CHECK (kind IN ('unclassified', 'retire_candidate',
                                                      'field_drift', 'link_candidate',
                                                      'missing_tags')),
    ci_id               UUID REFERENCES config_items (id),
    observed_object_id  UUID REFERENCES observed_objects (id) ON DELETE CASCADE,
    field               TEXT,
    ledger_value        JSONB,
    observed_value      JSONB,
    status              TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved')),
    resolution          TEXT CHECK (resolution IN ('take_observed', 'fix_ledger', 'ignore')),
    reason              TEXT,
    resolved_by         TEXT,
    resolved_at         TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (ci_id IS NOT NULL OR observed_object_id IS NOT NULL),
    CHECK ((status = 'resolved') = (resolution IS NOT NULL AND resolved_at IS NOT NULL)),
    -- "Ignore" needs a reason (ADR-005).
    CHECK (resolution IS DISTINCT FROM 'ignore' OR reason IS NOT NULL)
);
CREATE INDEX review_items_open_idx ON review_items (kind, created_at) WHERE status = 'open';

-- ---------------------------------------------------------------------------------------------
-- Service catalogue
-- ---------------------------------------------------------------------------------------------

CREATE TABLE services (
    id              UUID PRIMARY KEY,
    tier            TEXT NOT NULL CHECK (tier IN ('business', 'application', 'technical')),
    name            TEXT NOT NULL UNIQUE CHECK (length(btrim(name)) > 0),
    criticality     SMALLINT NOT NULL DEFAULT 3 CHECK (criticality BETWEEN 1 AND 5),
    owner_team_id   UUID REFERENCES teams (id),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE service_relations (
    from_service_id UUID NOT NULL REFERENCES services (id) ON DELETE CASCADE,
    to_service_id   UUID NOT NULL REFERENCES services (id) ON DELETE CASCADE,
    relation        TEXT NOT NULL CHECK (relation IN ('parent_of', 'depends_on')),
    PRIMARY KEY (from_service_id, to_service_id, relation),
    CHECK (from_service_id <> to_service_id)
);

-- A CI's criticality is the highest of its services', computed on read, never stored (ADR-005).
CREATE TABLE service_members (
    service_id  UUID NOT NULL REFERENCES services (id) ON DELETE CASCADE,
    ci_id       UUID NOT NULL REFERENCES config_items (id),
    PRIMARY KEY (service_id, ci_id)
);
CREATE INDEX service_members_ci_idx ON service_members (ci_id);

-- ---------------------------------------------------------------------------------------------
-- Audit: every ledger write, with who, when, before and after
-- ---------------------------------------------------------------------------------------------

CREATE TABLE audit_log (
    id          UUID PRIMARY KEY,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    actor       TEXT NOT NULL,
    entity      TEXT NOT NULL,
    entity_id   UUID NOT NULL,
    action      TEXT NOT NULL CHECK (action IN ('create', 'update')),
    before      JSONB,
    after       JSONB NOT NULL
);
CREATE INDEX audit_log_entity_idx ON audit_log (entity, entity_id, at);
