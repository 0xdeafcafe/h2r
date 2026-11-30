#!/usr/bin/env bash
# Build the lifted game's modules for the browser
# (docs/runtime/web-runtime.md, "Building it") into web/halo2/public/game/,
# where the game worker (web/halo2/src/gameWorker.ts) loads them:
#
#   1. crates/runtime/web-runtime for wasm32-unknown-unknown (release) with
#      feature `draw` (the services, boot's plan and the renderer on
#      WebGPU), linked with its function table exported and growable, so
#      the page can bind the lifted module's imports to the runtime's
#      helpers and put the lifted handlers in the table;
#   2. wasm-bindgen's glue for it, web target: web_runtime.js and
#      web_runtime_bg.wasm;
#   3. crates/apps/lift-web, the lifter, with room for the whole lift in
#      its memory: lift_web.wasm, a plain module the worker instantiates
#      itself.
#
# Needs: the wasm32-unknown-unknown target and wasm-bindgen-cli at the
# lock's wasm-bindgen version.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/web/halo2/public/game"
target="${CARGO_TARGET_DIR:-$root/target}"
wasm="$target/wasm32-unknown-unknown/release"
bindgen_version="0.2.130"

if command -v wasm-bindgen >/dev/null; then
  have="$(wasm-bindgen --version | awk '{print $2}')"
  if [ "$have" != "$bindgen_version" ]; then
    echo "game-web: wasm-bindgen $have, the lock wants $bindgen_version (cargo install wasm-bindgen-cli --version $bindgen_version)" >&2
    exit 1
  fi
else
  echo "game-web: wasm-bindgen not found (cargo install wasm-bindgen-cli --version $bindgen_version)" >&2
  exit 1
fi

mkdir -p "$out"
cd "$root"
echo "game-web: web-runtime --features draw (release, wasm32)"
cargo rustc --locked -p web-runtime --lib --release --target wasm32-unknown-unknown --features draw -- \
  -C link-arg=--export-table \
  -C link-arg=--growable-table
echo "game-web: wasm-bindgen web-runtime"
wasm-bindgen --target web --no-typescript --out-name web_runtime --out-dir "$out" \
  "$wasm/web_runtime.wasm"
echo "game-web: lift-web (release, wasm32)"
cargo rustc --locked -p lift-web --lib --release --target wasm32-unknown-unknown -- \
  -C link-arg=--max-memory=4294967296

# The worker loads the runtime through its glue only: drop a plain
# web_runtime.wasm an older build left.
rm -f "$out/web_runtime.wasm"
cp "$wasm/lift_web.wasm" "$out/"
echo "game-web: $out"
ls -l "$out"
