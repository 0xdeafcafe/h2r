#!/bin/bash
set -euo pipefail
export LC_ALL=C
filters=$(cd "$(dirname "$0")" && pwd)
cd "${1:?supply a survey directory containing maps.json and surveys/}"
shopt -s nullglob
files=(surveys/halo{1,2}/*.json)
(( ${#files[@]} > 0 )) || { echo "No surveys" >&2; exit 1; }
scratch=$(mktemp -d "$TMPDIR/maprows.XXXXXXXX")
jq -c -f "$filters/normalize.jq" "${files[@]}" > "$scratch/game.jsonl"
jq -es 'length>0 and length== (unique_by(.game,.map,.material)|length) and all(.[]; .area>0 and (.area|isfinite) and (.triangles>0))' "$scratch/game.jsonl" >/dev/null
jq -c '. + {game:(input_filename|split("/")|.[-2])}' "${files[@]}" |
  jq -s --slurpfile maps maps.json --slurpfile rows "$scratch/game.jsonl" -f "$filters/coverage.jq" > "$scratch/coverage.json"
mv "$scratch/game.jsonl" game.jsonl
mv "$scratch/coverage.json" game-coverage.json
jq 'del(.coverage)' game-coverage.json
