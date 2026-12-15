# E10 content evidence

Date: 2026-12-15

This note records a read-only survey of the supplied Halo: Campaign Evolved
files. The game files are untrusted data; no executable from them was run.

All sizes below are bytes. Tag class means the filename portion after its
last hyphen and before its extension. Class file counts include every listed
file in `Tags/`, including `.uasset` and `.ubulk` sidecars.

## Baseline

Command, run in this worktree:

```sh
CAMPAIGN_EVOLVED_PAKS=/Volumes/Builds/setup-1-extracted/Meteorite/Content/Paks scripts/agent-build cargo xtask test -p campaign-evolved-map -p level-sources
```

| Crate | Passed tests | Failed tests |
|---|---:|---:|
| `campaign-evolved-map` | 22 | 0 |
| `level-sources` | 7 | 0 |
| Total | 29 | 0 |

No test failed. The 22 `campaign-evolved-map` tests include
`real_tests::pakchunk115_reads_every_chunk` (66.4 seconds).

The same command failed only at its doctest stage. The workspace had just
gained `crates/games/campaign-evolved-import`, which was not yet on disk in this
worktree, so neither package could be loaded for doctests. The reported chain
is `ark-install` -> `boot` -> `campaign-evolved-import`, ending in
`failed to read .../crates/games/campaign-evolved-import/Cargo.toml: No such file or
directory (os error 2)`. That failure belongs to the half-registered tree of
the moment, not to either crate.

## E10 tag classes

Source: `h2 campaign-evolved list /Volumes/Builds/setup-1-extracted/Meteorite/Content/Paks/pakchunk510-Windows.utoc`.
The tag paths in this listing are relative to the container mount.

| Class | Files | Total bytes |
|---|---:|---:|
| `scenario_structure_bsp` | 22 | 149,614,014 |
| `scenario_structure_lighting_info` | 22 | 38,010 |
| `scenario` | 2 | 3,947,992 |
| `structure_design` | 2 | 13,260 |
| `structure_seams` | 2 | 19,543 |
| **Total** | **50** | **153,632,819** |

Reproduce by saving that command's output and selecting paths beginning
`Tags/`. For each such path, take the basename, remove its final extension,
then take the text after the final hyphen. Sum the first (size) column by that
class and count rows.

## Shared pool tag classes

Source: `h2 campaign-evolved list /Volumes/Builds/setup-1-extracted/Meteorite/Content/Paks/pakchunk0-Windows.utoc`.
Top 40 classes by listed-file count:

| Class | Files | Total bytes |
|---|---:|---:|
| `sound` | 11,790 | 33,106,115 |
| `effect` | 1,768 | 6,350,867 |
| `skeleton_model` | 920 | 2,740,436 |
| `model` | 902 | 11,470,198 |
| `collision_model` | 848 | 18,772,567 |
| `physics_model` | 842 | 9,877,141 |
| `text_value_pair_definition` | 742 | 20,772,332 |
| `squad_template` | 686 | 1,319,795 |
| `crate` | 584 | 3,507,930 |
| `chud_animation_definition` | 360 | 775,320 |
| `damage_effect` | 356 | 965,683 |
| `model_animation_graph` | 352 | 1,010,967,769 |
| `sound_looping` | 326 | 954,956 |
| `damage_response_definition` | 310 | 662,306 |
| `rumble` | 278 | 262,850 |
| `character` | 264 | 5,459,298 |
| `frame_event_list` | 260 | 2,422,094 |
| `material_effects` | 208 | 1,572,284 |
| `multiplayer_variant_settings_interface_definition` | 178 | 1,529,296 |
| `camera_shake` | 166 | 225,550 |
| `weapon` | 150 | 2,462,483 |
| `device_machine` | 126 | 801,520 |
| `chud_definition` | 124 | 3,057,171 |
| `projectile` | 122 | 1,373,300 |
| `simulated_input` | 120 | 162,300 |
| `cinematic` | 90 | 97,559 |
| `dialogue` | 76 | 1,570,033 |
| `style` | 76 | 520,738 |
| `biped` | 64 | 1,397,060 |
| `wave_template` | 62 | 73,383 |
| `scenery` | 60 | 335,017 |
| `shader` | 58 | 1,337,227 |
| `shield_impact` | 58 | 127,233 |
| `collision_damage` | 52 | 49,332 |
| `vehicle` | 50 | 1,334,227 |
| `camera_track` | 46 | 34,821 |
| `device_control` | 40 | 244,396 |
| `equipment` | 40 | 670,585 |
| `multilingual_unicode_string_list` | 40 | 1,325,629 |
| `performance_template` | 36 | 145,164 |

The `Tags/` subtree has 23,994 listed files. Reproduce the E10 grouping above,
selecting paths containing `/Tags/` (the pool paths have the
`Meteorite/Content/` prefix), then sort by count descending. The table shows
the first 40 classes; ties are ordered by class name.

## UE level files and wrapper references

In the same 510 listing, under `Levels/` there are:

| Extension | Files |
|---|---:|
| `.umap` | 111 |
| `.uasset` | 64 |
| `.ubulk` | 12 |

These counts come from filtering listing paths to `Levels/` and counting the
final extension.

The two supplied wrappers were inspected with `strings`:

- `e10-BSP_1_DockingBay-scenario_structure_bsp.uasset`: 9 distinct `/Game/`
  tag paths; classes are `scenario_structure_bsp` (1) and `shader` (8).
- `e10-E10-scenario.uasset`: 130 distinct `/Game/` tag paths across 23
  suffix classes. Counts are listed below.

| Scenario wrapper class | Paths |
|---|---:|
| `sound` | 30 |
| `crate` | 26 |
| `weapon` | 18 |
| `character` | 16 |
| `equipment` | 7 |
| `device_machine` | 6 |
| `vehicle` | 4 |
| `cinematic` | 4 |
| `scenery` | 3 |
| `biped` | 3 |
| `effect` | 2 |
| `sound_scenery` | 1 |
| `scenario_required_resource` | 1 |
| `scenario` | 1 |
| `model_animation_graph` | 1 |
| `globals` | 1 |
| `game_performance_throttle` | 1 |
| `encounter_remix` | 1 |
| `effect_scenery` | 1 |
| `device_terminal` | 1 |
| `device_control` | 1 |
| `ai_mission_dialogue` | 1 |

Twenty example paths (all nine BSP-wrapper paths, then eleven scenario paths):

```text
/Game/Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/BSP_1_DockingBay-scenario_structure_bsp
/Game/Tags/shaders/energy_shield_thick_cov_jackal-shader
/Game/Tags/shaders/energy_hologram-shader
/Game/Tags/shaders/default_material-shader
/Game/Tags/shaders/tough_inorganic_rubber-shader
/Game/Tags/shaders/hard_metal_thin-shader
/Game/Tags/shaders/hard_metal_thick_for-shader
/Game/Tags/shaders/hard_metal_solid-shader
/Game/Tags/shaders/invalid-shader
/Game/Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/E10-scenario
/Game/Tags/sound/scripted/vo_scr_m12dlc1/m12_01830_harmony-sound
/Game/Tags/objects/levels/halo1/solo/e10/johnson_window/cov_johnson_window-device_machine
/Game/Tags/sound/music/e10/mus_07_docking_bay_hunters-sound
/Game/Tags/objects/weapons/grenade/frag_grenade/fx/airborne_detonation_MET-effect
/Game/Tags/sound/scripted/vo_scr_m12dlc1/m12_01840_harmony-sound
/Game/Tags/objects/levels/halo1/solo/a50/cov_prison_door/cov_prison_door-device_machine
/Game/Tags/cinematics/e10/e10_forge-cinematic
/Game/Tags/ai/encounter_remix/encounter_remix_default-encounter_remix
/Game/Tags/objects/characters/jackal/jackal-biped
/Game/Tags/sound/music/e10/mus_03_grunts_end-sound
```

The BSP wrapper's readable references point to its own structure-BSP tag and
shader tags. These wrappers' printable strings did not expose UE object paths
or literal `StaticMesh`, `Material`, or `Texture2D` class names. This is a
limit of what `strings` revealed; the evidence here establishes tag
references, not a decoded UE export/object graph.

Reproduce by running `strings` on the two extracted `.uasset` wrappers named
in the supplied sample directory and collecting each `/Game/` path up to the
next `/Game/` occurrence. Class counts use the final path component's suffix
after the last hyphen.

## Tag definition vocabulary

The vocabulary source is the public
[`camden-smallwood/definitions` repository's `haloce_evolved` directory](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved).
Its JSON files have no licence; they were downloaded to session scratch only,
not copied into the repository. The directory has 140 JSON files including
`_meta.json` and 139 class definitions. E10's five shipped classes are shown,
alongside the requested common classes where present. `bitmap` is not present
in this definitions directory.

Root size is the `size` of the struct referenced by the definition's root
block. Counts are the number of entries in each JSON collection.

| Class | Version | Root struct bytes | Blocks | Structs | Arrays | Datas |
|---|---:|---:|---:|---:|---:|---:|
| `scenario_structure_bsp` | 5 | 776 | 136 | 177 | 11 | 4 |
| `scenario_structure_lighting_info` | 1 | 40 | 4 | 4 | 0 | 0 |
| `scenario` | 2 | 1,780 | 238 | 273 | 4 | 3 |
| `structure_design` | 1 | 112 | 9 | 11 | 0 | 0 |
| `structure_seams` | 1 | 100 | 19 | 30 | 5 | 1 |
| `shader` | 1 | 76 | 1 | 1 | 0 | 0 |
| `bitmap` | none | none | none | none | none | none |

The following table counts each `type` property occurrence in the `structs`
field arrays across all 139 class definition JSONs (not values in explanatory
text or `_meta.json`):

| Field type | Count | Field type | Count |
|---|---:|---|---:|
| `real` | 2,668 | `terminator` | 1,987 |
| `block` | 1,490 | `string_id` | 890 |
| `struct` | 796 | `pad` | 785 |
| `tag_reference` | 758 | `short_integer` | 661 |
| `custom` | 633 | `short_block_index` | 611 |
| `long_integer` | 580 | `explanation` | 577 |
| `char_enum` | 343 | `short_enum` | 316 |
| `word_flags` | 220 | `long_flags` | 210 |
| `angle` | 202 | `real_bounds` | 200 |
| `byte_flags` | 178 | `real_point_3d` | 173 |
| `real_fraction` | 130 | `real_vector_3d` | 129 |
| `char_integer` | 126 | `custom_short_block_index` | 97 |
| `real_argb_color` | 80 | `byte_integer` | 80 |
| `int64_integer` | 77 | `long_enum` | 72 |
| `string` | 69 | `long_block_flags` | 49 |
| `real_euler_angles_2d` | 48 | `data` | 48 |
| `array` | 48 | `real_point_2d` | 45 |
| `rgb_color` | 39 | `word_integer` | 38 |
| `long_string` | 37 | `long_block_index` | 35 |
| `short_bounds` | 33 | `dword_integer` | 30 |
| `real_plane_3d` | 25 | `real_rgb_color` | 20 |
| `real_euler_angles_3d` | 18 | `angle_bounds` | 18 |
| `real_quaternion` | 16 | `tag` | 12 |
| `real_vector_2d` | 9 | `char_block_index` | 9 |
| `real_plane_2d` | 9 | `fraction_bounds` | 6 |
| `tag_resource` | 5 | `rectangle_2d` | 5 |
| `tag_interop` | 4 | `custom_long_block_index` | 4 |
| `argb_color` | 2 | `skip` | 1 |

Reproduce the definition tables by listing the `haloce_evolved/*.json` files
from the repository tree API, fetching each with the GitHub contents API
(`Accept: application/vnd.github.raw+json`), and keeping downloads outside the
repo. For each class JSON, use `.blocks[.block].struct` to find the root
struct and count the `blocks`, `structs`, `arrays`, and `datas` object keys.
For type frequencies, walk the `fields` arrays in every value of `structs`
and count each field's `type`. The class set is the five suffix classes in
the E10 census plus `scenario`, `scenario_structure_bsp`, `shader`, and
`bitmap` when the definition exists.
