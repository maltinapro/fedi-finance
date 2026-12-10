#!/usr/bin/env bash
# Connects an external OIDC provider (company SSO) to a Rauthy instance (idempotent, E22-09, docs/identity.md §5).
#
#   PROVISION_KEY_SECRET=<secret> IDP_CLIENT_SECRET=<secret> apply-idp.sh <rauthy-base-url> <provider.json>
#
# <provider.json> follows deploy/rauthy/idp/generic-oidc.example.json: `metadata_url` (discovery document of the
# provider) plus the fields of Rauthy's provider API (`name`, `client_id`, `scope`, `claim_mappings`, `mfa_claim_*`, ...).
# The endpoints come from the discovery document (Rauthy's lookup); values in the file win. The client secret is never
# part of the file: it comes from IDP_CLIENT_SECRET (omit it for a public client with PKCE).
# A provider with the same `name` is updated, otherwise it is created. Without a claim mapping an external user gets
# no role at all.
#
# Uses the API key "fedifinance-provision" (AuthProviders read/create/update, see render-bootstrap.sh).
set -euo pipefail

if [ "$#" -ne 2 ] || [ -z "${PROVISION_KEY_SECRET:-}" ]; then
  echo "usage: PROVISION_KEY_SECRET=<secret> [IDP_CLIENT_SECRET=<secret>] $0 <rauthy-base-url> <provider.json>" >&2
  exit 2
fi
base=${1%/}/auth/v1
file=$2
auth="Authorization: API-Key fedifinance-provision\$${PROVISION_KEY_SECRET}"

name=$(jq -er '.name' "$file")
metadata_url=$(jq -er '.metadata_url' "$file")
if jq -e 'has("client_secret")' "$file" >/dev/null; then
  echo "$file must not contain client_secret; pass it in IDP_CLIENT_SECRET" >&2
  exit 2
fi

discovered=$(jq -n --arg url "$metadata_url" '{metadata_url: $url}' |
  curl -fsS -X POST -H "$auth" -H 'Content-Type: application/json' --data-binary @- "$base/providers/lookup")

# Defaults < discovery < file; a confidential client authenticates with client_secret_post unless the file says otherwise
body=$(jq -n --argjson discovered "$discovered" --slurpfile file "$file" --arg secret "${IDP_CLIENT_SECRET:-}" '
  {typ: "oidc", enabled: true, auto_onboarding: true, auto_link: false, hide_login: false, use_pkce: true}
  + ($discovered | del(.scope))
  + ($file[0] | del(.metadata_url))
  + (if $secret == "" then {client_secret: null}
     else {client_secret: $secret}
       + (if (($file[0].client_secret_basic // false) or ($file[0].client_secret_post // false)) then {}
          else {client_secret_basic: false, client_secret_post: true} end)
     end)')

id=$(curl -fsS -X POST -H "$auth" "$base/providers" | jq -r --arg n "$name" 'map(select(.name == $n)) | .[0].id // empty')
if [ -n "$id" ]; then
  curl -fsS -X PUT -H "$auth" -H 'Content-Type: application/json' --data-binary "$body" "$base/providers/$id" >/dev/null
  echo "provider $name updated"
else
  curl -fsS -X POST -H "$auth" -H 'Content-Type: application/json' --data-binary "$body" "$base/providers/create" >/dev/null
  echo "provider $name created"
fi
