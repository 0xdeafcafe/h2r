#!/usr/bin/env bash
# Build the main menu's scene for the browser (docs/apps/play-web/web-scene.md,
# "Building it") into web/halo2/public/scene/, where the scene worker
# (web/halo2/src/menuSceneWorker.ts) loads it:
#
#   1. crates/apps/play-web for wasm32-unknown-unknown (release);
#   2. wasm-bindgen's glue for the web target (play-web.js,
#      play-web_bg.wasm).
#
# Needs: the wasm32-unknown-unknown target and wasm-bindgen-cli at the
# lock's wasm-bindgen version.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/web/halo2/public/scene"
target="${CARGO_TARGET_DIR:-$root/target}"
bindgen_version="0.2.130"

if command -v wasm-bindgen >/dev/null; then
  have="$(wasm-bindgen --version | awk '{print $2}')"
  if [ "$have" != "$bindgen_version" ]; then
    echo "play-web: wasm-bindgen $have, the lock wants $bindgen_version (cargo install wasm-bindgen-cli --version $bindgen_version)" >&2
    exit 1
  fi
else
  echo "play-web: wasm-bindgen not found (cargo install wasm-bindgen-cli --version $bindgen_version)" >&2
  exit 1
fi

mkdir -p "$out"
echo "play-web: cargo build -p play-web (release, wasm32)"
(cd "$root" && cargo build --locked -p play-web --lib --release --target wasm32-unknown-unknown)

wasm-bindgen --target web --no-typescript --out-name play-web --out-dir "$out" \
  "$target/wasm32-unknown-unknown/release/play_web.wasm"

echo "play-web: $out"
ls -l "$out"
