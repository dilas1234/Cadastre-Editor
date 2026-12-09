#!/usr/bin/env bash
# PRODUCTION (10.10.10.6). Same read-only kit; the folder appears as \\tsclient\inventory.
# Production only offers legacy TLS, so OpenSSL's security level is lowered for this connection only.
# NTLM only: the plagis.com Kerberos servers in DNS resolve to unreachable public addresses, so Kerberos hangs.
# /timeout:60000: FreeRDP gives up after 9 s by default; .6 can take longer to build the desktop when busy (9 Dec 2026).
exec env RDP_HOST=10.10.10.6 RDP_EXTRA="/tls-seclevel:0 /auth-pkg-list:ntlm,!kerberos /timeout:60000" "$(dirname "$0")/connect.sh"
