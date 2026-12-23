-- SPDX-License-Identifier: AGPL-3.0-only
-- 0019_token_surfaces: where an API token may be used, the REST API or the MCP server (ADR-029).
--
-- reversible: adds a column with a default. Every token that exists keeps the REST API and gains
-- nothing. An older core ignores the column, so while it runs an MCP-only token also opens its REST
-- API, with the same access and owner.

ALTER TABLE api_tokens
    ADD COLUMN surfaces TEXT[] NOT NULL DEFAULT '{rest}'
        CHECK (cardinality(surfaces) > 0 AND surfaces <@ ARRAY['rest', 'mcp']);
