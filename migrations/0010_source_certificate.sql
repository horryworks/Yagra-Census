-- SPDX-License-Identifier: AGPL-3.0-only
-- A certificate a person pastes on a pull source (ADR-017): a self-signed server presenting
-- exactly it is trusted, and a CA among it signs for the usual name-checked kind. PEM text.
ALTER TABLE sources ADD COLUMN ca_cert TEXT
    CHECK (ca_cert IS NULL OR (delivery = 'pull' AND length(ca_cert) <= 65536));
