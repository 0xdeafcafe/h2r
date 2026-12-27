#!/bin/bash
set -euo pipefail
export LC_ALL=C
umask 077
dir=$(dirname "$0")
out=$1
stage=$(mktemp -d "$out/.width.XXXXXXXX")
awk -v out="$stage" -f "$dir/widen.awk" "$out/owners.tsv" "$out/fields.tsv"
for f in owner field; do
    { head -1 "$stage/$f"; tail -n +2 "$stage/$f" | sort -t $'\t' -k1,1 -k3,3n -k2,2; } > "$stage/$f.tsv"
done
mv "$stage/owner.tsv" "$out/owners.tsv"
mv "$stage/field.tsv" "$out/fields.tsv"
rm "$stage/owner" "$stage/field"
rmdir "$stage"
