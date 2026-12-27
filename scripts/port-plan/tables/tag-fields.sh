#!/bin/bash
set -euo pipefail
export LC_ALL=C
umask 077
out=${1:?private table directory}
stage=$(mktemp -d "$out/.tag-fields.XXXXXXXX")
trap 'rm -f "$stage"/{owners,fields,owners.tsv,fields.tsv}; rmdir "$stage"' EXIT
awk -v out="$stage" -f "$(dirname "$0")/tag-fields.awk" "$out/owners.tsv" "$out/fields.tsv" "$(dirname "$0")/symbols.tsv" "$out/knowledge.tsv"
for f in owners fields; do
    { head -1 "$stage/$f"; tail -n +2 "$stage/$f" | sort -t $'\t' -k1,1 -k3,3n -k2,2; } > "$stage/$f.tsv"
done
mv "$stage"/*.tsv "$out/"
