-- SPDX-License-Identifier: AGPL-3.0-only
-- IPAM, first slice (ADR-019): prefixes and IP addresses, a site's status, and the links that say
-- which source fills a Census record. People enter these records, or a source fills them.

-- Whether a site is in use. Every place has one; only a site's means much yet.
ALTER TABLE places ADD COLUMN status TEXT NOT NULL DEFAULT 'active'
    CHECK (status IN ('planned', 'active', 'retired'));

-- A range of addresses. Its parent is the smallest prefix in the same VRF that holds it, worked
-- out on read and never stored, so a wider prefix added later takes its place in the tree.
CREATE TABLE prefixes (
    id          UUID PRIMARY KEY,
    cidr        CIDR NOT NULL,
    -- A routing table's name. Empty (NULL) for the one table a network without VRFs has.
    vrf         TEXT CHECK (vrf IS NULL OR length(btrim(vrf)) > 0),
    site_id     UUID REFERENCES places (id),
    status      TEXT NOT NULL DEFAULT 'active'
                     CHECK (status IN ('container', 'active', 'reserved', 'deprecated')),
    description TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX prefixes_cidr_vrf_idx ON prefixes (cidr, coalesce(vrf, ''));
CREATE INDEX prefixes_cidr_gist_idx ON prefixes USING gist (cidr inet_ops);
CREATE INDEX prefixes_site_idx ON prefixes (site_id);

-- One address, with the prefix length it is configured with. Its prefix is the longest one in
-- the same VRF that holds it, worked out on read.
CREATE TABLE ip_addresses (
    id              UUID PRIMARY KEY,
    -- The host address alone; `prefix_length` carries the mask it is configured with.
    address         INET NOT NULL CHECK (masklen(address) = CASE WHEN family(address) = 4 THEN 32 ELSE 128 END),
    prefix_length   SMALLINT NOT NULL CHECK (prefix_length BETWEEN 0 AND 128),
    vrf             TEXT CHECK (vrf IS NULL OR length(btrim(vrf)) > 0),
    status          TEXT NOT NULL DEFAULT 'active'
                         CHECK (status IN ('active', 'reserved', 'deprecated', 'dhcp', 'slaac')),
    dns_name        TEXT,
    description     TEXT,
    ci_id           UUID REFERENCES config_items (id),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (prefix_length <= CASE WHEN family(address) = 4 THEN 32 ELSE 128 END)
);
CREATE UNIQUE INDEX ip_addresses_address_vrf_idx ON ip_addresses (address, coalesce(vrf, ''));
CREATE INDEX ip_addresses_gist_idx ON ip_addresses USING gist (address inet_ops);
CREATE INDEX ip_addresses_ci_idx ON ip_addresses (ci_id);

-- Which source fills a Census record, and under which id of its own. The source's id lives only
-- here (ADR-004). One source owns a record; while its link is not gone, the fields that source
-- owns are not a person's to write (ADR-003).
CREATE TABLE record_links (
    source_id   UUID NOT NULL REFERENCES sources (id),
    entity      TEXT NOT NULL CHECK (entity IN ('place', 'prefix', 'ip_address')),
    external_id TEXT NOT NULL,
    entity_id   UUID NOT NULL,
    first_seen  TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen   TIMESTAMPTZ NOT NULL DEFAULT now(),
    gone_at     TIMESTAMPTZ,
    PRIMARY KEY (source_id, entity, external_id)
);
CREATE UNIQUE INDEX record_links_entity_idx ON record_links (entity, entity_id);

-- What a run read besides devices.
ALTER TABLE source_runs ADD COLUMN sites INTEGER NOT NULL DEFAULT 0;
ALTER TABLE source_runs ADD COLUMN prefixes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE source_runs ADD COLUMN addresses INTEGER NOT NULL DEFAULT 0;
-- Records a source sent that Census already has from elsewhere, or that it sent twice.
ALTER TABLE source_runs ADD COLUMN skipped INTEGER NOT NULL DEFAULT 0;
