#!/usr/bin/env bash
# Renders the realm template of one tenant to stdout (a Keycloak realm import file).
#
#   render-realm.sh <realm> <app-url> > <realm>.json
#
# <realm>    realm name = tenant name (one realm per tenant, see docs/identity.md)
# <app-url>  public base URL of the web app, e.g. https://f1.example.com (redirect URIs, web origins)
#
# Optional environment variables:
#   USERS_FILE         JSON array of Keycloak user representations to import (development only)
#   IDP_FILE           JSON file with {"identityProviders": [...], "identityProviderMappers": [...]}
#                      (see idp/generic-oidc.example.json)
#   AI_CLIENT_SECRET   fixed secret of the client fedifinance-ai (development only; Keycloak generates one otherwise)
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <realm> <app-url>" >&2
  exit 2
fi
realm=$1
app_url=${2%/}

if ! [[ "$realm" =~ ^[a-z0-9][a-z0-9-]{0,62}$ ]]; then
  echo "realm must be lowercase letters, digits and '-' (max. 63 characters)" >&2
  exit 2
fi
if ! [[ "$app_url" =~ ^https?://[][A-Za-z0-9.:-]+$ ]]; then
  echo "app-url must be an http(s) origin without path, e.g. https://f1.example.com" >&2
  exit 2
fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

jq --arg realm "$realm" --arg app_url "$app_url" \
  --slurpfile users "${USERS_FILE:-/dev/null}" \
  --slurpfile idp "${IDP_FILE:-/dev/null}" \
  --arg ai_secret "${AI_CLIENT_SECRET:-}" '
  walk(if type == "string" then gsub("@REALM@"; $realm) | gsub("@APP_URL@"; $app_url) else . end)
  | if ($users | length) > 0 then .users += $users[0] else . end
  | if ($idp | length) > 0 then . + $idp[0] else . end
  | if $ai_secret != "" then
      (.clients[] | select(.clientId == "fedifinance-ai")) += {secret: $ai_secret}
    else . end
' "$here/realm.template.json"
