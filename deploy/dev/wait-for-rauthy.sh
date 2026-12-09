#!/usr/bin/env bash
# Waits until Rauthy of the dev stack is healthy (the image has no shell, so there is no Compose healthcheck).
set -euo pipefail
base=${RAUTHY_URL:-http://localhost:${RAUTHY_PORT:-8081}}
for _ in $(seq 1 90); do
  if curl -fsS -o /dev/null "$base/auth/v1/health"; then
    exit 0
  fi
  sleep 2
done
echo "Rauthy is not healthy at $base/auth/v1/health" >&2
exit 1
