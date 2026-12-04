# Halo 1 cache files: Xbox (version 5) and Custom Edition (`0x261`)

This describes the reader in `crates/tools/h1map`, step 1 of the campaigns work
([campaign.md](../campaign/campaign.md)): Halo: Combat Evolved's Xbox maps,
read so they can later be converted into Halo 2 v8 maps
([map-format.md](../../../formats/map/map-format.md)). It is not an on-disk
Rust struct ABI.

It reads Halo Custom Edition (PC) maps too; where they differ the page says
so, and [Custom Edition](#custom-edition) collects the differences.
All integers are little-endian. Offsets are hexadecimal. Unless a section
says otherwise, they are offsets into the **decompressed** file: the
`0x800`-byte header followed by the inflated body.

Evidence labels, as in map-format.md:

- **V - verified-on-disc:** checked against the owner's retail Halo 1 maps
  by the ignored tests `real_maps_read_and_their_multiplayer_parts_and_collision_check_out`
  (maps as stored, from `$H1_MAP_DIR`) and `real_disc_every_map_reads` (the
  whole disc, `$H1_ISO`).
- **S - unverified:** the reader relies on this, but it is not
  checked on the disc.
- **Design:** an implementation choice, not a format fact.
- **CE-V:** checked against the owner's Custom Edition maps (`dangercanyon`,
  `timberland`, version `0x261`) and their `bitmaps.map`, `sounds.map` and
  `loc.map`, by the ignored tests in `ce_tests.rs` (`$H1_CE_DIR`).

**Status:** Built. The multiplayer parts and the collision BSP are checked
on two retail maps (`beavercreek`, `carousel`, by
`real_maps_read_and_their_multiplayer_parts_and_collision_check_out`). The
whole disc (24 maps, [bitmaps.md](bitmaps.md)) is read by
`real_disc_every_map_reads`, and the converter ([multiplayer.md](../multiplayer/multiplayer.md))
reads all 13 multiplayer maps. What those confirm is marked V; the rest
stays S.

No map bytes, tag dumps, tag-name lists or extracted assets are included
here or in tests. The tests build invented maps and discs in memory
(`h1map::testing`).

Model and animation tag layouts (`mode`, `antr`) are in
[models.md](../objects/models.md), checked on real maps.
Bitmap tags (`bitm`) and where their pixels are in the file are in
[bitmaps.md](bitmaps.md), checked on every map of the disc.

## Header and compression

**S:** the header is `0x800` bytes and is stored uncompressed. `head`
(bytes `daeh`) at `0`, `foot` (bytes `toof`) at `0x7fc`. For cache version 5
(Xbox) everything after the header is one zlib stream. **CE-V:** a Custom
Edition map (version `0x261`) has no zlib stream: the file is the header
and the body, `file_length` bytes in all. PC retail maps (version 7) are
refused (`Error::Unsupported`).

| Offset | Type | Meaning | Evidence |
|---|---|---|---|
| `000` | FourCC | `head` | V |
| `004` | u32 | Cache version: 5 (Xbox), `0x261` (Custom Edition, `Version::CustomEdition`) | V, CE-V |
| `008` | u32 | Decompressed file length, header included | V: both maps inflate to exactly this less `0x800` |
| `00c` | u32 | "Padding length", Xbox only; kept as `field_0c` | S, meaning unverified: small values (`0x12d`, `0x336`) unrelated to the stored or inflated size |
| `010` | u32 | Tag data offset in the decompressed file (the tag index header) | V, CE-V |
| `014` | u32 | Tag data size | V, CE-V |
| `020` | char[32] | Scenario (map) name, NUL-terminated | V: equals the file name |
| `040` | char[32] | Build, `01.10.12.2276` on Xbox, `01.00.00.0609` on Custom Edition | V, CE-V |
| `060` | u16 | Cache type: 0 campaign, 1 multiplayer, 2 UI | V for 1 (multiplayer); 0 and 2 S |
| `064` | u32 | CRC32 over BSPs, model data and tag data | S |
| `7fc` | FourCC | `foot` | V |

**Design:** the reader inflates the stream and requires exactly
`file_length - 0x800` bytes out of it (one byte more or less is an error),
then keeps header + body as one buffer, so header offsets work unchanged.
Bytes after the end of the zlib stream (sector padding) are ignored.
**V:** `file_length` counts the header. The two maps as stored end exactly
at the end of the zlib stream (no padding after it). `0x0c` is still open.

**S:** size limits by type: campaign 278 MiB, multiplayer 47 MiB, UI 35 MiB
(the disk cache partition each one is inflated into). The reader caps
`file_length` at 512 MiB (Design).

## Tag index header

At the header's tag data offset.

| Offset | Type | Meaning | Evidence |
|---|---|---|---|
| `00` | u32 | Address of the tag array | V |
| `04` | u32 | Scenario tag ID | V: tag 0, a `scnr` |
| `08` | u32 | Checksum | S |
| `0c` | u32 | Tag count (at most 65535) | V |
| `10` | u32 | Model part count | S (equals `18` on both maps) |
| `14` | u32 | Vertex data **address** (Xbox) | V: an address inside the tag data |
| `18` | u32 | Model part count, repeated | V: equals `10` |
| `1c` | u32 | Triangle (index) data **address** (Xbox) | V: an address inside the tag data |
| `20` | FourCC | `tags` | V (never at `24` on Xbox) |

**S:** on Xbox the model data is inside the tag data, so `14` and `1c` are
addresses. **CE-V:** on Custom Edition `14` is the file offset of the model
data (before the tag data), `1c` the size in bytes of its vertex data, and
`20` the size of the whole model data, so `14 + 20` is the tag index
header's offset (checked on infinity, timberland and dangercanyon). Each
part's vertices are at its offset in the vertex data (from `14`) and its
strip at its offset in the index data (from `14 + 1c`). `tags` is at `24`.
The reader accepts `tags` at `20` or `24` and keeps the fields before it as
`model_fields` (`IndexHeader::pc_model_data`, `H1Map::pc_model_data`).

## Addresses

**S:** the Xbox engine loads tag data at `0x803a6000`
(`XBOX_METADATA_BASE`): that address is the tag index header. So a tag
data address `a` is at file offset `tag_data_offset + (a - base)`, and must
fall inside the tag data size. The active BSP is loaded at the other end of
the 22 MiB tag space.

**Design:** the reader does not assume the base. The tag array directly
follows the index header, so it derives
`base = tag_array_address - index_header_len` from each file
(`H1Map::metadata_base`). The disc check asserts that this equals
`0x803a6000` for every map. **V** on both maps. **CE-V:** a Custom Edition
map loads its tag data at `0x40440000` (`CE_METADATA_BASE`), the same
derivation.

## Tag array

`tag count` entries of `0x20` bytes at the tag array address.

| Offset | Type | Meaning | Evidence |
|---|---|---|---|
| `00` | u32 | Group (FourCC as a u32: `scnr` is the bytes `rncs`) | V |
| `04` | u32 | Parent group, or `ffffffff` | V |
| `08` | u32 | Grandparent group, or `ffffffff` | S |
| `0c` | u32 | Tag ID: array index in the low 16 bits, salt above | V |
| `10` | u32 | Address of the tag path (NUL-terminated, no extension) | V |
| `14` | u32 | Address of the tag's data | V |
| `18` | u32 | External (indexed) flag; padding on Xbox (no resource maps). **CE-V:** set on every `bitm`, `snd!`, `font`, `ustr` and `hmt ` tag that is in a resource map, see [Custom Edition](#custom-edition) | S, CE-V |
| `1c` | u32 | Unused | S |

Group codes shorter than four characters are space-padded (`hmt `).

**Design:** the reader requires each ID's index to be its position in the
array, and the scenario ID to name a tag. A tag's data range runs from its
address to the next tag's data (by address), or to the end of the tag data;
external tags and addresses outside the tag data have no range. The real
size of a tag is its layout's business, which the converter will know.

## Tag blocks and references

**V:** a tag block field is 12 bytes: count, address of element 0, unused.
A tag reference field is 16 bytes: group, path address, path length, tag
ID. `H1Map::block` turns a block and an element size into the elements'
bytes; an empty block reads nothing, whatever its address.

## Structure BSPs

**S:** each BSP lives in its own region of the file, outside the tag data,
and is loaded at the end of tag space when it becomes active. The scenario's
`structure bsps` block holds, per BSP: BSP start (file offset), BSP size,
BSP address (where the region is loaded), and a reference to the `sbsp`
tag.

| Where | Value | Evidence |
|---|---|---|
| Scenario tag | `structure bsps` block at `5a4` | V |
| Element | `0x20` bytes: `00` start, `04` size, `08` address, `0c` unused, `10` `sbsp` reference | V: the region starts at file offset `0x800`, straight after the header, and the reference names the map's `sbsp` |

`H1Map::structure_bsps` reads them, checks each reference names an `sbsp`
tag and each region lies inside the file, and `H1Map::bsp_bytes` returns a
region. Reading inside a BSP region (its header, and addresses relative to
the BSP address) is left to the converter.

### The BSP region

**V** (both maps): the region opens with a `0x18`-byte header. Addresses
inside a region are relative to the BSP address from the scenario (the
region is loaded there), not to the tag data base.

| Offset | Type | Meaning | Evidence |
|---|---|---|---|
| `00` | u32 | Address of the `sbsp` root struct, inside the region | V |
| `04` | u32, u32 | Count and address: rendered lightmap vertex data | V for count = the second pair's count; meaning S |
| `0c` | u32, u32 | Count and address, the same count again | V for the count; meaning S |
| `14` | FourCC | `sbsp` | V |

`H1Map::structure_bsp` returns the region as a `Space` (bytes at an
address) with its root struct. The tag array's `sbsp` entry has data
address 0; its data lives only in the region.

### `sbsp` root (`0x288` bytes)

Strides were read from the spacing of consecutive blocks (count × stride
equals the gap to the next block); "V" here means both maps agree.

| Offset | Field | Element | Evidence |
|---|---|---|---|
| `000` | Lightmap bitmap reference (`bitm`) | | V: resolves to a `bitm` |
| `0a4` | Collision materials | `0x14`: a shader reference, then 4 bytes | V: every reference names a shader (`shdr` child) |
| `0b0` | Collision BSP (one element on both maps) | `0x60` | V |
| `0bc` | Render BSP nodes | 6 | V (stride) |
| `0c8` | World bounds: x, y, z as (min, max) pairs | | V: every spawn point lies inside |
| `0e0` | Leaves | `0x10` | V (stride) |
| `0ec` | Leaf surfaces | 8 | V (stride) |
| `0f8` | Surfaces (three u16 vertex indices) | 6 | V (stride) |
| `104` | Lightmaps (one per lightmap page) | | V (count) |
| `134` | Clusters | | V (count) |
| `140` | Cluster data (data reference, 20 bytes) | | V (shape) |
| `154` | Cluster portals | | V (count) |
| `178`, `184`, `190` | Fog planes, fog regions, fog palette | | count only |
| `1b4` | Weather palette | | count only |
| `1e4` | Pathfinding surfaces | 1 | V (stride) |
| `1fc`, `208` | Background sound and sound environment palettes | | count only |
| `214` | Sound PAS data (data reference) | | shape only |
| `24c`, `258` | Detail objects, runtime decals | | count only |

### Render geometry

Read by `StructureBsp::lightmaps` and `render_surfaces`. **V** on both
maps: the materials' surface runs tile the render surfaces in order, every
index is below its material's vertex count, every vertex is inside the world
bounds, every packed normal is unit length (±0.02), and lightmap texture
coordinates are in [0, 1].

Render surface (`sbsp+f8`, 6 bytes): three `u16` vertex indices into the
material that owns the surface.

Lightmap (`sbsp+104`, `0x20` bytes): `i16` image index in the lightmap
bitmap at `00` (`-1`: no lightmap; its materials have no lightmap
vertices), materials block at `14`.

Material (`0x100` bytes):

| Offset | Field | Evidence |
|---|---|---|
| `00` | Shader reference (a `shdr` child: `senv`, `sgla`, ...) | V |
| `14`, `18` | `i32` first render surface, surface count | V: tiling |
| `28`.. | Ambient colour, distant lights, reflection tint, shadow vector and colour (Halo 1 lighting scalars) | S: values look like colours and unit directions; not used yet |
| `b0`, `b4` | `u16` rendered vertex type (1), `u32` vertex count | V for the count |
| `c0` | Address of the material's Xbox vertex buffer resource (12 bytes) in the region header's first array | V: in the array |
| `c4`, `c8` | `u16` lightmap vertex type (3), `u32` count (= vertex count) | V |
| `d4` | Address of the lightmap vertex buffer resource, in the second array | V |
| `ec` | Data reference (size, flags, file offset, address, unused) to the compressed vertices | V: size is `32 × count`, plus `8 × count` when lit |

The region header's two arrays (`04`, `0c`) hold one 12-byte Xbox vertex
buffer resource per material, `0x41` of them on beavercreek, matching its
65 materials (V for the count; the resource layout isn't read).

Compressed rendered vertex (32 bytes): position (3 × `f32`), normal,
binormal, tangent (each a `u32` packed signed 11:11:10: x in bits 0–10, y
11–21, z 22–31, each over its field's largest magnitude), texture
coordinate (2 × `f32`). Compressed lightmap vertex (8 bytes): packed
incident direction, lightmap coordinate (2 × `i16` over 32767). All rendered
vertices come first, then all lightmap vertices.

### Collision BSP (`0x60`)

Eight blocks, `{count, address, unused}` each:

| Block | Element | Layout | Evidence |
|---|---|---|---|
| `00` 3D nodes | 12 | `i32 plane`, `i32 back`, `i32 front`. Child: `-1` solid, bit 31 a leaf (low 31 bits), else a node | V: every spawn point (raised 0.3 m) walks to a leaf with the rule "front when `n.p - d >= 0`", and solid lies within 1 m below every one; with the children swapped all 133 spawn points are solid |
| `10` planes | 16 | `nx, ny, nz, d`, `n.p - d = 0` | V: unit normals |
| `20` leaves | 8 | `u16 flags`, `u16 2D reference count`, `i32 first 2D reference` | V: ranges in bounds |
| `30` 2D references | 8 | `i32 plane` (bit 31 flips it), `i32 node` (bit 31: a surface) | V: indices in range |
| `40` 2D nodes | 20 | `a, b, d`, `i32 back`, `i32 front` (bit 31: a surface) | V: indices in range |
| `50` surfaces | 12 | `i32 plane` (bit 31 flips), `i32 first edge`, `u8 flags`, `i8 breakable surface`, `u16 material` | V: below |
| `60` edges | 24 | `start vertex, end vertex, forward edge, reverse edge, left surface, right surface` (`i32`, `-1` none) | V: below |
| `70` vertices | 16 | `x, y, z`, `i32 first edge` | V |

Ring rule, the same as Halo 2's object collision ([collision.md](../../../formats/tags/collision.md)):
from a surface's first edge, an edge whose right surface is this surface
gives its end vertex and continues at its reverse edge; otherwise its start
vertex and its forward edge, until the first edge comes round. **V:** on
both maps every ring closes and every ring vertex lies within 1 cm of its
surface's (flip-applied) plane. That one check confirms the plane, flip,
surface, edge and vertex layouts together. `CollisionBsp::validate` runs it.

**The converted collision answers as Halo 1's (V,
`crates/tools/h1convert/tests/collision_engine.rs`).** All 81 collision BSPs of
the nineteen multiplayer maps and ten campaign levels, converted
(`h1convert::collision`), encoded as a structure BSP holds them and read
back with `Bsp::decode_structure`, give the same answer as Halo 1's own
BSP to the engine's queries ([collision.md](../../../formats/tags/collision.md), "What the
engine does with a BSP"): the leaf or solid holding 1,620,000 random
points, and the vector test's outcome (hit fraction, plane, surface,
leaf, and every solid entry with no surface) on 3,710,774 rays: into
every surface at its centroid and at each edge midpoint (seams),
straight down onto every floor, and random ones. No disagreement.

Halo 1's data also follows the Halo 2 engine's rules, which the
conversion relies on (V, same test): every surface reached through a
leaf's 2D reference is found again at its centroid with Halo 2's
projection table and tie rule (2,413,786 of 2,413,786); every reference
lies on its leaf's path on the side its flip bit says (the volume
query's match); leaf flag bit 0 is set exactly on leaves reaching a
two-sided surface (none differ); surface flags use bits 0 to 3 as Halo 2
does (two-sided, invisible (Halo 2's skip-with-query-bit-3), climbable,
breakable); no ring has more than 8 vertices. Rays that enter solid with
no surface found (the engine's fall-through) are 0.30 % on Halo 1's data
and 0.16 % on retail Halo 2's, the same edge cases on both encodings.
The converted structure's MOPP code returns each surface to a 1 cm
sphere at its centroid and at every corner (5,231,511 queries, no miss).
So structure collision is not where a converted level's player falls
through or jitters.

The Halo 1 layout is Halo 2's with every index widened to `i32` (Halo 2
packs 3D children into 24 bits and the rest into `u16`, with bit 15 for the
flags Halo 1 keeps in bit 31).

## Scenario: multiplayer parts

Read by `H1Map::multiplayer`. Stride evidence as for the `sbsp` root.

| Offset | Block | Element | Evidence |
|---|---|---|---|
| `030` | Skies: a `sky ` reference each | `0x10` | V |
| `210`, `21c` | Scenery placements, palette | `0x48`, `0x30` | V (stride) |
| `240`, `24c` | Vehicle placements, palette | `0x78`, `0x30` | S: neither map has vehicles; the offsets follow the placement/palette pattern, which `2dc`/`2e8` (sound scenery, `0x28`) confirm |
| `354` | Player starting locations | `0x34` | V |
| `378` | Netgame flags | `0x94` | V |
| `384` | Netgame equipment | `0x90` | V |
| `390` | Starting equipment | `0xcc` | V (stride) |
| `3a8`, `3b4` | Decals, decal palette | `0x10`, `0x10` | V (stride) |

Player starting location (`0x34`): position `00`, facing `0c` (radians),
`u16` team `10`, `u16` BSP `12`, four `u16` game types `14`..`1a`, padding.
V: positions inside the BSP's bounds, facing in ±π, game types 12 and 13.

Netgame flag (`0x94`): position `00`, facing `0c`, `u16` kind `10`, `u16`
team (teleporter channel for teleporters) `12`, weapon group `itmc`
reference `14` (null on both maps), padding. Kinds (names unverified): 0 CTF flag, 1 CTF
vehicle, 2 oddball, 3 race track, 4 race vehicle, 5 Vegas bank, 6 teleport
from, 7 teleport to, 8 hill flag. V: every kind on both maps is in 0..=8 and
teleporter pairs share a channel. The values are what the maps hold.

Netgame equipment (`0x90`): `u32` flags `00`, four `u16` game types `04`,
`u16` team `0c`, `u16` respawn seconds `0e`, padding to `40`, position
`40`, facing `4c`, item collection reference `50`, padding. V: every
reference names an `itmc`, every spawn sits in the map.

Game types (`u16`): 0 none, 1 CTF, 2 slayer, 3 oddball, 4 king of the hill,
5 race, 12 all, 13 all except CTF, 14 all except race and CTF (S: names
unverified; 12 and 13 seen).

Item collection (`itmc`): permutations block at `00` (`0x54` each: weight
`f32` at `20`, item reference at `24`, a `weap` or `eqip`), `u16` default
respawn seconds at `0c`. V.

## The disc

| Fact | Evidence |
|---|---|
| `default.xbe`'s certificate title ID is `4D530004` | S |
| Maps are files directly under `\maps\`, named `<scenario>.map` | S |
| Campaign levels: a10, a30, a50, b30, b40, c10, c20, c40, d20, d40 | S |
| `ui.map` holds the menus; Xbox has no `bitmaps.map`/`sounds.map` (Custom Edition has, see [Custom Edition](#custom-edition)) | S |

`h1map::disc` checks the title ID and lists the maps. `campaign_maps()`
needs every level and adds `ui`, `bitmaps` and `sounds` when present.

## Custom Edition

`H1Map` reads both builds through one type: `H1Map::version()` is
`Version::Xbox` or `Version::CustomEdition`. `H1Map::open(path)` reads a map
and looks for its resource maps beside it; `H1Map::open_ce(path, dir)` names
the directory, and `from_bytes(..).with_resources(ResourceMaps::..)` takes
them in memory. A resource map is read the first time something needs it
(`bitmaps.map` is 118 MB). Without one, a read that needs it fails with
the file's name. Each fact below is **CE-V**.

| Part | Custom Edition |
|---|---|
| Body | Not compressed (Header and compression) |
| Layout | Header, structure BSPs, model vertex and index data, tag data (index header at the tag data offset) |
| Tag data base | `0x40440000`; the index header is `0x28` bytes (`tags` at `24`) |
| Tag array `18` | Non-zero for `bitm`, `snd!`, `font`, `ustr`, `hmt ` tags that are indexed |
| `bitm`, `font`, `ustr`, `hmt ` | Entirely external: `14` is the table index of the resource (`Tag::resource`), in `bitmaps.map` for `bitm` and `loc.map` for the rest; the resource's name is the tag's name. The bytes are the tag's data with block addresses as offsets from the start of the resource (`H1Map::tag_view`, `tag_data`) |
| `snd!` | The header (`0xa4` bytes) is in the tag data with a block address of 0; the pitch ranges, permutations and mouth data are in the resource of `sounds.map` named like the tag, after a copy of the header, and block addresses are offsets from the end of that copy (`H1Map::sound_blocks`) |
| Bitmap pixels | An image with flag `0x100` (`FLAG_EXTERNAL`) has `+0x18` as an offset in `bitmaps.map` (`H1Map::image_pixels`) |
| Sound samples | A data reference with flags bit 0 has `+8` as an offset in `sounds.map` |

A resource map has a `0x10`-byte header (type, name block offset,
resource table offset, resource count) and a table of `0xc`-byte entries
(name offset in the name block, size, file offset). The type is 1
(`bitmaps.map`), 2 (`sounds.map`) or 3 (`loc.map`). Every resource's bytes
are inside the file.

`bitmaps.map` and `sounds.map` hold two resources per tag: first the data
(`<name>__pixels` or `<name>__permutations`), then the tag's structure
(`<name>`). A `bitm` resource is the `0x6c`-byte header, the sequences, then
the image elements, `0xdc` bytes for a one-image bitmap.

Read on `dangercanyon` and `timberland` (the PC-exclusive maps): every tag
is read (the structure BSPs through the scenario), every `bitm` image is
external, every permutation is flagged external. On `dangercanyon`: 461
`bitm` tags, 340 `snd!` tags with 981 permutations and 104 text tags. The resource name of every indexed tag equals its tag name.

The `ustr` and `hmt ` readers in `h1-assets` read a CE text tag through
`tag_view`: block and data addresses are offsets in the tag's `loc.map`
resource. Their ignored test reads every `ustr`, `hmt ` and `font` of both
maps.

## Commands

- `h2 h1 info <iso|map> [map]`: with a disc and no map, the title and each
  map's (uncompressed) header; with a map, its header, tag index, base,
  structure BSPs and tag counts by group.
- `h2 h1 tags <iso|map> [map] [--group G]`: ID, group, data range and name
  of every tag (or one group's).
- `h2 h1 bitmap <iso|map> [map] <tag> --out DIR [--mips]`: one bitmap's
  images as PNGs ([bitmaps.md](bitmaps.md)).
- `h2 h1 convert <iso|map> [map] --out DIR [--sandbox h2|h1] [--base MAP]
  [--disc halo2.iso] [--dry-run] [--force]`: converts a multiplayer map onto
  a Halo 2 base map (`crates/tools/h1convert`;
  [multiplayer.md](../multiplayer/multiplayer.md)).
- `h2 import halo1 [iso] [--ce DIR]... [--data DIR] [--disc H2ISO] [--force]
  [--only LEVEL]...`: imports the disc's maps and the Custom Edition maps in
  `--ce` into the tag store, assets first, then objects, then each level
  ([asset-store.md](../asset-store.md), "Import CLI"). `h2 h1 store
  status|errors` reads what it wrote. With `--maps` and
  `--copy-source` it checks the title and every campaign map's header, then
  copies the maps as stored (still compressed) into
  `<data>/campaigns/halo1/source/` and writes `manifest.txt` there:
  `<sha256>  <size>  <name>` per file. `--data` defaults to
  `~/Library/Application Support/h2recomp/data` and the disc to `disc/halo1.iso`.

## Verifying on the disc

```
H1_CE_DIR=/path/to/halo1-ce/maps cargo xtask test -p h1map --disc -E 'test(/ce_tests/)'
```

`H1_CE_DIR` holds the Custom Edition maps; the three ignored `ce_tests`
open `dangercanyon.map` and `timberland.map` with their resource maps, walk
every tag, read every `bitm` image's pixels and every `snd!` permutation's
samples and mouth data, and assert the counts are non-zero. The Xbox checks:

```
H1_MAP_DIR=/path/to/maps cargo test -p h1map --release -- --ignored real_maps --nocapture
H1_ISO=/path/to/halo1.iso cargo test -p h1map --release -- --ignored real_disc --nocapture
```

`real_maps_read_and_their_multiplayer_parts_and_collision_check_out` reads
every `*.map` in a folder (as stored on the disc), checks the header, index,
base and names as below, then reads the multiplayer parts and each BSP's
region, root and collision BSP: references resolve to the right groups, the
collision BSP validates (rings on planes), and every spawn point is in open
space with ground under it. Run it on the two multiplayer maps; it passes.

`real_disc_every_map_reads` opens every map on the disc and asserts: the
title ID; every campaign map present; each map inflates to exactly the
header's length; the derived base is `0x803a6000`; the header name matches
the file name; the scenario tag is a `scnr`; every tag name is non-empty
ASCII; every non-UI map has structure BSPs, each naming an `sbsp` tag, with
its region outside the tag data. It prints each map's header fields, base,
tag count, index header length, model fields and BSPs, from which this
page's table rows can be marked V.
