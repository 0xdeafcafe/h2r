#!/bin/sh
# Fetches the retail default.xbe from the private R2 bucket to $1 and checks
# its SHA-256 (.github/workflows/xbe.yml, docs/dev/xbe-ci.md). Needs
# AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY (a read-only R2 key) and
# ACCOUNT (the Cloudflare account ID). Prints nothing of the key.
set -eu
dest=$1
sha=03215919bb7163259257d361f4c7bf802a7ab12aa85e2689436369b5c427935d
mkdir -p "$(dirname "$dest")"
aws s3 cp s3://h2-host-data/ci/default.xbe "$dest" \
  --endpoint-url "https://$ACCOUNT.r2.cloudflarestorage.com" --region auto --only-show-errors
got=$(shasum -a 256 "$dest" | cut -d' ' -f1)
if [ "$got" != "$sha" ]; then
  echo "fetch-xbe: $dest has SHA-256 $got, expected $sha" >&2
  exit 1
fi
echo "fetch-xbe: default.xbe, $(wc -c < "$dest" | tr -d ' ') bytes, SHA-256 checked"
