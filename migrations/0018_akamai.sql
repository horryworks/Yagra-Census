-- SPDX-License-Identifier: AGPL-3.0-only
-- 0018_akamai: an Akamai source, and what a WAF says of a published host name (ADR-026).
--
-- reversible: re-adds the adapter CHECK wider and adds a table. An older core lists an Akamai
-- source and ends its runs as failed; it never reads the table.

ALTER TABLE sources DROP CONSTRAINT sources_adapter_check;
ALTER TABLE sources ADD CONSTRAINT sources_adapter_check
    CHECK (adapter IS NULL OR adapter IN ('yagra', 'netbox', 'meraki', 'msgraph', 'gcp',
                                          'vcenter', 'proxmox', 'aws', 'huawei', 'redfish',
                                          'akamai'));

-- One row per observed host name, in no vendor's words. `protection` copies `domain::Protection`.
CREATE TABLE observed_hostnames (
    observed_object_id  UUID PRIMARY KEY REFERENCES observed_objects (id) ON DELETE CASCADE,
    protection          TEXT NOT NULL
                             CHECK (protection IN ('protected', 'no_match_target', 'unprotected')),
    -- The WAF configurations that name it: [{"name": "...", "version": 12}].
    configurations      JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(configurations) = 'array'),
    policies            TEXT[] NOT NULL DEFAULT '{}'
);
