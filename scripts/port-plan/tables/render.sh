#!/bin/bash
set -euo pipefail
export LC_ALL=C
umask 077
out=${1:?private table directory}
stage=$(mktemp -d "$out/.render.XXXXXXXX")
trap 'rm -f "$stage"/{owners,fields,globals,owners.tsv,fields.tsv,globals.tsv,variants.tsv}; rmdir "$stage"' EXIT
awk -v out="$stage" -f "$(dirname "$0")/render.awk" "$out/owners.tsv" "$out/fields.tsv"
for f in owners fields globals; do
    { head -1 "$stage/$f"; tail -n +2 "$stage/$f" | sort -t $'\t' -k1,1 -k3,3n -k2,2; } > "$stage/$f.tsv"
done
mv "$stage"/*.tsv "$out/"
