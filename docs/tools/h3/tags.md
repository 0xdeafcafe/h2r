# Halo 3 tag definitions: typed groups read from a map

Status: Built for slice 2 of [import.md](import.md), for 18 groups, and slice 9's four sound groups ([sound.md](sound.md)). The round trip is proved on Guardian by the disc tier (`cargo xtask test --disc -p h3map`).
Code: `crates/tools/h3map/src/def.rs` (definitions), `crates/tools/h3map/src/tag.rs` (read and write), definition files in `crates/tools/h3map/src/defs/`. Tests: `crates/tools/h3map/src/tag_tests.rs`.
Switch: none. The disc tests are the disc tier (`cargo xtask test --disc -p h3map`).

`h3map` turns a tag's bytes into a tree of named values and back. A definition file names every field of a group's root struct and of each block's element, with its offset and type; `H3Map::read_typed` follows every block and data pointer and decodes each struct by its definition. The tree writes back to the byte ranges it was read from.

```
tag bytes (big-endian) --def: group, offsets, types, names--> Tag { root: Struct }
   Struct = one Value per field: Int | Float | Floats | Enum | Flags | TagRef | DataRef | Block { elements }
   Tag::segments --> [(address, bytes)] == the bytes read, address for address
```

## Why a definition format of our own

| Option | Verdict |
|---|---|
| `crates/formats/tags` definitions (`defs/*.txt`, generated codecs) | Halo 2: little-endian, one tag file per group on the `map` crate, 12-byte tag blocks with a different `wire` layer. Reusing it means big-endian and a second block layout threaded through generated code |
| `h1map` / `h1convert` | Halo 1 reads fixed offsets by hand in each converter (`SCNR_STRUCTURE_BSPS`); no shared definition, so nothing to extend to ~2,000 structs |
| A definition text format read at run time (this page) | Same idea as the Halo 2 files (one line per field: offset, type, name), parsed by `def::parse`, no code generation |

The text format is ours; the field names and layouts come from Assembly's retail Halo 3 plugins, used as our own with the owner's permission, each layout proven against Guardian's data by the round trip (see "Evidence"). Descriptions are not carried over.

## The definition files

One file per group in `src/defs/`, named by the group (`rmd_.txt` for `rmd `). Indentation (two spaces) nests a block's element fields under the block.

| Line | Meaning |
|---|---|
| `# text` | comment |
| `group rmd_ 0x40 name` | the group FourCC (`_` stands for a space), the root struct's size, our name for it |
| `0x24 i16 name` | a field: offset, type, name |
| `0x10 block name 0x28` | a block field; its element size follows, its element fields are the lines below, indented |
| `0x4 enum16 name 0=a 1=b` | an enum or flags field, then `value=name` pairs (a flag's value is its bit index) |
| `0x8 ascii name 0x20` | `ascii` and `hexstring` take a width in bytes |

| Type | Width | Value |
|---|---|---|
| `i8 u8 i16 u16 i32 u32` | 1 to 4 | `Int` |
| `f32 degree` | 4 | `Float` |
| `point2 vector2 rangef ranged degree2` | 8 | `Floats(2)` |
| `point3 vector3 degree3 colorf plane2` | 12 | `Floats(3)` |
| `vector4 plane3` | 16 | `Floats(4)` |
| `rect16 quat16`, `range16 point16` | 8, 4 | `Ints(4)`, `Ints(2)` |
| `enum8 enum16 enum32`, `flags8 flags16 flags32` | 1, 2, 4 | `Enum`, `Flags` |
| `stringid`, `datum` | 4 | `StringId`, `Datum` |
| `color32`, `hexstring`, `ascii` | 4, n, n | `Bytes` |
| `tagref` | 16 | `TagRef`: group, two zero words, datum |
| `dataref` | 20 | `DataRef`: size, two zero words, address, one zero word; the bytes are read |
| `block` | 12 | `Block`: count, address, one zero word; the elements are read |

`def::parse` refuses a field outside its struct, an overlap, a duplicate name, an unknown type and an odd indent. Bytes no field names become `raw_<offset>` spans of type `raw`, read and written as bytes, so every struct is tiled exactly and nothing is dropped.

## Reading and writing

| Step | Code | Rule |
|---|---|---|
| Find the definition | `def::group` | by the tag's group; no definition is `Error::Unsupported` |
| Read the root | `tag::read_root` | `root.size` bytes at the tag's address |
| Follow a block | `tag::decode_field` | `count * element size` bytes at the block's address, in one read; a count with no address, or a range outside the tag image, is an error |
| Follow data | `tag::decode_field` | `size` bytes at the address; a size with no address is an error |
| Write back | `Tag::segments` | the root, each block's elements and each data run, at the addresses read, sorted; a field whose value does not fit its type is `Error::Invalid` |

Tag memory is not one blob per tag. A block's elements may lie anywhere in the tag image, before or after the root, and two blocks may name the same bytes (`ambience_sound_clusters` and `reverb_sound_clusters` do). The tree keeps each block's address and writes it back where it was found; it does not lay a tag out afresh. Moving a tag to a new address, or growing a block, is the importer's job, not the reader's.

### Reading values

| Call | Gives |
|---|---|
| `Struct::get(name)`, `int`, `float`, `floats`, `bytes`, `text` | one field's value |
| `Struct::block(name)` | a block's elements |
| `Struct::tag_ref(name)`, `data(name)` | a tag reference (its datum resolves with `H3Map::tag`), a data reference and its bytes |
| `Struct::enum_name(name)`, `flag_names(name)` | the definition's names for an enum value or the set bits |

## Groups

| Group | Name | Root | Struct defs | Fields | Raw bytes |
|---|---|---|---|---|---|
| `bitm` | bitmap | 0xa4 | 9 | 77 | 56 |
| `sbsp` | scenario_structure_bsp | 0x388 | 117 | 662 | 144 |
| `sLdT` | structure_lighting | 0x58 | 30 | 318 | 224 |
| `scnr` | scenario | 0x7b8 | 241 | 1616 | 868 |
| `mode` | render_model | 0x1cc | 31 | 315 | 0 |
| `rmsh` `rmtr` `rmd ` `rmhg` | the four material families | 0x44 / 0x5c / 0x40 / 0x44 | 12 each | about 70 | 4 each |
| `rmt2` `rmdf` `rmop` | template, definition, option | 0x84 / 0x5c / 0xc | 16 / 9 / 2 | 63 / 28 / 14 | 0 |
| `pixl` `vtsh` | pixel and vertex shader ([materials.md](materials.md)) | 0x20 each | 5 / 6 | 22 / 23 | 6 each |
| `skya` | sky_atmosphere | 0x4c | 3 | 45 | 0 |
| `coll` | collision_model | 0x44 | 18 | 114 | 12 |
| `phmo` | physics_model | 0x198 | 38 | 496 | 172 |
| `scen` | scenery | 0x100 | 11 | 93 | 8 |
| `lsnd` `snd!` `ugh!` `snde` | looping sound, sound, sound gestalt, sound environment ([sound.md](sound.md)) | 0x40 / 0x20 / 0xb8 / 0x48 | | | |

Names the import slices use:

| Need | Where |
|---|---|
| The level's BSPs and skies | `scnr.structure_bsps` (`structure_bsp`, a `sbsp` reference), `scnr.skies` |
| Spawns | `scnr.player_starting_locations`, `scnr.player_starting_profile` |
| Scenery placements and palette | `scnr.scenery`, `scnr.scenery_palette` (and the same pair for `weapons`, `vehicles`, `equipment`, `crates`, `machines`, `controls`, `sound_scenery`, `light_volumes`) |
| Trigger volumes, zone sets, decals | `scnr.trigger_volumes`, `scnr.zone_sets`, `scnr.decals`, `scnr.decal_palette` |
| Render geometry and its resource info | `sbsp.render_geometry_meshes`, `render_geometry_compression_info`, `render_geometry_per_mesh_*`, and the resource words `raw_resources_block*`, `zone_tag_resources_asset_datum`, `use_resource_items` |
| Clusters, materials, instances | `sbsp.clusters`, `sbsp.materials`, `sbsp.instanced_geometry_instances` |
| Static lighting | `sLdT` (lightmap BSP data; fields as the file; [lighting.md](lighting.md) reads `lightmap_bsp_s`) |
| Ambient sound | `sbsp.acoustics_palette`, `sbsp.clusters.acoustics_index`; a sound's `ugh!` rows through `snd!` `codec_index`, `playback_index`, `scale_index`, `first_pitch_range`, `zone_asset_datum` |

The scenario definition has no netgame flag or netgame equipment block: the plugin names none, and the placements (`weapons`, `vehicles`, `equipment`, `scenery`) carry no multiplayer sub-block. The player spawns are `player_starting_locations`. Whether Guardian's gametype placements sit in bytes left as `raw_` spans in `scnr` (868 bytes) is open.

## Rules and limits

- No game data is in the crate or the tests: the hermetic tests use invented tag memory (`tag_tests.rs`) and the disc tests skip without `$H3_ISO`.
- A block with a zero element size (`scen.predicted_resources`) reads only when empty; it is empty in every Guardian `scen`.
- Fields the Assembly plugin lists twice over the same bytes (its "[Readable]" views of `scnr` node orientations) are one field here, the first. Where the plugin gives a `tagref` only four bytes before the next field (`sbsp` and `coll` BSP physics `runtime_model_tag`, `scnr` `unit_seats_mapping` and `simulation_definition_table`), the field is a `u32`.
- Enum and flag names are carried for reading; an unnamed value or bit is kept as the number.

## Evidence

| Claim | Label | Where |
|---|---|---|
| Every block of the 16 groups in Guardian (2,398 tags) has a pointer and a count inside the tag image, with a zero third word | V (checked with a script against the file, 341,524 struct ranges) | `disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes` |
| Every tag reference's datum is the none datum or a live tag, and its group is that tag's group | V (script) | `disc_tag_references_name_tags_of_their_own_group` |
| Every data reference (6,993 in these groups) lies inside the tag image | V (script) | the same test |
| Round trip: each written range equals the bytes read | Test | `disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes` |
| The scenario's BSP references name Guardian's `sbsp`; spawns, scenery palette, clusters and meshes are not empty | Test | `disc_guardian_scenario_and_structure_say_what_a_multiplayer_map_has` |
| Definitions tile, parse errors, reading and writing on invented memory | Test | `crates/tools/h3map/src/tag_tests.rs` |

## Not verified

- The disc tier ran only as a script against the file (the checks above), not as the Rust tests.
- `pixl` and `vtsh` are in the round-trip test but not in the script check of the 16 groups above; their blocks were read by script for every Guardian shader ([materials.md](materials.md)). Run `cargo xtask test --disc -p h3map` first.
- Layouts are checked for pointer sanity, not field by field. A wrong type for a field the data never exercises (a field that is zero in Guardian) is not caught; the `raw_` spans and `u32` stand-ins are where the plugin and the data disagreed or were silent.
- Two pairs of blocks name the same address at different element sizes in Guardian: `rmtr.options` (2-byte elements) with `scnr.ai_user_hint_data.flood_hints` (12 bytes), and `scnr.zone_set_audibility.game_portal_to_door_occluder_mapping` (8 bytes) with `sbsp.per_mesh_mopp.mopp_reorder_table` (2 bytes). One side of each is probably a wrong count or element size; the round trip is unaffected because both read the same memory.
- Geometry vertex and index data, bitmap pixels, sound and collision payloads are resources named by `zone` and `play` ([map-format.md](map-format.md)); they are not tag memory and are not read here.
