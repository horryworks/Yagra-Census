-- SPDX-License-Identifier: AGPL-3.0-only
-- Where a site is (ADR-015): its time zone, position, postal code and address, and a name and
-- address in the local language beside the English ones. All optional; all a person's to set.
ALTER TABLE places ADD COLUMN name_local TEXT;
ALTER TABLE places ADD COLUMN time_zone TEXT;
ALTER TABLE places ADD COLUMN latitude DOUBLE PRECISION;
ALTER TABLE places ADD COLUMN longitude DOUBLE PRECISION;
ALTER TABLE places ADD COLUMN postal_code TEXT;
ALTER TABLE places ADD COLUMN address TEXT;
ALTER TABLE places ADD COLUMN address_local TEXT;

-- A local name for the places people name themselves below the country; the rest is a site's.
ALTER TABLE places ADD CONSTRAINT places_name_local_check
    CHECK (name_local IS NULL OR level IN ('site', 'building', 'room'));
ALTER TABLE places ADD CONSTRAINT places_site_location_check
    CHECK (level = 'site' OR (time_zone IS NULL AND latitude IS NULL AND longitude IS NULL
                              AND postal_code IS NULL AND address IS NULL AND address_local IS NULL));
-- A position is both coordinates or neither, each in its range.
ALTER TABLE places ADD CONSTRAINT places_position_check
    CHECK ((latitude IS NULL) = (longitude IS NULL)
           AND (latitude IS NULL OR latitude BETWEEN -90 AND 90)
           AND (longitude IS NULL OR longitude BETWEEN -180 AND 180));
