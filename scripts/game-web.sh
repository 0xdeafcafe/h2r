#!/usr/bin/env bash
# Build the lifted game's modules for the browser
# (docs/runtime/web-runtime/web-runtime.md, "Building it") into web/public/halo2/game/,
# where the game worker (web/src/halo2/gameWorker.ts) loads them:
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
out="$root/web/public/halo2/game"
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

# zstd-sys compiles zstd's C for wasm32 (its wasm shim stands in for libc).
# That takes a clang with the WebAssembly backend and an ar that indexes
# wasm objects: Apple's clang has no wasm backend and Apple's ar writes an
# empty archive, which then fails the link with undefined ZSTD_* symbols.
# Use Homebrew's LLVM on macOS, or clang and llvm-ar (llvm-ar-NN on Ubuntu)
# from PATH; CC_/AR_wasm32_unknown_unknown, if set, win.
llvm_tool() {
  local name="$1" prefix
  for prefix in "$(brew --prefix llvm 2>/dev/null || true)" /opt/homebrew/opt/llvm /usr/local/opt/llvm; do
    [ -n "$prefix" ] && [ -x "$prefix/bin/$name" ] && { echo "$prefix/bin/$name"; return; }
  done
  command -v "$name" 2>/dev/null && return
  compgen -c "$name-" | grep -E "^$name-[0-9]+$" | sort -V | tail -1 || true
}
if [ -z "${AR_wasm32_unknown_unknown:-}" ]; then
  AR_wasm32_unknown_unknown="$(llvm_tool llvm-ar)"
  [ -n "$AR_wasm32_unknown_unknown" ] || { echo "game-web: llvm-ar not found (brew install llvm, or apt install llvm)" >&2; exit 1; }
  export AR_wasm32_unknown_unknown
fi
if [ -z "${CC_wasm32_unknown_unknown:-}" ]; then
  CC_wasm32_unknown_unknown="$(llvm_tool clang)"
  [ -n "$CC_wasm32_unknown_unknown" ] || { echo "game-web: clang not found (brew install llvm, or apt install clang)" >&2; exit 1; }
  export CC_wasm32_unknown_unknown
fi

mkdir -p "$out"
cd "$root"
echo "game-web: web-runtime --features draw (release, wasm32)"
cargo rustc --locked -p web-runtime --lib --release --target wasm32-unknown-unknown --features draw -- \
  -C link-arg=--export-table \
  -C link-arg=--growable-table
echo "game-web: wasm-bindgen web-runtime"
wasm-bindgen --target web --no-typescript --keep-lld-exports --out-name web_runtime --out-dir "$out" \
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
