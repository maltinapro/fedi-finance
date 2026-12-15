#!/bin/sh
# Checks the Object Lock guarantees of a tenant's archive bucket and the separation of the
# data and archive users. Usage: check-archive.sh [GOVERNANCE|COMPLIANCE] (default GOVERNANCE).
# Same inputs as provision-tenant.sh (S3_ENDPOINT or S3_ADMIN_ENDPOINT, DATA_*/ARCHIVE_*, also as
# ..._FILE); the admin credentials are not needed. Runs inside the rustfs/rustfs image.
# Every run leaves one locked object checks/<timestamp> in the archive bucket (retention 1 day).
set -eu

mode=${1:-GOVERNANCE}
case $mode in
GOVERNANCE | COMPLIANCE) ;;
*) echo "usage: $0 [GOVERNANCE|COMPLIANCE]" >&2 && exit 2 ;;
esac

die() {
	echo "check-archive: FAIL: $*" >&2
	exit 1
}
ok() { echo "check-archive: ok: $*"; }

load() {
	eval "value=\${$1:-}"
	eval "file=\${$1_FILE:-}"
	if [ -z "$value" ] && [ -n "$file" ]; then
		[ -r "$file" ] || die "$1_FILE: cannot read $file"
		value=$(cat "$file")
	fi
	[ -n "$value" ] || die "$1 (or $1_FILE) is required"
	eval "$1=\$value"
}

S3_ENDPOINT=${S3_ENDPOINT:-${S3_ADMIN_ENDPOINT:-}}
for name in S3_ENDPOINT DATA_BUCKET ARCHIVE_BUCKET DATA_ACCESS_KEY DATA_SECRET_KEY \
	ARCHIVE_ACCESS_KEY ARCHIVE_SECRET_KEY; do
	load "$name"
done

rc -q alias set ffarchive "$S3_ENDPOINT" "$ARCHIVE_ACCESS_KEY" "$ARCHIVE_SECRET_KEY"
rc -q alias set ffdata "$S3_ENDPOINT" "$DATA_ACCESS_KEY" "$DATA_SECRET_KEY"

stamp=$(date -u +%Y%m%dT%H%M%SZ)
key="checks/$stamp"
until=$(date -u -d "@$(($(date +%s) + 86400))" +%Y-%m-%dT%H:%M:%SZ)
shorter=$(date -u -d "@$(($(date +%s) + 3600))" +%Y-%m-%dT%H:%M:%SZ)
nl='
'
flat() { tr -d " $nl"; }

# 1. The archive user writes an object with retention.
echo "fedifinance archive check $stamp" \
	| rc -q pipe "ffarchive/$ARCHIVE_BUCKET/$key" --retention-mode "$mode" --retain-until "$until" \
	|| die "archive user cannot write $key with $mode retention"
info=$(rc retention info "ffarchive/$ARCHIVE_BUCKET/$key" --json | flat)
case $info in
*"\"mode\":\"$mode\""* | *"\"mode\":\"$(echo "$mode" | tr 'A-Z' 'a-z')\""*) ;;
*) die "$key has no $mode retention: $info" ;;
esac
version=$(rc object stat "ffarchive/$ARCHIVE_BUCKET/$key" --json | flat | sed -n 's/.*"version_id":"\([^"]*\)".*/\1/p')
[ -n "$version" ] || die "$key has no version id"
ok "archive user wrote $key ($mode until $until, version $version)"

# 2. Deleting the locked version fails (archive user, also with bypass).
if rc -q object remove "ffarchive/$ARCHIVE_BUCKET/$key" --version-id "$version" 2>/dev/null; then
	die "locked version could be deleted"
fi
if rc -q object remove "ffarchive/$ARCHIVE_BUCKET/$key" --version-id "$version" --bypass 2>/dev/null; then
	die "locked version could be deleted with governance bypass"
fi
ok "deleting the locked version fails"

# 3. Shortening the retention fails.
lower=$(echo "$mode" | tr 'A-Z' 'a-z')
if rc -q retention set "$lower" "$shorter" "ffarchive/$ARCHIVE_BUCKET/$key" --version-id "$version" 2>/dev/null; then
	die "retention could be shortened"
fi
ok "shortening the retention fails"

# 4. The data user cannot write into the archive bucket.
if echo denied | rc -q pipe "ffdata/$ARCHIVE_BUCKET/checks/data-user-$stamp" 2>/dev/null; then
	die "data user can write into the archive bucket"
fi
ok "data user cannot write into the archive bucket"

# 5. The data user can write, read and delete in tmp/.
tmpkey="tmp/check-archive-$stamp"
echo "fedifinance data check $stamp" | rc -q pipe "ffdata/$DATA_BUCKET/$tmpkey" || die "data user cannot write $tmpkey"
[ "$(rc object show "ffdata/$DATA_BUCKET/$tmpkey")" = "fedifinance data check $stamp" ] \
	|| die "data user cannot read $tmpkey"
rc -q object remove "ffdata/$DATA_BUCKET/$tmpkey" || die "data user cannot delete $tmpkey"
ok "data user can write, read and delete in tmp/"

echo "check-archive: all checks passed"
