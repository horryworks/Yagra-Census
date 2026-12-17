-- 0001_init: the first migration, deliberately empty of domain tables.
--
-- The CMDB data model (asset base type, ids, sites, owners, the three-layer licence model) is
-- still being designed; its tables arrive in their own migrations once it is decided.
-- Like Yagra (ADR-017), every migration is expand-contract and an applied one is never edited.
SELECT 1;
