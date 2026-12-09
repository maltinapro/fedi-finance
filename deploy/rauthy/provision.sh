#!/usr/bin/env bash
# Sets the audience of the app client after the first start (idempotent). The bootstrap JSON of Rauthy cannot carry
# "allowed_resources", so the app client gets it through the Admin API with the API key "fedifinance-provision":
# the SPA sends resource=fedifinance-api, and Rauthy then issues access tokens with aud=fedifinance-api (E22-01).
#
#   PROVISION_KEY_SECRET=<secret> provision.sh <issuer-base-url>     e.g. http://localhost:8081
#
# Optional: AUDIENCE (default fedifinance-api), CLIENT_ID (default fedifinance-app).
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "${PROVISION_KEY_SECRET:-}" ]; then
  echo "usage: PROVISION_KEY_SECRET=<secret> $0 <rauthy-base-url>" >&2
  exit 2
fi
base=${1%/}/auth/v1
client=${CLIENT_ID:-fedifinance-app}
audience=${AUDIENCE:-fedifinance-api}
auth="Authorization: API-Key fedifinance-provision\$${PROVISION_KEY_SECRET}"

current=$(curl -fsS -H "$auth" "$base/clients/$client")
if jq -e --arg a "$audience" '(.allowed_resources // []) | index($a)' <<<"$current" >/dev/null; then
  echo "client $client already allows the resource $audience"
  exit 0
fi

body=$(jq --arg a "$audience" '.allowed_resources = ((.allowed_resources // []) + [$a] | unique) | .default_aud = [$a]' <<<"$current")
curl -fsS -X PUT -H "$auth" -H 'Content-Type: application/json' -d "$body" "$base/clients/$client" >/dev/null
echo "client $client now allows the resource $audience"
