#!/bin/bash
# Exercise the exact material allowlist without a disc, Studio or asset payloads.
set -euo pipefail
filter="$(cd "$(dirname "$0")" && pwd)/normalize.jq"
work=$(mktemp -d "$TMPDIR/incursion-normalize.XXXXXXXX")
mkdir "$work/halo1" "$work/halo2" "$work/halo3"
jq -n '
  ["b40/shaders/b40_metal panels generator", "b40/shaders/b40_panels generic ext",
   "b40/shaders/b40_metal plate floor ext", "b40/shaders/b40_metal strips narrow ext",
   "c20/shaders/metal flat generic-copper", "c20/shaders/metal flat generic-copper a",
   "c20/shaders/metal panels generator-copper", "c20/shaders/metal strips wide b",
   "b40/shaders/b40_cliffmetal", "b40/shaders/b40_light_white_fake",
   "b40/shaders/b40_panels generic ext debris", "c10/shaders/c10_light_fungal_green",
   "c20/shaders/metal flat generic-copper unknown", "c20/shaders/metal plates",
   "b40/shaders/b40_covenant panel"] as $names |
  {map:"sample", failed:0, truncated:false, area:($names|length),
   materials:[$names[] | {shader:(("halo1/levels/"+.)|split("/")|join("\\")),area:1,triangles:1}]}
' > "$work/halo1/sample.json"
for game in halo2 halo3; do
  cp "$work/halo1/sample.json" "$work/$game/sample.json"
done
jq -c -f "$filter" "$work"/halo*/sample.json | jq -se '
  length==45 and
  ([.[] | select(.basis=="context")] | length==8 and all(.[]; .game=="halo1" and .faction=="forerunner")) and
  ([.[] | select(.basis=="token")] | length==3 and all(.[]; .faction=="covenant")) and
  ([.[] | select(.game=="halo1" and .faction=="unknown")] | length==6) and
  all(.[]; if .game=="halo3" then .scope=="converted_bsps" else .scope=="whole_map" end)
' >/dev/null

# Page and vertex partitions share a base shader. Decals can carry an explicit
# faction token despite providing no evidence about the surface underneath.
jq -n '
  "halo3/levels/multi/guardian/shaders/" as $dir |
  (["guardian_metal_b@page0", "guardian_metal_b@page12", "guardian_metal_b@vertex",
    "guardian_metal_bar_side@vertex", "guardian_outside_panel_a@page0",
    "guardian_panel_cust_arch_int@vertex", "guardian_hall_panel@vertex",
    "guardian_metal_a_stain@page0", "guardian_panel_trim_a_light@vertex",
    "guardian_tree_a_blend@page0", "guardian_ground@vertex", "guardian_light_volume_a@page0",
    "panel_wall_vert@page0", "waste_panel_wall@vertex", "guardian_metal_b@page0@vertex"]
    | map($dir+.)) + ["halo3/levels/shared/decals/stains/forerunner_stains/water_04_big@vertex",
                      "halo3/levels/shared/shaders/guardian_metal_b@page0"] |
  length as $n |
  {map:"halo3_guardian", failed:0, truncated:false, area:$n,
   materials:map({shader:(split("/")|join("\\")),area:1,triangles:2,share:(1/$n)})}
' > "$work/halo3/halo3_guardian.json"
jq -c -f "$filter" "$work/halo3/halo3_guardian.json" | jq -se '
  length==15 and (map(.area)|add)==17 and (map(.triangles)|add)==34 and
  (((map(.share)|add)-1)|fabs)<0.000001 and
  ([.[] | select(.material|endswith("\\guardian_metal_b"))|select(.basis=="context")]
    | length==1 and .[0].area==3 and .[0].triangles==6) and
  ([.[] | select(.faction!="unknown")] | length==5 and
    all(.[]; .basis=="context" and .faction=="forerunner" and (.material|contains("@")|not)))
' >/dev/null
jq '.map="other"' "$work/halo3/halo3_guardian.json" > "$work/halo3/other.json"
cp "$work/halo3/halo3_guardian.json" "$work/halo2/halo3_guardian.json"
jq -c -f "$filter" "$work/halo3/other.json" "$work/halo2/halo3_guardian.json" |
  jq -se 'all(.[]; .basis!="context")' >/dev/null
