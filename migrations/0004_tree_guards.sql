-- SPDX-License-Identifier: AGPL-3.0-only
-- A service has at most one parent (ADR-011 security fix). The API already replaces the parent
-- under a per-tree lock; this makes a second parent impossible whatever writes the table.
CREATE UNIQUE INDEX service_relations_one_parent_idx
    ON service_relations (to_service_id) WHERE relation = 'parent_of';
