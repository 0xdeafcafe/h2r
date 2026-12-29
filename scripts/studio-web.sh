#!/usr/bin/env bash
# Build Studio in the browser (docs/apps/studio-web/web-editor.md, "Building it")
# into web/public/halo2/studio/, where web/ick.html loads it:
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
out="$root/web/public/halo2/studio"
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

# The one memory both modules share, in MiB: the module's --max-memory and
# the provider's SHARED_MEMORY_SIZE. 256 holds the tag document and a
# multiplayer level; a campaign level's scenario document needs 512, and its
# surfaces, models and live light as much again
# (docs/apps/studio-web/studio-crates.md, "Memory"). Studio's limits
# follow it (crates/apps/studio/src/web/shell.rs, `max_level_bytes`).
memory_mib=1024

# How many functions the one table both modules share holds. The provider
# makes it this long before the module starts, and a browser refuses to start
# a module that needs more. The provider's own number is 16384, which Studio
# has outgrown. A slot is a few bytes.
table_slots=65536

# The memory is the provider's and does not grow; Rust's static data and
# stack sit in the first 64 MiB, below the provider's GLOBAL_BASE, and
# Rust's function table entries start at 4096, above the provider's
# (dear-imgui-rs xtask, build_web_demo).
echo "studio-web: cargo rustc -p studio-web (release, wasm32)"
(cd "$root" && cargo rustc -p studio-web --lib --release --target wasm32-unknown-unknown -- \
  -C link-arg=--import-memory \
  -C link-arg=--export-memory \
  -C link-arg=--initial-memory=67108864 \
  -C link-arg=--max-memory=$((memory_mib * 1024 * 1024)) \
  -C link-arg=--import-table \
  -C link-arg=--growable-table \
  -C link-arg=--table-base=4096)

wasm-bindgen --target web --no-typescript --out-name studio-web --out-dir "$out" \
  "$target/wasm32-unknown-unknown/release/studio_web.wasm"

echo "studio-web: functions in the table, of $table_slots"
node "$root/scripts/wasm-table.mjs" "$out/studio-web_bg.wasm" "$table_slots"

if [ "${STUDIO_WEB_SKIP_PROVIDER:-}" = "1" ]; then
  echo "studio-web: skipped the provider; $out has the module only"
  exit 0
fi

src="${STUDIO_WEB_PROVIDER_DIR:-$target/dear-imgui-rs-$imgui_version}"
if [ ! -d "$src/.git" ] && [ -z "${STUDIO_WEB_PROVIDER_DIR:-}" ]; then
  git clone --depth 1 --branch "v$imgui_version" --recurse-submodules --shallow-submodules \
    https://github.com/Latias94/dear-imgui-rs "$src"
fi
# The provider's build has its memory and its table as constants: set them in
# the clone made here. A checkout given to this script is not edited, only
# checked.
xtask="$src/xtask/src/main.rs"
memory="const SHARED_MEMORY_SIZE: u32 = $memory_mib * 1024 * 1024;"
table="const SHARED_TABLE_SIZE: u32 = $table_slots;"
if [ -z "${STUDIO_WEB_PROVIDER_DIR:-}" ]; then
  sed -e "s/^const SHARED_MEMORY_SIZE: u32 = .*;\$/$memory/" \
    -e "s/^const SHARED_TABLE_SIZE: u32 = .*;\$/$table/" "$xtask" >"$xtask.new"
  mv "$xtask.new" "$xtask"
fi
for want in "$memory" "$table"; do
  if ! grep -qxF "$want" "$xtask"; then
    echo "studio-web: $xtask must have the line '$want', the module's own" >&2
    exit 1
  fi
done
# The checkout pins its own toolchain (rust-toolchain.toml) and lock.
echo "studio-web: the imgui-sys-v1 provider from $src"
(cd "$src" && cargo run --locked -p xtask -- build-cimgui-provider --out-dir "$out")

echo "studio-web: $out"
ls -l "$out"
