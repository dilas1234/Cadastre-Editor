#!/usr/bin/env bash
# READ-ONLY: what happened when a digitising job was committed. Run on the server host (10.10.10.11):
#   sudo bash scripts/check-job-commit.sh WF-1000326
#   sudo bash scripts/check-job-commit.sh PLS000075749      (the job's Registry transaction)
#   sudo bash scripts/check-job-commit.sh PL53326           (the file: its newest job)
# Shows the job (status, task, transaction, file), its parcels in every state, its task history,
# the audit log of the job and of its UPINs (wf_commit, registry_link_made / registry_link_failed
# with the Registry's reason), whether the server writes UPINs to the Registry on commit, and the
# server's log lines about it today. SELECTs only, in a read-only session; no password is printed.
# Output is printed and saved to job-commit-<job>-<time>.txt in the current folder.
set -uo pipefail
[ $# -eq 1 ] || { echo "usage: $0 WF-1000326 | PLS000075749 | PL53326" >&2; exit 2; }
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

arg=$(echo "$1" | tr '[:lower:]' '[:upper:]' | tr -d ' ')
[[ "$arg" =~ ^[A-Z0-9/_-]+$ ]] || { echo "bad job, transaction or file: $1" >&2; exit 2; }
if [[ "$arg" =~ ^WF-?([0-9]+)$ ]]; then job=${BASH_REMATCH[1]}
elif [[ "$arg" =~ ^[0-9]+$ ]]; then job=$arg
elif [[ "$arg" =~ ^PLS[0-9]+$ ]]; then
  job=$(pg -At -c "SELECT id FROM cadastre.wf_job_instance WHERE upper(btrim(lrs_transaction_number)) = '$arg' ORDER BY id DESC LIMIT 1")
else
  job=$(pg -At -c "SELECT j.id FROM cadastre.wf_job_instance j LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id
                   WHERE upper(btrim(l.property_number)) = '$arg' OR j.name = 'Job-$arg' ORDER BY j.id DESC LIMIT 1")
fi
if [ -z "$job" ]; then
  # A job opened from a Registry transaction may carry the file or transaction number only in its
  # copy of the Registry's details (lrs_properties XML, parameters, comment): search every text
  # field, as a whole number (PL4968 must not match PL49689).
  hay="upper(concat_ws(' ', j.name, j.comment, j.parameters, j.lrs_key, j.lrs_transaction_number, j.lrs_properties, j.link_parcels_properties))"
  re="(^|[^A-Z0-9])$arg([^0-9]|\$)"
  found=$(pg -At -F' ' -c "SELECT j.id, COALESCE(s.label, j.status::text) FROM cadastre.wf_job_instance j
                           LEFT JOIN cadastre.wf_job_status s ON s.code = j.status
                           WHERE $hay ~ '$re' ORDER BY j.id DESC")
  if [ -n "$found" ]; then
    job=$(echo "$found" | head -1 | cut -d' ' -f1)
    if [ "$(echo "$found" | wc -l)" -gt 1 ]; then
      echo "Several jobs mention $arg in their Registry details (newest is checked below):"
      echo "$found" | sed 's/^\([0-9]*\) /  WF-\1  /'
    else
      echo "$arg found in the Registry details of job WF-$job (not in its name or file link)."
    fi
  fi
fi
if [ -z "$job" ]; then
  echo "No job found for $arg: not in any job's name, transaction, file link or Registry details."
  echo
  echo "Audit log entries mentioning $arg (a job that was deleted or cancelled leaves these):"
  pg -P footer=off -c "SELECT a.created_at, a.actor, a.action, a.entity, a.entity_id, left(a.payload::text, 160) AS payload
                       FROM cadastre.audit_log a
                       WHERE upper(a.entity_id) ~ '$re' OR upper(a.payload::text) ~ '$re'
                       ORDER BY a.id DESC LIMIT 20"
  echo
  echo "If this is empty, no job for $arg was ever opened in this Cadastre. Check the number exists in"
  echo "the Registry (scripts/registry/find-file.sql in SSMS on .5), or search by the transaction (PLS...)."
  exit 1
fi
out="job-commit-WF-$job-$(date +%Y%m%d-%H%M).txt"

{
echo "Job commit check for WF-$job ($arg), $(date) on $(hostname)"

pg -v job="$job" <<'SQL'
\echo
\echo ===== 1. The job
SELECT j.id, j.name, j.status, s.label AS status_label, j.current_task_id AS task, t.name AS task_name,
       j.lrs_transaction_number AS transaction, l.property_number AS file, l.lrs_id, l.linkage_status,
       j.created, j.updated, j.ended
FROM cadastre.wf_job_instance j
LEFT JOIN cadastre.wf_job_status s ON s.code = j.status
LEFT JOIN cadastre.wf_task t ON t.id = j.current_task_id
LEFT JOIN cadastre.wf_job_linkage l ON l.wf_job_instance_id = j.id
WHERE j.id = :job;

\echo
\echo ===== 2. Its parcels, every state (draft = not committed yet; posted = committed, live)
SELECT COALESCE(p.parcel_number, '(no UPIN yet)') AS upin, p.status, round(ST_Area(p.geom)::numeric, 2) AS m2,
       p.posted_at, p.updated_at, p.id
FROM cadastre.parcel p JOIN cadastre.wf_job_instance j ON j.cadastre_job_id = p.job_id
WHERE j.id = :job ORDER BY p.updated_at;

\echo
\echo ===== 3. Task history (each step the job went through)
SELECT ti.task_id, t.name AS task_name, ti.sid, ti.assigned, ti.started, ti.ended, left(ti.comment, 80) AS comment
FROM cadastre.wf_task_instance ti LEFT JOIN cadastre.wf_task t ON t.id = ti.task_id
WHERE ti.job_instance_id = :job ORDER BY COALESCE(ti.assigned, ti.started), ti.task_id;

\echo
\echo ===== 4. Audit log: the job and its UPINs (newest first). registry_link_failed gives the reason the Registry refused.
WITH u AS (SELECT p.parcel_number FROM cadastre.parcel p JOIN cadastre.wf_job_instance j ON j.cadastre_job_id = p.job_id
           WHERE j.id = :job AND p.parcel_number IS NOT NULL)
SELECT a.created_at, a.actor, a.action, a.entity, a.entity_id, left(a.payload::text, 400) AS payload
FROM cadastre.audit_log a
WHERE (a.entity = 'wf_job_instance' AND a.entity_id = :'job')
   OR a.entity_id IN (SELECT parcel_number FROM u)
   OR a.payload->>'job_instance_id' = :'job'
ORDER BY a.id DESC LIMIT 30;
SQL

echo; echo "===== 5. Does this server write the UPIN to the Registry on commit?"
w=$(setting CADASTRE_REGISTRY_WRITE); l=$(setting CADASTRE_REGISTRY_LINK_ON_COMMIT)
echo "CADASTRE_REGISTRY_WRITE=${w:-(not set)}   CADASTRE_REGISTRY_LINK_ON_COMMIT=${l:-(not set: on)}"
if [ "$w" != "1" ]; then
  echo "-> Writing to the Registry is off: a commit posts the parcel and completes the job, but never puts the UPIN on the Registry file."
elif [ "$l" = "0" ]; then
  echo "-> Link on commit is turned off: the UPIN is not written to the Registry at commit."
else
  echo "-> On: after each commit the server writes the UPIN to the Registry file; a refusal shows as registry_link_failed in section 4."
fi

echo; echo "===== 6. Server log today about this job / its UPINs / the Registry link"
upins=$(pg -At -c "SELECT string_agg(DISTINCT p.parcel_number, '|') FROM cadastre.parcel p JOIN cadastre.wf_job_instance j ON j.cadastre_job_id = p.job_id WHERE j.id = $job AND p.parcel_number IS NOT NULL")
pat="$job${upins:+|$upins}|registry|link"
if command -v journalctl >/dev/null; then
  journalctl -u cadastre-server --since today --no-pager 2>/dev/null | grep -Ei -- "$pat" | tail -40 || true
  echo "(last 40 matching lines; pattern: $pat)"
else
  echo "(no journalctl on this host)"
fi

echo; echo "===== 7. Verdict"
status=$(pg -At -c "SELECT s.label FROM cadastre.wf_job_instance j JOIN cadastre.wf_job_status s ON s.code = j.status WHERE j.id = $job")
drafts=$(pg -At -c "SELECT count(*) FROM cadastre.parcel p JOIN cadastre.wf_job_instance j ON j.cadastre_job_id = p.job_id WHERE j.id = $job AND p.status = 'draft'")
posted=$(pg -At -c "SELECT string_agg(DISTINCT p.parcel_number, ', ') FROM cadastre.parcel p JOIN cadastre.wf_job_instance j ON j.cadastre_job_id = p.job_id WHERE j.id = $job AND p.status = 'posted'")
commits=$(pg -At -c "SELECT count(*) FROM cadastre.audit_log WHERE action = 'wf_commit' AND entity = 'wf_job_instance' AND entity_id = '$job'")
linkfail=$(pg -At -c "SELECT a.payload->>'reason' FROM cadastre.audit_log a WHERE a.action = 'registry_link_failed' AND (a.payload->>'job_instance_id' = '$job' OR a.entity_id = ANY(string_to_array('${upins}', '|'))) ORDER BY a.id DESC LIMIT 1")
linked=$(pg -At -c "SELECT count(*) FROM cadastre.audit_log a WHERE a.action = 'registry_link_made' AND a.entity_id = ANY(string_to_array('${upins}', '|'))")
echo "WF-$job is ${status:-unknown}; $drafts draft(s) left; committed parcel(s): ${posted:-none}; commits logged: $commits."
if [ "${commits:-0}" -gt 0 ] && [ -n "$posted" ]; then
  echo "-> The commit went through: the parcel is live and the job moved on. Finish Sketch / Commit is no longer offered on a completed job."
elif [ "${drafts:-0}" -gt 0 ]; then
  echo "-> Not committed yet: the job still has its draft. Run the system check and Commit again; send the message it shows."
else
  echo "-> No draft and no logged commit: the sketch was never saved. Draw it again (or paste the corners) and commit."
fi
if [ -n "$posted" ]; then
  if [ "${linked:-0}" -gt 0 ]; then echo "-> Registry: the UPIN was written to the Registry file."
  elif [ -n "$linkfail" ]; then echo "-> Registry: the UPIN was NOT written to the Registry file. Reason: $linkfail"
  else
    txn=$(pg -At -c "SELECT btrim(COALESCE(lrs_transaction_number, '')) FROM cadastre.wf_job_instance WHERE id = $job")
    if [ -z "$txn" ]; then echo "-> Registry: the job has no Registry transaction, so nothing is written to the Registry at commit."
    else echo "-> Registry: no link written and no failure logged (see section 5: writing on commit may be off, or the commit predates it)."
    fi
  fi
fi
} 2>&1 | tee "$out"
echo; echo "Saved: $PWD/$out"
