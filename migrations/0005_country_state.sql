-- SPDX-License-Identifier: AGPL-3.0-only
-- The Sites tree gains Country and State levels, chosen from the bundled ISO 3166 list
-- (ADR-013). A country or state place carries its code; its name comes from the list.
ALTER TABLE places DROP CONSTRAINT places_level_check;
ALTER TABLE places ADD CONSTRAINT places_level_check
    CHECK (level IN ('region', 'country', 'state', 'site', 'building', 'room',
                     'cloud', 'cloud_region', 'cloud_zone'));

ALTER TABLE places ADD COLUMN code TEXT;
-- Exactly the country and state places carry a code.
ALTER TABLE places ADD CONSTRAINT places_code_check
    CHECK ((level IN ('country', 'state')) = (code IS NOT NULL));
-- One place per country and per state.
CREATE UNIQUE INDEX places_code_idx ON places (code) WHERE code IS NOT NULL;
