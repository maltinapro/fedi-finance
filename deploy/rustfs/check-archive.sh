#!/bin/sh
# Verifies the protection of the archive bucket of ONE tenant with the real credentials (E23-03, docs/storage.md §4).
# Used by `make dev-check-s3` (E23-04), as `helm test` per tenant cluster (E12-04) and in the offsite check (E13-01).
#
#   check-archive.sh GOVERNANCE|COMPLIANCE      GOVERNANCE in dev, COMPLIANCE in production
#
# It writes the object checks/<timestamp> with a retention of one day into the archive bucket and expects that
#   - deleting the version fails (with and without the bypass flag),
#   - shortening the retention fails (with and without the bypass flag),
#   - writing into the archive bucket with the data credentials fails,
#   - the data user can write, read and delete in tmp/ of the data bucket.
# The locked object stays until its retention has expired (it cannot be removed with these credentials; in COMPLIANCE
# mode not at all), so run it with COMPLIANCE only against clusters where that is acceptable.
#
# Input (environment; every value NAME may also be given as NAME_FILE, see provision-tenant.sh):
#   S3_ENDPOINT, DATA_BUCKET, ARCHIVE_BUCKET, DATA_ACCESS_KEY, DATA_SECRET_KEY, ARCHIVE_ACCESS_KEY, ARCHIVE_SECRET_KEY
# Needs `rc`, `date` and `grep` (all in the RustFS image). Secrets are never printed (no `set -x`).
set -eu

fail() {
  echo "check-archive: $*" >&2
  exit 1
}

require() {
  eval "_value=\${$1:-}"
  if [ -z "$_value" ]; then
    eval "_file=\${$1_FILE:-}"
    if [ -n "$_file" ]; then
      [ -r "$_file" ] || fail "$1_FILE: cannot read $_file"
      _value=$(cat "$_file")
    fi
  fi
  [ -n "$_value" ] || fail "$1 (or $1_FILE) is required"
  eval "$1=\$_value"
}

[ "$#" -eq 1 ] || fail "usage: $0 GOVERNANCE|COMPLIANCE"
mode=$1
case "$mode" in
  GOVERNANCE | COMPLIANCE) ;;
  *) fail "mode must be GOVERNANCE or COMPLIANCE, got: $mode" ;;
esac
for name in S3_ENDPOINT DATA_BUCKET ARCHIVE_BUCKET DATA_ACCESS_KEY DATA_SECRET_KEY ARCHIVE_ACCESS_KEY ARCHIVE_SECRET_KEY; do
  require "$name"
done

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
HOME=$tmp
export HOME

rc -q alias set archive "$S3_ENDPOINT" "$ARCHIVE_ACCESS_KEY" "$ARCHIVE_SECRET_KEY"
rc -q alias set data "$S3_ENDPOINT" "$DATA_ACCESS_KEY" "$DATA_SECRET_KEY"

failures=0
pass() { echo "ok   $1"; }
miss() {
  echo "FAIL $1" >&2
  failures=$((failures + 1))
}
# must_work DESCRIPTION COMMAND...: the command has to succeed. must_fail: it has to be rejected.
must_work() {
  description=$1
  shift
  if "$@" >/dev/null 2>&1; then pass "$description"; else miss "$description (was rejected)"; fi
}
must_fail() {
  description=$1
  shift
  if "$@" >/dev/null 2>&1; then miss "$description (was accepted)"; else pass "$description"; fi
}

timestamp() { date -u -d "@$(($(date +%s) + $1))" +%Y-%m-%dT%H:%M:%SZ; }

stamp=$(date -u +%Y%m%dT%H%M%SZ)-$$
key="checks/$stamp"
echo "check-archive: $mode, object $ARCHIVE_BUCKET/$key"
echo "check-archive" >"$tmp/object"

# Archive user: write with retention (one day).
rc -q object copy "$tmp/object" "archive/$ARCHIVE_BUCKET/$key" --retention-mode "$mode" --retain-until "$(timestamp 86400)" ||
  fail "the archive user cannot write an object with retention"
version=$(rc object stat --json "archive/$ARCHIVE_BUCKET/$key" | sed -n 's/.*"version_id": *"\([^"]*\)".*/\1/p')
[ -n "$version" ] || fail "no version id for $key (is versioning enabled on the archive bucket?)"
rc retention info "archive/$ARCHIVE_BUCKET/$key" --version-id "$version" | grep -q "$mode" ||
  fail "the object has no $mode retention"
pass "archive user writes with $mode retention"

# The locked version cannot be removed or weakened.
object="archive/$ARCHIVE_BUCKET/$key"
must_fail "deleting the version" rc object remove "$object" --version-id "$version" --force
must_fail "deleting the version with bypass" rc object remove "$object" --version-id "$version" --force --bypass
must_fail "shortening the retention" rc retention set governance "$(timestamp 60)" "$object" --version-id "$version"
must_fail "shortening the retention with bypass" rc retention set governance "$(timestamp 60)" "$object" --version-id "$version" --bypass
if [ "$mode" = COMPLIANCE ]; then
  must_fail "changing COMPLIANCE to GOVERNANCE" rc retention set governance "$(timestamp 172800)" "$object" --version-id "$version" --bypass
fi
must_work "version and retention are still there" sh -c "rc retention info '$object' --version-id '$version' | grep -q '$mode'"

# The data user has no access to the archive bucket.
must_fail "writing into the archive bucket with the data credentials" rc object copy "$tmp/object" "data/$ARCHIVE_BUCKET/$key-data"

# The data user works in tmp/ of the data bucket.
tmpkey="data/$DATA_BUCKET/tmp/check-$stamp"
must_work "data user writes to tmp/" rc object copy "$tmp/object" "$tmpkey"
must_work "data user reads from tmp/" sh -c "rc object show '$tmpkey' | grep -q check-archive"
must_work "data user deletes in tmp/" rc object remove "$tmpkey" --force
must_fail "the archive user cannot read the data bucket" rc object list "archive/$DATA_BUCKET/"

[ "$failures" -eq 0 ] || fail "$failures check(s) failed"
echo "check-archive: all checks passed"
