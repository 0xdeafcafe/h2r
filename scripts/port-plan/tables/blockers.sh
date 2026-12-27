#!/bin/bash
# Count tracked Rust source at the current checkout. No compilation or graph.
set -euo pipefail
export LC_ALL=C
umask 077
cd "$(dirname "$0")/../../.."
dir=scripts/port-plan/tables
out=${1:?private output directory}
mkdir -p "$out"
git ls-files -z 'crates/*.rs' | xargs -0 awk -f "$dir/blockers.awk" > "$out/sites.tsv"
for group in totals crates; do
    awk -F '\t' -v group="$group" '{
        split($2,p,"/")
        k=($1=="layout" ? $4 : $1)
        if(group=="crates")k=p[2] "/" p[3] "\t" k
        n[k]++
        if(!seen[k,$2]++)files[k]++
    } END{for(k in n)print k "\t" n[k] "\t" files[k]}' "$out/sites.tsv" | sort > "$out/$group.tsv"
done
cat "$out/totals.tsv"
