#!/bin/sh
# Provisions the buckets, users, policies, lifecycle rules and the quota of ONE tenant in its own RustFS cluster
# (E23-03, docs/storage.md §5). Idempotent: a second run changes nothing and ends with 0. Runs in the RustFS image
# (POSIX sh, only `rc` and `sed`), as the Helm-hook job in the tenant namespace (E12-07) and in the dev stack (E23-04).
#
# Input (environment; every value NAME may also be given as NAME_FILE = path of a file that holds the value, e.g. the
# keys RUSTFS_ACCESS_KEY / RUSTFS_SECRET_KEY of the mounted secret `s3-root`):
#   S3_ADMIN_ENDPOINT                         e.g. http://s3.tenant-acme.svc:9000
#   S3_ADMIN_ACCESS_KEY, S3_ADMIN_SECRET_KEY  root credentials of this cluster
#   DATA_BUCKET, ARCHIVE_BUCKET               bucket names
#   DATA_ACCESS_KEY, DATA_SECRET_KEY          user with access to the data bucket only
#   ARCHIVE_ACCESS_KEY, ARCHIVE_SECRET_KEY    user with the restricted rights on the archive bucket (policies/archive.json)
#   DATA_QUOTA                                optional, e.g. 10GiB (resource profile of the tenant, E12-11)
#   RUSTFS_CONFIG_DIR                         directory with policies/ and lifecycle/ (default: directory of this script)
#
# The script does not write Kubernetes secrets; generating the credentials and writing fedifinance-s3-data /
# fedifinance-s3-archive is part of E12-07. Secrets are never printed (no `set -x`).
set -eu

fail() {
  echo "provision-tenant: $*" >&2
  exit 1
}

# require NAME: value from $NAME or from the file $NAME_FILE (trailing newlines are removed), else abort.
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

for name in S3_ADMIN_ENDPOINT S3_ADMIN_ACCESS_KEY S3_ADMIN_SECRET_KEY DATA_BUCKET ARCHIVE_BUCKET \
  DATA_ACCESS_KEY DATA_SECRET_KEY ARCHIVE_ACCESS_KEY ARCHIVE_SECRET_KEY; do
  require "$name"
done

# The bucket names end up in sed expressions, policy names and paths.
for bucket in "$DATA_BUCKET" "$ARCHIVE_BUCKET"; do
  case "$bucket" in
    *[!a-z0-9.-]* | -* | .*) fail "invalid bucket name: $bucket" ;;
  esac
  if [ "${#bucket}" -lt 3 ] || [ "${#bucket}" -gt 63 ]; then
    fail "invalid bucket name: $bucket"
  fi
done
[ "$DATA_BUCKET" != "$ARCHIVE_BUCKET" ] || fail "DATA_BUCKET and ARCHIVE_BUCKET must differ"
[ "$DATA_ACCESS_KEY" != "$ARCHIVE_ACCESS_KEY" ] || fail "DATA_ACCESS_KEY and ARCHIVE_ACCESS_KEY must differ"

dir=${RUSTFS_CONFIG_DIR:-$(cd "$(dirname "$0")" && pwd)}
for file in policies/data.json policies/archive.json lifecycle/data.json; do
  [ -r "$dir/$file" ] || fail "missing $dir/$file"
done

# `rc alias set` stores the root secret in $HOME/.config/rc: use a private, temporary home that is removed at the end.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
HOME=$tmp
export HOME

rc -q alias set ff "$S3_ADMIN_ENDPOINT" "$S3_ADMIN_ACCESS_KEY" "$S3_ADMIN_SECRET_KEY"

# Buckets. Object Lock cannot be enabled afterwards: for an existing archive bucket without it, `rc` fails with a
# conflict instead of reporting "matches the request"; the message below makes the reason clear.
rc -q bucket create "ff/$DATA_BUCKET" --ignore-existing
rc -q bucket create "ff/$ARCHIVE_BUCKET" --with-versioning --with-lock --ignore-existing ||
  fail "archive bucket $ARCHIVE_BUCKET exists without versioning/Object Lock or cannot be created; Object Lock cannot be enabled afterwards, create a new bucket"

# Policies (name = bucket name; every tenant has its own cluster), users and their attachment.
# `policy create` replaces an existing policy, `user add` creates the user or sets the secret again.
provision_user() {
  bucket=$1 access_key=$2 secret_key=$3 template=$4
  sed "s/@BUCKET@/$bucket/g" "$dir/policies/$template.json" >"$tmp/$template.json"
  rc -q admin policy create ff "$bucket" "$tmp/$template.json"
  rc -q admin user add ff "$access_key" "$secret_key"
  rc -q admin policy attach ff "$bucket" --user "$access_key"
}
provision_user "$DATA_BUCKET" "$DATA_ACCESS_KEY" "$DATA_SECRET_KEY" data
provision_user "$ARCHIVE_BUCKET" "$ARCHIVE_ACCESS_KEY" "$ARCHIVE_SECRET_KEY" archive

# Lifecycle of the data bucket: `rule import` replaces all rules (`rule add` would add one more on every run).
rc -q bucket lifecycle rule import "ff/$DATA_BUCKET" "$dir/lifecycle/data.json"

DATA_QUOTA=${DATA_QUOTA:-}
[ -z "$DATA_QUOTA" ] || rc -q bucket quota set "ff/$DATA_BUCKET" "$DATA_QUOTA"

echo "provision-tenant: $DATA_BUCKET and $ARCHIVE_BUCKET are provisioned"
