-- SPDX-License-Identifier: AGPL-3.0-only
-- 0017_hostnames: a CI kind for the host names published on the internet (ADR-026). A registered
-- domain (`domain`) is something else: it has a registrar and an expiry date; a host name has
-- neither.
--
-- reversible: re-adds the kind CHECK wider. An older core lists and opens the new kind's rows as
-- plain text; it only refuses to edit them.

ALTER TABLE config_items DROP CONSTRAINT config_items_kind_check;
ALTER TABLE config_items ADD CONSTRAINT config_items_kind_check
    CHECK (kind IN ('network_device', 'device_stack', 'server', 'vm', 'cloud_resource', 'pc',
                    'circuit', 'certificate', 'domain', 'hostname'));
