-- SPDX-License-Identifier: AGPL-3.0-only
-- People and team members (ADR-016). A person is entered by hand for now; once an IdP is
-- imported, a person linked to it takes their name and email from it (the link lives in its own
-- table, ADR-004). A person may be in several teams, with no role inside one.
CREATE TABLE people (
    id          UUID PRIMARY KEY,
    name        TEXT NOT NULL CHECK (length(btrim(name)) > 0),
    name_local  TEXT,
    email       TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
-- One person per address, whatever its case.
CREATE UNIQUE INDEX people_email_key ON people (lower(email));

CREATE TABLE team_members (
    team_id     UUID NOT NULL REFERENCES teams (id),
    person_id   UUID NOT NULL REFERENCES people (id),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (team_id, person_id)
);
CREATE INDEX team_members_person_idx ON team_members (person_id);
