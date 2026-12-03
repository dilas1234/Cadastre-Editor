#!/usr/bin/env bash
# Opens a Remote Desktop session to the Aumentum server with THIS folder shared into it.
# Inside the session the folder appears as \\tsclient\inventory (also under "This PC").
# Usage: ./connect.sh            (prompts for the password)
set -euo pipefail
HOST="${RDP_HOST:-10.10.10.5}"
USER_NAME="${RDP_USER:-Administrator@plagis.com}"
DIR="$(cd "$(dirname "$0")" && pwd)"
read -rsp "Password for $USER_NAME@$HOST: " PASS; echo
echo "Connecting... inside the session open:  \\\\tsclient\\inventory\\RUN-ME.cmd"
# 10.10.10.5 only offers legacy TLS (like .6 and .2) and Kerberos hangs, so both are relaxed by default.
EXTRA="${RDP_EXTRA-/tls-seclevel:0 /auth-pkg-list:ntlm,!kerberos}"
if command -v xfreerdp3 >/dev/null; then
  RDP=xfreerdp3
elif command -v xfreerdp >/dev/null; then
  RDP=xfreerdp
else
  echo "xfreerdp not found: sudo apt-get install -y freerdp3-x11" >&2
  exit 1
fi
# FreeRDP 3 (also when installed as plain `xfreerdp`): `/tls-seclevel:N` became `/tls:seclevel:N`.
if "$RDP" /version 2>&1 | grep -q 'version 3\.'; then
  EXTRA="${EXTRA//\/tls-seclevel:/\/tls:seclevel:}"
fi
# The title deed tools (tools/titledeed) are shared too, as \\tsclient\titledeed.
TD="$(cd "$DIR/../titledeed" 2>/dev/null && pwd || true)"
if [ -n "$TD" ]; then EXTRA="$EXTRA /drive:titledeed,$TD"; echo "Title deed tools in the session: \\\\tsclient\\titledeed"; fi
# FreeRDP tries Kerberos before NTLM even with /auth-pkg-list:ntlm,!kerberos. Its ~60 s of KDC timeouts outlast the
# server's login timeout (.2 resets the connection), so for this process only, point the realm at a closed local
# port: Kerberos fails at once and NTLM is used. The system's /etc/krb5.conf is untouched.
KRB5_CONFIG="$(mktemp)"; export KRB5_CONFIG
trap 'rm -f "$KRB5_CONFIG"' EXIT
cat > "$KRB5_CONFIG" <<'KRB5'
[libdefaults]
  dns_lookup_kdc = false
  dns_lookup_realm = false
[realms]
  PLAGIS.COM = {
    kdc = 127.0.0.1:1
  }
KRB5
"$RDP" /v:"$HOST" /u:"$USER_NAME" /p:"$PASS" /cert:ignore \
  /drive:inventory,"$DIR" +clipboard /dynamic-resolution /size:1600x900 $EXTRA
