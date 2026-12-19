-- SPDX-License-Identifier: AGPL-3.0-only
-- Ledger rows that are not CIs can be removed (a place alias, a service membership), and that
-- removal is audited like any other write (ADR-011). Widening the CHECK is additive.
ALTER TABLE audit_log DROP CONSTRAINT audit_log_action_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_action_check
    CHECK (action IN ('create', 'update', 'delete'));
