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
  length==13 and (map(.area)|add)==15 and (map(.triangles)|add)==30 and
  (((map(.share)|add)-15/17)|fabs)<0.000001 and
  ([.[] | select(.material|endswith("\\guardian_metal_b"))|select(.basis=="context")]
    | length==1 and .[0].area==3 and .[0].triangles==6) and
  ([.[] | select(.faction!="unknown")] | length==5 and
    all(.[]; .basis=="context" and .faction=="forerunner" and (.material|contains("@")|not)))
' >/dev/null
jq '.map="other"' "$work/halo3/halo3_guardian.json" > "$work/halo3/other.json"
cp "$work/halo3/halo3_guardian.json" "$work/halo2/halo3_guardian.json"
jq -c -f "$filter" "$work/halo3/other.json" "$work/halo2/halo3_guardian.json" |
  jq -se 'all(.[]; .basis!="context")' >/dev/null

# A reused level name supplies no Halo 3 evidence. Exclude stains and decals
# even with faction and role tokens, then group actual shader partitions.
jq -n '
  ["halo3/levels/multi/lockout/shaders/metal_plate@page0",
   "halo3/levels/shared/shaders/covenant/metal_panel@page4",
   "halo3/levels/shared/shaders/covenant/metal_panel@vertex",
   "halo3/levels/shared/decals/human/metal_panel@page0",
   "halo3/levels/shared/stains/forerunner_metal@vertex"] |
  {map:"halo3_lockout", failed:0, truncated:false, area:5,
   materials:map({shader:(split("/")|join("\\")),area:1,triangles:2,share:0.2})}
' > "$work/halo3/halo3_lockout.json"
jq -c --arg mode mp -f "$filter" "$work/halo3/halo3_lockout.json" | jq -se '
  length==2 and all(.[];.mode=="mp") and
  any(.[]; .faction=="covenant" and .area==2 and .triangles==4) and
  any(.[]; .faction=="unknown" and .area==1)
' >/dev/null

# Check both public call shapes on local Ark finishes, shared overlays and
# unrelated paths. The original lighting partition is not a new material.
jq -n '
  "halo3/levels/solo/070_waste/shaders/" as $dir |
  (["waste_metal_a@none","waste_metal_a@page0","waste_metal_a@vertex",
    "waste_panel_wall_diagonal@page1","waste_ext_alcove_panel@none",
    "panel_ext_005_strut@page1","waste_metal_finger@page0","waste_metal_bowlspike@page0",
    "waste_int_light_basic@none","terrain/000_cliff@page0","waste_panel_trim_blue_light@none"]
    | map($dir+.)) + ["halo3/levels/solo/100_citadel/shaders/waste_metal_a@page0",
                      "halo3/levels/shared/decals/stains/forerunner_stains/water_04_big@page0",
                      "halo3/levels/shared/decals/human/damage/scorch_sm@vertex",
                      "halo3/fx/decals/impact_explosion/sand@none"] |
  length as $n |
  {map:"halo3_070_waste", failed:0, truncated:false, area:$n,
   materials:map({shader:(split("/")|join("\\")),area:1,triangles:2,share:(1/$n)})}
' > "$work/halo3/halo3_070_waste.json"
jq -c -f "$filter" "$work/halo3/halo3_070_waste.json" > "$work/ark.jsonl"
jq -c --arg mode sp -f "$filter" "$work/halo3/halo3_070_waste.json" | jq -c 'del(.mode)' > "$work/ark-mode.jsonl"
cmp "$work/ark.jsonl" "$work/ark-mode.jsonl"
jq -se '
  length==10 and (map(.area)|add)==12 and
  all(.[]; .material|test("decal|stain|@")|not) and
  ([.[] | select(.faction!="unknown")] | length==4 and all(.[];.faction=="forerunner" and .basis=="context")) and
  any(.[]; .area==3 and .triangles==6 and .faction=="forerunner")
' "$work/ark.jsonl" >/dev/null
jq '.map="other"' "$work/halo3/halo3_070_waste.json" > "$work/halo3/other.json"
jq -c -f "$filter" "$work/halo3/other.json" | jq -se 'all(.[]; .faction=="unknown")' >/dev/null

# One positive and one close exclusion per setting. The two mixed settings
# allow only explicit faction evidence. Keep unlisted and borrowed paths out.
while read -r dir stem label positive negative; do
  file="$work/halo3/halo3_$stem.json"
  jq -n --arg scope "$dir" --arg s "$stem" --arg p "$positive" --arg n "$negative" '
    ("halo3/levels/"+$scope+"/"+$s+"/shaders/") as $prefix |
    [$prefix+$p,$prefix+$n,"halo3/levels/multi/another/shaders/metal_floor",
     $prefix+"lights/metal_wall", $prefix+"terrain/concrete_wall"] |
    {map:("halo3_"+$s),failed:0,truncated:false,area:length,
     materials:map({shader:(split("/")|join("\\")),area:1,triangles:2,share:0.2})}
  ' > "$file"
  jq -c -f "$filter" "$file" | jq -se --arg label "$label" --arg positive "$positive" '
    length==5 and ([.[] | select(.faction!="unknown")] |
      length==1 and .[0].faction==$label and
      (.[0].material|split("\\")|join("/")|endswith("/"+$positive)))
  ' >/dev/null || { echo "unexpected structural evidence for $stem" >&2; exit 1; }
done <<'LOCATIONS'
dlc armory human concrete_poured_wall_02_blue metal_doodad_a
dlc bunkerworld human bunker_concrete_ext bunker_metal_boiler
multi chill forerunner metal_bridge metal_blue
dlc chillout forerunner chillout_metal_dark chillout_metal_light
multi construct forerunner panel_platform panel_light_platform
multi cyberdyne human metal_rail panel_generic
multi deadlock human concrete_wall deadlock_concrete_wall_a_rubble
dlc descent covenant d_panel_g_blue d_for_panels_generator
dlc docks human concrete/concrete_subwall_dark metals/conveyor_belt
dlc fortress forerunner panel_wall_alcove panel_pipe_simple
dlc ghosttown human brick_wall brick_wall_rubble
multi isolation forerunner panel_floor flood_panel_floor
dlc lockout human metal_walkway metal_plate
dlc midship covenant panel_floor glass_panel_floor
dlc midship covenant midship_panel_g_purple midship_rubber_panel_a
dlc midship covenant midship_panel_f_blue midship_panel_f_green
multi riverworld forerunner tower_metal_wall metal_floor
multi salvation forerunner tile_hall metal_plate
dlc sandbox forerunner stone_wall stone_ground
multi shrine forerunner stone_pillar sand_stone_pillar
dlc sidewinder forerunner panel_ramp metal_red
multi snowbound covenant cov_metal_wall metal_wall
dlc spacecamp human metal_rail metal_red
dlc warehouse human metal_roof metal_red
multi zanzibar human zan_metal_factory_ibeam metal_red
solo 010_jungle human concrete/concrete_wall_waterline_ext metal_wall
solo 010_jungle human concrete/concrete_spillway concrete/concrete_spillway_broken
solo 010_jungle human concrete/concrete_spillway_side concrete_spillway_side
solo 010_jungle human metal/metal_floodgate metal/metal_tank_storage
solo 020_base human hb_metal_arch_unwrap_a hb_metal_hvac2
solo 020_base human hb_drain_metal_2 hb_metal_armory
solo 020_base human hb_metal_grate_01 grate_a
solo 020_base human hb_metal_grate_trim_01 hb_metal_grate_trim_02
solo 030_outskirts human concrete_bridge panel_wall
solo 030_outskirts human hb_concrete_floor_smooth_out hb_metal_painted_yellow
solo 030_outskirts human out_metal_floorplate_cavern out_metal_floor_panel_03
solo 030_outskirts human out_tether_dark_girder_metal out_tether_dark_girder
solo 040_voi human factory_metal_roof panel_wall
solo 040_voi human metals/voi_industrial_grating voi_industrial_grating
solo 040_voi human metals/metal_factory_outerpanel_a metals/metal_factory_outerpanel_h
solo 040_voi human metals/metal_factory_outerpanel_e_crudcorner metals/metal_factory_outerpanel_a_crudcorner
solo 040_voi human metals/metal_factory_outerpanel_g_crudcorner metals/metal_factory_outerpanel_g_nostripe
solo 040_voi human metals/metal_factory_outerpanel_i_nostripe metals/metal_factory_outerpanel_i_extra
solo 050_floodvoi human factory_metal_roof flood_panel_wall
solo 050_floodvoi covenant fs_panel_f_purple_burned fs_panel_f_purple
solo 050_floodvoi covenant fs_panel_g_purple_burnt fs_panel_g_purple_burned
solo 050_floodvoi covenant fs_panel_h_blue_burned metals/fs_panel_h_blue_burned
solo 100_citadel forerunner panel_hall_floor panel_floor
solo 100_citadel forerunner panel_column_activation panel_glass_activation
solo 100_citadel forerunner panel_floor_activation panel_ext_tile
solo 100_citadel forerunner panel_wall_activation panel_tapestry_wall_back
solo 100_citadel forerunner panel_wall_control_floor_2 panel_wall_control_floor_3
solo 100_citadel forerunner panel_elevator panel_elevator_generator
solo 100_citadel forerunner panel_floor_ele panel_mast_side_blue
solo 100_citadel forerunner panel_floor_ele_corner panel_floor_ele_corner_extra
solo 110_hc covenant fs_cov_metal_strips_narrow panel_wall
solo 110_hc covenant metals/fs_panel_f_blue metals/fs_panel_f_light_purple
solo 110_hc covenant metals/fs_panel_f_purple fs_panel_f_purple
solo 110_hc covenant metals/fs_panel_g_blue metals/fs_panel_g_light_purple
solo 110_hc covenant metals/fs_panel_g_purple metals/fs_panel_g_purple_burnt
solo 110_hc covenant metals/fs_panel_h_blue metals/fs_panel_h_purple
solo 120_halo forerunner control_room_metal_wall metal_wall
solo 120_halo forerunner ziggaraut_base_metal_ext ziggaraut_snowtrim
solo 120_halo forerunner ziggaraut_base_metal ziggaraut_glass1
solo 120_halo forerunner ziggaraut_panel ziggaraut_lights
solo 120_halo forerunner halo_metalbeams halo_metalflat
solo 120_halo forerunner russel/120_metalbeams russel/120_metal_b
solo 120_halo forerunner russel/120_panel_elevatorb russel/120_panel_elevator_generator
solo 120_halo forerunner russel/120_panel_wall_horizontal russel/120_panel_tapestry_wall_back
solo 120_halo forerunner russel/120_panel_trim_blue 120_panel_trim_blue
solo 120_halo forerunner russel/120_panel_trim russel/120_panel_trim_light
solo 120_halo forerunner halo_panel_trim halo_panel_trim_b
solo 120_halo forerunner 120_panel_deco_trim 120_panel_deco_trim_extra
LOCATIONS

# These are mission-specific even when the borrowed path itself matches.
jq '.map="halo3_050_floodvoi"' "$work/halo3/halo3_040_voi.json" "$work/halo3/halo3_110_hc.json" > "$work/halo3/other.json"
jq -c --arg mode sp -f "$filter" "$work/halo3/other.json" |
  jq -se 'length==10 and all(.[]; .faction=="unknown")' >/dev/null
jq '.map="halo3_030_outskirts"' "$work/halo3/halo3_020_base.json" "$work/halo3/halo3_010_jungle.json" > "$work/halo3/other.json"
jq -c --arg mode sp -f "$filter" "$work/halo3/other.json" |
  jq -se 'length==10 and all(.[]; .faction=="unknown")' >/dev/null
jq '.map="halo3_070_waste"' "$work/halo3/halo3_120_halo.json" > "$work/halo3/other.json"
jq -c --arg mode sp -f "$filter" "$work/halo3/other.json" |
  jq -se 'all(.[]; .faction=="unknown")' >/dev/null
