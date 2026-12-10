#!/usr/bin/env bash
# Renders the bootstrap files of Rauthy for one tenant (docs/identity.md).
#
#   render-bootstrap.sh <tenant> <app-url> <out-dir>
#
# <tenant>   tenant name (lowercase letters, digits and '-'), also the Rauthy client name prefix of the tenant
# <app-url>  public base URL of the web app, e.g. https://f1.example.com (redirect URIs, allowed origins)
# <out-dir>  target directory; Rauthy reads it as its bootstrap_dir (roles, clients, API keys and optional users)
#
# Optional environment variables (alphanumeric secrets; client secrets exactly 64 characters, API key secrets at least 64):
#   USERS_FILE                 JSON array of Rauthy bootstrap users (development only; never for a real tenant)
#   AI_CLIENT_SECRET, BACKEND_AI_CLIENT_SECRET
#                              fixed secrets of the clients fedifinance-ai / fedifinance-backend-ai (development only)
#   BACKEND_API_KEY_SECRET     fixed secret of the API key "fedifinance-backend" (development only)
#   PROVISION_KEY_SECRET       enables the API key "fedifinance-provision" (clients read/update, auth providers
#                              read/create/update) for provision.sh, apply-branding.sh and apply-idp.sh; omitted otherwise
#   PROVISION_KEY_EXP          optional Unix timestamp at which that key expires (production: a few minutes)
#   FORCE_MFA                  "false" lets users of the app client sign in without a passkey (development only;
#                              default "true": every user needs a passkey, see docs/identity.md §6)
# Without a fixed secret Rauthy generates one on the first start ("generate"; Rauthy's encrypted bootstrap container).
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <tenant> <app-url> <out-dir>" >&2
  exit 2
fi
tenant=$1
app_url=${2%/}
out=$3

if ! [[ "$tenant" =~ ^[a-z0-9][a-z0-9-]{0,62}$ ]]; then
  echo "tenant must be lowercase letters, digits and '-' (max. 63 characters)" >&2
  exit 2
fi
if ! [[ "$app_url" =~ ^https?://[][A-Za-z0-9.:-]+$ ]]; then
  echo "app-url must be an http(s) origin without path, e.g. https://f1.example.com" >&2
  exit 2
fi
# Rauthy requires client secrets of exactly 64 characters and API key secrets of at least 64
for var in AI_CLIENT_SECRET BACKEND_AI_CLIENT_SECRET; do
  value=${!var:-}
  if [ -n "$value" ] && ! [[ "$value" =~ ^[A-Za-z0-9]{64}$ ]]; then
    echo "$var must be exactly 64 alphanumeric characters" >&2
    exit 2
  fi
done
for var in BACKEND_API_KEY_SECRET PROVISION_KEY_SECRET; do
  value=${!var:-}
  if [ -n "$value" ] && ! [[ "$value" =~ ^[A-Za-z0-9]{64,}$ ]]; then
    echo "$var must be at least 64 alphanumeric characters" >&2
    exit 2
  fi
done
force_mfa=${FORCE_MFA:-true}
if [ "$force_mfa" != true ] && [ "$force_mfa" != false ]; then
  echo "FORCE_MFA must be true or false" >&2
  exit 2
fi
if [ -n "${PROVISION_KEY_EXP:-}" ] && ! [[ "$PROVISION_KEY_EXP" =~ ^[0-9]+$ ]]; then
  echo "PROVISION_KEY_EXP must be a Unix timestamp" >&2
  exit 2
fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mkdir -p "$out"
rm -f "$out"/*.json

subst='walk(if type == "string" then gsub("@APP_URL@"; $app_url) | gsub("@TENANT@"; $tenant) else . end)'

jq --arg app_url "$app_url" --arg tenant "$tenant" "$subst" "$here/bootstrap/roles.json" >"$out/roles.json"

jq --arg app_url "$app_url" --arg tenant "$tenant" --argjson force_mfa "$force_mfa" \
  --arg ai "${AI_CLIENT_SECRET:-}" --arg backend_ai "${BACKEND_AI_CLIENT_SECRET:-}" "
  $subst
  | map(if .id == \"fedifinance-app\" then .force_mfa = \$force_mfa else . end)
  | map(if .id == \"fedifinance-ai\" and \$ai != \"\" then .secret = {Plain: \$ai}
        elif .id == \"fedifinance-backend-ai\" and \$backend_ai != \"\" then .secret = {Plain: \$backend_ai}
        else . end)
" "$here/bootstrap/clients.json" >"$out/clients.json"

jq --arg app_url "$app_url" --arg tenant "$tenant" \
  --arg backend "${BACKEND_API_KEY_SECRET:-}" --arg provision "${PROVISION_KEY_SECRET:-}" \
  --arg exp "${PROVISION_KEY_EXP:-}" "
  $subst
  | map(if .name == \"fedifinance-backend\" and \$backend != \"\" then .secret = {Plain: \$backend}
        elif .name == \"fedifinance-provision\" then (if \$provision == \"\" then empty
          else (.secret = {Plain: \$provision}) + (if \$exp != \"\" then {exp: (\$exp | tonumber)} else {} end) end)
        else . end)
" "$here/bootstrap/api_keys.json" >"$out/api_keys.json"

if [ -n "${USERS_FILE:-}" ]; then
  cp "$USERS_FILE" "$out/users.json"
fi
