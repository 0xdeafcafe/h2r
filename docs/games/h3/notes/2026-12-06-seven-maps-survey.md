# Seven Halo 3 maps the importer has not run on (2026-12-06)

What `h2 import halo3 --map <m>` needs before chill (Narrows), construct, deadlock (High Ground), isolation, salvation (Epitaph), snowbound and zanzibar (Last Resort) load and play under the halo3, halo2 and halo1 sandboxes. Guardian, riverworld, cyberdyne (The Pit) and shrine (Sandtrap) already import. Base: master `f5c2830703`. Read only: no import, no build, no game run. Item verdicts come from code read plus disc data; nothing here was run through the importer.

Reproduce (both read `disc/halo3.iso`, no writes):

- `python3 -I scripts/h3-sandbox-inventory.py disc/halo3.iso > inv.tsv` (weapons, equipment, vehicles, bipeds with placements).
- `python3 -I scripts/h3-map-census.py disc/halo3.iso > census.json` (tag groups, scenario placement blocks and palettes, structure BSP block counts, every render method with its picks). Coverage is the picks checked against `h3_convert::shader::{STANDARD, TERRAIN, HALOGRAM, FOLIAGE}`, `decals::DECAL` and `water::ACCEPTED` as of the base commit.

## Status

Items 1, 2, 4 and 5 below are fixed (`CONVERTER` 64): the seven level tomls and their `base`s, the water options (`bankalpha=paint`, `watercolor=pure`; [water evidence](2026-12-06-water-shader-evidence.md), "Options of the other maps"), the sandbox rows for `jammer_equipment`, `regenerator_equipment` and `cov_defender`, and teams 2 to 7 on spawns (`scenario::h2_team`). Item 3 is fixed (`CONVERTER` 66; [evidence](2026-12-06-self-illumination-families-evidence.md)): `plasma`, `3_channel_self_illum`, `multilayer_additive`, `edge_fade=none` and `rmcs` draw natively; unit tests written, the disc test and the build not yet run. Item 6 (lighting probes) remains. Nothing has been imported or run.

## Blocking, ranked

| # | Item | Maps | Fix |
|---|---|---|---|
| 1 | No `content/halo3/levels/<stem>.toml`: `content_of` fails, so the level step refuses the level ("the level's authored content"), whatever else converts. `base`, `[fog]`, `[sky]` are authored per level, not read from the map. Also list the files in `build/buck/root_exports.bzl` (lines 133-136) | all 7 | add 7 tomls beside `guardian.toml`; `h3_store_level::content_of`, `parse_content` |
| 2 | Water looks refused: `bankalpha=paint` (deadlock, zanzibar), `watercolor=pure` (zanzibar). The water surfaces already left the structure, so the water is a hole, not drawn. Level import still succeeds | deadlock, zanzibar | decode those options and widen `h3_convert::water::ACCEPTED`, `water::build`; the shader decode is the work (`notes/2026-12-06-water-shader-evidence.md`) |
| 3 | `self_illumination` options with no native family on level materials: `plasma` (chill 5, isolation 3, salvation 1, snowbound 2), `3_channel_self_illum` (snowbound 2); halograms with `multilayer_additive`, `edge_fade=none` (construct 1, salvation 2); `rmcs` custom shaders (deadlock 2). Each draws the `shaders\invalid` placeholder, named, not a refusal | chill, isolation, salvation, snowbound, construct, deadlock | extend `h3_convert::shader::STANDARD`, `HALOGRAM` and `family_for` (new group `rmcs`), `h3_store_level::halo3_shader`; native side `crates/engine/native-render/src/h3/standard.wgsl` |
| 4 | Equipment tags placed with no sandbox role: `jammer_equipment` (chill 1, zanzibar 1), `regenerator_equipment` (isolation 2), `cov_defender` vehicle (snowbound, 9 placements). Named errors, not refusals (the done maps already carry the regenerator) | chill, zanzibar, isolation, snowbound | rows in `content/halo3/sandboxes/halo3.sandbox.yaml` and `none` rows in `content/core/sandboxes/halo2.sandbox.yaml`, `content/halo1/sandboxes/halo1.sandbox.yaml`; `h3_store_level::item_step` |
| 5 | Teams past red/blue/neutral on spawns: deadlock free-for-all `slayer_initial_spawn_point` teams 2-7 (6 dropped), zanzibar `territories_*` teams 2-3, isolation territories team 2. Each is a dropped placement with a named error (shrine already hits this) | deadlock, zanzibar, isolation | `h3_convert::scenario::h2_team` |
| 6 | Not surveyed: lighting probes (`sLdT` airprobes, scenery probes) are "not read" on every map ([lighting.md](../lighting.md)); the per-map count was not taken (the first script run was lost to a restart) | all | `h3_convert::lighting` |

Nothing else found that would refuse a level: every map has one `sbsp`, one sky, one zone set, one `scnr`; the four done maps already exercised instanced geometry, decorators, decals, wind, cubemaps, machines, sound scenery, creatures, flocks and the `rmtr`, `rmfl`, `rmhg` families.

## What the four done maps did not exercise

| Group / feature | Where | Handling |
|---|---|---|
| `rmcs` (custom shader) | construct 1 (not on the level), deadlock 2 (on the level) | no native family: placeholder, named error |
| `ctrl` controls | deadlock 2, zanzibar 1 | placed as machines, named ("does not operate") |
| `lswd` | deadlock 1 | a named loss (`CONVERTER` 97, `h3_convert::ambient`, [objects.md](../objects.md), "Leaf systems and muffins") |
| `mffn` | zanzibar 1 | a named loss (the same) |
| `char` (+14 `styl`) | isolation 2 | AI characters, placed only by AI squads: `halo3.sandbox.yaml` `characters` rows are `none`; named losses since `CONVERTER` 97 (`scenario::character_loss`, [scenario.md](../scenario.md), "Characters") |
| Water look options `bankalpha=paint`, `watercolor=pure` | deadlock, zanzibar | refused, see 2 |
| Teams 2-7 on spawns | deadlock, zanzibar, isolation | see 5 |
| 27 and 59 `player_starting_locations` | construct, zanzibar | read as starts by `scenario::read`; the four done maps have 1 |
| `environment_objects` | isolation 1, snowbound 9 | read and placed since `CONVERTER` 97 (`scenario::read_environment_objects`; [objects.md](../objects.md), "Placements") |
| `zone_sets` > 1, BSP count > 1 | none | all 11 maps have 1 |

## Per map

Placement counts are scenario blocks; "rm level" is render methods the BSP names, "uncovered" is how many of those have no native family.

| | chill | construct | deadlock | isolation | salvation | snowbound | zanzibar |
|---|---|---|---|---|---|---|---|
| BSP clusters / instances / render meshes | 35 / 201 / 139 | 15 / 545 / 150 | 43 / 857 / 318 | 49 / 391 / 149 | 31 / 383 / 154 | 40 / 550 / 247 | 40 / 1130 / 376 |
| level materials (rm) | 66 | 61 | 55 | 34 | 38 | 68 | 85 |
| level materials uncovered | 5 rmsh | 1 rmhg | 2 rmcs, 1 rmw | 3 rmsh | 1 rmsh, 2 rmhg | 4 rmsh | 1 rmw |
| water (`rmw`) on level | no | no | 1, refused | no | no | no | 1, refused |
| terrain (`rmtr`) | 5 | 0 | 2 | 6 | 2 | 1 | 4 |
| foliage (`rmfl`) | 0 | 0 | 3 | 1 | 0 | 0 | 1 |
| decorator sets | 0 | 0 | 11 | 2 | 0 | 0 | 14 |
| runtime decals | 214 | 77 | 243 | 190 | 58 | 96 | 253 |
| scenery / crates | 269 / 98 | 135 / 84 | 154 / 196 | 189 / 51 | 73 / 114 | 271 / 87 | 178 / 168 |
| machines | 0 | 0 | 2 (`switch_lever`, `deadlock_gate_v3`) | 1 (`flood_door`, `flood_door_fast` palette) | 0 | 1 (`cov_defender`) | 3 (`zan_barricade`, `big_wheel`, `house_gate`) |
| controls | 0 | 0 | 2 (`switch_monitor`) | 0 | 0 | 0 | 1 |
| device groups | 0 | 0 | 1 | 0 | 0 | 0 | 1 |
| sound scenery | 17 | 5 | 12 | 40 | 42 | 41 | 92 |
| effect scenery (dropped) | 2 | 5 | 0 | 2 | 4 | 0 | 0 |
| creatures / flocks | 0 / 0 | 2 (sentinels) / 8 | 1 (fish) / 1 | 2 (sentinels) / 5 | 1 (bird) / 3 | 0 / 0 | 1 (seagull) / 5 |
| placed bipeds / giants (dropped) | 0 | 0 | 0 | 0 | 0 | 0 | 2 bipeds |
| vehicles placed | 0 | 0 | 6 | 3 | 0 | 10 | 8 |
| starting locations | 1 | 27 | 1 | 1 | 1 | 1 | 59 |
| scripts | 39 | 1 | 38 | 0 | 1 | 1 | 41 |
| sky | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| wind | no | no | yes | yes | no | no | yes |
| atmosphere (scenario) | 1 | 1 | 0 | 1 | 0 | 1 | 0 |
| level fog authored | needed | needed | needed | needed | needed | needed | needed |

Level materials counts above are the BSP's `materials` block (render method refs) and may be higher than the unique `rm*` tags. Uncovered picks, from the census:

| Map | Level materials with no native family |
|---|---|
| chill | 5 `rmsh` `self_illumination=plasma` |
| construct | 1 `rmhg` `self_illumination=multilayer_additive`, `edge_fade=none` |
| deadlock | 2 `rmcs` (no family); 1 `rmw` `bankalpha=paint` |
| isolation | 3 `rmsh` `self_illumination=plasma` |
| salvation | 1 `rmsh` `plasma`; 2 `rmhg` `multilayer_additive`, `edge_fade=none` |
| snowbound | 2 `rmsh` `plasma`; 2 `rmsh` `3_channel_self_illum` |
| zanzibar | 1 `rmw` `watercolor=pure`, `bankalpha=paint` |

Object-model materials (not on the level) uncovered on every map, the same set the done maps have: `self_illumination` `plasma`, `3_channel_self_illum`, `meter`, `simple_with_alpha_mask`, `from_diffuse` on `rmsh`; most `rmhg`; 5-7 `rmd` of the decal kinds outside `decals::DECAL`.

## Items (inventory vs `halo3.sandbox.yaml`)

All weapons, vehicles and grenades placed on the seven maps have a role row, and every halo3 role has a row, alias or `none` in `halo2.sandbox.yaml` and `halo1.sandbox.yaml` (checked by role name). The ones with no row:

| Tag | Placed on | Notes |
|---|---|---|
| `jammer_equipment` | chill 1, zanzibar 1 | named error, not placed |
| `regenerator_equipment` | isolation 2 | named error (cyberdyne, shrine, riverworld have it too) |
| `cov_defender` (`vehi`, turret) | snowbound 9 | automated turret AI, `sandbox-audit.md` "Automated turrets: no" |
| `behemoth`, `shrine_defender`, `security_camera` | shrine, cyberdyne only | not in the seven |

Vehicles on the seven are all rowed: mongoose, warthog (+gauss), ghost, banshee, wraith, chopper, hornet, scorpion, mauler (Prowler), shade, plasma and machine-gun turrets.

## Not checked

- No bitmap census (volumes are refused by name, arrays left out); the tag layout does not carry the type, the map's resource does. Run the importer's own report for it.
- Whether `h2_team` drops or errors a whole level's starts: read as a per-placement named error.
- Halo 2 block-size limits on zanzibar's 59 starts and 1,130 instances: no limit was found in `h3_convert::structure`, none was proven absent.
- Lighting probes (blocking item 6), HUD per map, sound conversions per map, `scripts` (not converted at all, as on the done maps).
