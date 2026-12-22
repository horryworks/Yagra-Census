-- 0016_release_check: the last look at the registry for releases to move to (ADR-025, step 3).
--
-- One row at most. A failed check keeps the tags of the last good one, and records why it failed.
-- `registry` is where the tags were read: after the host points Census at another registry, the
-- old list no longer counts.
--
-- Additive: an older core never reads it.

CREATE TABLE release_check (
    only_row     BOOLEAN PRIMARY KEY DEFAULT true CHECK (only_row),
    registry     TEXT        NOT NULL,
    checked_at   TIMESTAMPTZ NOT NULL,
    error        TEXT,
    error_status INTEGER,
    tags         TEXT[]      NOT NULL DEFAULT '{}'
);
