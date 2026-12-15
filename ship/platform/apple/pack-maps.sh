#!/bin/sh
# Apple external data transfers use the same isolated import as bundled builds.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
host_target=${H2_APPLE_HOST_TARGET_DIR:-${CARGO_TARGET_DIR:-$root/target}}
"$here/../pack-content.sh" "$root" "$host_target" "$3" "$1" "$2" "${4:-}" "${5:-}" "${6:-}" "${7:-}"
