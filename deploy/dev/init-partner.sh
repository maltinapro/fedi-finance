#!/usr/bin/env bash
# Prepares the second dev instance "partner" (`make dev-partner`, docs/federation.md "Zweite lokale Instanz"), idempotent:
#   - database "fedifinance_partner" in the dev Postgres,
#   - buckets "fedifinance-partner" and "fedifinance-partner-archive" with their own users in the dev RustFS,
#   - the web app of the second instance (http://localhost:5174) as additional redirect URI / origin of the Rauthy client
#     "fedifinance-app", so the same dev users can sign in there.
#
#   PROVISION_KEY_SECRET=<secret> init-partner.sh <rauthy-base-url>     e.g. http://localhost:8081
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "${PROVISION_KEY_SECRET:-}" ]; then
  echo "usage: PROVISION_KEY_SECRET=<secret> $0 <rauthy-base-url>" >&2
  exit 2
fi
cd "$(dirname "$0")"
app_url=${PARTNER_APP_URL:-http://localhost:5174}
base=${1%/}/auth/v1
auth="Authorization: API-Key fedifinance-provision\$${PROVISION_KEY_SECRET}"

exists=$(docker compose exec -T postgres psql -U fedifinance -d fedifinance -tAc \
  "SELECT 1 FROM pg_database WHERE datname = 'fedifinance_partner'")
if [ "$exists" != "1" ]; then
  docker compose exec -T postgres psql -U fedifinance -d fedifinance -c 'CREATE DATABASE fedifinance_partner' >/dev/null
  echo "database fedifinance_partner created"
else
  echo "database fedifinance_partner exists"
fi

docker compose exec -T \
  -e S3_ADMIN_ENDPOINT=http://127.0.0.1:9000 \
  -e S3_ADMIN_ACCESS_KEY=fedifinance-admin -e S3_ADMIN_SECRET_KEY="${S3_ADMIN_SECRET_KEY:-fedifinance-dev-admin}" \
  -e DATA_BUCKET=fedifinance-partner -e DATA_ACCESS_KEY=fedifinance-partner-data -e DATA_SECRET_KEY="${S3_SECRET_KEY:-fedifinance-dev}" \
  -e ARCHIVE_BUCKET=fedifinance-partner-archive -e ARCHIVE_ACCESS_KEY=fedifinance-partner-archive \
  -e ARCHIVE_SECRET_KEY="${S3_ARCHIVE_SECRET_KEY:-fedifinance-dev-archive}" \
  s3 sh /etc/fedifinance/rustfs/provision-tenant.sh

current=$(curl -fsS -H "$auth" "$base/clients/fedifinance-app")
if jq -e --arg u "$app_url/auth/callback" '.redirect_uris | index($u)' <<<"$current" >/dev/null; then
  echo "client fedifinance-app already allows $app_url"
else
  body=$(jq --arg u "$app_url" '
    .redirect_uris = ((.redirect_uris + [$u + "/auth/callback"]) | unique)
    | .post_logout_redirect_uris = (((.post_logout_redirect_uris // []) + [$u + "/signed-out"]) | unique)
    | .allowed_origins = (((.allowed_origins // []) + [$u]) | unique)' <<<"$current")
  curl -fsS -X PUT -H "$auth" -H 'Content-Type: application/json' -d "$body" "$base/clients/fedifinance-app" >/dev/null
  echo "client fedifinance-app now allows $app_url"
fi
