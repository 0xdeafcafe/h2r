# Halo 3's lightmap storage suffix marks pieces of the same shader.
# Sum their measured use within the map before assigning any labels.
def survey_materials($game):
  if $game=="halo3" then
    map(.shader |= (ascii_downcase | sub("@(page[0-9]+|vertex|none)$";""))) |
    group_by(.shader) | map({
      shader:.[0].shader,
      area:(map(.area)|add), triangles:(map(.triangles)|add), share:(map(.share)|add)
    })
  else sort_by(.shader) end;
# A map's setting only supports its own architectural families. Keep the
# directory and the surveyed map separate, as maps borrow shaders.
# halo3-context.md records the evidence and exceptions for each location.
def h3_local_context($owner; $family):
  ($family | split("/") | last) as $leaf |
  ($leaf|test("(^|_)(floor|floorplate|floortrim|walls?|subwall|roof|roofing|ceiling|arch|door|doorway|platform|rails?|railing|ramp|catwalk|bridge|gate|silo|tower|bunker|pillars?|columns?|ibeam|supports?|slabs?|strut|bracing|fence|fencepost|walkway|hall|alcove|stairs?|stairway|facade|beam|girder|foundation|spillway|joist|ventshaft)[0-9]*(_|$)")) as $structural |
  if $owner=="dlc/chillout" and ($family|test("^chillout_(balcony_panel|metal_dark|panel_(generic_dark|gradient|simple|thin)|tech_panel_dark|trim_(a|b|shared_dark|wall|wall_plain|wall_top))$")) then "forerunner"
  elif $owner=="dlc/descent" and ($family|test("^d_panel_[fg]_(blue|purple)$")) then "covenant"
  elif $owner=="dlc/midship" and ($family|test("^midship_panel_[fg]_(blue|purple)$")) then "covenant"
  elif $owner=="dlc/docks" and ($family|test("^metals/(docks_industrial_grating(_alpha)?|metal_modular_panel(_dark|_trim)?|metal_rollup_panel)$")) then "human"
  elif $owner=="dlc/armory" and ($family|test("^armory_vertical_concrete$")) then "human"
  # Sierra 117's dam, and Tsavo Highway's base, cavern and fallen tether.
  # Keep the borrowed 020_base shaders out of the latter's local evidence.
  elif $owner=="solo/010_jungle" and ($family|test("^(concrete/concrete_spillway(_side)?|metal/metal_floodgate)$")) then "human"
  elif $owner=="solo/030_outskirts" and ($family|test("^(hb_concrete_floor_smooth_out|out_metal_floorplate_cavern|out_tether_dark_girder_metal)$")) then "human"
  # Installed fittings, Voi factory cladding and the Ark's lift and
  # activation-room finishes. Do not extend these to reused shader paths.
  elif $owner=="solo/020_base" and ($family|test("^hb_(drain_metal_2|metal_grate(_trim)?_01)$")) then "human"
  elif $owner=="solo/040_voi" and ($family|test("^metals/(voi_industrial_grating|metal_factory_outerpanel_([a-g]|[eg]_crudcorner|i(_nostripe)?))$")) then "human"
  # Only the three burned panels with an intact Flood Ship counterpart.
  elif $owner=="solo/050_floodvoi" and ($family|test("^fs_panel_(f_purple_burned|g_purple_burnt|h_blue_burned)$")) then "covenant"
  # High Charity's intact ship panels. The light-purple names are ambiguous.
  elif $owner=="solo/110_hc" and ($family|test("^metals/fs_panel_([fg]_(blue|purple)|h_blue)$")) then "covenant"
  elif $owner=="solo/100_citadel" and ($family|test("^panel_((column|floor|wall)_activation|wall_control_floor_2|elevator|floor_ele(_corner)?)$")) then "forerunner"
  elif ($structural|not) then null
  elif $owner|test("^(dlc/(armory|bunkerworld|docks|ghosttown|lockout|spacecamp|warehouse)|multi/(cyberdyne|deadlock|zanzibar)|solo/020_base)$") then "human"
  elif $owner|test("^(multi/(chill|construct|isolation|salvation|shrine)|dlc/(fortress|sandbox|sidewinder))$") then "forerunner"
  elif $owner=="multi/riverworld" and ($leaf|test("(^|_)(tower|beacon|base)(_|$)")) then "forerunner"
  elif $owner=="dlc/midship" then "covenant"
  elif $owner=="solo/010_jungle" and ($family|test("^concrete/concrete_(wall|panel)")) then "human"
  elif $owner=="solo/030_outskirts" and ($leaf|test("(^|_)(highway|bridge|tunnel|overpass)(_|$)")) then "human"
  elif ($owner=="solo/040_voi" or $owner=="solo/050_floodvoi") and ($leaf|test("(^|_)(factory|warehouse|industrial|traxus)(_|$)")) then "human"
  elif $owner=="solo/100_citadel" and ($leaf|test("(^|_)(tower|hall|citadel)(_|$)")) then "forerunner"
  elif $owner=="solo/120_halo" and ($leaf|test("(^|_)(controlroom|control_room)(_|$)")) then "forerunner"
  else null end;
def h3_architecture($s; $map):
  ($s|split("\\")|join("/")) as $path |
  ($path|split("/")|last) as $leaf |
  ($map | ascii_downcase | ltrimstr("halo3_")) as $stem |
  # The Control Room ziggurat and mission-local architectural finishes.
  # The two metalbeams names fuse the component and the material token.
  if $stem=="120_halo" and ($path|test("^halo3/levels/solo/120_halo/shaders/(ziggaraut_(base_metal(_ext)?|panel)|halo_metalbeams|halo_panel_trim|120_panel_deco_trim|russel/120_(metalbeams|panel_(elevatorb|trim(_blue)?|wall_horizontal)))$"))
    then ["forerunner","context"]
  # Require a recognized finish on the actual material. A folder named
  # "metals" alone cannot establish what a conveyor or boiler is made of.
  elif ($leaf|test("(^|[_ ])(metal|metals|concrete|brick|steel|plate|plates|grate|grating|stone|tile|panel|panels|trim|strips)([_ ]|$)")|not)
    or ($path|test("(^|[/_ ])(objects|fx|gear|lights?|lighting|effects|terrain|temp|vehicles?|battery|reactor|boiler|blender|machine|crane|doodad|conveyor|equipment|engine|glass|flood|biomass|water|tree|sky|fog|grass|rock|sand|soil|ground|rubble|debris|signs?|fake|invis|illum|glow|volume|hoses?|crate|tools?|generator|worklight|cargo|blades?)([/_ ]|$)"))
    then ["unknown","unresolved"]
  elif $path | test("(^|[/_ ])(forerunner|forerunners)([/_ ]|$)") then ["forerunner","token"]
  elif $path | test("(^|[/_ ])(covenant|cov)([/_ ]|$)") then ["covenant","token"]
  elif $path | test("(^|[/_ ])(human|unsc)([/_ ]|$)") then ["human","token"]
  else
    ($path|split("/")) as $p |
    if $p[0]=="halo3" and $p[1]=="levels" and $p[3]==$stem and $p[4]=="shaders" then
      h3_local_context($p[2]+"/"+$stem; $p[5:]|join("/")) as $label |
      if $label!=null then [$label,"context"] else ["unknown","unresolved"] end
    else ["unknown","unresolved"] end
  end;
def affiliation($s; $game; $map):
  if $game=="halo3" and ($map=="halo3_guardian" or $map=="guardian") then
    # Only Guardian's own structural families. Even an explicit faction
    # in a shared stain path says nothing about the supporting surface.
    if $s | test("^halo3\\\\levels\\\\multi\\\\guardian\\\\shaders\\\\guardian_(metal_([a-d]|bar|bar_side)|panel_(trim_a|cust_arch_int|tech_trim|door_trim|simple)|outside_panel_[ab]|hall_panel)$")
    then ["forerunner","context"] else ["unknown","unresolved"] end
  # The Ark's local wall, column and walkway finishes. Keep uncertain
  # silhouettes (finger and bowlspike), lights and terrain unresolved.
  elif $game=="halo3" and ($map=="halo3_070_waste" or $map=="070_waste") and
    ($s | test("^halo3\\\\levels\\\\solo\\\\070_waste\\\\shaders\\\\(waste_metal_[a-d]|waste_panel_(catwalk|floor_ext|trim|trim_blue|wall_diagonal|wall_inset_decor_blue)|waste_(int|ext)_alcove_panel|panel_(080_column|catwalk|ext_005|ext_005_strut|floor_waste))$"))
  then ["forerunner","context"]
  elif $game=="halo3" then h3_architecture($s;$map)
  elif $s | test("(^|[\\\\_ ])(forerunner|forerunners)([\\\\_ ]|$)") then ["forerunner","token"]
  elif $s | test("(^|[\\\\_ ])(covenant|cov)([\\\\_ ]|$)") then ["covenant","token"]
  elif $s | test("(^|[\\\\_ ])(human|unsc)([\\\\_ ]|$)") then ["human","token"]
  # Never infer a different game's faction from a reused map name.
  elif $s | test("^(halo1\\\\levels\\\\a10\\\\|halo1\\\\scenery\\\\vehicles\\\\poa\\\\)") then ["human","context"]
  elif $s | test("^halo1\\\\levels\\\\(b30|a30|test\\\\dangercanyon)\\\\shaders\\\\(dangercanyon_)?(metal|lights?|glass|tech|tubes|decor)") then ["forerunner","context"]
  # B40 variants of B30's generator panels, exterior panels, plate and strips.
  elif $game=="halo1" and ($s | test("^halo1\\\\levels\\\\b40\\\\shaders\\\\b40_(metal panels generator|panels generic ext|metal plate floor ext|metal strips narrow ext)$")) then ["forerunner","context"]
  # C20 uses copper variants of the same flat and generator families.
  elif $game=="halo1" and ($s | test("^halo1\\\\levels\\\\c20\\\\shaders\\\\metal (flat generic-copper( a)?|panels generator-copper|strips wide b)$")) then ["forerunner","context"]
  elif ($s | split("\\") | last) | test("(ground|terrain|cliff|sand|grass|tree|plant|leaf|vine|cloud|sky|bush|rock|snow|water|ice_|moss|fung|mist|fog|sunlight|ocean|beach|flood|nature|lava|palm|mountain|underbrush|dirt_road|boulder|fern|puddle|wave|haze|debris|lichen|space_|stars)") then ["unknown","unresolved"]
  elif $ARGS.named.mode!=null and $game!="halo2" then ["unknown","unresolved"]
  elif $s | test("\\\\(midship|highcharity|alphagasgiant)\\\\") then ["covenant","context"]
  elif $s | test("\\\\(earthcity|newmombasa|oldmombasa|spacestation|headlong|zanzibar|marathon)\\\\") then ["human","context"]
  elif $s | test("\\\\(deltatemple|deltatowers|deltaapproach|deltacliffs|deltacontrol|deltacontrolroom|sentinelhq|sentinelwalls|lockout)\\\\") then ["forerunner","context"]
  else ["unknown","unresolved"] end;
input_filename as $src | ($src | split("/") | .[-2]) as $game |
if .failed != 0 or .truncated or .area<=0 or (.materials|length)==0 then error($src+" incomplete")
elif ((.area-([.materials[].area]|add))|fabs) > .area*0.000001 then error($src+" area mismatch") else . end |
.map as $map | (if $game=="halo1" and $map=="a30" then "tower_box" elif $game=="halo1" and $map=="a50" then "deck_box" elif $game=="halo3" then "converted_bsps" else "whole_map" end) as $scope |
.materials |survey_materials($game)[]|select(.area>0 and (.shader|type=="string")) |
# An explicit faction in a shared decal or stain name identifies the overlay.
select($game!="halo3" or
       (.shader|test("(^|[^a-z0-9])(decals?|stains?)([^a-z0-9]|$)")|not)) |
select(.shader|test("weapons?|rifle|grenade|ammo|rocket|gun_|_gun|turret";"i")|not) |
affiliation(.shader|ascii_downcase; $game; $map) as $a |
{game:$game,map:$map,material:.shader,area,triangles,share,faction:$a[0],basis:$a[1],scope:$scope,source:$src} |
if $ARGS.named.mode!=null then .mode=$ARGS.named.mode | if $game=="halo1" then .scope="whole_map" else . end else . end
