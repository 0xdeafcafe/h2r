# Halo 1 cache files: Xbox (version 5) and Custom Edition (`0x261`)

Status: Built. Both builds read through one `H1Map`; the Xbox disc (24 maps) and two Custom Edition maps are checked by ignored tests.
Code: `crates/games/h1-map/src/` (`reader.rs`, `format.rs`, `bsp.rs`, `scenario.rs`, `resource.rs`, `disc.rs`). Tests: `tests.rs`, `ce_tests.rs`, `bitmap_tests.rs`.
Switch: none.

```text
header 0x800 | body (zlib stream on Xbox, raw on CE)
body = [model data (CE)] [structure BSP regions] tag data: index header, tag array, tags
tag address a  ->  file offset tag_data_offset + (a - base)      base 0x803a6000 Xbox, 0x40440000 CE
```

The reader gives step 1 of the campaign work ([campaign.md](../campaign/campaign.md)):
Halo 1's maps, read so they convert into Halo 2 v8 maps
([map-format.md](../../../formats/map/map-format.md)). Integers are little-endian;
offsets are hexadecimal into the **decompressed** file unless a section
says otherwise. No map bytes, tag names or extracted assets are in the
repository: tests build invented maps in memory (`h1_map::testing`).
Tag layouts: [models.md](../objects/models.md), [bitmaps.md](bitmaps.md).

| Label | Meaning |
|---|---|
| **V** | checked on the owner's Xbox maps by `real_maps_read_and_their_multiplayer_parts_and_collision_check_out` (`$H1_MAP_DIR`; `beavercreek`, `carousel`) and `real_disc_every_map_reads` (`$H1_ISO`, all 24) |
| **CE-V** | checked on Custom Edition `dangercanyon`, `timberland` (version `0x261`) with `bitmaps.map`, `sounds.map`, `loc.map` by `ce_tests.rs` (`$H1_CE_DIR`) |
| **S** | the reader relies on it; not checked on the disc |
| **Design** | an implementation choice |

## Header, index and addresses

The `0x800`-byte header holds `head`/`foot` FourCCs, the version (5 Xbox, `0x261` CE; version 7 is `Error::Unsupported`), the decompressed length, the tag data offset and size at `10`/`14`, the scenario name and the build string. The reader inflates and requires exactly `file_length - 0x800` bytes, and caps `file_length` at 512 MiB. The tag index header at the tag data offset holds the tag array address, the scenario tag ID and the tag count. The base derives per file as `tag_array_address - index_header_len` (`H1Map::metadata_base`): `0x803a6000` Xbox (V on all 24 maps), `0x40440000` CE (CE-V).

Field offsets and evidence: [Header and compression](notes/2026-12-05-map-format-reference.md#header-and-compression); [Tag index header](notes/2026-12-05-map-format-reference.md#tag-index-header); [Addresses](notes/2026-12-05-map-format-reference.md#addresses).

## Tag array and blocks

`tag count` entries of `0x20` bytes: group FourCC, parent group, tag ID (index low 16 bits, salt above; the index must be its array position), path address, data address and an external flag. A tag's data runs to the next tag's data. A block field is 12 bytes (count, address, unused); a reference field is 16 bytes. `H1Map::block` returns the elements' bytes.

Entry offsets and evidence: [reference](notes/2026-12-05-map-format-reference.md#tag-array).

## Tag names

A tag's name is the path of the tag file the tools built the map from, relative to `tags\`. `Tag::name` makes each run of backslashes one (`h1_map::tag_path`), and `H1Map::find` does the same to the name it is given, so a tag keeps one path in the store whatever spelling the map holds.

| Fact | Evidence |
|---|---|
| Windows opens `a\\b` as `a\b`, so a doubled separator names the same tag file | the tools read tags as files |
| The engine finds a loaded tag by ID; a name is only read by tools | tag references carry the ID |
| Halo PC's `icefields` holds the only doubled names: its `mod2` and `coll` `levels\test\icefields\scenery\\mp_tree_pine_snow_tall\mp_tree_pine_snow_tall`, both local, with no single-separator twin. The other five PC levels, Yoyorast Island V2, `bitmaps.map` and `sounds.map` hold none | CE-V |

`a_doubled_separator_in_a_tag_name_reads_as_one` checks it on an invented map.

## Structure BSPs

Each BSP is a file region outside the tag data, loaded at the end of tag space when active. The scenario's `structure bsps` block (`5a4`) has `0x20`-byte elements (start, size, load address, `sbsp` reference); the first region starts at `0x800`. `H1Map::structure_bsps` checks references and bounds, `bsp_bytes` returns a region, `structure_bsp` a `Space` with its root struct.

| Part | Where | Reader |
|---|---|---|
| `sbsp` root, `0x288` bytes | block offsets for collision, nodes, leaves, surfaces, lightmaps, clusters | `bsp.rs` |
| Render geometry | materials (`0x100`): Xbox, packed 32-byte vertices and 8-byte lightmap vertices (data reference `ec`); Halo PC and CE, 56-byte and 20-byte float vertices (data reference `d8`), packed to the Xbox form as read | `StructureBsp::lightmaps`, `render_surfaces` |
| Collision BSP, `0x60` | eight blocks (3D nodes, planes, leaves, 2D references and nodes, surfaces, edges, vertices): Halo 2's layout with every index widened to i32 | `CollisionBsp::validate` |

The converted collision answers as Halo 1's: all 81 collision BSPs of the 19 multiplayer maps and 10 campaign levels, converted (`h1_convert::collision`), match Halo 1's own BSP on 1,620,000 point lookups and 3,710,774 rays (`crates/games/h1-convert/tests/collision_engine.rs`).

Layouts, offsets and the full evidence: [Structure BSPs](notes/2026-12-05-map-format-reference.md#structure-bsps), [`sbsp` root (`0x288` bytes)](notes/2026-12-05-map-format-reference.md#sbsp-root-0x288-bytes), [Render geometry](notes/2026-12-05-map-format-reference.md#render-geometry), [Collision BSP (`0x60`)](notes/2026-12-05-map-format-reference.md#collision-bsp-0x60).

## Scenario: multiplayer parts

`H1Map::multiplayer` (`scenario.rs`) reads the scenario's skies, scenery and vehicle placements and palettes, player starting locations, netgame flags and equipment, starting equipment and decals. Block offsets, element layouts, game type values and evidence: [reference](notes/2026-12-05-map-format-reference.md#scenario-multiplayer-parts).

## The disc

| Fact | Evidence |
|---|---|
| `default.xbe` certificate title ID `4D530004` | S |
| maps are `\maps\<scenario>.map` | S |
| campaign levels: a10, a30, a50, b30, b40, c10, c20, c40, d20, d40 | S |
| `ui.map` holds the menus; Xbox has no `bitmaps.map` or `sounds.map` | S |

`h1_map::disc` checks the title ID and lists maps; `campaign_maps()` needs
every level and adds `ui`, `bitmaps`, `sounds` when present.

## Custom Edition

`H1Map::version()` is `Version::Xbox` or `Version::CustomEdition`. `H1Map::open(path)` looks for resource maps beside the map; `open_ce(path, dir)` names the directory; `from_bytes(..).with_resources(ResourceMaps::..)` takes them in memory. A resource map loads on first need (`bitmaps.map` is 118 MB); a read that needs a missing one fails naming the file. Every fact here is CE-V.

A tag array `18` is non-zero for indexed `bitm`, `snd!`, `font`, `ustr` and `hmt ` tags. Those tags are external: `bitm` reads from `bitmaps.map`, the rest from `loc.map` (`Tag::resource`, `H1Map::tag_view`); a `snd!` header stays in the tag data and its permutations come from `sounds.map` (`H1Map::sound_blocks`); a bitmap image with flag `0x100` has `+0x18` as an offset in `bitmaps.map` (`H1Map::image_pixels`). On `dangercanyon` and `timberland` every tag reads.

A tag held by a resource map is found there by its path, never by the index the map stores (`H1Map::resolve`). A resource-held tag's pixels and samples are offsets into the same file its bytes came from, so another release's resource maps serve it too (`ResourceMaps::borrowed`). A local tag whose pixels or samples are an offset into its own release's resource map does not read from a borrowed one: named error. Without a `loc.map`, a text tag is the first `TextDonor`'s inline copy of the same group and path (Halo PC's `ui.map`, then the Xbox disc's); found nowhere, a named error. `H1Map::resource_report` counts where each reference resolves.

An external `snd!`'s own header has the sample rate (`+0x06`), encoding (`+0x6c`) and compression (`+0x6e`) zeroed; the `0xa4`-byte copy that starts its `sounds.map` resource has them (`H1Map::sound_resource_header`, read by `Sound::read`). Its promotion reference and pitch range block address are stale in the copy; the map's are used. **CE-V** on all 340 `dangercanyon` sounds.

Per-part layout, resource map format and counts: [reference](notes/2026-12-05-map-format-reference.md#custom-edition).

### Halo PC maps

The six Halo PC levels (`dangercanyon`, `deathisland`, `gephyrophobia`, `icefields`, `infinity`, `timberland`) read here are Custom Edition's `0x261` builds of them (build `01.00.00.0609`), like the owner's `disc/h1pc`. Their resource references are the Custom Edition ones above: 461 `bitm` (dangercanyon) in `bitmaps.map`, 340 `snd!` in `sounds.map`, 104 `font`/`ustr`/`hmt ` in `loc.map`. Their text is not inline; 101 of those 104 paths are inline in the same folder's `ui.map`, including `ui\hud\hud messages`, `hud_item_messages` and `hud_icon_messages`. A community map's indices fit this `bitmaps.map` too (all 434 of Yoyorast Island V2's).

A PC structure BSP's lightmap materials keep their vertices uncompressed and inline in the BSP region: the data reference at material `d8` (size, flags, file offset, address at `e4`) holds `b4` 56-byte rendered vertices then `c8` (0 or the vertex count) 20-byte lightmap vertices; the compressed reference at `ec` is empty. All 1,348 materials of the six levels fit that size exactly. `StructureBsp::lightmaps` packs their vectors 11:11:10 so the converter sees the Xbox's vertices ([reference](notes/2026-12-05-map-format-reference.md#render-geometry)). A PC `mod2`'s vertices and strips are in the map's model data region instead (`H1Map::pc_model_data`, [models.md](../objects/models.md)).

Retail Halo PC (2004) maps, cache version 7 (`PC_RETAIL_VERSION`), are refused by name: none is at hand to check a reader against.

| Resource | In the PC folder | Notes |
|---|---|---|
| `bitmaps.map` | 1,706 resources | one `P8Bump` image (`levels\test\infinity\bitmaps\infinity_sign_bump`), expanded through the Xbox disc's bump palette ([bitmaps.md](bitmaps.md#p8-bump-on-halo-pc)) |
| `sounds.map` | 752 resources | 41 sounds Ogg Vorbis (compression 3): 38 announcer and Chief lines with Xbox disc twins, and `plasma_cannon_overheat` |
| `loc.map` | absent | text from `ui.map` by path |

## Commands

| Command | Does |
|---|---|
| `h2 h1 info <iso\|map> [map]` | a disc: title and each map's header; a map: header, index, base, BSPs, tag counts by group |
| `h2 h1 tags <iso\|map> [map] [--group G]` | ID, group, data range, name of each tag |
| `h2 h1 bitmap <iso\|map> [map] <tag> --out DIR [--mips]` | a bitmap's images as PNGs ([bitmaps.md](bitmaps.md)) |
| `h2 import halo1 [iso] [--ce DIR]... [--data DIR] [--disc H2ISO] [--force] [--only LEVEL]...` | the import into the tag store ([asset-store.md](../asset-store.md), "Import CLI"); `h2 h1 store status\|errors` reads it |

## Checking on the disc

```sh
H1_MAP_DIR=/path/to/maps cargo xtask test --disc -p h1-map -E 'test(real_maps)'
H1_ISO=/path/to/halo1.iso cargo xtask test --disc -p h1-map -E 'test(real_disc)'
H1_CE_DIR=/path/to/h1pc cargo xtask test -p h1-map --disc -E 'test(/ce_tests/)'
```

- `real_maps_read_and_...` reads every `*.map` of a folder: header, index, base and names, then the multiplayer parts and each BSP's region, root and collision BSP (references resolve to the right groups, rings validate, every spawn is in open space with ground under it).
- `real_disc_every_map_reads` asserts the title ID, every campaign map present, exact inflated length, base `0x803a6000`, header name equals file name, scenario is a `scnr`, non-empty ASCII tag names, and for every non-UI map structure BSPs naming `sbsp` tags with regions outside the tag data.
- The three `ce_tests` open both CE maps with resource maps, walk every tag, read every `bitm` image's pixels and every `snd!` permutation's samples and mouth data, and assert non-zero counts.

## What's left

| Item | State | Where |
|---|---|---|
| header `0c` "padding length", checksum `08`, CRC32 `064` | meaning unverified | `format.rs` |
| cache type 0 and 2, size limits per type | S | `format.rs` |
| vehicle placement stride | offset follows the pattern; not checked against a map with vehicles | `scenario.rs` `VEHICLES` |
| placement game type and team bits | kept raw, not interpreted | `scenario.rs` |
| netgame kind and game type names | unverified (12 and 13 seen) | `scenario.rs` |
| material lighting scalars `28`.. | read as S, unused | `bsp.rs` |
| Xbox vertex buffer resource layout | not read | `bsp.rs` |
| fog, weather, sound palettes, detail objects, decals | count only | `bsp.rs` |
| PC retail (version 7) | refused | `reader.rs` |
