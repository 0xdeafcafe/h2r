#!/bin/bash
# render.sh OUT [CAIRO_PNG [STUDIO_PORTRAIT_PNG]]
# The Cairo export uses the isolated 2048px game shot. Supply portrait.png
# from a Studio run to restore facial detail under the hologram. With no
# PNGs, use a private Studio session with 01b_spacestation open (--pick).
# H2_STUDIO selects the socket. Output stays outside Git. No saved map edits.
set -euo pipefail
out=${1:?supply an output directory outside Git}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out/source"
out=$(cd "$out" && pwd)
if git -C "$out" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    echo "Choose a directory outside Git for the local render." >&2
    exit 1
fi
hb-view "$here/../../crates/apps/studio/assets/fonts/Inter-SemiBold.ttf" ick \
    --font-size=420 --margin=0 --background=00000000 --foreground=ffffff -o "$out/source/word.png"
export_icons() {
    go run "$here/main.go" "$out" "$@"
    if command -v iconutil >/dev/null; then
        iconutil -c icns -o "$out/ick.icns" "$out/ick.iconset"
        if [[ $# -gt 0 ]]; then
            iconutil -c icns -o "$out/portrait-only/ick.icns" "$out/portrait-only/ick.iconset"
        fi
    fi
}
if [[ $# -ge 2 ]]; then
    export_icons "${@:2}"
    exit 0
fi
: "${H2_STUDIO:?select the private Studio socket}"
model='objects\characters\cortana\cortana'
clip="ick_portrait_$$"
h2 studio status | jq -e 'any(.docs[]; .doc=="map" and .name=="01b_spacestation" and .open)' >/dev/null
h2 studio check.run "$(jq -nc --arg tag "mode:$model" '{what:"models", target:$tag}')" > "$out/cairo-check.json"
jq -e '.counts.error==0 and any(.ran[]; .check=="model.check")' "$out/cairo-check.json" >/dev/null
doc=$(h2 studio anim.new "$(jq -nc --arg tag "jmad:$model" --arg name "$clip" '{tag:$tag,name:$name,frames:1}')" | jq -er .doc)
h2 studio anim.pose "$(jq -nc --argjson doc "$doc" '{doc:$doc,size:[256,256]}')" |
    jq -c --argjson doc "$doc" -f "$here/pose.jq" > "$out/source/keys.ndjson"
test "$(wc -l < "$out/source/keys.ndjson")" -eq 27
while IFS= read -r key; do
    h2 studio anim.key "$key" >/dev/null
done < "$out/source/keys.ndjson"
h2 studio anim.check "{\"doc\":$doc}" > "$out/final-check.json"
jq -e '.feet_below_ground==[] and all(.loop_seam[]; .translation==0 and .rotation_degrees==0)' "$out/final-check.json" >/dev/null
render_pose() {
    h2 studio anim.sample "$(jq -nc --arg tag "bipd:$model" --arg name "$clip" --arg out "$out/$1.png" \
        --argjson size "$2" --argjson picks "$3" \
        '{tag:$tag,camera:"front",animation:$name,size:[$size,$size],bones:false,markers:false,picks:$picks,out:$out}')" |
        jq -e '(.covered>0 and .shading=="textured" and .notes==[])' >/dev/null
}
render_pose portrait 2560 '{"arms":null,"body":null}'
render_pose scene 4096 '{}'
h2 studio shader.read '{"tag":"shad:objects\\characters\\cortana\\shaders\\cortana_head"}' |
    jq -e '[.colours[5,6,8].value] | select(all(.[];type=="number"))' > "$out/source/plasma.json"
for texture in trace_a trace_b; do
    h2 studio bitmap.export "$(jq -nc --arg t "$texture" --arg out "$out/source/$texture.png" \
        '{bitmap:("objects\\characters\\cortana\\bitmaps\\"+$t),out:$out}')" >/dev/null
done
export_icons
