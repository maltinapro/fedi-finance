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

optional_setting() {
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
  printf '%s' "$value"
}

S3_ADMIN_ENDPOINT=$(setting S3_ADMIN_ENDPOINT) || exit 1
S3_ADMIN_ACCESS_KEY=$(setting S3_ADMIN_ACCESS_KEY) || exit 1
S3_ADMIN_SECRET_KEY=$(setting S3_ADMIN_SECRET_KEY) || exit 1
DATA_BUCKET=$(setting DATA_BUCKET) || exit 1
ARCHIVE_BUCKET=$(setting ARCHIVE_BUCKET) || exit 1
DATA_ACCESS_KEY=$(setting DATA_ACCESS_KEY) || exit 1
DATA_SECRET_KEY=$(setting DATA_SECRET_KEY) || exit 1
ARCHIVE_ACCESS_KEY=$(setting ARCHIVE_ACCESS_KEY) || exit 1
ARCHIVE_SECRET_KEY=$(setting ARCHIVE_SECRET_KEY) || exit 1
DATA_QUOTA=$(optional_setting DATA_QUOTA) || exit 1

for bucket in "$DATA_BUCKET" "$ARCHIVE_BUCKET"; do
  case "$bucket" in
    ''|*[!a-z0-9.-]*)
      fail "Bucket names must contain only lowercase letters, digits, dots, and hyphens"
      ;;
  esac
done
[ "$DATA_BUCKET" != "$ARCHIVE_BUCKET" ] || fail "DATA_BUCKET and ARCHIVE_BUCKET must differ"

case $0 in
  */*) script_dir=${0%/*}; [ -n "$script_dir" ] || script_dir=/ ;;
  *) script_dir=. ;;
esac
dir=${RUSTFS_CONFIG_DIR:-$script_dir}
[ -r "$dir/policies/data.json" ] || fail "Cannot read $dir/policies/data.json"
[ -r "$dir/policies/archive.json" ] || fail "Cannot read $dir/policies/archive.json"
[ -r "$dir/lifecycle/data.json" ] || fail "Cannot read $dir/lifecycle/data.json"

umask 077
tmp=${TMPDIR:-/tmp}/fedifinance-rustfs-$$.json
trap 'rm -f "$tmp"' 0
trap 'exit 1' HUP INT TERM

rc -q alias set ff "$S3_ADMIN_ENDPOINT" "$S3_ADMIN_ACCESS_KEY" "$S3_ADMIN_SECRET_KEY"
rc -q bucket create "ff/$DATA_BUCKET" --ignore-existing
if ! rc -q bucket create "ff/$ARCHIVE_BUCKET" --with-versioning --with-lock --ignore-existing; then
  printf 'Archive bucket %s must have versioning and Object Lock enabled at creation\n' "$ARCHIVE_BUCKET" >&2
  exit 1
fi

sed "s/@BUCKET@/$DATA_BUCKET/g" "$dir/policies/data.json" > "$tmp"
rc -q admin policy create ff "$DATA_BUCKET" "$tmp"
rc -q admin user add ff "$DATA_ACCESS_KEY" "$DATA_SECRET_KEY"
rc -q admin policy attach ff "$DATA_BUCKET" --user "$DATA_ACCESS_KEY"

sed "s/@BUCKET@/$ARCHIVE_BUCKET/g" "$dir/policies/archive.json" > "$tmp"
rc -q admin policy create ff "$ARCHIVE_BUCKET" "$tmp"
rc -q admin user add ff "$ARCHIVE_ACCESS_KEY" "$ARCHIVE_SECRET_KEY"
rc -q admin policy attach ff "$ARCHIVE_BUCKET" --user "$ARCHIVE_ACCESS_KEY"

rc -q bucket lifecycle rule import "ff/$DATA_BUCKET" "$dir/lifecycle/data.json"
[ -z "$DATA_QUOTA" ] || rc -q bucket quota set "ff/$DATA_BUCKET" "$DATA_QUOTA"

printf 'Provisioned RustFS buckets %s and %s\n' "$DATA_BUCKET" "$ARCHIVE_BUCKET"
