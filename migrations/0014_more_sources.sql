-- SPDX-License-Identifier: AGPL-3.0-only
-- More pull sources (ADR-020, ADR-024): Microsoft Graph, GCP, vCenter, Proxmox VE, AWS, Huawei
-- Cloud and Redfish. A source keeps its one secret in `token` and its other settings, which are
-- not secret, in `options`. People come from an identity source; cloud resources carry where
-- they are and who owns them.

-- Settings an adapter needs besides its URL and its secret (a tenant id, a region, a BMC list).
-- `intake/adapters.rs` says which keys each adapter takes.
ALTER TABLE sources ADD COLUMN options JSONB NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(options) = 'object');

ALTER TABLE sources DROP CONSTRAINT sources_adapter_check;
ALTER TABLE sources ADD CONSTRAINT sources_adapter_check
    CHECK (adapter IS NULL OR adapter IN ('yagra', 'netbox', 'meraki', 'msgraph', 'gcp',
                                          'vcenter', 'proxmox', 'aws', 'huawei', 'redfish'));
-- Redfish reads a list of BMCs rather than one URL.
ALTER TABLE sources DROP CONSTRAINT sources_pull_check;
ALTER TABLE sources ADD CONSTRAINT sources_pull_check
    CHECK (delivery <> 'pull' OR (token IS NOT NULL AND (url IS NOT NULL OR adapter = 'redfish')));

-- A person an identity source fills (Entra ID).
ALTER TABLE record_links DROP CONSTRAINT record_links_entity_check;
ALTER TABLE record_links ADD CONSTRAINT record_links_entity_check
    CHECK (entity IN ('place', 'prefix', 'ip_address', 'contract', 'entitlement', 'person'));
ALTER TABLE source_runs ADD COLUMN people INTEGER NOT NULL DEFAULT 0;

-- Where a cloud resource is and who owns it. The provider copies `domain::CloudProvider`.
ALTER TABLE observed_objects ADD COLUMN cloud_provider TEXT
    CHECK (cloud_provider IN ('aws', 'gcp', 'azure', 'huawei'));
-- The owning unit's id (a GCP project, an AWS account, an Azure subscription) and its name.
ALTER TABLE observed_objects ADD COLUMN cloud_account TEXT;
ALTER TABLE observed_objects ADD COLUMN cloud_account_name TEXT;
-- The provider's own name for the type (`microsoft.compute/virtualmachines`).
ALTER TABLE observed_objects ADD COLUMN resource_type TEXT;
ALTER TABLE observed_objects ADD COLUMN region TEXT;
ALTER TABLE observed_objects ADD COLUMN zone TEXT;
ALTER TABLE observed_objects ADD COLUMN tags JSONB NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(tags) = 'object');
ALTER TABLE observed_objects ADD CONSTRAINT observed_objects_cloud_check
    CHECK ((cloud_provider IS NULL) = (cloud_account IS NULL));
CREATE INDEX observed_objects_cloud_idx ON observed_objects (cloud_provider)
    WHERE cloud_provider IS NOT NULL AND gone_at IS NULL;
