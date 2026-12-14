#!/bin/sh
# Run h2quest-tools (ship/platform/devtools): check-launch, verify-native and
# verify-transfer. A portable kit carries a prebuilt binary beside this script
# and needs no Go. A checkout builds the binary with Go into app/build/tools.
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
H2_QUEST_DIR=$root
export H2_QUEST_DIR
if [ -x "$root/h2quest-tools" ]; then
    exec "$root/h2quest-tools" "$@"
fi
if ! command -v go >/dev/null 2>&1; then
    echo "Building h2quest-tools needs Go (brew install go)." >&2
    exit 1
fi
bin=$root/app/build/tools/h2quest-tools
mkdir -p "$root/app/build/tools"
(cd "$root/../devtools" && go build -o "$bin" ./cmd/h2quest-tools) || exit 1
exec "$bin" "$@"
