#!/usr/bin/env bash
# READ-ONLY: can the cadastre server reach what a commit and its system check depend on?
# Run on the server host (10.10.10.11):   sudo bash scripts/check-connections.sh
#   (add a number to repeat every that many seconds, e.g. `... check-connections.sh 30`, Ctrl+C to stop)
# Uses the service's own settings (/etc/cadastre/cadastre-server.env, else the repo's .env) and its
# outgoing address (CADASTRE_OUTBOUND_ADDR). For each: ping, TCP connect, and for web services an
# HTTP GET with its status and time. Nothing is signed in to and nothing is written.
# Output is printed and appended to connections-<date>.txt in the current folder.
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
every="${1:-}"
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
outbound=$(setting CADASTRE_OUTBOUND_ADDR)
out="connections-$(date +%Y%m%d).txt"

# host port from a URL (http://h[:p]/..., postgres://u:p@h:p/db)
hostport() {
  local u=${1#*://}; u=${u#*@}; u=${u%%/*}
  local h=${u%:*} p=${u##*:}
  [ "$h" = "$u" ] && p=$2
  echo "$h ${p:-$2}"
}
tcp() { # host port -> "open 12ms" / "FAILED: reason"
  local t0 t1 err
  t0=$(date +%s%N)
  if err=$(timeout 5 bash -c "exec 3<>/dev/tcp/$1/$2" 2>&1); then
    t1=$(date +%s%N); echo "open $(( (t1 - t0) / 1000000 )) ms"
  else
    [ -z "$err" ] && err="no answer in 5 s"
    echo "FAILED: ${err##*: }"
  fi
}
http() { # url -> "HTTP 200 in 0.123 s" / "FAILED: ..."
  local r
  r=$(curl -sS --noproxy '*' -m 20 ${outbound:+--interface "$outbound"} -o /dev/null -w 'HTTP %{http_code} in %{time_total} s' "$1" 2>&1) || true
  case "$r" in HTTP\ 000*|curl:*|"") r=${r#curl: }; echo "FAILED: ${r%%$'\n'*}" ;; *) echo "$r" ;; esac
}
line() { printf '%-34s %-22s %s\n' "$1" "$2" "$3"; }

check_once() {
  echo "===== $(date '+%Y-%m-%d %H:%M:%S') on $(hostname)${outbound:+, outgoing address $outbound}"
  line "What" "Where" "Result"
  # Pings first: "No route to host" in the log means the machine itself is not answering.
  for ip in 10.10.10.5 10.10.10.6; do
    if ping -c 2 -W 2 ${outbound:+-I "$outbound"} "$ip" >/dev/null 2>&1; then line "Ping" "$ip" "answers"; else line "Ping" "$ip" "NO ANSWER"; fi
  done
  local u hp
  u=$(setting CADASTRE_DATABASE_URL);            [ -n "$u" ] && { hp=$(hostport "$u" 5432); line "Cadastre database" "${hp/ /:}" "$(tcp $hp)"; }
  u=$(setting CADASTRE_REGISTRY_URL);            [ -n "$u" ] && { hp=$(hostport "$u" 80); line "Registry API (transaction check)" "${hp/ /:}" "$(tcp $hp) | $(http "$u")"; }
  for k in CADASTRE_LRS_SQL CADASTRE_REGISTRY_SQL; do
    local h p; h=$(setting ${k}_HOST); p=$(setting ${k}_PORT); p=${p:-1433}
    [ -n "$h" ] && line "Registry SQL ($k)" "$h:$p" "$(tcp "$h" "$p")"
  done
  u=$(setting CADASTRE_AUMENTUM_JOBSERVICE_URL); [ -n "$u" ] && { hp=$(hostport "$u" 80); line "Aumentum job service (UPIN)" "${hp/ /:}" "$(tcp $hp) | $(http "$u")"; }
  u=$(setting CADASTRE_GISVIEWER_UPSTREAM)
  if [ -n "$u" ]; then
    u=${u%/}; hp=$(hostport "$u" 80)
    line "Aumentum map (GISViewer)" "${hp/ /:}" "$(tcp $hp) | $(http "$u/GISViewer/")"
    line "Aumentum map parcel query" "gis.gate/0/0/query" "$(http "$u/GISViewer/gis.gate/0/0/query?where=1%3D0&outFields=UPIN&returnGeometry=false&f=json")"
  fi
  local bind; bind=$(setting CADASTRE_BIND); bind=${bind:-0.0.0.0:8080}
  local hh=${bind%:*}; case "$hh" in ''|0.0.0.0|'[::]') hh=127.0.0.1 ;; esac
  line "This cadastre server /health" "$hh:${bind##*:}" "$(http "http://$hh:${bind##*:}/health")"
  line "Service" "cadastre-server" "$(systemctl is-active cadastre-server 2>/dev/null; true)"
  echo
}

if [ -n "$every" ]; then
  [[ "$every" =~ ^[0-9]+$ ]] || { echo "repeat interval must be seconds" >&2; exit 2; }
  while true; do check_once 2>&1 | tee -a "$out"; sleep "$every"; done
else
  check_once 2>&1 | tee -a "$out"
  echo "Saved (appended): $(pwd)/$out"
fi
