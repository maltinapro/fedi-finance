#!/usr/bin/env bash
# Creates the buckets and users of the dev tenant in the RustFS container (idempotent): the data bucket
# "fedifinance" and the archive bucket "fedifinance-archive" with Object Lock, one user per bucket
# (deploy/rustfs/provision-tenant.sh, docs/storage.md §5). Part of `make dev`.
set -euo pipefail

cd "$(dirname "$0")"
port="${S3_PORT:-9000}"

for _ in $(seq 1 60); do
  if curl -fsS "http://127.0.0.1:${port}/health/ready" >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 1
done
if [ "${ready:-0}" != "1" ]; then
  echo "S3 (RustFS) did not become ready on port ${port}" >&2
  exit 1
fi

docker compose exec -T \
  -e S3_ADMIN_ENDPOINT=http://127.0.0.1:9000 \
  -e S3_ADMIN_ACCESS_KEY=fedifinance-admin -e S3_ADMIN_SECRET_KEY="${S3_ADMIN_SECRET_KEY:-fedifinance-dev-admin}" \
  -e DATA_BUCKET=fedifinance -e DATA_ACCESS_KEY=fedifinance-data -e DATA_SECRET_KEY="${S3_SECRET_KEY:-fedifinance-dev}" \
  -e ARCHIVE_BUCKET=fedifinance-archive -e ARCHIVE_ACCESS_KEY=fedifinance-archive \
  -e ARCHIVE_SECRET_KEY="${S3_ARCHIVE_SECRET_KEY:-fedifinance-dev-archive}" \
  s3 sh /etc/fedifinance/rustfs/provision-tenant.sh
