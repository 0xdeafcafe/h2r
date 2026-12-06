# Tag definition evidence and rationale

Evidence and measurements for [tags.md](../tags.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3-map` (the rows that name a `disc_*` test), or the script named in the row.

### Why a definition format of our own

| Option | Verdict |
|---|---|
| `crates/formats/tags` definitions (`defs/*.txt`, generated codecs) | Halo 2: little-endian, one tag file per group on the `map` crate, 12-byte tag blocks with a different `wire` layer. Reusing it means big-endian and a second block layout threaded through generated code |
| `h1-map` / `h1-convert` | Halo 1 reads fixed offsets by hand in each converter (`SCNR_STRUCTURE_BSPS`); no shared definition, so nothing to extend to ~2,000 structs |
| A definition text format read at run time (this page) | Same idea as the Halo 2 files (one line per field: offset, type, name), parsed by `def::parse`, no code generation |

The text format is ours; the field names and layouts come from Assembly's retail Halo 3 plugins, used as our own with the owner's permission, each layout proven against Guardian's data by the round trip (see "Evidence"). Descriptions are not carried over.

| Group | Name | Root | Struct defs | Fields | Raw bytes |
|---|---|---|---|---|---|
| `bitm` | bitmap | 0xa4 | 9 | 77 | 56 |
| `sbsp` | scenario_structure_bsp | 0x388 | 117 | 662 | 144 |
| `sLdT` | structure_lighting | 0x58 | 30 | 318 | 224 |
| `scnr` | scenario | 0x7b8 | 241 | 1616 | 868 |
| `mode` | render_model | 0x1cc | 31 | 315 | 0 |
| `rmsh` `rmtr` `rmd ` `rmhg` | the four material families | 0x44 / 0x5c / 0x40 / 0x44 | 12 each | about 70 | 4 each |
| `rmt2` `rmdf` `rmop` | template, definition, option | 0x84 / 0x5c / 0xc | 16 / 9 / 2 | 63 / 28 / 14 | 0 |
| `pixl` `vtsh` | pixel and vertex shader ([materials.md](../materials.md)) | 0x20 each | 5 / 6 | 22 / 23 | 6 each |
| `skya` | sky_atmosphere | 0x4c | 3 | 45 | 0 |
| `coll` | collision_model | 0x44 | 18 | 114 | 12 |
| `phmo` | physics_model | 0x198 | 38 | 496 | 172 |
| `scen` | scenery | 0x100 | 11 | 93 | 8 |
| `lsnd` `snd!` `ugh!` `snde` | looping sound, sound, sound gestalt, sound environment ([sound.md](../sound.md)) | 0x40 / 0x20 / 0xb8 / 0x48 | | | |

### Evidence

| Claim | Label | Where |
|---|---|---|
| Every block of the 16 groups in Guardian (2,398 tags) has a pointer and a count inside the tag image, with a zero third word | V (checked with a script against the file, 341,524 struct ranges) | `disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes` |
| Every tag reference's datum is the none datum or a live tag, and its group is that tag's group | V (script) | `disc_tag_references_name_tags_of_their_own_group` |
| Every data reference (6,993 in these groups) lies inside the tag image | V (script) | the same test |
| Round trip: each written range equals the bytes read | Test | `disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes` |
| The scenario's BSP references name Guardian's `sbsp`; spawns, scenery palette, clusters and meshes are not empty | Test | `disc_guardian_scenario_and_structure_say_what_a_multiplayer_map_has` |
| Definitions tile, parse errors, reading and writing on invented memory | Test | `crates/games/h3-map/src/tag_tests.rs` |
