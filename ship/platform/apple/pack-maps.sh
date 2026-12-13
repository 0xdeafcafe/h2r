#!/bin/sh
# Host-side importer shared by bundled builds and data-only transfers.
set -eu
root=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$root"
iso=$1
mappack=$2
stage=$3
export CARGO_INCREMENTAL=0 H2_TIER=clang
export H2_OBJ_CACHE="${H2_OBJ_CACHE:-$HOME/Library/Caches/h2recomp/obj}"
echo "Packaging Multiplayer Map Pack from $mappack"
host_target=${H2_APPLE_HOST_TARGET_DIR:-${CARGO_TARGET_DIR:-$root/target}}
scripts/agent-build cargo build --locked --release --target-dir "$host_target" -p cli --bin h2
"$host_target/release/h2" import-mappack "$mappack" --disc "$iso" \
  --data "$stage" --no-update --disk-only
[ -d "$stage/disk/Partition1/TDATA/4D530064/\$c" ] || { echo 'Map Pack has no offers' >&2; exit 1; }
