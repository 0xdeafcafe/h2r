#!/usr/bin/env bash
# Resolve each root independently. A workspace build merges Cargo features
# and can silently supply a live reader that the offline renderer cannot use.
set -euo pipefail

case "$1" in
  renderer)
    roots=(-p native-render)
    forbidden='^(sim-.*|engine|render-bridge)$'
    ;;
  simulation)
    roots=()
    for path in crates/engine/sim-*/Cargo.toml; do
      name=$(basename "$(dirname "$path")")
      [[ $name == *-bridge ]] || roots+=(-p "$name")
    done
    forbidden='^(native-render|render-bridge|scene-extract|sim-bench|gfx|wgpu|cpal|engine)$'
    ;;
  simulator)
    roots=(-p sim-bench)
    forbidden='^(native-render|render-bridge|scene-extract|sim-bridge|gfx|wgpu|cpal|engine)$'
    ;;
  *) echo "expected renderer, simulation or simulator" >&2; exit 2 ;;
esac

tree=$(cargo tree --locked --edges normal,build --prefix none --format '{p}' "${roots[@]}")
if awk '{print $1}' <<<"$tree" | grep -Ex "$forbidden"; then
  echo "Forbidden dependencies above in $1" >&2
  exit 1
fi
cargo check --locked --lib "${roots[@]}"
