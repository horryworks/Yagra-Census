-- SPDX-License-Identifier: AGPL-3.0-only
-- Sign-in, roles, API tokens and the deployment settings (ADR-022). Everything here is additive:
-- new tables, a new nullable column, and a CHECK widened.

-- Who can sign in. A user is not a person in the ledger (`people`); `person_id` joins the two
-- when someone chooses to. An OIDC user's subject lives in `user_identities`, never here (ADR-004).
CREATE TABLE users (
    id              UUID PRIMARY KEY,
    username        TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    email           TEXT,
    role            TEXT NOT NULL CHECK (role IN ('admin', 'editor', 'finance', 'viewer')),
    auth_source     TEXT NOT NULL CHECK (auth_source IN ('local', 'oidc')),
    -- A PHC string for a local password; NULL for an OIDC user, who has none to check.
    password_hash   TEXT,
    enabled         BOOLEAN NOT NULL DEFAULT true,
    person_id       UUID REFERENCES people (id),
    preferences     JSONB NOT NULL DEFAULT '{}'::jsonb,
    last_sign_in_at TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (auth_source = 'oidc' OR password_hash IS NOT NULL)
);
CREATE UNIQUE INDEX users_username_key ON users (lower(username));

-- The IdP's subject for an OIDC user, per issuer.
CREATE TABLE user_identities (
    user_id     UUID NOT NULL REFERENCES users (id),
    issuer      TEXT NOT NULL,
    subject     TEXT NOT NULL,
    PRIMARY KEY (issuer, subject)
);
CREATE INDEX user_identities_user_idx ON user_identities (user_id);

-- A signed-in browser. Only the SHA-256 of the token is kept, so a copy of the table signs no one in.
CREATE TABLE sessions (
    token_hash  TEXT PRIMARY KEY,
    user_id     UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX sessions_user_idx ON sessions (user_id);

-- Long-lived tokens for scripts and other tools (Yagra ADR-028). Shown once, kept as SHA-256.
CREATE TABLE api_tokens (
    id              UUID PRIMARY KEY,
    name            TEXT NOT NULL,
    token_hash      TEXT NOT NULL UNIQUE,
    access          TEXT NOT NULL CHECK (access IN ('read', 'write')),
    owner_user_id   UUID NOT NULL REFERENCES users (id),
    expires_at      TIMESTAMPTZ,
    last_used_at    TIMESTAMPTZ,
    revoked_at      TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One row per settings group (`authentication`, `intake`, `outbound`). The id lets a settings
-- change be audited like any other row.
CREATE TABLE settings (
    key         TEXT PRIMARY KEY,
    id          UUID NOT NULL UNIQUE,
    value       JSONB NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Fields people add to configuration items (ledger: people own them). Their values live in
-- `config_items.custom`, which the foundation (0002) already has.
CREATE TABLE custom_fields (
    id          UUID PRIMARY KEY,
    key         TEXT NOT NULL UNIQUE CHECK (key ~ '^[a-z][a-z0-9_]{0,39}$'),
    label       TEXT NOT NULL,
    format      TEXT NOT NULL CHECK (format IN ('text', 'number', 'date', 'list')),
    choices     TEXT[] NOT NULL DEFAULT '{}',
    -- The CI kinds it applies to; empty = every kind people can edit.
    kinds       TEXT[] NOT NULL DEFAULT '{}',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- How a write arrived, beside who made it. Rows from before sign-in say nothing.
ALTER TABLE audit_log ADD COLUMN via TEXT
    CHECK (via IN ('webui', 'api_token', 'intake', 'system'));
ALTER TABLE audit_log DROP CONSTRAINT audit_log_action_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_action_check
    CHECK (action IN ('create', 'update', 'delete', 'sign_in', 'revoke'));
CREATE INDEX audit_log_at_idx ON audit_log (at DESC);
