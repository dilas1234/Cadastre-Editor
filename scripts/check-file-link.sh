#!/usr/bin/env bash
# READ-ONLY: is a Registry file linked to its Cadastre parcel? Run on the server host (10.10.10.11):
#   sudo bash scripts/check-file-link.sh PL58483 [PL65162 ...]
# Reads both halves of the link and says whether they agree:
#   Registry (.5, LRS43.LRSAdmin.lr_spatial_unit): upin, spatial_date1 (link date), suid, refnum
#   Cadastre (.11, cadastre.parcel_attribute): LRSID, LinkageStatus, LinkageDate, PropertyNumber
# plus the parcel's shape here and the link entries in the audit log. SELECTs only: the Registry is
# read with READ UNCOMMITTED, the Cadastre in a read-only session. The Registry login is the
# server's own (CADASTRE_REGISTRY_SQL_*, else CADASTRE_LRS_SQL_*), never printed.
# sqlcmd: the local one if installed, else Docker image mcr.microsoft.com/mssql-tools (pulled once).
# Output is printed and saved to file-link-<files>-<time>.txt in the current folder.
set -uo pipefail
[ $# -ge 1 ] || { echo "usage: $0 PL58483 [PL65162 ...]" >&2; exit 2; }
here="$(cd "$(dirname "$0")/.." && pwd)"
if [ -e /etc/cadastre/cadastre-server.env ] && [ ! -r /etc/cadastre/cadastre-server.env ]; then
  echo "Cannot read /etc/cadastre/cadastre-server.env: run with sudo" >&2; exit 1
fi
setting() {
  local envf v
  for envf in /etc/cadastre/cadastre-server.env "$here/.env"; do
    [ -r "$envf" ] || continue
    v=$({ grep -E "^$1=" "$envf" || true; } | head -1 | cut -d= -f2- | sed -e 's/[[:space:]]*$//' -e "s/^[\"']//" -e "s/[\"']$//")
    [ -n "$v" ] && { echo "$v"; return; }
  done
}
first() { local v; for k in "$@"; do v=$(setting "$k"); [ -n "$v" ] && { echo "$v"; return; }; done; }

files=()
for f in "$@"; do
  f=$(echo "$f" | tr '[:lower:]' '[:upper:]')
  [[ "$f" =~ ^[A-Z0-9/_-]+$ ]] || { echo "bad file number: $f" >&2; exit 2; }
  files+=("$f")
done
inlist=$(printf "'%s'," "${files[@]}"); inlist=${inlist%,}
arr="{$(IFS=,; echo "${files[*]}")}"

# --- Cadastre database (read-only session)
url=$(setting CADASTRE_DATABASE_URL)
if command -v psql >/dev/null && [ -n "$url" ]; then
  pg() { PGOPTIONS='-c default_transaction_read_only=on' psql "$url" -X -P pager=off -v files="$arr" "$@"; }
elif docker ps --format '{{.Names}}' 2>/dev/null | grep -qx cadastre-db; then
  pg() { docker exec -i -e PGOPTIONS='-c default_transaction_read_only=on' cadastre-db psql -U cadastre -d cadastre -X -P pager=off -v files="$arr" "$@"; }
else
  echo "No psql with CADASTRE_DATABASE_URL and no running cadastre-db container." >&2; exit 1
fi

pg -At -c "SELECT 1" >/dev/null 2>&1 || { echo "Cannot reach the Cadastre database from $(hostname): run this on the server (10.10.10.11)." >&2; exit 1; }
# --- Registry SQL (the server's login)
sh=$(first CADASTRE_REGISTRY_SQL_HOST CADASTRE_LRS_SQL_HOST)
sp=$(first CADASTRE_REGISTRY_SQL_PORT CADASTRE_LRS_SQL_PORT); sp=${sp:-1433}
sd=$(first CADASTRE_REGISTRY_SQL_DATABASE CADASTRE_LRS_SQL_DB); sd=${sd:-LRS43}
su=$(first CADASTRE_REGISTRY_SQL_USER CADASTRE_LRS_SQL_USER)
spw=$(first CADASTRE_REGISTRY_SQL_PASSWORD CADASTRE_LRS_SQL_PASSWORD)
reg() { echo "(Registry not read: $1)"; }
if [ -n "$sh" ] && [ -n "$su" ] && [ -n "$spw" ]; then
  if command -v sqlcmd >/dev/null || [ -x /opt/mssql-tools18/bin/sqlcmd ] || [ -x /opt/mssql-tools/bin/sqlcmd ]; then
    sq=$(command -v sqlcmd || ls /opt/mssql-tools18/bin/sqlcmd /opt/mssql-tools/bin/sqlcmd 2>/dev/null | head -1)
    extra=""; "$sq" -? 2>&1 | grep -q -- ' -No' && extra="-C -No"
    reg() { SQLCMDPASSWORD="$spw" "$sq" -S "$sh,$sp" -U "$su" -d "$sd" $extra -l 15 -W -s '|' -Q "SET NOCOUNT ON; SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED; $1"; }
  elif command -v docker >/dev/null; then
    reg() { docker run --rm --network host -e SQLCMDPASSWORD="$spw" mcr.microsoft.com/mssql-tools \
              /opt/mssql-tools/bin/sqlcmd -S "$sh,$sp" -U "$su" -d "$sd" -l 15 -W -s '|' -Q "SET NOCOUNT ON; SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED; $1"; }
  else
    reg() { echo "(Registry not read: no sqlcmd and no docker on this host)"; }
  fi
else
  reg() { echo "(Registry not read: CADASTRE_REGISTRY_SQL_* / CADASTRE_LRS_SQL_* not set)"; }
fi

out="file-link-$(IFS=-; echo "${files[*]}")-$(date +%Y%m%d-%H%M).txt"
tmp=$(mktemp); trap 'rm -f "$tmp"' EXIT
{
echo "File link check for ${files[*]}, $(date) on $(hostname); Registry $sh:$sp/$sd"

echo; echo "===== 1. Registry (.5): the file's property, every version (current = end_lifespan_version empty)"
reg "SELECT refnum, id, suid, upin, CONVERT(varchar(19), spatial_date1, 120) AS link_date, status,
            CASE WHEN end_lifespan_version IS NULL THEN 'CURRENT' ELSE 'history' END AS version_state,
            version, begin_lifespan_version, end_lifespan_version, plan_number, lot_number, block_number, area
     FROM LRSAdmin.lr_spatial_unit WHERE refnum IN ($inlist)
     ORDER BY refnum, CASE WHEN end_lifespan_version IS NULL THEN 0 ELSE 1 END, id DESC" 2>&1 | tee "$tmp"
# sqlcmd that cannot log in (port firewalled, e.g. from .7) prints an error, not rows: without this
# the verdict would read "NO current property" as if the Registry had been searched.
if grep -qE '^Sqlcmd: Error|^Msg [0-9]+, Level' "$tmp"; then
  echo "(Registry not read: sqlcmd could not query $sh:$sp, see the error above)" | tee -a "$tmp"
fi

echo; echo "===== 2. Cadastre (.11): attribute records of the file and of the UPINs the Registry holds for it"
# UPINs from the Registry's current rows (column 4 of section 1), to look them up here as well.
upins=$(awk -F'|' 'NR>2 && $7=="CURRENT" && $4 ~ /^PL[0-9]+$/ {print $4}' "$tmp" | sort -u | paste -sd, -)
pg -v upins="{${upins}}" <<'SQL'
\pset footer off
SELECT pa.property_number, pa.upin, pa.lrs_id, pa.linkage_status, pa.linkage_date, pa.status AS attr_status, pa.object_id
FROM cadastre.parcel_attribute pa
WHERE upper(pa.property_number) = ANY(:'files'::text[]) OR pa.upin = ANY(:'upins'::text[])
ORDER BY pa.property_number, pa.upin, pa.object_id DESC;

\echo
\echo ===== 3. Cadastre (.11): the parcel shapes for those UPINs (posted = live)
SELECT p.parcel_number AS upin, p.status, round(ST_Area(p.geom)::numeric, 2) AS m2, p.posted_at, p.id
FROM cadastre.parcel p
WHERE p.parcel_number IN (SELECT upin FROM cadastre.parcel_attribute WHERE upper(property_number) = ANY(:'files'::text[]))
   OR p.parcel_number = ANY(:'upins'::text[])
ORDER BY 1, 2;

\echo
\echo ===== 4. Cadastre (.11): what the Cadastre last saw of the Registry property (sync cache)
SELECT su_id, registry_id, upin, refnum, seen_at FROM cadastre.registry_property
WHERE upper(refnum) = ANY(:'files'::text[]) OR upin = ANY(:'upins'::text[]) ORDER BY refnum;

\echo
\echo ===== 5. Link history in the audit log (newest first)
SELECT a.created_at, a.actor, a.action, a.entity_id AS upin, left(a.payload::text, 250) AS payload
FROM cadastre.audit_log a
WHERE (a.action LIKE 'registry_link%' OR a.action LIKE 'registry_unlink%')
  AND (a.entity_id = ANY(:'upins'::text[]) OR upper(a.payload->>'property_number') = ANY(:'files'::text[]))
ORDER BY a.id DESC LIMIT 20;
SQL

echo; echo "===== 6. Verdict"
for f in "${files[@]}"; do
  cur=$(awk -F'|' -v f="$f" 'NR>2 && toupper($1)==f && $7=="CURRENT"' "$tmp")
  n=$(printf '%s' "$cur" | grep -c . || true)
  if [ "$n" = 0 ] && grep -q "Registry not read" "$tmp"; then
    # The Registry could not be read here: use the server's copy of its links (sync cache, section 4).
    cur=$(pg -At -F'|' -c "SELECT refnum, registry_id, su_id, upin, to_char(seen_at, 'YYYY-MM-DD HH24:MI') FROM cadastre.registry_property WHERE upper(refnum) = '$f'")
    n=$(printf '%s' "$cur" | grep -c . || true)
    if [ "$n" = 0 ]; then echo "$f: not in the server's copy of the Registry links (read the Registry on .5 to be sure: likely NOT LINKED)"
    else echo "$f: (Registry read from the server's link copy, last refreshed $(printf '%s' "$cur" | head -1 | cut -d'|' -f5))"; fi
  elif [ "$n" = 0 ]; then
    echo "$f: NO current property with this refnum in the Registry"; continue
  fi
  # Another live UPIN under the same file: the plot digitised twice?
  pg -At -F'|' -c "SELECT pa.upin, round(ST_Area(p.geom)::numeric, 2), COALESCE(pa.linkage_status, 0) FROM cadastre.parcel_attribute pa JOIN cadastre.parcel p ON p.parcel_number = pa.upin AND p.status = 'posted' WHERE upper(pa.property_number) = '$f' AND (pa.status = '0' OR pa.status IS NULL) ORDER BY 1" > "$tmp.live"
  if [ "$(grep -c . "$tmp.live")" -gt 1 ]; then
    list=$(awk -F'|' '{printf "%s%s (%s m2, %s)", s, $1, $2, ($3==1?"linked":"not linked"); s="; "}' "$tmp.live")
    same=$(awk -F'|' '{n[$2]++; u[$2]=u[$2] (u[$2]?" and ":"") $1} END {for (a in n) if (n[a] > 1) printf "%s%s (%s m2)", (s++?"; ":""), u[a], a}' "$tmp.live")
    if [ -n "$same" ]; then
      echo "$f: WARNING the plot looks stored twice: $same have the same area. Check Geoprocessing > Duplicate Parcels and retire the unlinked one. All live parcels of the file: $list."
    else
      echo "$f: note: $(grep -c . "$tmp.live") live parcels under this file, all different areas: $list."
    fi
  fi
  rm -f "$tmp.live"
  [ "$n" -gt 1 ] && echo "$f: WARNING $n current properties carry this refnum"
  [ -n "$cur" ] && while IFS='|' read -r _ _ suid upin ldate _; do
    if [ -z "$upin" ] || [ "$upin" = "NULL" ]; then echo "$f (suid $suid): NOT LINKED: the Registry property holds no UPIN"; continue; fi
    row=$(pg -At -F'|' -c "SELECT COALESCE(lrs_id,''), COALESCE(linkage_status::text,''), COALESCE(linkage_date::text,''), COALESCE(property_number,'') FROM cadastre.parcel_attribute WHERE upin = '$upin' ORDER BY (status = '0') DESC NULLS LAST, object_id DESC LIMIT 1")
    live=$(pg -At -c "SELECT count(*) FROM cadastre.parcel WHERE parcel_number = '$upin' AND status = 'posted'")
    IFS='|' read -r lrs st cdate pn <<<"$row"
    problems=()
    [ -z "$row" ] && problems+=("no attribute record for $upin on .11")
    [ -n "$row" ] && [ "$lrs" != "$suid" ] && problems+=("LRSID is '$lrs', Registry suid is '$suid'")
    [ -n "$row" ] && [ "$st" != "1" ] && problems+=("LinkageStatus is '${st:-empty}', not 1")
    [ -n "$row" ] && [ "${pn^^}" != "$f" ] && problems+=("PropertyNumber is '$pn'")
    { [ "$ldate" = "NULL" ] || [ -z "$ldate" ]; } && [[ ! "$ldate" =~ ^[0-9]{4}- ]] && ! grep -q "Registry not read" "$tmp" && problems+=("Registry link date (spatial_date1) is empty")
    [ "$live" = 0 ] && problems+=("no live (posted) shape for $upin on .11")
    if [ ${#problems[@]} -eq 0 ]; then
      if grep -q "Registry not read" "$tmp"; then
        echo "$f (suid $suid): LINKED to $upin, both sides agree (Cadastre link date $cdate; Registry side from the server's copy of $ldate)"
      else
        echo "$f (suid $suid): LINKED to $upin, both sides agree (Registry link date $ldate, Cadastre $cdate)"
      fi
    else
      echo "$f (suid $suid): Registry holds $upin, but: $(IFS=';'; echo "${problems[*]}" | sed 's/;/; /g')"
    fi
  done <<<"$cur"
done
} 2>&1 | tee "$out"
echo
echo "Saved: $(pwd)/$out"
