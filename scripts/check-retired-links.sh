#!/usr/bin/env bash
# READ-ONLY: Registry files whose UPIN is a RETIRED parcel here. Run on the server host (10.10.10.11):
#   sudo bash scripts/check-retired-links.sh            (every file)
#   sudo bash scripts/check-retired-links.sh PL36233    (one file)
# A Registry property (file) holds one UPIN. If that UPIN has no live (posted) parcel in this
# Cadastre, only a retired one (archived / historic / superseded), the file points at a dead shape:
# corrections on the file's live parcel fail the system check ("Title on the land"), and the title
# deed plan is drawn from the wrong record. Found 10 Dec 2026 on PL36233 (Registry: PL000000021686,
# archived; live parcel of the same plot: PL000000005846).
#
# The Registry side is read from this server's snapshot of it (cadastre.registry_property, refreshed
# by the Registry sync every 15 min), so no Registry login or sqlcmd is needed. For each file it
# lists the live parcels on the retired shape's land and says what to do:
#   RE-LINK to X      one live parcel covers the same land (>= 90 %) and no other file holds it:
#                     pull back the Registry's UPIN (Correct on it), or link the file to X
#   HELD BY OTHER FILE  the live parcel on that land is already another file's: duplicate files?
#   SPLIT             several live parcels together cover the land: it was subdivided
#   MERGED / ENLARGED one larger live parcel covers the land: merged into it or redrawn bigger
#   CHANGED           live parcels cover only part of the land: check by hand
#   NO LIVE PARCEL    nothing live covers 5 % of the land: retired without a replacement
# SELECTs only, in a read-only session. Output is printed; the full list is saved as CSV.
set -uo pipefail
[ $# -le 1 ] || { echo "usage: $0 [PL36233]" >&2; exit 2; }
here="$(cd "$(dirname "$0")/.." && pwd)"
envf=/etc/cadastre/cadastre-server.env
if [ -e "$envf" ] && [ ! -r "$envf" ]; then echo "Cannot read $envf: run with sudo" >&2; exit 1; fi
setting() {
  local f v
  for f in "$envf" "$here/.env"; do
    [ -r "$f" ] || continue
    v=$({ grep -E "^$1=" "$f" || true; } | head -1 | cut -d= -f2- | sed -e 's/[[:space:]]*$//' -e "s/^[\"']//" -e "s/[\"']$//")
    [ -n "$v" ] && { echo "$v"; return; }
  done
}
url=$(setting CADASTRE_DATABASE_URL)
if command -v psql >/dev/null && [ -n "$url" ]; then
  pg() { PGOPTIONS='-c default_transaction_read_only=on' psql "$url" -X -P pager=off "$@"; }
elif docker ps --format '{{.Names}}' 2>/dev/null | grep -qx cadastre-db; then
  pg() { docker exec -i -e PGOPTIONS='-c default_transaction_read_only=on' cadastre-db psql -U cadastre -d cadastre -X -P pager=off "$@"; }
else
  echo "No psql with CADASTRE_DATABASE_URL and no running cadastre-db container." >&2; exit 1
fi
pg -At -c "SELECT 1" >/dev/null 2>&1 || { echo "Cannot reach the Cadastre database from $(hostname): run this on the server (10.10.10.11)." >&2; exit 1; }

file=""
if [ $# -eq 1 ]; then
  file=$(echo "$1" | tr '[:lower:]' '[:upper:]' | tr -d ' ')
  [[ "$file" =~ ^[A-Z0-9/_-]+$ ]] || { echo "bad file number: $1" >&2; exit 2; }
fi
tag=${file:-all}
out="retired-links-$tag-$(date +%Y%m%d-%H%M)"

# One row per Registry file whose UPIN has no live parcel here but a retired one.
read -r -d '' ROWS <<SQL
WITH ret AS (
  SELECT r.su_id, r.upin, r.refnum, x.status AS retired_status, x.geom
  FROM cadastre.registry_property r
  CROSS JOIN LATERAL (SELECT p.status, p.geom FROM cadastre.parcel p
                      WHERE p.parcel_number = r.upin AND p.status IN ('archived', 'historic', 'superseded')
                      ORDER BY (p.status = 'archived') DESC, p.updated_at DESC LIMIT 1) x
  WHERE NOT EXISTS (SELECT 1 FROM cadastre.parcel p WHERE p.parcel_number = r.upin AND p.status = 'posted')
    AND ('$file' = '' OR upper(btrim(r.refnum)) = '$file')
),
cand AS (
  SELECT su_id, live_upin, held_by,
         round((a_int / GREATEST(a_live, a_ret) * 100)::numeric) AS same,
         round((a_int / a_ret * 100)::numeric) AS cov
  FROM (SELECT t.su_id, c.parcel_number AS live_upin, ST_Area(ST_Intersection(c.geom, t.geom)) AS a_int,
               ST_Area(c.geom) AS a_live, ST_Area(t.geom) AS a_ret,
               (SELECT min(COALESCE(h.refnum, h.su_id)) FROM cadastre.registry_property h WHERE h.upin = c.parcel_number) AS held_by
        FROM ret t
        JOIN cadastre.parcel c ON c.status = 'posted' AND c.geom && t.geom AND ST_Intersects(c.geom, t.geom)) i
  WHERE a_int >= 0.05 * a_ret
),
row AS (
  SELECT t.refnum AS file, t.su_id, t.upin AS registry_upin, t.retired_status,
         round(ST_Area(t.geom)::numeric, 1) AS retired_m2,
         (SELECT to_char(max(l.changed_to_history), 'YYYY-MM-DD') FROM cadastre.parcel_lineage l WHERE l.upin = t.upin) AS retired_on,
         (SELECT string_agg(c.live_upin || ' covers ' || c.cov || '%, same ' || c.same || '%' || COALESCE(' (file ' || c.held_by || ')', ''), '; ' ORDER BY c.cov DESC)
            FROM cand c WHERE c.su_id = t.su_id) AS live_on_land,
         (SELECT c.live_upin FROM cand c WHERE c.su_id = t.su_id AND c.same >= 90 AND c.held_by IS NULL ORDER BY c.same DESC LIMIT 1) AS relink_to,
         (SELECT min(c.held_by) FROM cand c WHERE c.su_id = t.su_id AND c.same >= 90 AND c.held_by IS NOT NULL) AS same_plot_file,
         (SELECT count(*) FROM cand c WHERE c.su_id = t.su_id) AS n_live,
         (SELECT sum(c.cov) FROM cand c WHERE c.su_id = t.su_id) AS cov_total,
         (SELECT max(c.cov) FROM cand c WHERE c.su_id = t.su_id) AS cov_max,
         (SELECT string_agg(DISTINCT l.upin, ' ') FROM cadastre.parcel_lineage l WHERE l.parent_upin = t.upin AND l.upin IS NOT NULL) AS successors,
         (SELECT string_agg('WF-' || j.id || ' ' || COALESCE(k.name, ''), ', ' ORDER BY j.id)
            FROM cadastre.wf_job_instance j
            JOIN cadastre.wf_job_status s ON s.code = j.status AND s.is_open
            LEFT JOIN cadastre.wf_task k ON k.id = j.current_task_id
            WHERE j.name = 'Job-' || btrim(t.refnum)
               OR EXISTS (SELECT 1 FROM cadastre.wf_job_linkage x WHERE x.wf_job_instance_id = j.id AND upper(btrim(x.property_number)) = upper(btrim(t.refnum)))) AS open_jobs
  FROM ret t
)
SELECT CASE WHEN relink_to IS NOT NULL THEN 'RE-LINK to ' || relink_to
            WHEN same_plot_file IS NOT NULL THEN 'HELD BY OTHER FILE ' || same_plot_file
            WHEN n_live = 0 THEN 'NO LIVE PARCEL'
            WHEN n_live >= 2 AND cov_total >= 80 THEN 'SPLIT'
            WHEN cov_max >= 90 THEN 'MERGED / ENLARGED'
            ELSE 'CHANGED' END AS verdict,
       file, su_id, registry_upin, retired_status, retired_m2, retired_on, live_on_land, successors, open_jobs
FROM row
SQL

{
echo "Registry files pointing at retired parcels${file:+ ($file)}, $(date) on $(hostname)"

echo; echo "===== 1. The Registry snapshot this is read from"
pg -P footer=off -c "SELECT count(*) AS registry_files_with_upin,
         count(*) FILTER (WHERE EXISTS (SELECT 1 FROM cadastre.parcel p WHERE p.parcel_number = r.upin AND p.status = 'posted')) AS upin_live_here,
         count(*) FILTER (WHERE NOT EXISTS (SELECT 1 FROM cadastre.parcel p WHERE p.parcel_number = r.upin AND p.status = 'posted')
                            AND EXISTS (SELECT 1 FROM cadastre.parcel p WHERE p.parcel_number = r.upin AND p.status IN ('archived', 'historic', 'superseded'))) AS upin_retired_here,
         count(*) FILTER (WHERE NOT EXISTS (SELECT 1 FROM cadastre.parcel p WHERE p.parcel_number = r.upin)) AS upin_not_here_at_all,
         to_char(max(seen_at), 'YYYY-MM-DD HH24:MI') AS snapshot_taken
  FROM cadastre.registry_property r"

echo; echo "===== 2. Files pointing at a retired parcel, by verdict"
pg -P footer=off -c "SELECT regexp_replace(verdict, '^(RE-LINK|HELD BY OTHER FILE) .*$', '\1') AS verdict, count(*) AS files, count(*) FILTER (WHERE open_jobs IS NOT NULL) AS with_open_job
  FROM ($ROWS) v GROUP BY 1 ORDER BY 2 DESC"

echo; echo "===== 3. The files (open jobs first; at most 200 shown, all in the CSV)"
pg -c "SELECT * FROM ($ROWS) v ORDER BY (open_jobs IS NULL), verdict, file LIMIT 200"

echo; echo "===== 4. What to do"
echo "RE-LINK to X       Same plot, live under X, no other file holds X. Either pull back: Correct on the"
echo "                   Registry's UPIN (registry_upin) brings it back and its commit retires X (nothing is"
echo "                   written to the Registry); or link the file to X in the Registry map and press OK."
echo "HELD BY OTHER FILE Two files point at one plot: one file number is likely a duplicate. Registry desk decides."
echo "SPLIT              The plot was subdivided (see successors): the file may need one of the new UPINs once"
echo "                   its own transaction is registered. Check with the Registry desk."
echo "MERGED / ENLARGED  The plot is inside one bigger live parcel: merged, or redrawn bigger. Check the plan."
echo "CHANGED            Live parcels cover only part of the plot: compare with the survey plan by hand."
echo "NO LIVE PARCEL     The plot was retired with no replacement: digitising must restore or redraw it."
echo "Retired shapes came from Aumentum's import (1-2 Nov 2026) unless retired_on is later."
} 2>&1 | tee "$out.txt"

pg -q -c "COPY (SELECT * FROM ($ROWS) v ORDER BY verdict, file) TO STDOUT WITH CSV HEADER" > "$out.csv" \
  && echo "Saved: $PWD/$out.txt and $PWD/$out.csv" || echo "Saved: $PWD/$out.txt (CSV export failed)"
