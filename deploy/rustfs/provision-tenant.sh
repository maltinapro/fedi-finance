#!/bin/sh
# Provisions the S3 buckets, users, policies, lifecycle rules and quota of one tenant
# against the tenant's own RustFS cluster. Idempotent: a second run changes nothing.
# Runs inside the rustfs/rustfs image (needs only `rc`, `sed` and `tr`). See README.md.
set -eu

die() {
	echo "provision-tenant: $*" >&2
	exit 1
}

# load NAME: use $NAME, or the content of the file named by $NAME_FILE.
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

for name in S3_ADMIN_ENDPOINT S3_ADMIN_ACCESS_KEY S3_ADMIN_SECRET_KEY DATA_BUCKET ARCHIVE_BUCKET \
	DATA_ACCESS_KEY DATA_SECRET_KEY ARCHIVE_ACCESS_KEY ARCHIVE_SECRET_KEY; do
	load "$name"
done
[ "$DATA_BUCKET" != "$ARCHIVE_BUCKET" ] || die "DATA_BUCKET and ARCHIVE_BUCKET must differ"
for bucket in "$DATA_BUCKET" "$ARCHIVE_BUCKET"; do
	case $bucket in
	*[!a-z0-9.-]*) die "invalid bucket name: $bucket" ;;
	esac
done

dir=${RUSTFS_CONFIG_DIR:-$(cd "$(dirname "$0")" && pwd)}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

rc -q alias set ff "$S3_ADMIN_ENDPOINT" "$S3_ADMIN_ACCESS_KEY" "$S3_ADMIN_SECRET_KEY"

echo "provision-tenant: buckets $DATA_BUCKET, $ARCHIVE_BUCKET"
rc -q bucket create "ff/$DATA_BUCKET" --ignore-existing
rc -q bucket create "ff/$ARCHIVE_BUCKET" --with-versioning --with-lock --ignore-existing \
	|| die "archive bucket $ARCHIVE_BUCKET exists without Object Lock; it cannot be enabled safely afterwards"

# Verify the settings of the archive bucket explicitly (also covers older rc versions).
nl='
'
version=$(rc bucket version info "ff/$ARCHIVE_BUCKET" --json) || die "cannot read versioning of $ARCHIVE_BUCKET"
case $(printf '%s' "$version" | tr -d " $nl") in
*'"status":"Enabled"'*) ;;
*) die "archive bucket $ARCHIVE_BUCKET has no versioning enabled" ;;
esac
lock=$(rc retention info --default "ff/$ARCHIVE_BUCKET" --json) || die "cannot read Object Lock of $ARCHIVE_BUCKET"
case $(printf '%s' "$lock" | tr -d " $nl") in
*'"object_lock_enabled":true'*) ;;
*) die "archive bucket $ARCHIVE_BUCKET has no Object Lock; it cannot be enabled safely afterwards" ;;
esac
echo "provision-tenant: $ARCHIVE_BUCKET: Versioning: enabled, Object Lock: enabled (verified)"

# Policy name = bucket name (unique within the tenant's cluster).
grant() { # grant BUCKET TEMPLATE ACCESS_KEY SECRET_KEY
	sed "s/@BUCKET@/$1/g" "$dir/policies/$2.json" >"$tmp/$2.json"
	rc -q admin policy create ff "$1" "$tmp/$2.json"
	rc -q admin user add ff "$3" "$4"
	rc -q admin policy attach ff "$1" --user "$3"
}
echo "provision-tenant: users and policies"
grant "$DATA_BUCKET" data "$DATA_ACCESS_KEY" "$DATA_SECRET_KEY"
grant "$ARCHIVE_BUCKET" archive "$ARCHIVE_ACCESS_KEY" "$ARCHIVE_SECRET_KEY"

echo "provision-tenant: lifecycle rules"
# `rule import` replaces all rules; `rule add` would append a duplicate on every run.
rc -q bucket lifecycle rule import "ff/$DATA_BUCKET" "$dir/lifecycle/data.json"

if [ -n "${DATA_QUOTA:-}" ]; then
	echo "provision-tenant: quota $DATA_QUOTA on $DATA_BUCKET"
	rc -q bucket quota set "ff/$DATA_BUCKET" "$DATA_QUOTA"
fi
echo "provision-tenant: done"
