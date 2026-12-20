-- SPDX-License-Identifier: AGPL-3.0-only
-- Licences, first slice (ADR-021): contracts and what they entitle, filled by a source (Meraki
-- first). People add meaning only: the decision on renewal, the owning team, the notice period,
-- a note. No amounts until Census has sign-in.

CREATE TABLE contracts (
    id              UUID PRIMARY KEY,
    party_id        UUID REFERENCES parties (id),
    name            TEXT NOT NULL CHECK (length(btrim(name)) > 0),
    kind            TEXT NOT NULL CHECK (kind IN ('license', 'subscription', 'maintenance', 'support',
                                                  'circuit', 'certificate', 'domain')),
    -- The contract's own number, as its vendor writes it.
    reference       TEXT,
    starts_on       DATE,
    -- Empty for a contract that does not end.
    ends_on         DATE,
    -- What the source says of it ("OK", "License Required", "active"), kept as it says it.
    source_status   TEXT,
    -- The ledger's: what to do at renewal, who looks after it, how early notice must be given.
    decision        TEXT NOT NULL DEFAULT 'undecided'
                         CHECK (decision IN ('undecided', 'considering', 'renew', 'reduce', 'cancel')),
    owner_team_id   UUID REFERENCES teams (id),
    notice_days     INTEGER CHECK (notice_days BETWEEN 0 AND 730),
    notes           TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (starts_on IS NULL OR ends_on IS NULL OR starts_on <= ends_on)
);
CREATE INDEX contracts_ends_idx ON contracts (ends_on);

-- What a contract entitles: a product, what it is counted on, and how many.
CREATE TABLE entitlements (
    id          UUID PRIMARY KEY,
    contract_id UUID NOT NULL REFERENCES contracts (id) ON DELETE CASCADE,
    product     TEXT NOT NULL CHECK (length(btrim(product)) > 0),
    -- Whom it is given to: a person, a configuration item, or nobody in particular (a pool).
    binds_to    TEXT NOT NULL CHECK (binds_to IN ('person', 'ci', 'pool')),
    metric      TEXT NOT NULL CHECK (metric IN ('users', 'devices', 'cores', 'sockets', 'vms',
                                                'concurrent', 'capacity', 'flat')),
    -- Empty when it is not counted.
    quantity    INTEGER CHECK (quantity >= 0),
    -- How many are in use, when the source says.
    in_use      INTEGER CHECK (in_use >= 0),
    -- When this entitlement ends, if not with its contract.
    ends_on     DATE,
    -- Which organisation or tenant it belongs to, in words.
    scope       TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX entitlements_contract_idx ON entitlements (contract_id);

-- A source may fill contracts and entitlements too.
ALTER TABLE record_links DROP CONSTRAINT record_links_entity_check;
ALTER TABLE record_links ADD CONSTRAINT record_links_entity_check
    CHECK (entity IN ('place', 'prefix', 'ip_address', 'contract', 'entitlement'));

-- Meraki joins the pull adapters.
ALTER TABLE sources DROP CONSTRAINT sources_adapter_check;
ALTER TABLE sources ADD CONSTRAINT sources_adapter_check
    CHECK (adapter IS NULL OR adapter IN ('yagra', 'netbox', 'meraki'));

ALTER TABLE source_runs ADD COLUMN contracts INTEGER NOT NULL DEFAULT 0;
