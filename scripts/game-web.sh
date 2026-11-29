#!/usr/bin/env bash
# Build the lifted game's two modules for the browser
# (docs/runtime/web-runtime.md, "Building it") into web/halo2/public/game/,
# where the game worker (web/halo2/src/gameWorker.ts) loads them:
#
#   1. crates/runtime/web-runtime for wasm32-unknown-unknown (release),
#      linked with its function table exported and growable, so the page
#      can bind the lifted module's imports to the runtime's helpers and put
#      the lifted handlers in the table: web_runtime.wasm;
#   2. crates/apps/lift-web, the lifter, with room for the whole lift in
#      its memory: lift_web.wasm.
#
# No glue: both are plain modules the worker instantiates itself.
# Needs: the wasm32-unknown-unknown target.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/web/halo2/public/game"
target="${CARGO_TARGET_DIR:-$root/target}"
wasm="$target/wasm32-unknown-unknown/release"

mkdir -p "$out"
cd "$root"
echo "game-web: web-runtime (release, wasm32)"
cargo rustc --locked -p web-runtime --lib --release --target wasm32-unknown-unknown -- \
  -C link-arg=--export-table \
  -C link-arg=--growable-table
echo "game-web: lift-web (release, wasm32)"
cargo rustc --locked -p lift-web --lib --release --target wasm32-unknown-unknown -- \
  -C link-arg=--max-memory=4294967296

cp "$wasm/web_runtime.wasm" "$wasm/lift_web.wasm" "$out/"
echo "game-web: $out"
ls -l "$out"
