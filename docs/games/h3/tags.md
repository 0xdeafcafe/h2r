# Halo 3 tag definitions: typed groups read from a map

Status: Built (slice 2 of [import.md](import.md)): 20 groups (`jmad` with them, [animation.md](animation.md)), the four item groups of [weapons.md](weapons.md) (`weap`, `eqip`, `proj`, `jpt!`), `cfxs` (its exposure fields, [materials.md](materials.md) "Exposure"), the four sound groups of [sound.md](sound.md) the two HUD groups of [hud.md](hud.md) (`chdt`, `chgd`), `lens` (effects' lens flares, [weapons.md](weapons.md#lens-flares)), `vehi` ([vehicles.md](vehicles.md)), `bipd`, `hlmt` and the `matg` player blocks (`h3_map::biped`, [h3-bipeds.md](bipeds.md)), `decs` ([decals.md](decals.md)), `effe` (item effects, [weapons.md](weapons.md) "Effects and sounds"; those five made by `cargo xtask gen h3-def`), `beam` (the effects' beams, [weapons.md](weapons.md) "Beams") and `efsc` (effect scenery, [objects.md](objects.md) "Effect scenery") and `matg` (only its global materials block, from Assembly's retail Halo 3 plugin layout, [geometry.md](geometry.md#global-materials)). `h3-map` turns a tag's bytes into a tree of named values and back, byte for byte; the round trip is proved on Guardian, on Riverworld's vehicles and decal systems, and on every multiplayer map's custom shaders (`rmcs`, which structure collision materials name; not on Guardian).
Code: `crates/games/h3-map/src/def.rs` (definitions), `tag.rs` (read, write), `defs/` (one file per group). Tests: `tag_tests.rs`; disc tier `cargo xtask test --disc -p h3-map`.
Switch: none. Evidence and rationale (why a text format of our own, group sizes): [notes/2026-12-05-tags-evidence.md](notes/2026-12-05-tags-evidence.md).

```
tag bytes (big-endian) --def: group, offsets, types, names--> Tag { root: Struct }
   Struct = one Value per field: Int | Float | Floats | Enum | Flags | TagRef | DataRef | Block { elements }
   Tag::segments --> [(address, bytes)] == the bytes read, address for address
```

Names and layouts come from Assembly's retail Halo 3 plugins, each proven on Guardian by the round trip; descriptions are not carried over.

## The definition files

One file per group, named by the group (`rmd_.txt` for `rmd `); two-space indent nests a block's element fields.

| Line | Meaning |
|---|---|
| `group rmd_ 0x40 name` | FourCC (`_` is a space), root size, our name |
| `0x24 i16 name` | offset, type, name |
| `0x10 block name 0x28` | block field, element size; element fields follow, indented |
| `0x4 enum16 name 0=a 1=b` | enum or flags; `value=name` (a flag's value is its bit index) |
| `0x8 ascii name 0x20` | `ascii`, `hexstring` take a byte width |

| Type | Width | Value |
|---|---|---|
| `i8 u8 i16 u16 i32 u32` | 1 to 4 | `Int` |
| `f32 degree` | 4 | `Float` |
| `point2 vector2 rangef ranged degree2` | 8 | `Floats(2)` |
| `point3 vector3 degree3 colorf plane2` | 12 | `Floats(3)` |
| `vector4 plane3` | 16 | `Floats(4)` |
| `rect16 quat16`, `range16 point16` | 8, 4 | `Ints(4)`, `Ints(2)` |
| `enum8/16/32`, `flags8/16/32` | 1, 2, 4 | `Enum`, `Flags` |
| `stringid`, `datum` | 4 | `StringId`, `Datum` |
| `color32`, `hexstring`, `ascii` | 4, n, n | `Bytes` |
| `tagref` | 16 | group, two zero words, datum |
| `dataref` | 20 | size, two zero words, address, a zero word; bytes read |
| `block` | 12 | count, address, a zero word; elements read |

`def::parse` refuses a field outside its struct, an overlap, a duplicate name, an unknown type and an odd indent. Bytes no field names become `raw_<offset>` spans (type `raw`), so every struct is tiled and nothing is dropped.

## Reading and writing

| Step | Code | Rule |
|---|---|---|
| Find the definition | `def::group` | by group; none is `Error::Unsupported` |
| Read the root | `tag::read_root` | `root.size` bytes at the tag's address |
| Follow a block | `tag::decode_field` | `count * element size` in one read; no address or out of image is an error |
| Follow data | `tag::decode_field` | `size` bytes; a size with no address is an error |
| Write back | `Tag::segments` | root, block elements and data runs at their read addresses, sorted; a value that does not fit is `Error::Invalid` |

A block's elements may lie anywhere in the tag image, and two blocks may name the same bytes (`ambience_sound_clusters`, `reverb_sound_clusters`). The tree writes each back where it was found; moving a tag or growing a block is the importer's job.

| Call | Gives |
|---|---|
| `Struct::get`, `int`, `float`, `floats`, `bytes`, `text` | one field's value |
| `Struct::block(name)` | a block's elements |
| `Struct::tag_ref(name)`, `data(name)` | a reference (datum resolves with `H3Map::tag`); a data reference and its bytes |
| `Struct::enum_name`, `flag_names` | the definition's names for an enum value or set bits |

## Groups

`bitm`, `sbsp`, `sLdT`, `scnr`, `mode`, `rmsh` `rmtr` `rmd ` `rmhg` `rmw ` `rmfl` `rmcs`, `rmt2` `rmdf` `rmop`, `pixl` `vtsh`, `skya`, `sddt` (the water volumes, `h3_convert::water::volumes`; the soft ceilings are laid out and not converted), `coll`, `phmo`, `scen`, `jmad` ([animation.md](animation.md)), and `lsnd` `snd!` `ugh!` `snde` ([sound.md](sound.md)), `cine` `cisc` ([missions.md](missions.md#films)), `chdt` `chgd` ([hud.md](hud.md)), `weap` `eqip` `proj` `jpt!` `effe` `beam` ([weapons.md](weapons.md)), `efsc` ([objects.md](objects.md)), `vehi` ([vehicles.md](vehicles.md)), `decs` ([decals.md](decals.md)), `dctr` ([plants.md](plants.md)), `matg` ([geometry.md](geometry.md#global-materials); its language tables, [map-format.md](map-format.md#locale)), `unic` ([map-format.md](map-format.md#locale); laid out from salvation.map's bytes), `mdlg` ([missions.md](missions.md#lines)), `lswd` `mffn` ([objects.md](objects.md), "Leaf systems and muffins"; layouts from Assembly's plugins, not yet round-tripped on retail data). `crea` `flck` ([scenario.md](scenario.md), "Creatures and flocks"; layouts from Assembly's plugins, round-tripped by the disc tests `disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes` and `disc_creatures_and_flocks_are_read_and_named`; not yet run).

| Need | Where |
|---|---|
| Sierra 117 allies | `char` parent, unit, style, promotion, variants, general, vitality, placement, perception, look and ready blocks from the retail Halo 3 layout. The `disc_sierra_characters` test checks each segment against disc bytes. See [Campaign characters](bipeds.md#campaign-characters). |
| BSPs, skies | `scnr.structure_bsps` (`structure_bsp`, a `sbsp` reference), `scnr.skies` |
| Spawns | `scnr.player_starting_locations`, `scnr.player_starting_profile` |
| Placements, palettes | `scnr.scenery`, `scenery_palette`; the pair for `weapons`, `vehicles`, `equipment`, `crates`, `machines`, `controls`, `sound_scenery`, `light_volumes` |
| Volumes, zone sets, decals | `scnr.trigger_volumes`, `zone_sets`, `decals`, `decal_palette` |
| Decals as drawn | `sbsp.runtime_decals` (palette index, rotation, position), `scnr.decal_palette`, `decs.decal_system` ([decals.md](decals.md)) |
| Render geometry | `sbsp.render_geometry_meshes`, `render_geometry_compression_info`, `render_geometry_per_mesh_*`, `raw_resources_block*`, `zone_tag_resources_asset_datum`, `use_resource_items` |
| Clusters, materials, instances | `sbsp.clusters`, `sbsp.materials`, `sbsp.instanced_geometry_instances` |
| Animation | `jmad.skeleton_nodes`, `animations` (`resource_group_index`, `resource_group_member_index`), `modes`, `tag_resource_groups` ([animation.md](animation.md)) |
| Static lighting | `sLdT` ([lighting.md](lighting.md) reads `lightmap_bsp_s`) |
| Ambient sound | `sbsp.acoustics_palette`, `sbsp.clusters.acoustics_index`; `snd!` `codec_index`, `playback_index`, `scale_index`, `first_pitch_range`, `zone_asset_datum` |

`scnr` has no netgame flag or netgame equipment block, and its placements carry no multiplayer sub-block; spawns are `player_starting_locations`.

## Rules and limits

- No game data in the crate or tests: invented tag memory (`tag_tests.rs`); disc tests skip without `$H3_ISO`.
- A zero-element-size block (`scen.predicted_resources`) reads only when empty (empty in every Guardian `scen`).
- A field the plugin lists twice over the same bytes (`scnr` node orientation "[Readable]" views) is one field, the first.
- A `tagref` the plugin places four bytes before the next field is a `u32` (`sbsp` and `coll` BSP physics `runtime_model_tag`, `scnr` `unit_seats_mapping`, `simulation_definition_table`).
- Unnamed enum values and flag bits stay numbers.

## Evidence

[notes/2026-12-05-tags-evidence.md](notes/2026-12-05-tags-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The disc tier ran as a script against the file, not as the Rust tests; `pixl` and `vtsh` were scripted for every Guardian shader ([materials.md](materials.md)).
- Layouts are checked for pointer sanity, not field by field: a wrong type on a field zero in Guardian is not caught.
- Two block pairs name one address at different element sizes (`rmtr.options` with `scnr.ai_user_hint_data.flood_hints`; `scnr.zone_set_audibility.game_portal_to_door_occluder_mapping` with `sbsp.per_mesh_mopp.mopp_reorder_table`); one side of each is probably a wrong size.
- Whether Guardian's gametype placements sit in `scnr`'s `raw_` spans (868 bytes).
- Geometry, bitmap, sound and collision payloads are resources, not tag memory ([map-format.md](map-format.md)).
