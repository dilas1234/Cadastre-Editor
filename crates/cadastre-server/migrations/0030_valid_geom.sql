-- A stored parcel shape that is not valid (a ring crossing itself, a spike) makes PostGIS stop
-- with "TopologyException: side location conflict" when it is intersected, and the system check
-- failed with "database error" on every sketch near it (10 Dec 2026, near E 491640 N 1086931).
-- Overlap tests use the shape through this: unchanged when valid, else repaired for the test (the
-- polygons of ST_MakeValid). The stored shape is not changed. ST_IsValidDetail, unlike ST_IsValid,
-- does not log a NOTICE for each invalid shape.
CREATE OR REPLACE FUNCTION cadastre.valid_geom(g geometry) RETURNS geometry
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE WHEN g IS NULL OR (ST_IsValidDetail(g)).valid THEN g
                ELSE ST_CollectionExtract(ST_MakeValid(g), 3) END
$$;
