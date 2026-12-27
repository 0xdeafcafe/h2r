#!/bin/bash
set -euo pipefail
export LC_ALL=C
umask 077
out=$(cd "${1:?private table directory}" && pwd)
stage=$(mktemp -d "$out/.bindings.XXXXXXXX")
trap 'rm -f "$stage"/{owners,fields,globals,owners.tsv,fields.tsv,globals.tsv}; rmdir "$stage"' EXIT
dir=$(cd "$(dirname "$0")" && pwd)
cd "$dir/../../.."
awk -v out="$stage" -f "$dir/bindings.awk" -f "$dir/global-fields.awk" -f "$dir/records-extra.awk" -f "$dir/usage-records.awk" "$out/owners.tsv" "$out/fields.tsv" "$out/globals.tsv" "$out/knowledge.tsv" \
    crates/hooking/guest-layout/src/global.rs crates/engine/sim-havok/src/layout.rs crates/apps/boot/src/simulation_records.rs \
    crates/engine/engine/src/particle_model.rs crates/runtime/kernel/src/layout.rs crates/extensions/game-core/src/lobby_quality.rs crates/engine/sim-havok/src/island_ops.rs \
    crates/engine/sim-ai/src/guest.rs crates/engine/sim-bridge/src/sim_damage_update.rs
for f in owners fields globals; do
    { head -1 "$stage/$f"; tail -n +2 "$stage/$f" | sort -t $'\t' -k1,1 -k3,3n -k2,2; } > "$stage/$f.tsv"
done
mv "$stage"/*.tsv "$out/"
