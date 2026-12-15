#!/bin/bash
# Keep each fit separate from the collected observations.
set -euo pipefail
export GO111MODULE=off
p=$(cd "$(dirname "$0")" && pwd)
src=$(cd "${1:?directory containing mp.jsonl, campaign.jsonl, angles.jsonl and runs.jsonl}" && pwd)
mkdir "${2:?fresh output directory}"
out=$(cd "$2" && pwd)
for f in mp campaign angles runs; do test -s "$src/$f.jsonl"; done
# Both Delta missions contain a common approach. Never put its two
# appearances on opposite sides of a validation fold.
group_delta() {
  jq -c 'if .map=="05a_deltaapproach" or .map=="05b_deltatowers"
    then .source_map=.map | .map="delta_pair" else . end' "$@"
}
group_delta "$p/space.jsonl" "$src/mp.jsonl" "$src/campaign.jsonl" > "$out/all.jsonl"
group_delta "$src/angles.jsonl" > "$out/angles.jsonl"
jq -sc -f "$p/angles/labels.jq" "$src/angles.jsonl" > "$out/regions.jsonl"
group_delta "$src/runs.jsonl" > "$out/runs.jsonl"
for tag in within global; do
  dir="$out/$tag"
  mkdir "$dir"
  opts=-global=false
  if [[ "$tag" == global ]]; then opts=-global=true; fi
  go run "$p/distinct/main.go" "$opts" "$out/all.jsonl" > "$dir/space.jsonl" 2> "$dir/counts.json" || { cat "$dir/counts.json" >&2; exit 1; }
  (cd "$dir" && go run "$p/local/main.go")
  (cd "$p/local" && OLD_SPACE="$p/space.jsonl" NEW_SPACE="$dir/space.jsonl" TEST_SPACE="$out/all.jsonl" COMPARE_OUT="$dir/compare.json" go test -run '^TestCompareSpace$' -count=1)
done
go run "$p/angles/main.go" < "$out/angles.jsonl" > "$out/angular-profile.json"
go run "$p/sequence/main.go" < "$out/runs.jsonl" > "$out/sequence-profile.json"
