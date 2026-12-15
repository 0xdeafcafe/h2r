# Halo 3's lightmap storage suffix marks pieces of the same shader.
# Sum their measured use within the map before assigning any labels.
def survey_materials($game):
  if $game=="halo3" then
    map(.shader |= (ascii_downcase | sub("@(page[0-9]+|vertex)$";""))) |
    group_by(.shader) | map({
      shader:.[0].shader,
      area:(map(.area)|add), triangles:(map(.triangles)|add), share:(map(.share)|add)
    })
  else sort_by(.shader) end;
def affiliation($s; $game; $map):
  if $game=="halo3" and ($map=="halo3_guardian" or $map=="guardian") then
    # Only Guardian's own structural families. Even an explicit faction
    # in a shared stain path says nothing about the supporting surface.
    if $s | test("^halo3\\\\levels\\\\multi\\\\guardian\\\\shaders\\\\guardian_(metal_([a-d]|bar|bar_side)|panel_(trim_a|cust_arch_int|tech_trim|door_trim|simple)|outside_panel_[ab]|hall_panel)$")
    then ["forerunner","context"] else ["unknown","unresolved"] end
  elif $s | test("(^|[\\\\_ ])(forerunner|forerunners)([\\\\_ ]|$)") then ["forerunner","token"]
  elif $s | test("(^|[\\\\_ ])(covenant|cov)([\\\\_ ]|$)") then ["covenant","token"]
  elif $s | test("(^|[\\\\_ ])(human|unsc)([\\\\_ ]|$)") then ["human","token"]
  elif $s | test("^(halo1\\\\levels\\\\a10\\\\|halo1\\\\scenery\\\\vehicles\\\\poa\\\\)") then ["human","context"]
  elif $s | test("^halo1\\\\levels\\\\(b30|a30|test\\\\dangercanyon)\\\\shaders\\\\(dangercanyon_)?(metal|lights?|glass|tech|tubes|decor)") then ["forerunner","context"]
  # B40 variants of B30's generator panels, exterior panels, plate and strips.
  elif $game=="halo1" and ($s | test("^halo1\\\\levels\\\\b40\\\\shaders\\\\b40_(metal panels generator|panels generic ext|metal plate floor ext|metal strips narrow ext)$")) then ["forerunner","context"]
  # C20 uses copper variants of the same flat and generator families.
  elif $game=="halo1" and ($s | test("^halo1\\\\levels\\\\c20\\\\shaders\\\\metal (flat generic-copper( a)?|panels generator-copper|strips wide b)$")) then ["forerunner","context"]
  elif ($s | split("\\") | last) | test("(ground|terrain|cliff|sand|grass|tree|plant|leaf|vine|cloud|sky|bush|rock|snow|water|ice_|moss|fung|mist|fog|sunlight|ocean|beach|flood|nature|lava|palm|mountain|underbrush|dirt_road|boulder|fern|puddle|wave|haze|debris|lichen|space_|stars)") then ["unknown","unresolved"]
  elif $s | test("\\\\(midship|highcharity|alphagasgiant)\\\\") then ["covenant","context"]
  elif $s | test("\\\\(earthcity|newmombasa|oldmombasa|spacestation|headlong|zanzibar|marathon)\\\\") then ["human","context"]
  elif $s | test("\\\\(deltatemple|deltatowers|deltaapproach|deltacliffs|deltacontrol|deltacontrolroom|sentinelhq|sentinelwalls|lockout)\\\\") then ["forerunner","context"]
  else ["unknown","unresolved"] end;
input_filename as $src | ($src | split("/") | .[-2]) as $game |
if .failed != 0 or .truncated or .area<=0 or (.materials|length)==0 then error($src+" incomplete")
elif ((.area-([.materials[].area]|add))|fabs) > .area*0.000001 then error($src+" area mismatch") else . end |
.map as $map | (if $game=="halo1" and $map=="a30" then "tower_box" elif $game=="halo1" and $map=="a50" then "deck_box" elif $game=="halo3" then "converted_bsps" else "whole_map" end) as $scope |
.materials |survey_materials($game)[]|select(.area>0 and (.shader|type=="string")) |
select(.shader|test("weapons?|rifle|grenade|ammo|rocket|gun_|_gun|turret";"i")|not) |
affiliation(.shader|ascii_downcase; $game; $map) as $a |
{game:$game,map:$map,material:.shader,area,triangles,share,faction:$a[0],basis:$a[1],scope:$scope,source:$src}
