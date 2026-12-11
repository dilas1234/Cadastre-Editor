#!/usr/bin/env bash
# Restart the cadastre service on this host (10.10.10.11) when it is running but has stopped
# answering. Unlike scripts/restart-server.sh it never pulls or builds: it restarts the program that
# is installed. Run from root's crontab every 2 minutes:
#
#   */2 * * * * /home/plagis/Desktop/Cadastre-Editor/scripts/watchdog-server.sh
#
#   scripts/watchdog-server.sh            # one check (what cron runs)
#   scripts/watchdog-server.sh --status   # when it last checked and what it found, and its log
#
# A check fails when /health (the process) or /ready (its database) does not answer within 10 s.
# After 3 failures in a row (about 6 minutes) the last 300 journal lines are kept in
# /var/log/cadastre-watchdog/ and the service is restarted. It leaves the service alone when:
#   - the service is stopped or failed: systemd restarts crashes itself (Restart=on-failure), and a
#     service stopped on purpose, or held by its start limit, must stay stopped;
#   - PostgreSQL is down: a restart cannot help, and every start signs in to the Registry again;
#   - scripts/restart-server.sh or install-service.sh is running, or the service started < 3 min ago;
#   - it has already restarted the service 3 times in the last 6 hours (the Registry's licence seats).
# Every check that fails, and every restart, is logged in /var/log/cadastre-watchdog/watchdog.log.
set -uo pipefail
cd "$(dirname "$0")/.."
. scripts/lib-server.sh

LOG_DIR=/var/log/cadastre-watchdog
LOG=$LOG_DIR/watchdog.log
STATE=/run/cadastre-watchdog   # cleared at reboot, on purpose
FAILS_BEFORE_RESTART=3
MAX_RESTARTS=3
RESTART_WINDOW=$((6 * 3600))
GRACE_AFTER_START=180

if [[ "${1:-}" == --status ]]; then
  # Written by every run, healthy or not: says whether cron is running the watchdog at all.
  if { read -r at what < "$STATE/last-run"; } 2>/dev/null; then
    age=$(( $(date +%s) - at ))
    echo "last check: $(date -d "@$at" '+%F %T') ($(( age / 60 )) min $(( age % 60 )) s ago): $what"
    (( age <= 300 )) || echo "WARNING: no check for over 5 minutes: is it in root's crontab? (sudo crontab -l)"
  else
    echo "WARNING: the watchdog has not run since the last reboot: is it in root's crontab? (sudo crontab -l)"
  fi
  if [[ -s "$LOG" ]]; then echo "--- last log lines ($LOG)"; tail -n 30 "$LOG"
  else echo "no failures or restarts logged ($LOG)"; fi
  exit 0
fi
[[ -z "${1:-}" ]] || { sed -n '2,19p' "$0"; exit 2; }
[[ $EUID -eq 0 ]] || { echo "run as root (root's crontab)" >&2; exit 1; }

mkdir -p "$LOG_DIR" "$STATE"
log() { printf '%s %s\n' "$(date '+%F %T')" "$*" >> "$LOG"; }
seen() { echo "$(date +%s) $*" > "$STATE/last-run"; }   # for --status

# One run at a time.
exec 9> "$STATE/lock"
flock -n 9 || exit 0

[[ -e "$UNIT_FILE" ]] || { seen "no $UNIT on this host"; log "no $UNIT on this host: nothing to watch"; exit 0; }

# A deploy in progress stops and starts the server itself.
if pgrep -f 'scripts/(restart-server|install-service)\.sh' >/dev/null; then seen "skipped: a deploy is running"; exit 0; fi

state=$(systemctl show "$UNIT" -p ActiveState --value)
if [[ "$state" != active ]]; then
  # Logged once per state, not every 2 minutes.
  if [[ "$(cat "$STATE/last-state" 2>/dev/null)" != "$state" ]]; then
    log "service is $state: left to systemd / the admin, not restarted by the watchdog"
  fi
  echo "$state" > "$STATE/last-state"; echo 0 > "$STATE/fails"
  seen "service is $state: left alone"
  exit 0
fi
echo active > "$STATE/last-state"

started=$(systemctl show "$UNIT" -p ActiveEnterTimestampMonotonic --value)
now_mono=$(awk '{printf "%d", $1 * 1000000}' /proc/uptime)
if (( started > 0 && (now_mono - started) / 1000000 < GRACE_AFTER_START )); then seen "skipped: service started under $GRACE_AFTER_START s ago"; exit 0; fi

bind=$(sed -nE "s/^CADASTRE_BIND=['\"]?([^'\"]*)['\"]?$/\1/p" "$ENV_FILE")
health=$(health_url "$bind")
ready=${health%/health}/ready

problem=
if ! out=$(curl -fsS --noproxy '*' -m 10 "$health" 2>&1); then
  problem="/health: ${out:-no answer}"
elif ! out=$(curl -fsS --noproxy '*' -m 10 "$ready" 2>&1); then
  problem="/ready: ${out:-no answer}"
fi

fails=$(cat "$STATE/fails" 2>/dev/null || echo 0)
if [[ -z "$problem" ]]; then
  (( fails == 0 )) || log "answering again after $fails failed check(s)"
  echo 0 > "$STATE/fails"
  seen "ok (/health and /ready answered)"
  exit 0
fi

fails=$((fails + 1))
echo "$fails" > "$STATE/fails"
seen "FAILED ($fails in a row): $problem"
log "check failed ($fails in a row, restart at $FAILS_BEFORE_RESTART): $problem"
(( fails >= FAILS_BEFORE_RESTART )) || exit 0

# /ready failing because PostgreSQL itself is down: a restart cannot help.
for pg in postgresql.service postgresql@16-main.service; do
  if systemctl list-unit-files "$pg" >/dev/null 2>&1 && systemctl is-enabled -q "$pg" 2>/dev/null \
     && ! systemctl is-active -q "$pg"; then
    log "NOT restarting: $pg is $(systemctl show "$pg" -p ActiveState --value); start PostgreSQL first"
    exit 0
  fi
done

# At most MAX_RESTARTS in RESTART_WINDOW: past that, a restart is not fixing it.
now=$(date +%s)
touch "$STATE/restarts"
recent=$(awk -v cut=$((now - RESTART_WINDOW)) '$1 >= cut' "$STATE/restarts")
printf '%s\n' "$recent" | sed '/^$/d' > "$STATE/restarts"
if (( $(wc -l < "$STATE/restarts") >= MAX_RESTARTS )); then
  log "NOT restarting: already $MAX_RESTARTS restarts in the last $((RESTART_WINDOW / 3600)) h; needs a person (journalctl -u $UNIT)"
  exit 0
fi

saved=$LOG_DIR/before-restart-$(date '+%Y%m%d-%H%M%S').log
journalctl -u "$UNIT" -n 300 --no-pager > "$saved" 2>&1
log "RESTARTING $UNIT (pid $(service_pid)) after $fails failed checks; journal kept in $saved"
echo "$now" >> "$STATE/restarts"
echo 0 > "$STATE/fails"
systemctl restart "$UNIT"
if wait_healthy "$health" 60; then
  log "up again: pid $(service_pid)"
else
  log "STILL NOT ANSWERING 60 s after the restart: journalctl -u $UNIT"
fi
# Old saved journals: keep 30 days.
find "$LOG_DIR" -name 'before-restart-*.log' -mtime +30 -delete
