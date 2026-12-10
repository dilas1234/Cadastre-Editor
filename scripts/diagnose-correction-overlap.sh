#!/usr/bin/env bash
# READ-ONLY: why a corrected file is flagged as overlapping. Run on the server host (10.10.10.11):
#   bash scripts/diagnose-correction-overlap.sh PL43139 PL66796
# For each file: its jobs, every parcel it has here (all UPINs, all statuses), and for each shape
# being corrected (or, with none open, its live shape) every committed parcel it overlaps, with
# whether that overlap counts (wider than editor.overlap_min_width_m, as the commit's rule) and
# whether the parcel it hits belongs to the same file. Then shapes stored twice and the files'
# recent audit entries. The session is read-only (default_transaction_read_only): nothing is written.
# Output is printed and saved to correction-overlap-<files>-<time>.txt in the current folder.
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: $0 PL43139 [PL66796 ...]" >&2; exit 2; }
files=()
for f in "$@"; do
  f=$(echo "$f" | tr '[:lower:]' '[:upper:]')
  [[ "$f" =~ ^[A-Z0-9/_-]+$ ]] || { echo "bad file number: $f" >&2; exit 2; }
  files+=("$f")
done
arr="{$(IFS=,; echo "${files[*]}")}"
here="$(cd "$(dirname "$0")/.." && pwd)"

# The database URL: the service's env file first, then the repo's .env.
url=""
for envf in /etc/cadastre/cadastre-server.env "$here/.env"; do
  [ -r "$envf" ] || continue
  url=$({ grep -E '^CADASTRE_DATABASE_URL=' "$envf" || true; } | head -1 | cut -d= -f2- | sed -e 's/[[:space:]]*$//' -e "s/^[\"']//" -e "s/[\"']$//")
  [ -n "$url" ] && break
done
if [ -z "$url" ] && [ -e /etc/cadastre/cadastre-server.env ]; then
  echo "Cannot read /etc/cadastre/cadastre-server.env: run with sudo, or put CADASTRE_DATABASE_URL in $here/.env" >&2; exit 1
fi

if command -v psql >/dev/null && [ -n "$url" ]; then
  run() { PGOPTIONS='-c default_transaction_read_only=on' psql "$url" -X -v ON_ERROR_STOP=0 -v files="$arr" -P pager=off "$@"; }
elif docker ps --format '{{.Names}}' 2>/dev/null | grep -qx cadastre-db; then
  run() { docker exec -i -e PGOPTIONS='-c default_transaction_read_only=on' cadastre-db psql -U cadastre -d cadastre -X -v ON_ERROR_STOP=0 -v files="$arr" -P pager=off "$@"; }
else
  echo "No psql with CADASTRE_DATABASE_URL and no running cadastre-db container." >&2; exit 1
fi

out="correction-overlap-$(IFS=-; echo "${files[*]}")-$(date +%Y%m%d-%H%M).txt"
{
echo "Correction overlap diagnosis for ${files[*]}, $(date) on $(hostname)"
run <<'SQL'
\pset footer off
\echo
\echo ===== 1. Jobs of the files (status 3 = completed)
WITH f_jobs AS (SELECT DISTINCT j.id, j.name, j.status, j.cadastre_job_id, j.lrs_transaction_number AS txn, upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) AS file FROM cadastre.wf_job_instance j LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) = ANY(:'files'::text[]) OR EXISTS (SELECT 1 FROM unnest(:'files'::text[]) x WHERE upper(j.name) LIKE '%' || x || '%')), f_upins AS (SELECT DISTINCT upper(pa.property_number) AS file, pa.upin FROM cadastre.parcel_attribute pa WHERE upper(pa.property_number) = ANY(:'files'::text[]) AND pa.upin IS NOT NULL UNION SELECT DISTINCT fj.file, p.parcel_number FROM f_jobs fj JOIN cadastre.parcel p ON p.job_id = fj.cadastre_job_id WHERE p.parcel_number IS NOT NULL)
SELECT id, name, file, status, txn, cadastre_job_id FROM f_jobs ORDER BY file, id;

\echo
\echo ===== 2. Every shape of the files here (posted = live, draft = correction being made, superseded = replaced)
WITH f_jobs AS (SELECT DISTINCT j.id, j.name, j.status, j.cadastre_job_id, j.lrs_transaction_number AS txn, upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) AS file FROM cadastre.wf_job_instance j LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) = ANY(:'files'::text[]) OR EXISTS (SELECT 1 FROM unnest(:'files'::text[]) x WHERE upper(j.name) LIKE '%' || x || '%')), f_upins AS (SELECT DISTINCT upper(pa.property_number) AS file, pa.upin FROM cadastre.parcel_attribute pa WHERE upper(pa.property_number) = ANY(:'files'::text[]) AND pa.upin IS NOT NULL UNION SELECT DISTINCT fj.file, p.parcel_number FROM f_jobs fj JOIN cadastre.parcel p ON p.job_id = fj.cadastre_job_id WHERE p.parcel_number IS NOT NULL)
SELECT u.file, p.parcel_number AS upin, p.status, p.posted_at, round(ST_Area(p.geom)::numeric, 2) AS m2,
       (SELECT string_agg(DISTINCT COALESCE(pa.status, '?'), ',') FROM cadastre.parcel_attribute pa WHERE pa.upin = p.parcel_number) AS attr_status,
       (SELECT fj.id FROM f_jobs fj WHERE fj.cadastre_job_id = p.job_id LIMIT 1) AS wf_job, p.id AS parcel_id
FROM cadastre.parcel p JOIN f_upins u ON u.upin = p.parcel_number
UNION ALL
SELECT fj.file, '(no UPIN yet)', p.status, p.posted_at, round(ST_Area(p.geom)::numeric, 2), NULL, fj.id, p.id
FROM cadastre.parcel p JOIN f_jobs fj ON fj.cadastre_job_id = p.job_id WHERE p.parcel_number IS NULL
ORDER BY 1, 2, 4 NULLS LAST;

\echo
\echo ===== 3. What each correction (draft) overlaps; with no draft open, what the live shape overlaps
\echo        counts = wider than the overlap width, as the commit rule; same_file = the hit is another UPIN of this file
WITH f_jobs AS (SELECT DISTINCT j.id, j.name, j.status, j.cadastre_job_id, j.lrs_transaction_number AS txn, upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) AS file FROM cadastre.wf_job_instance j LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) = ANY(:'files'::text[]) OR EXISTS (SELECT 1 FROM unnest(:'files'::text[]) x WHERE upper(j.name) LIKE '%' || x || '%')), f_upins AS (SELECT DISTINCT upper(pa.property_number) AS file, pa.upin FROM cadastre.parcel_attribute pa WHERE upper(pa.property_number) = ANY(:'files'::text[]) AND pa.upin IS NOT NULL UNION SELECT DISTINCT fj.file, p.parcel_number FROM f_jobs fj JOIN cadastre.parcel p ON p.job_id = fj.cadastre_job_id WHERE p.parcel_number IS NOT NULL),
w AS (SELECT COALESCE((SELECT NULLIF(value, '')::float8 FROM cadastre.app_setting WHERE key = 'editor.overlap_min_width_m'), 0.05) AS width),
shapes AS (
  SELECT u.file, p.parcel_number AS upin, p.status, p.geom, p.job_id FROM cadastre.parcel p JOIN f_upins u ON u.upin = p.parcel_number WHERE p.status = 'draft'
  UNION ALL
  SELECT u.file, p.parcel_number, p.status, p.geom, p.job_id FROM cadastre.parcel p JOIN f_upins u ON u.upin = p.parcel_number
   WHERE p.status = 'posted' AND NOT EXISTS (SELECT 1 FROM cadastre.parcel d WHERE d.parcel_number = p.parcel_number AND d.status = 'draft')
)
SELECT s.file, s.upin AS shape, s.status AS shape_status, o.parcel_number AS overlaps_upin,
       round(ST_Area(ST_Intersection(o.geom, s.geom))::numeric, 3) AS overlap_m2,
       (ST_Area(ST_Intersection(o.geom, s.geom)) > 0.01
        AND NOT ST_IsEmpty(ST_Buffer(ST_CollectionExtract(ST_Intersection(o.geom, s.geom), 3), -(w.width) / 2.0))) AS counts,
       EXISTS (SELECT 1 FROM f_upins x WHERE x.file = s.file AND x.upin = o.parcel_number) AS same_file,
       (SELECT string_agg(DISTINCT pa.property_number, ',') FROM cadastre.parcel_attribute pa WHERE pa.upin = o.parcel_number) AS its_file,
       o.posted_at AS its_posted_at, ST_Equals(o.geom, s.geom) AS identical
FROM shapes s CROSS JOIN w
JOIN cadastre.parcel o ON o.status = 'posted' AND o.geom && s.geom AND o.parcel_number IS DISTINCT FROM s.upin
 AND ST_Area(ST_Intersection(o.geom, s.geom)) > 0.01
ORDER BY 1, 2, 6 DESC, 5 DESC;

\echo
\echo ===== 4. Live parcels stored more than once (same UPIN posted twice, or the same shape under two UPINs)
WITH f_jobs AS (SELECT DISTINCT j.id, j.name, j.status, j.cadastre_job_id, j.lrs_transaction_number AS txn, upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) AS file FROM cadastre.wf_job_instance j LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) = ANY(:'files'::text[]) OR EXISTS (SELECT 1 FROM unnest(:'files'::text[]) x WHERE upper(j.name) LIKE '%' || x || '%')), f_upins AS (SELECT DISTINCT upper(pa.property_number) AS file, pa.upin FROM cadastre.parcel_attribute pa WHERE upper(pa.property_number) = ANY(:'files'::text[]) AND pa.upin IS NOT NULL UNION SELECT DISTINCT fj.file, p.parcel_number FROM f_jobs fj JOIN cadastre.parcel p ON p.job_id = fj.cadastre_job_id WHERE p.parcel_number IS NOT NULL)
SELECT p.parcel_number AS upin, count(*) AS live_copies FROM cadastre.parcel p JOIN f_upins u ON u.upin = p.parcel_number
 WHERE p.status = 'posted' GROUP BY 1 HAVING count(*) > 1;
WITH f_jobs AS (SELECT DISTINCT j.id, j.name, j.status, j.cadastre_job_id, j.lrs_transaction_number AS txn, upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) AS file FROM cadastre.wf_job_instance j LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) = ANY(:'files'::text[]) OR EXISTS (SELECT 1 FROM unnest(:'files'::text[]) x WHERE upper(j.name) LIKE '%' || x || '%')), f_upins AS (SELECT DISTINCT upper(pa.property_number) AS file, pa.upin FROM cadastre.parcel_attribute pa WHERE upper(pa.property_number) = ANY(:'files'::text[]) AND pa.upin IS NOT NULL UNION SELECT DISTINCT fj.file, p.parcel_number FROM f_jobs fj JOIN cadastre.parcel p ON p.job_id = fj.cadastre_job_id WHERE p.parcel_number IS NOT NULL)
SELECT a.parcel_number AS upin, b.parcel_number AS same_shape_as FROM cadastre.parcel a JOIN f_upins u ON u.upin = a.parcel_number
  JOIN cadastre.parcel b ON b.status = 'posted' AND b.id <> a.id AND b.geom && a.geom AND ST_Equals(a.geom, b.geom)
 WHERE a.status = 'posted';

\echo
\echo ===== 5. Settings used by the commit rule
SELECT key, value FROM cadastre.app_setting WHERE key IN ('editor.allow_overlap', 'editor.overlap_min_width_m');

\echo
\echo ===== 6. Recent audit entries of the jobs of the files (newest first)
WITH f_jobs AS (SELECT DISTINCT j.id, j.name, j.status, j.cadastre_job_id, j.lrs_transaction_number AS txn, upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) AS file FROM cadastre.wf_job_instance j LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) = ANY(:'files'::text[]) OR EXISTS (SELECT 1 FROM unnest(:'files'::text[]) x WHERE upper(j.name) LIKE '%' || x || '%')), f_upins AS (SELECT DISTINCT upper(pa.property_number) AS file, pa.upin FROM cadastre.parcel_attribute pa WHERE upper(pa.property_number) = ANY(:'files'::text[]) AND pa.upin IS NOT NULL UNION SELECT DISTINCT fj.file, p.parcel_number FROM f_jobs fj JOIN cadastre.parcel p ON p.job_id = fj.cadastre_job_id WHERE p.parcel_number IS NOT NULL)
SELECT a.created_at, a.actor, a.action, fj.id AS wf_job, left(a.payload::text, 300) AS payload
FROM cadastre.audit_log a JOIN f_jobs fj ON a.entity = 'wf_job_instance' AND a.entity_id = fj.id::text
ORDER BY a.id DESC LIMIT 30;
SQL
} 2>&1 | tee "$out"
echo
echo "Saved: $(pwd)/$out"
