#!/usr/bin/env bash
# #1011: local HTTPS as a church device gets it, run by the deploy's own job on the runner (another
# machine on the LAN, so the host's firewall counts too): the real name at the LAN address, with
# the certificate checked (never -k). Opt-in: TLS_ADDRESS is set only once the router entry
# exists. Fails when any state on /healthz means a device cannot use it, wherever it is listed.
#   TLS_NAME     the site's public name (its *_TLS_NAME variable)
#   TLS_ADDRESS  the address to ask (its *_TLS_CHECK_ADDRESS variable); empty = no check
set -euo pipefail

if [ -z "${TLS_ADDRESS:-}" ]; then
  echo "No local HTTPS check (its variable is unset)"
  exit 0
fi
case "$TLS_ADDRESS" in *[!0-9.]*) echo "::error::the check address must be an IPv4 address"; exit 1 ;; esac
case "${TLS_NAME:-}" in
  '') echo "::error::local HTTPS is off, but its check is on: while the router entry exists, church devices cannot open the app"; exit 1 ;;
  *[!a-z0-9.-]*) echo "::error::the TLS name must be a lowercase host name"; exit 1 ;;
esac

get() {
  curl -sS --fail --noproxy '*' --max-time 10 --resolve "$TLS_NAME:443:$TLS_ADDRESS" "https://$TLS_NAME$1"
}

HEALTH=""
for _ in $(seq 1 30); do
  if HEALTH=$(get /healthz); then break; fi
  HEALTH=""
  sleep 2
done
if [ -z "$HEALTH" ]; then
  echo "::error::local HTTPS does not answer with a valid certificate: if it cannot be repaired now, do the rollback in docs/cloudflare-tunnel-setup.md (the router entry first)"
  exit 1
fi
get /ui/tablet > /dev/null

# Every listed state counts. These still let a device in; any other one (or no list: a server
# older than the list) fails.
VERDICT=$(python3 -c '
import json, sys
https = json.load(sys.stdin).get("https") or {}
states = https.get("states")
if not isinstance(states, list):
    print("fail no list of states (state %s)" % https.get("state"))
    sys.exit()
works = {"certificateExpiring", "renewalHeld", "taskFailed"}
bad = [s for s in states if s not in works]
print(("fail " + ", ".join(bad)) if bad else ("warn " + ", ".join(states)) if states else "ok")
' <<< "$HEALTH")
case "$VERDICT" in
  ok) echo "Local HTTPS: serving, with a valid certificate" ;;
  warn*) echo "::warning::local HTTPS works, but needs a person: ${VERDICT#warn } (see https.problem on /healthz)" ;;
  *) echo "::error::local HTTPS answers, but tablets may not be able to use it: ${VERDICT#fail } (see https.problem on /healthz)"; exit 1 ;;
esac
