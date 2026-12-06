-- This fork does not use ElectricSQL: the web app polls REST endpoints.
-- The upstream migration created a replication role and a publication,
-- which managed Postgres hosts (e.g. Neon) may not allow. Later migrations
-- still call electric_sync_table(), so it is kept as a no-op.
CREATE OR REPLACE FUNCTION electric_sync_table(p_schema text, p_table text)
RETURNS void
LANGUAGE plpgsql
AS $$
BEGIN
    RETURN;
END;
$$;
