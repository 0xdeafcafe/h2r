#!/usr/bin/env bash
# Build Studio in the browser (docs/apps/studio-web/web-editor.md, "Building it")
# into web/halo2/public/studio/, where web/halo2/public/editor/index.html loads it:
#
#   1. crates/apps/studio-web for wasm32-unknown-unknown, linked to import
#      the Dear ImGui provider's memory and table;
#   2. wasm-bindgen's glue (studio-web.js, studio-web_bg.wasm);
#   3. the provider itself (imgui-sys-v1.js, .wasm and -wrapper.js), built
#      with Emscripten from a dear-imgui-rs checkout at the version
#      Cargo.lock pins.
#
# Needs: the wasm32-unknown-unknown target, wasm-bindgen-cli at the
# lock's wasm-bindgen version, git, and em++ on PATH (or EMSDK set).
# STUDIO_WEB_PROVIDER_DIR: an existing dear-imgui-rs checkout to build the
# provider from, instead of cloning one into target/.
# STUDIO_WEB_SKIP_PROVIDER=1: build only the Rust module and its glue.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/web/halo2/public/studio"
target="${CARGO_TARGET_DIR:-$root/target}"
imgui_version="0.23.0"
bindgen_version="0.2.130"

mkdir -p "$out"

if command -v wasm-bindgen >/dev/null; then
  have="$(wasm-bindgen --version | awk '{print $2}')"
  if [ "$have" != "$bindgen_version" ]; then
    echo "studio-web: wasm-bindgen $have, the lock wants $bindgen_version (cargo install wasm-bindgen-cli --version $bindgen_version)" >&2
    exit 1
  fi
else
  echo "studio-web: wasm-bindgen not found (cargo install wasm-bindgen-cli --version $bindgen_version)" >&2
  exit 1
fi

# The module shares the provider's fixed 256 MiB memory; Rust's static data
# and stack sit in the first 64 MiB, below the provider's GLOBAL_BASE, and
# Rust's function table entries start at 4096, above the provider's
# (dear-imgui-rs xtask, build_web_demo).
echo "studio-web: cargo rustc -p studio-web (release, wasm32)"
(cd "$root" && cargo rustc -p studio-web --lib --release --target wasm32-unknown-unknown -- \
  -C link-arg=--import-memory \
  -C link-arg=--export-memory \
  -C link-arg=--initial-memory=67108864 \
  -C link-arg=--max-memory=268435456 \
  -C link-arg=--import-table \
  -C link-arg=--growable-table \
  -C link-arg=--table-base=4096)

wasm-bindgen --target web --no-typescript --out-name studio-web --out-dir "$out" \
  "$target/wasm32-unknown-unknown/release/studio_web.wasm"

if [ "${STUDIO_WEB_SKIP_PROVIDER:-}" = "1" ]; then
  echo "studio-web: skipped the provider; $out has the module only"
  exit 0
fi

src="${STUDIO_WEB_PROVIDER_DIR:-$target/dear-imgui-rs-$imgui_version}"
if [ ! -d "$src/.git" ] && [ -z "${STUDIO_WEB_PROVIDER_DIR:-}" ]; then
  git clone --depth 1 --branch "v$imgui_version" --recurse-submodules --shallow-submodules \
    https://github.com/Latias94/dear-imgui-rs "$src"
fi
# The checkout pins its own toolchain (rust-toolchain.toml) and lock.
echo "studio-web: the imgui-sys-v1 provider from $src"
(cd "$src" && cargo run --locked -p xtask -- build-cimgui-provider --out-dir "$out")

echo "studio-web: $out"
ls -l "$out"
