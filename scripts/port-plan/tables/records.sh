#!/bin/bash
set -euo pipefail
export LC_ALL=C
umask 077
out=${1:?private table directory}
stage=$(mktemp -d "$out/.records.XXXXXXXX")
trap 'rm -f "$stage"/{owners,fields,owners.tsv,fields.tsv}; rmdir "$stage"' EXIT
dir=$(cd "$(dirname "$0")" && pwd)
observer=0
if [[ -n ${2:-} ]] && grep -Eq 'struct s_observer_command[[:space:]]+\*' "$2"; then observer=1; fi
awk -v out="$stage" -v observer="$observer" -f "$dir/records.awk" "$out/owners.tsv" "$out/fields.tsv" \
    "$dir/../../../crates/engine/sim-players/src/seats/command.rs"
for f in owners fields; do
    { head -1 "$stage/$f"; tail -n +2 "$stage/$f" | sort -t $'\t' -k1,1 -k3,3n -k2,2; } > "$stage/$f.tsv"
done
mv "$stage"/*.tsv "$out/"
