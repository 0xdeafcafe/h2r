#!/bin/bash
# Synthetic Studio inventories. No game files or socket needed.
set -euo pipefail
filters=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d "$TMPDIR/incursion-full-test.XXXXXXXX")
cd "$root"
for game in halo1 halo2 halo3; do
  mkdir "$game"
  cat > "$game-inventory.json" <<'JSON'
[
  {"map":"campaign","mode":"sp","status":"ok"},
  {"map":"arena","mode":"mp","status":"ok","source":"dlc","custom":false},
  {"map":"community","mode":"mp","status":"ok","custom":true},
  {"map":"pending_custom","mode":"mp","status":"pending","custom":true},
  {"map":"intro","mode":"sp","status":"nonplayable","reason":"cinematic"}
]
JSON
  for spec in "campaign human_metal_ext" "arena covenant_panel" "community human_metal"; do
    jq -n --arg m "${spec% *}" --arg s "${spec#* }" '
      {map:$m,bsp:null,failed:0,truncated:false,area:2,
       materials:[{shader:$s,area:2,share:1,triangles:2}]}' > "$game/${spec% *}.json"
  done
done
bash "$filters/fit-games.sh" "$root" > first.json
jq -e 'length==6 and all(.[];
  .expected==1 and .included==1 and .available and .complete and .test_game==null and
  if .mode=="sp" then .nonplayable==1 and .custom==0 and .support["human/open"]=="trained" and
    .direct_context_groups["human/open"]==1 and .support["covenant/open"]=="absent"
  else .nonplayable==0 and .custom==2 and .custom_maps==["community","pending_custom"] and
    .support["human/open"]=="absent" and .support["covenant/open"]=="indirect_only" and
    .direct_context_groups["covenant/open"]==0 end)' first.json >/dev/null
jq -e 'any(.maps[]; .included and .source=="dlc")' surfaces/halo2/mp/coverage.json >/dev/null
cp surfaces/halo2/mp/profile.json untouched.json
# A duplicate across modes invalidates the title. A missing map, a failed
# survey with an old file and a truncated survey must all lose their weights.
jq '.+[{map:"halo1_campaign",mode:"mp",status:"ok"}]' halo1-inventory.json > dup.json
mv dup.json halo1-inventory.json
mv halo2/campaign.json missing.json
jq '.[1].status="refused"' halo3-inventory.json > refused.json
mv refused.json halo3-inventory.json
jq '.truncated=true' halo3/campaign.json > bad.json
mv bad.json halo3/campaign.json
if bash "$filters/fit-games.sh" "$root" > second.json 2> failures.log; then
  echo "accepted incomplete inventory" >&2
  exit 1
fi
cmp surfaces/halo2/mp/profile.json untouched.json
jq -e 'length==6 and all(.[];
  if .game=="halo2" and .mode=="mp" then .complete and .available
  else (.complete|not) and (.available|not) and
    (.direct_context_groups|length==6 and all(.[];.==0)) end)' second.json >/dev/null
jq -e '.maps | any(.[]; .issue=="missing survey")' surfaces/halo2/sp/coverage.json >/dev/null
jq -e '.maps | any(.[]; .status=="refused" and (.included|not))' surfaces/halo3/mp/coverage.json >/dev/null
jq -e 'has("weights")|not' surfaces/halo3/sp/profile.json >/dev/null
