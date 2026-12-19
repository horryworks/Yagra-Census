-- SPDX-License-Identifier: AGPL-3.0-only
-- A site carries an optional site code a person gives it (ADR-014). Only the site level has one,
-- and no two sites share a code, whatever its case.
ALTER TABLE places ADD COLUMN site_code TEXT;
ALTER TABLE places ADD CONSTRAINT places_site_code_check
    CHECK (site_code IS NULL OR level = 'site');
CREATE UNIQUE INDEX places_site_code_idx ON places (lower(site_code)) WHERE site_code IS NOT NULL;
