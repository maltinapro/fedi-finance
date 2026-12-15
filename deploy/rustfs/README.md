# RustFS tenant provisioning

`provision-tenant.sh` creates one tenant's `data` and `archive` buckets, per-bucket
users and policies, and the `data` lifecycle rules on that tenant's RustFS
cluster. Run it from the tenant namespace's Helm hook with the `s3-root`
credentials; it does not create Kubernetes Secrets. E12-07 owns credential
generation and writing `fedifinance-s3-data` and `fedifinance-s3-archive`.

The script requires `rc` and `sed`. Required settings are
`S3_ADMIN_ENDPOINT`, `S3_ADMIN_ACCESS_KEY`, `S3_ADMIN_SECRET_KEY`, `DATA_BUCKET`,
`ARCHIVE_BUCKET`, `DATA_ACCESS_KEY`, `DATA_SECRET_KEY`, `ARCHIVE_ACCESS_KEY`, and
`ARCHIVE_SECRET_KEY`. Each accepts a corresponding `_FILE` setting for mounted
secret files. `DATA_QUOTA` (also `DATA_QUOTA_FILE`) is optional. The policies,
lifecycle rules, and script are read from the script directory by default;
override this with `RUSTFS_CONFIG_DIR`.

Example from the repository root:

```sh
docker run --rm --entrypoint sh \
  -v "$PWD/deploy/rustfs:/etc/fedifinance/rustfs:ro" \
  -e S3_ADMIN_ENDPOINT=http://rustfs:9000 \
  -e S3_ADMIN_ACCESS_KEY -e S3_ADMIN_SECRET_KEY \
  -e DATA_BUCKET=tenant-data -e ARCHIVE_BUCKET=tenant-archive \
  -e DATA_ACCESS_KEY -e DATA_SECRET_KEY \
  -e ARCHIVE_ACCESS_KEY -e ARCHIVE_SECRET_KEY \
  rustfs/rustfs:<tag> /etc/fedifinance/rustfs/provision-tenant.sh
```

In Kubernetes, mount `s3-root` as files and set `S3_ADMIN_ACCESS_KEY_FILE` to
`/path/RUSTFS_ACCESS_KEY` and `S3_ADMIN_SECRET_KEY_FILE` to
`/path/RUSTFS_SECRET_KEY`. Mount the generated tenant credentials as files (or
provide them through the job's environment) and keep them out of command-line
arguments and logs.

The script is idempotent and uses lifecycle `rule import` to replace, not
append, the configured rules. RustFS rejects `--with-lock --ignore-existing`
when an existing archive bucket has no Object Lock; Object Lock cannot be
enabled retroactively.

`check-archive.sh` uses `S3_ENDPOINT`, both bucket names, and the data/archive
access keys and secrets (each supports `_FILE`). Set `OBJECT_LOCK_MODE` to
`GOVERNANCE` for Dev/Test or `COMPLIANCE` for production. It verifies
versioning and Object Lock, rejects deletion, retention shortening and changing
COMPLIANCE to GOVERNANCE, denies data-user access to the archive, and verifies
write/read/delete access to `data/tmp/`.

If a future provisioner runs without root/admin access and cannot attach an
IAM policy, grant each bucket access with a bucket policy instead. RustFS
expects the access-key name itself as the `Principal` (not an ARN); archive
writes that set lock headers also require `s3:PutObjectRetention`. Do not grant
`admin:AttachUserOrGroupPolicy` to that restricted provisioner.
