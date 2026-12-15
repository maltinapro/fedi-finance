#!/usr/bin/env bash
# Checks the protection of the dev archive bucket with the dev credentials (deploy/rustfs/check-archive.sh, mode
# GOVERNANCE as in dev; production uses COMPLIANCE). Needs `make dev`. The checked object stays until its retention
# (one day) has expired.
set -euo pipefail

cd "$(dirname "$0")"

docker compose exec -T \
  -e S3_ENDPOINT=http://127.0.0.1:9000 \
  -e DATA_BUCKET=fedifinance -e DATA_ACCESS_KEY=fedifinance-data -e DATA_SECRET_KEY="${S3_SECRET_KEY:-fedifinance-dev}" \
  -e ARCHIVE_BUCKET=fedifinance-archive -e ARCHIVE_ACCESS_KEY=fedifinance-archive \
  -e ARCHIVE_SECRET_KEY="${S3_ARCHIVE_SECRET_KEY:-fedifinance-dev-archive}" \
  s3 sh /etc/fedifinance/rustfs/check-archive.sh GOVERNANCE
