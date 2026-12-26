#!/bin/bash
# Usage: generate.sh EXPORT RAW_SIGNATURES [OUTPUT]. No game build required.
set -euo pipefail
umask 077
export LC_ALL=C
dir=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$dir/../../.." && pwd)
export_dir=${1:?export directory}
signatures=${2:?raw signatures.tsv with module and mangled columns}
out=${3:-"$HOME/Library/Caches/h2recomp/rewrite-pairs/tables"}
mkdir -p "$out"
out=$(cd "$out" && pwd)
case "$out/" in "$root/"*) echo 'Private output must be outside the repository' >&2; exit 1;; esac
stage=$(mktemp -d "$out/.generation.XXXXXXXX")
# Pass absolute input paths before changing directory for relative source evidence.
export_dir=$(cd "$export_dir" && pwd)
signatures=$(cd "$(dirname "$signatures")" && pwd)/$(basename "$signatures")
cd "$root"
awk -v out="$stage" -f "$dir/extract.awk" "$dir/modules.tsv" "$signatures" \
    "$export_dir/types.tsv" crates/hooking/guest-layout/src/{actor,damage,datum_array,game,object,player,sound,tag,unit}.rs \
    crates/engine/sim-ai/src/records/*.rs crates/engine/sim-tags/src/generated.rs "$export_dir/view_fields.tsv"
target=$(dirname "$signatures")/target.txt
(cd "$export_dir" && awk -f "$dir/flow.awk" "$root/crates/hooking/guest-layout/src/global.rs" \
    types.tsv signatures.tsv "$signatures" index.tsv) > "$stage/flow"
mv "$stage/owners" "$stage/raw"
mv "$stage/fields" "$stage/raw-fields"
awk -v out="$stage" -f "$dir/merge.awk" "$target" "$stage/flow" "$stage/raw" "$stage/raw-fields" \
    crates/runtime/kernel/src/layout.rs crates/live/bots/src/phantom/session.rs \
    crates/engine/{sim-havok/src/layout,engine/src/game_shared/mod,sim-objects/src/damage/section}.rs \
    "$export_dir/view_fields.tsv"
awk -F '\t' 'NR==1 || $6~/crates\//' "$stage/raw" > "$stage/layouts"
awk -F '\t' 'NR==1 || $7~/^crates\//' "$stage/raw-fields" > "$stage/layout-fields"
for file in owners fields modules extraction-rejects layouts layout-fields ranked; do
    keys=(-k1,1 -k3,3n -k2,2)
    if [[ $file == ranked ]]; then keys=(-k3,3nr -k2,2nr -k1,1); fi
    { head -n 1 "$stage/$file"; tail -n +2 "$stage/$file" | sort -t "$(printf '\t')" "${keys[@]}"; } > "$stage/$file.tsv"
done
cat "$stage/summary"
mv "$stage/summary" "$stage/summary.tsv"
mv "$stage"/*.tsv "$out/"
rm "$stage"/{flow,raw,raw-fields,owners,fields,modules,extraction-rejects,layouts,layout-fields,ranked}
rmdir "$stage"
