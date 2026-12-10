#!/usr/bin/env bash
# READ-ONLY: what Aumentum's live parcels (GISViewer gis.gate, the map the commit's system check
# asks) hold around a file's correction, and which of them the correction overlaps.
# Run on the server host (10.10.10.11):
#   sudo bash scripts/diagnose-aumentum-overlap.sh PL43139 PL66796
#   sudo bash scripts/diagnose-aumentum-overlap.sh WF-6956 PLS000136270   (a job, or a job's transaction)
# For each file: the shape being corrected (its draft; with none, its live shape), then every
# Aumentum parcel in its bounding box with all of Aumentum's attributes, its overlap with the
# shape, whether that overlap counts (wider than editor.overlap_min_width_m, as at commit), whether
# the system check leaves it out (the UPIN being corrected, retired in Aumentum, or another file's
# parcel this Cadastre holds, whose shape here is checked instead), and how far its outline is
# from the shape's (Hausdorff, m: near 0 = the same plot). The same GET request the server makes;
# the database session is read-only. Output is printed and saved to aumentum-overlap-<files>-<time>.txt.
#
# A sketch that was never saved (the system check refused it, so there is no draft): type its
# corners from the survey plan into a file, one per line, Easting then Northing (UTM 32N metres),
# beacon names allowed in front, and pass it with --coords (or --coords - to paste them, Ctrl+D):
#   sudo bash scripts/diagnose-aumentum-overlap.sh --coords corners.txt PLS000075749
#     C4117J 487938.326 1084775.373
#     G4322J 487937.909 1084771.310   ...
# The job or file after it is optional; with it, Aumentum parcels of that same file are marked.
# The corners are also checked against this Cadastre's committed parcels ("Overlap with this Cadastre").
set -euo pipefail
usage="usage: $0 [--coords FILE|-] PL43139 [PL66796 ...]   (a file, a job WF-…, or a transaction PLS…)"
coords_file=""
if [ "${1:-}" = "--coords" ]; then
  [ $# -ge 2 ] || { echo "$usage" >&2; exit 2; }
  coords_file="$2"; shift 2
fi
[ $# -ge 1 ] || [ -n "$coords_file" ] || { echo "$usage" >&2; exit 2; }
here="$(cd "$(dirname "$0")/.." && pwd)"
command -v python3 >/dev/null || { echo "python3 is needed" >&2; exit 1; }

# Typed corners -> WKT polygon, box and area (the last two numbers on each line are E and N).
wkt=""
if [ -n "$coords_file" ]; then
  if [ "$coords_file" = "-" ]; then
    [ -t 0 ] && echo "Paste the corners, one per line (Easting Northing), then Ctrl+D:" >&2
    coords_text=$(cat)
  else
    [ -r "$coords_file" ] || { echo "Cannot read $coords_file" >&2; exit 1; }
    coords_text=$(cat "$coords_file")
  fi
  shape_line=$(printf '%s\n' "$coords_text" | python3 -I -c '
import re, sys
pts = []
for n, line in enumerate(sys.stdin, 1):
    nums = re.findall(r"(?<![A-Za-z0-9.])-?\d+(?:\.\d+)?(?![A-Za-z0-9])", line.replace(",", " "))
    if not nums: continue
    if len(nums) < 2: sys.exit(f"line {n}: needs an Easting and a Northing: {line.strip()}")
    e, nn = float(nums[-2]), float(nums[-1])
    if not (100000 <= e <= 900000 and 0 <= nn <= 10000000):
        sys.exit(f"line {n}: E {e}, N {nn} is not a UTM 32N position (Easting then Northing, metres)")
    pts.append((e, nn))
if len(pts) > 1 and pts[0] == pts[-1]: pts.pop()
if len(pts) < 3: sys.exit("at least 3 corners are needed")
ring = pts + [pts[0]]
area = abs(sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(ring, ring[1:]))) / 2
xs = [p[0] for p in pts]; ys = [p[1] for p in pts]
wkt = "POLYGON((" + ", ".join(f"{x!r} {y!r}" for x, y in ring) + "))"
print(f"{len(pts)}|{min(xs)}|{min(ys)}|{max(xs)}|{max(ys)}|{area:.2f}|{wkt}")
') || exit 1
  IFS='|' read -r ncorners cx0 cy0 cx1 cy1 cm2 wkt <<<"$shape_line"
fi
command -v curl >/dev/null || { echo "curl is needed" >&2; exit 1; }

# Settings: the service's env file first, then the repo's .env.
setting() {
  local envf v
  for envf in /etc/cadastre/cadastre-server.env "$here/.env"; do
    [ -r "$envf" ] || continue
    v=$({ grep -E "^$1=" "$envf" || true; } | head -1 | cut -d= -f2- | sed -e 's/[[:space:]]*$//' -e "s/^[\"']//" -e "s/[\"']$//")
    [ -n "$v" ] && { echo "$v"; return; }
  done
}
if [ -e /etc/cadastre/cadastre-server.env ] && [ ! -r /etc/cadastre/cadastre-server.env ]; then
  echo "Cannot read /etc/cadastre/cadastre-server.env: run with sudo" >&2; exit 1
fi
url=$(setting CADASTRE_DATABASE_URL)
up=$(setting CADASTRE_GISVIEWER_UPSTREAM); up=${up%/}
outbound=$(setting CADASTRE_OUTBOUND_ADDR || true)
[ -n "$up" ] || { echo "CADASTRE_GISVIEWER_UPSTREAM is not set: the server has no Aumentum link either" >&2; exit 1; }

if command -v psql >/dev/null && [ -n "$url" ]; then
  sql() { PGOPTIONS='-c default_transaction_read_only=on' psql "$url" -X -v ON_ERROR_STOP=1 -P pager=off "$@"; }
elif docker ps --format '{{.Names}}' 2>/dev/null | grep -qx cadastre-db; then
  sql() { docker exec -i -e PGOPTIONS='-c default_transaction_read_only=on' cadastre-db psql -U cadastre -d cadastre -X -v ON_ERROR_STOP=1 -P pager=off "$@"; }
else
  echo "No psql with CADASTRE_DATABASE_URL and no running cadastre-db container." >&2; exit 1
fi

tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
files=(); [ $# -ge 1 ] || files=(SKETCH)
for f in "$@"; do files+=("$(echo "$f" | tr '[:lower:]' '[:upper:]')"); done
out="aumentum-overlap-$(IFS=-; echo "${files[*]}")-$(date +%Y%m%d-%H%M).txt"

{
echo "Aumentum overlap diagnosis for ${files[*]}, $(date) on $(hostname)"
echo "Aumentum map: $up/GISViewer/gis.gate/0/0/query${outbound:+ (from $outbound)}"
width=$(sql -At -c "SELECT COALESCE((SELECT NULLIF(value, '')::float8 FROM cadastre.app_setting WHERE key = 'editor.overlap_min_width_m'), 0.05)")
echo "Overlap width: $width m"

for f in "${files[@]}"; do
  [[ "$f" =~ ^[A-Z0-9/_-]+$ ]] || { echo "bad file number: $f"; continue; }
  echo; echo "=================== $f ==================="
  # A job (WF-1000658) or a transaction (PLS000136270): the job's draft being digitised or corrected.
  job=""; jfile="$f"; row=""
  if [[ "$f" =~ ^WF-([0-9]+)$ ]]; then job=${BASH_REMATCH[1]}
  elif [[ "$f" =~ ^PLS[0-9]+$ ]]; then
    job=$(sql -At -c "SELECT id FROM cadastre.wf_job_instance WHERE upper(btrim(lrs_transaction_number)) = '$f' ORDER BY (status IN (2, 8)) DESC, id DESC LIMIT 1")
    [ -n "$job" ] || { echo "No job here for transaction $f"; [ -n "$wkt" ] || continue; }
  fi
  if [ -n "$job" ]; then
    jfile=$(sql -At -c "SELECT upper(COALESCE(NULLIF(btrim(l.property_number), ''), substring(j.name from '^Job-(.+)$'))) FROM cadastre.wf_job_instance j \
                        LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id WHERE j.id = $job")
    echo "Job WF-$job, file ${jfile:-unknown}"
    [ -n "$wkt" ] || row=$(sql -At -F '|' -c "
      SELECT COALESCE(p.parcel_number, '(new, no UPIN yet)'), p.status, p.id, ST_XMin(p.geom), ST_YMin(p.geom), ST_XMax(p.geom), ST_YMax(p.geom), round(ST_Area(p.geom)::numeric, 2)
      FROM cadastre.parcel p JOIN cadastre.wf_job_instance j ON j.cadastre_job_id = p.job_id
      WHERE j.id = $job AND p.status = 'draft' ORDER BY p.updated_at DESC NULLS LAST LIMIT 1")
    [ -n "$row" ] || [ -n "$wkt" ] || echo "The job has no draft: checking the file's live shape instead."
    [[ "$jfile" =~ ^[A-Z0-9/_-]+$ ]] && f="$jfile"
  fi
  # Typed corners, else the shape being corrected: the file's UPIN with a draft, else its live shape.
  [ -z "$wkt" ] || row="(typed corners)|$ncorners corners|-|$cx0|$cy0|$cx1|$cy1|$cm2"
  [ -n "$row" ] || row=$(sql -At -F '|' -c "
    WITH u AS (SELECT DISTINCT upin FROM cadastre.parcel_attribute WHERE upper(property_number) = '$f' AND upin IS NOT NULL
               UNION SELECT p.parcel_number FROM cadastre.wf_job_instance j JOIN cadastre.parcel p ON p.job_id = j.cadastre_job_id
                      WHERE j.name = 'Job-$f' AND p.parcel_number IS NOT NULL)
    SELECT p.parcel_number, p.status, p.id, ST_XMin(p.geom), ST_YMin(p.geom), ST_XMax(p.geom), ST_YMax(p.geom), round(ST_Area(p.geom)::numeric, 2)
    FROM cadastre.parcel p JOIN u ON u.upin = p.parcel_number WHERE p.status IN ('draft', 'posted')
    ORDER BY (p.status = 'draft') DESC LIMIT 1")
  [ -n "$row" ] || { echo "No draft or live shape found for $f"; continue; }
  IFS='|' read -r upin status pid x0 y0 x1 y1 m2 <<<"$row"
  echo "Shape: $upin ($status, parcel $pid, $m2 m²), box E $x0..$x1  N $y0..$y1"
  if [ -n "$wkt" ]; then
    me_sql="SELECT ST_MakeValid(ST_SetSRID(ST_GeomFromText('$wkt'), 32632)) AS geom"
    echo "Overlap with this Cadastre's committed parcels (what the system check's first line looks at):"
    sql -c "WITH me AS ($me_sql)
      SELECT p.parcel_number AS upin, round(ST_Area(ST_Intersection(p.geom, me.geom))::numeric, 3) AS overlap_m2,
             (ST_Area(ST_Intersection(p.geom, me.geom)) > 0.01
              AND NOT ST_IsEmpty(ST_Buffer(ST_CollectionExtract(ST_Intersection(p.geom, me.geom), 3), -($width) / 2.0))) AS counts,
             ST_Contains(p.geom, ST_PointOnSurface(me.geom)) AS on_drop_point,
             (SELECT string_agg(DISTINCT x.property_number, ',') FROM cadastre.parcel_attribute x WHERE x.upin = p.parcel_number) AS file
      FROM cadastre.parcel p CROSS JOIN me
      WHERE p.status = 'posted' AND p.geom && me.geom AND ST_Area(ST_Intersection(p.geom, me.geom)) > 0.01
      ORDER BY overlap_m2 DESC"
  else
    me_sql="SELECT geom FROM cadastre.parcel WHERE id = '$pid'"
  fi

  geometry=$(python3 -I -c 'import sys,urllib.parse; print(urllib.parse.quote(",".join(sys.argv[1:5]), safe=""))' "$x0" "$y0" "$x1" "$y1")
  # All of Aumentum's fields first; if refused, exactly the fields the server's check asks for.
  ok=""
  for fields in '*' 'UPIN,propertyNo'; do
    q="$up/GISViewer/gis.gate/0/0/query?geometry=$geometry&geometryType=esriGeometryEnvelope&inSR=32632&spatialRel=esriSpatialRelIntersects&outFields=$fields&returnGeometry=true&outSR=32632&f=json"
    code=$(curl -sS --noproxy '*' --http1.0 -m 30 ${outbound:+--interface "$outbound"} -H 'Accept: application/json' -o "$tmp/aum.json" -w '%{http_code}' "$q" || echo "000")
    echo "GET ...query?...outFields=$fields -> HTTP $code"
    if [ "$code" = 200 ]; then ok=1; break; fi
    echo "  Aumentum's answer (first 400 characters):"; head -c 400 "$tmp/aum.json" 2>/dev/null | tr -d '\r' | sed 's/^/    /'; echo
  done
  [ -n "$ok" ] || { echo "Aumentum refused both requests. The server's own check gets the same answer: its 'Overlap with Aumentum' line is then a warning, not a failure."; continue; }
  # Aumentum's features -> one SQL VALUES row each (attributes as JSON, shape as GeoJSON).
  python3 -I - "$tmp/aum.json" "$tmp/aum.sql" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
if "error" in d:
    print("Aumentum refused the search:", json.dumps(d["error"])); open(sys.argv[2], "w").write(""); sys.exit(0)
feats = [f for f in d.get("features", []) if isinstance(f.get("geometry", {}).get("rings"), list)]
print(f"Aumentum returned {len(d.get('features', []))} feature(s), {len(feats)} with a polygon.")
print("Fields:", ", ".join(x.get("name", "?") for x in d.get("fields", [])) or "(none listed)")
lit = lambda s: "'" + s.replace("'", "''") + "'"
rows = []
for i, f in enumerate(feats, 1):
    a = f.get("attributes", {})
    upin = str(a.get("UPIN") or "").strip()
    gj = json.dumps({"type": "Polygon", "coordinates": f["geometry"]["rings"]})
    rows.append(f"({i}, {lit(upin)}, {lit(json.dumps(a))}, {lit(gj)})")
open(sys.argv[2], "w").write(",\n".join(rows))
PY
  [ -s "$tmp/aum.sql" ] || continue
  {
    echo "WITH me AS ($me_sql),"
    echo "aum(n, upin, attrs, gj) AS (VALUES"; cat "$tmp/aum.sql"; echo "),"
    cat <<SQL
a AS (SELECT n, upin, attrs, ST_MakeValid(ST_SetSRID(ST_GeomFromGeoJSON(gj), 32632)) AS g FROM aum)
SELECT a.n, COALESCE(NULLIF(a.upin, ''), '(no UPIN)') AS upin,
       (a.upin = '$upin'
        OR COALESCE(a.attrs::jsonb->>'Status', '') IN ('3', '4')
        OR (a.upin <> '' AND upper(btrim(COALESCE(a.attrs::jsonb->>'propertyNo', ''))) <> '$jfile'
            AND EXISTS (SELECT 1 FROM cadastre.parcel p WHERE upper(p.parcel_number) = upper(a.upin) AND p.status IN ('posted', 'historic', 'archived')))) AS left_out_by_check,
       round(ST_Area(a.g)::numeric, 2) AS aum_m2,
       round(ST_Area(ST_Intersection(a.g, me.geom))::numeric, 3) AS overlap_m2,
       (ST_Area(ST_Intersection(a.g, me.geom)) > 0.01
        AND NOT ST_IsEmpty(ST_Buffer(ST_CollectionExtract(ST_Intersection(a.g, me.geom), 3), -($width) / 2.0))) AS counts,
       round(ST_HausdorffDistance(a.g, me.geom)::numeric, 3) AS outline_diff_m,
       ST_Contains(a.g, ST_PointOnSurface(me.geom)) AS on_drop_point,
       EXISTS (SELECT 1 FROM cadastre.parcel p WHERE p.status = 'posted' AND p.parcel_number = NULLIF(a.upin, '')) AS live_here,
       a.attrs::jsonb->>'propertyNo' AS aum_file,
       upper(btrim(COALESCE(a.attrs::jsonb->>'propertyNo', ''))) = '$jfile' AS same_file,
       COALESCE((SELECT string_agg(DISTINCT p.status, ',') FROM cadastre.parcel p WHERE p.parcel_number = NULLIF(a.upin, '')), 'absent') AS local_status,
       (SELECT string_agg(DISTINCT x.property_number, ',') FROM cadastre.parcel_attribute x WHERE x.upin = NULLIF(a.upin, '')) AS local_file,
       a.attrs
FROM a CROSS JOIN me
ORDER BY counts DESC, overlap_m2 DESC;
SQL
  } > "$tmp/q.sql"
  sql -f "$tmp/q.sql"
  echo "A row with counts = t and left_out_by_check = f is what refuses the commit (\"Overlap with Aumentum\")."
  echo "left_out_by_check = t: the UPIN being corrected, historic/archived in Aumentum, or another file's parcel this Cadastre holds (its shape here is checked instead)."
  echo "outline_diff_m near 0 with a different or empty UPIN = Aumentum holds this same plot under another UPIN / none."
  echo "same_file = t: Aumentum's parcel belongs to this file (an earlier shape, or the plot digitised there already)."
  echo "local_status absent / historic / archived while Aumentum has it live: the two copies differ."
done
} 2>&1 | tee "$out"
echo
echo "Saved: $(pwd)/$out"
