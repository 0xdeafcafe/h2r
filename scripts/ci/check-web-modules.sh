#!/bin/sh
# Check the same bundle before Pages uploads it and after Live downloads it.
set -eu
root=${1:?expected the browser module directory}
for file in h2-web.wasm \
    game/web_runtime.js game/web_runtime_bg.wasm game/lift_web.wasm \
    studio/studio-web.js studio/studio-web_bg.wasm \
    studio/imgui-sys-v1.js studio/imgui-sys-v1.wasm studio/imgui-sys-v1-wrapper.js
do
    if [ ! -f "$root/$file" ] || [ ! -s "$root/$file" ]; then
        echo "Missing or empty browser module file: $root/$file" >&2
        exit 1
    fi
done
