-- SPDX-License-Identifier: AGPL-3.0-only
-- Pull sources and their runs (ADR-017): Census reads Yagra or NetBox, by hand or every N hours.
-- A pull source is the opt-in for its outbound connection; nothing is read until one exists.

-- Where to read and with what. The token is never returned by the API.
ALTER TABLE sources ADD COLUMN url TEXT;
ALTER TABLE sources ADD COLUMN token TEXT;
-- Hours between scheduled runs; NULL is "by hand only".
ALTER TABLE sources ADD COLUMN interval_hours INTEGER CHECK (interval_hours BETWEEN 1 AND 168);
ALTER TABLE sources ADD COLUMN next_run_at TIMESTAMPTZ;
ALTER TABLE sources ADD CONSTRAINT sources_adapter_check
    CHECK (adapter IS NULL OR adapter IN ('yagra', 'netbox'));
ALTER TABLE sources ADD CONSTRAINT sources_pull_check
    CHECK (delivery <> 'pull' OR (url IS NOT NULL AND token IS NOT NULL));
ALTER TABLE sources ADD CONSTRAINT sources_schedule_check
    CHECK (interval_hours IS NULL OR delivery = 'pull');

-- One row per read of a pull source: who started it, how it ended, what it found.
CREATE TABLE source_runs (
    id              UUID PRIMARY KEY,
    source_id       UUID NOT NULL REFERENCES sources (id),
    trigger         TEXT NOT NULL CHECK (trigger IN ('manual', 'schedule')),
    started_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at     TIMESTAMPTZ,
    status          TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'ok', 'failed')),
    -- Why a run failed, as a code the screen translates (never a remote error's text).
    error           TEXT,
    -- The HTTP status behind `error`, when there was one.
    error_status    INTEGER,
    seen            INTEGER NOT NULL DEFAULT 0,
    new_objects     INTEGER NOT NULL DEFAULT 0,
    gone            INTEGER NOT NULL DEFAULT 0,
    linked          INTEGER NOT NULL DEFAULT 0,
    created_cis     INTEGER NOT NULL DEFAULT 0,
    candidates      INTEGER NOT NULL DEFAULT 0,
    CHECK ((status = 'running') = (finished_at IS NULL)),
    CHECK ((status = 'failed') = (error IS NOT NULL))
);
CREATE INDEX source_runs_source_idx ON source_runs (source_id, started_at DESC);
-- One run at a time per source, whoever started it.
CREATE UNIQUE INDEX source_runs_one_running ON source_runs (source_id) WHERE status = 'running';
