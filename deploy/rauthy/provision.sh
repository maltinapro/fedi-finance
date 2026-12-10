#!/usr/bin/env bash
# Sets the audiences of the clients after the first start (idempotent). The bootstrap JSON of Rauthy cannot carry
# "allowed_resources", so the clients get them through the Admin API with the API key "fedifinance-provision": the
# client sends resource=<audience> and Rauthy then issues access tokens with aud=<audience> (E22-01, E22-06).
#
#   PROVISION_KEY_SECRET=<secret> provision.sh <issuer-base-url>     e.g. http://localhost:8081
#
#   fedifinance-app         -> fedifinance-api          (the SPA calls the API)
#   fedifinance-ai          -> fedifinance-api          (the AI assistant calls the API as service account, role ai-service)
#   fedifinance-backend-ai  -> fedifinance-ai-gateway   (the backend calls the AI gateway; the API must not accept it)
#
# It also sets the password policy (E22-10, docs/identity.md §6): at least 12 characters, none of the last 5 passwords,
# no composition rules and no expiry (NIST SP 800-63B). Rauthy keeps the policy in its database, not in the config.
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "${PROVISION_KEY_SECRET:-}" ]; then
  echo "usage: PROVISION_KEY_SECRET=<secret> $0 <rauthy-base-url>" >&2
  exit 2
fi
base=${1%/}/auth/v1
auth="Authorization: API-Key fedifinance-provision\$${PROVISION_KEY_SECRET}"

set_audience() {
  local client=$1 audience=$2 current body
  current=$(curl -fsS -H "$auth" "$base/clients/$client")
  if jq -e --arg a "$audience" '(.allowed_resources // []) | index($a)' <<<"$current" >/dev/null; then
    echo "client $client already allows the resource $audience"
    return
  fi
  body=$(jq --arg a "$audience" '.allowed_resources = ((.allowed_resources // []) + [$a] | unique) | .default_aud = [$a]' <<<"$current")
  curl -fsS -X PUT -H "$auth" -H 'Content-Type: application/json' -d "$body" "$base/clients/$client" >/dev/null
  echo "client $client now allows the resource $audience"
}

set_audience fedifinance-app fedifinance-api
set_audience fedifinance-ai fedifinance-api
set_audience fedifinance-backend-ai fedifinance-ai-gateway

curl -fsS -X PUT -H "$auth" -H 'Content-Type: application/json' \
  -d '{"length_min": 12, "length_max": 128, "not_recently_used": 5}' "$base/password_policy" >/dev/null
echo "password policy: min. 12 characters, none of the last 5"
