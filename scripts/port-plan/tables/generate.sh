#!/bin/bash
# Usage: generate.sh [--counted] EXPORT RAW_SIGNATURES [OUTPUT [KNOWLEDGE ANNOTATIONS]].
set -euo pipefail
umask 077
export LC_ALL=C
counted=0
if [[ ${1:-} == --counted ]]; then
    counted=1
    shift
    [[ -n ${3:-} ]] || { echo '--counted requires a separate output directory' >&2; exit 1; }
fi
dir=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$dir/../../.." && pwd)
export_dir=${1:?export directory}
signatures=${2:?raw signatures.tsv with module and mangled columns}
knowledge=${4:-}
annotations=${5:-}
out=${3:-"$HOME/Library/Caches/h2recomp/rewrite-pairs/tables"}
mkdir -p "$out"
out=$(cd "$out" && pwd)
case "$out/" in "$root/"*) echo 'Private output must be outside the repository' >&2; exit 1;; esac
stage=$(mktemp -d "$out/.generation.XXXXXXXX")
# Pass absolute input paths before changing directory for relative source evidence.
export_dir=$(cd "$export_dir" && pwd)
signatures=$(cd "$(dirname "$signatures")" && pwd)/$(basename "$signatures")
if [[ -n $knowledge ]]; then
    knowledge=$(cd "$(dirname "$knowledge")" && pwd)/$(basename "$knowledge")
    annotations=$(cd "$(dirname "${annotations:?annotations.csv required}")" && pwd)/$(basename "$annotations")
fi
types="$export_dir/types.tsv"
decisions="$export_dir/signatures.tsv"
if [[ ! -e $types && ! -e $decisions ]]; then types=/dev/null; decisions=/dev/null; fi
cd "$root"
awk -v out="$stage" -f "$dir/extract.awk" "$dir/modules.tsv" "$signatures" \
    "$types" crates/hooking/guest-layout/src/{actor,damage,datum_array,game,object,player,sound,tag,unit}.rs \
    crates/engine/sim-ai/src/records/*.rs crates/engine/sim-tags/src/generated.rs "$export_dir/view_fields.tsv"
target=$(dirname "$signatures")/target.txt
(cd "$export_dir" && awk -f "$dir/flow.awk" "$root/crates/hooking/guest-layout/src/global.rs" \
    "$types" "$decisions" "$signatures" index.tsv) > "$stage/flow"
mv "$stage/owners" "$stage/raw"
mv "$stage/fields" "$stage/raw-fields"
: > "$stage/facts"
if [[ -n $knowledge ]]; then
    "$dir/knowledge.sh" "$knowledge" "$annotations" "$signatures" "$types" "$stage"
fi
awk -v out="$stage" -f "$dir/merge.awk" "$target" "$stage/flow" "$stage/raw" "$stage/facts" "$stage/raw-fields" \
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
(cd "$export_dir" && cksum index.tsv view_fields.tsv) > "$stage/export.cksum"
awk -f "$dir/folders.awk" "$dir/folders.tsv" "$stage/modules.tsv" > "$stage/placed"
mv "$stage/placed" "$stage/modules.tsv"
mv "$stage/owners.tsv" "$stage/all-owners"
awk -f "$dir/storage.awk" crates/engine/sim-ai/src/limits.rs "$stage/all-owners" > "$stage/owners.tsv"
rm "$stage/all-owners"
bash "$dir/widen.sh" "$stage"
bash "$dir/records.sh" "$stage" "$signatures"
if awk -F '\t' '$1=="00041040" && $2=="render_submit" {found=1} END{exit !found}' "$signatures"; then
    bash "$dir/render.sh" "$stage"
    if [[ -s $stage/knowledge.tsv ]]; then
        bash "$dir/bindings.sh" "$stage"
    fi
else
    printf 'union\tvariant\n' > "$stage/variants.tsv"
    printf "address\tbytes\towner\tfield\tkind\tstride\tcount\trust_type\tsource\n" > "$stage/globals.tsv"
fi
if [[ -s $stage/knowledge.tsv ]]; then
    bash "$dir/datum.sh" "$stage"
    awk -v owners="$stage/obs-owners" -f "$dir/observation.awk" "$stage/owners.tsv" "$stage/fields.tsv" > "$stage/obs-fields"
    mv "$stage/obs-owners" "$stage/owners.tsv"
    { head -1 "$stage/obs-fields"; tail -n +2 "$stage/obs-fields" | sort -t "$(printf '\t')" -k1,1 -k3,3n -k2,2; } > "$stage/fields.tsv"
    rm "$stage/obs-fields"
    bash "$dir/tag-fields.sh" "$stage"
fi
awk -f "$dir/field-names.awk" "$stage/fields.tsv" > "$stage/normalized"
mv "$stage/normalized" "$stage/fields.tsv"
if ((counted)); then
    awk -F '\t' 'NF!=9 {exit 1} {print $0 "\t" (NR==1 ? "count" : "")}' \
        "$stage/fields.tsv" > "$stage/counted"
    mv "$stage/counted" "$stage/fields.tsv"
fi
awk -f "$dir/self-offsets.awk" "$stage/owners.tsv" "$stage/fields.tsv" > "$stage/self-offsets.tsv"
cat "$stage/summary"
mv "$stage/summary" "$stage/summary.tsv"
mv "$stage"/*.tsv "$stage/export.cksum" "$out/"
rm "$stage"/{flow,facts,raw,raw-fields,owners,fields,modules,extraction-rejects,layouts,layout-fields,ranked}
rmdir "$stage"
