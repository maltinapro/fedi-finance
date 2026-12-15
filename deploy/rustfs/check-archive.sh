#!/bin/sh
set -eu

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

setting() {
  name=$1
  file_name=${name}_FILE
  eval "value=\${$name-}"
  eval "file=\${$file_name-}"

  if [ -n "$value" ] && [ -n "$file" ]; then
    printf 'Set either %s or %s, not both\n' "$name" "$file_name" >&2
    return 1
  fi
  if [ -n "$file" ]; then
    [ -r "$file" ] || {
      printf 'Cannot read %s file\n' "$file_name" >&2
      return 1
    }
    value=
    IFS= read -r value < "$file" || [ -n "$value" ] || :
  fi
  [ -n "$value" ] || {
    printf 'Missing required setting %s (or %s)\n' "$name" "$file_name" >&2
    return 1
  }
  printf '%s' "$value"
}

S3_ENDPOINT=$(setting S3_ENDPOINT) || exit 1
DATA_BUCKET=$(setting DATA_BUCKET) || exit 1
ARCHIVE_BUCKET=$(setting ARCHIVE_BUCKET) || exit 1
DATA_ACCESS_KEY=$(setting DATA_ACCESS_KEY) || exit 1
DATA_SECRET_KEY=$(setting DATA_SECRET_KEY) || exit 1
ARCHIVE_ACCESS_KEY=$(setting ARCHIVE_ACCESS_KEY) || exit 1
ARCHIVE_SECRET_KEY=$(setting ARCHIVE_SECRET_KEY) || exit 1
OBJECT_LOCK_MODE=${OBJECT_LOCK_MODE:-GOVERNANCE}

case "$OBJECT_LOCK_MODE" in
  GOVERNANCE) retention_mode=governance ;;
  COMPLIANCE) retention_mode=compliance ;;
  *) fail "OBJECT_LOCK_MODE must be GOVERNANCE or COMPLIANCE" ;;
esac

umask 077
payload=${TMPDIR:-/tmp}/fedifinance-archive-check-$$
trap 'rm -f "$payload"' 0
trap 'exit 1' HUP INT TERM
printf 'FediFinance RustFS archive check\n' > "$payload"

timestamp=$(date -u '+%Y%m%dT%H%M%SZ')
archive_object="archive/$ARCHIVE_BUCKET/checks/$timestamp"
data_probe="data/$ARCHIVE_BUCKET/checks/data-user-$timestamp"
data_object="data/$DATA_BUCKET/tmp/check-$timestamp"

rc -q alias set archive "$S3_ENDPOINT" "$ARCHIVE_ACCESS_KEY" "$ARCHIVE_SECRET_KEY"
rc -q alias set data "$S3_ENDPOINT" "$DATA_ACCESS_KEY" "$DATA_SECRET_KEY"

version_info=$(rc bucket version info "archive/$ARCHIVE_BUCKET" --json)
case "$version_info" in
  *'"status": "Enabled"'*) ;;
  *) fail "Archive bucket versioning is not enabled" ;;
esac
lock_info=$(rc bucket lock info "archive/$ARCHIVE_BUCKET" --json)
case "$lock_info" in
  *'"object_lock_enabled": true'*) ;;
  *) fail "Archive bucket Object Lock is not enabled" ;;
esac

retain_until=$(date -u -d '+1 day' '+%Y-%m-%dT%H:%M:%SZ') ||
  fail "Cannot calculate the archive retention deadline"
shorter_until=$(date -u -d '+1 hour' '+%Y-%m-%dT%H:%M:%SZ') ||
  fail "Cannot calculate a shorter retention deadline"
longer_until=$(date -u -d '+2 days' '+%Y-%m-%dT%H:%M:%SZ') ||
  fail "Cannot calculate an extended retention deadline"
rc -q object copy "$payload" "$archive_object" \
  --retention-mode "$OBJECT_LOCK_MODE" --retain-until "$retain_until"
retention_info=$(rc object retention info "$archive_object" --json)
case "$retention_info" in
  *"$retention_mode"*) ;;
  *) fail "Archive object does not have the requested $OBJECT_LOCK_MODE retention" ;;
esac

if rc -q object remove "$archive_object" --versions --force; then
  fail "Archive credentials unexpectedly deleted a retained object version"
fi
if rc -q retention set "$retention_mode" "$shorter_until" "$archive_object"; then
  fail "Archive credentials unexpectedly shortened object retention"
fi
mode_probe=$archive_object
if [ "$OBJECT_LOCK_MODE" = GOVERNANCE ]; then
  mode_probe="archive/$ARCHIVE_BUCKET/checks/mode-$timestamp"
  rc -q object copy "$payload" "$mode_probe" \
    --retention-mode COMPLIANCE --retain-until "$retain_until"
fi
if rc -q retention set governance "$longer_until" "$mode_probe"; then
  fail "Archive credentials unexpectedly changed COMPLIANCE retention to GOVERNANCE"
fi
mode_info=$(rc object retention info "$mode_probe" --json)
case "$mode_info" in
  *'"mode": "compliance"'*) ;;
  *) fail "Archive object retention mode changed unexpectedly" ;;
esac
if rc -q object copy "$payload" "$data_probe"; then
  fail "Data credentials unexpectedly wrote to the archive bucket"
fi

rc -q object copy "$payload" "$data_object"
readback=$(rc -q object show "$data_object")
[ "$readback" = "FediFinance RustFS archive check" ] ||
  fail "Data credentials could not read back the temporary object"
rc -q object remove "$data_object"

printf 'RustFS archive checks passed (%s)\n' "$OBJECT_LOCK_MODE"
