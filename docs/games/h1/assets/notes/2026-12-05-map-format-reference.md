# Halo 1 cache files: reference

Reference for [map-format](../map-format.md). Commit 6cfb99a77e.

## Header and compression

Header `0x800` bytes, uncompressed: `head` (`daeh`) at `0`, `foot` (`toof`)
at `0x7fc`. Version 5 (Xbox): everything after is one zlib stream. Version
`0x261` (CE): no compression. PC retail (version 7) is `Error::Unsupported`.

| Offset | Type | Meaning | Evidence |
|---|---|---|---|
| `000` | FourCC | `head` | V |
| `004` | u32 | cache version: 5, or `0x261` (`Version::CustomEdition`) | V, CE-V |
| `008` | u32 | decompressed length, header included | V |
| `00c` | u32 | "padding length", Xbox only; kept as `field_0c` | S: small values unrelated to any size |
| `010` | u32 | tag data offset (the tag index header) | V, CE-V |
| `014` | u32 | tag data size | V, CE-V |
| `020` | char[32] | scenario name, equals the file name | V |
| `040` | char[32] | build: `01.10.12.2276` Xbox, `01.00.00.0609` CE | V, CE-V |
| `060` | u16 | cache type: 0 campaign, 1 multiplayer, 2 UI | V for 1; 0, 2 S |
| `064` | u32 | CRC32 over BSPs, model data, tag data | S |
| `7fc` | FourCC | `foot` | V |

**Design:** the reader inflates and requires exactly `file_length - 0x800`
bytes (one more or less is an error), keeps header + body as one buffer,
ignores sector padding after the stream, and caps `file_length` at 512 MiB.
**S:** size limits by type are 278 MiB campaign, 47 MiB multiplayer, 35 MiB
UI (the cache partition each inflates into).

## Tag index header

At the tag data offset.

| Offset | Type | Meaning | Evidence |
|---|---|---|---|
| `00` | u32 | address of the tag array | V |
| `04` | u32 | scenario tag ID (tag 0, a `scnr`) | V |
| `08` | u32 | checksum | S |
| `0c` | u32 | tag count (at most 65535) | V |
| `10`, `18` | u32 | model part count, twice | V |
| `14` | u32 | vertex data address (Xbox) | V |
| `1c` | u32 | triangle data address (Xbox) | V |
| `20` | FourCC | `tags` (at `24` on CE) | V |

On Xbox the model data is inside the tag data, so `14` and `1c` are
addresses (S). On CE `14` is the file offset of the model data, `1c` the
size of its vertex data and `20` the size of all model data, so `14 + 20` is
the index header's offset (CE-V on three maps). A part's vertices are at its
offset from `14`, its strip at its offset from `14 + 1c`. The reader accepts
`tags` at `20` or `24` and keeps the earlier fields as `model_fields`
(`IndexHeader::pc_model_data`, `H1Map::pc_model_data`).

## Addresses

Xbox loads tag data at `0x803a6000` (`XBOX_METADATA_BASE`, the index
header's address) and the active BSP at the other end of the 22 MiB tag
space (S). **Design:** the reader derives `base = tag_array_address -
index_header_len` per file (`H1Map::metadata_base`); the disc test asserts
`0x803a6000` for every map (V). CE derives `0x40440000` (`CE_METADATA_BASE`,
CE-V). An address must fall inside the tag data size.

## Tag array

`tag count` entries of `0x20` bytes.

| Offset | Type | Meaning | Evidence |
|---|---|---|---|
| `00` | u32 | group (FourCC as u32: `scnr` is bytes `rncs`) | V |
| `04` | u32 | parent group or `ffffffff` | V |
| `08` | u32 | grandparent group | S |
| `0c` | u32 | tag ID: index low 16 bits, salt above | V |
| `10` | u32 | address of the path (NUL-terminated, no extension) | V |
| `14` | u32 | address of the data | V |
| `18` | u32 | external flag; padding on Xbox. CE: set on every resource-map `bitm`, `snd!`, `font`, `ustr`, `hmt ` | S, CE-V |
| `1c` | u32 | unused | S |

Groups under four characters are space-padded (`hmt `). **Design:** each
ID's index must be its array position and the scenario ID must name a tag.
A tag's data runs to the next tag's data by address, or the end of the tag
data; external tags have no range. A tag's true size is its layout's
business.

## Tag blocks and references

**V:** a block field is 12 bytes (count, address of element 0, unused); a
reference field is 16 bytes (group, path address, path length, tag ID).
`H1Map::block` returns the elements' bytes; an empty block reads nothing.

## Structure BSPs

Each BSP lives in its own file region outside the tag data and is loaded
at the end of tag space when active. The scenario's `structure bsps` block
(`5a4`, V) has `0x20`-byte elements: `00` start (file offset), `04` size,
`08` load address, `10` `sbsp` reference. V: the first region starts at
`0x800`. `H1Map::structure_bsps` checks the references and bounds;
`bsp_bytes` returns a region; `structure_bsp` returns it as a `Space` with
its root struct. The tag array's `sbsp` data address is 0.

Region header (`0x18` bytes, V): `00` root struct address (relative to the
BSP address, not the tag base), `04` and `0c` count and address of the
rendered and lightmap vertex-buffer resource arrays (counts V, meaning S),
`14` `sbsp`.

### `sbsp` root (`0x288` bytes)

Strides come from block spacing; V means both maps agree.

| Offset | Field | Element | Evidence |
|---|---|---|---|
| `000` | lightmap bitmap (`bitm`) | | V |
| `010`, `014` | vehicle floor and ceiling (`f32`, 0 none); the converter writes them to Halo 2's `sbsp+0x1c`, `+0x20` | | E: the vehicle update `0x39a7a..0x39b1b` reads them through `0x39be58` ([physics.md](../../physics.md)) |
| `0a4` | collision materials | `0x14`: shader reference + 4 | V |
| `0b0` | collision BSP | `0x60` | V |
| `0bc` | render BSP nodes | 6 | V |
| `0c8` | world bounds, (min, max) per axis | | V: every spawn inside |
| `0e0` | leaves | `0x10` | V |
| `0ec` | leaf surfaces | 8 | V |
| `0f8` | surfaces (three u16 indices) | 6 | V |
| `104` | lightmaps | `0x20` | V (count) |
| `134` | clusters | `0x68` | V (count) |
| `140` | cluster data (data reference) | | V (shape) |
| `154` | cluster portals | | V (count) |
| `178`, `184`, `190` | fog planes, regions, palette | | count only |
| `1b4` | weather palette | | count only |
| `1e4` | pathfinding surfaces | 1 | V |
| `1fc`, `208` | background sound, sound environment palettes | | count only |
| `214` | sound PAS data | | shape only |
| `24c`, `258` | detail objects, runtime decals | | count only |

### Render geometry

`StructureBsp::lightmaps`, `render_surfaces`. V: the materials' surface runs
tile the surfaces in order, every index is below its material's vertex
count, every vertex is inside the world bounds, every packed normal is unit
(+-0.02), lightmap coordinates are in [0, 1].

- Render surface (`sbsp+f8`, 6 bytes): three u16 vertex indices into the owning material.
- Lightmap (`sbsp+104`, `0x20`): `00` i16 image index in the lightmap bitmap (`-1`: none, and its materials have no lightmap vertices), `14` materials block.

Material (`0x100`):

| Offset | Field | Evidence |
|---|---|---|
| `00` | shader reference (`senv`, `sgla`, ...) | V |
| `14`, `18` | i32 first render surface, count | V |
| `28`.. | ambient colour, distant lights, reflection tint, shadow vector and colour | S: not used |
| `b0`, `b4` | u16 vertex type (1), u32 vertex count | V (count) |
| `c0` | address of the vertex buffer resource (12 bytes) in the first array | V |
| `c4`, `c8` | u16 lightmap vertex type (3), u32 count (= vertex count; `0` on an unlit PC material) | V |
| `d4` | address of the lightmap vertex buffer resource, second array | V |
| `d8` | data reference (size, flags, file offset, address `e4`) to the uncompressed vertices: `56 x b4` plus `20 x c8`. Empty on the Xbox; Halo PC's and CE's only vertices | V: PC |
| `ec` | data reference to the compressed vertices: `32 x count`, plus `8 x count` when lit. Empty on Halo PC | V |

The two header arrays hold one 12-byte resource per material (`0x41` on
beavercreek, 65 materials; the resource layout is not read). Rendered
vertex (32 bytes): position 3 x f32; normal, binormal, tangent (u32 packed
signed 11:11:10, x bits 0-10, y 11-21, z 22-31); texture coordinate 2 x f32.
Lightmap vertex (8 bytes): packed incident direction, coordinate 2 x i16
over 32767. All rendered vertices come first, then all lightmap vertices.

Uncompressed (Halo PC, CE; `d8`): rendered vertex (56 bytes) position,
normal, binormal, tangent (3 x f32 each), texture coordinate 2 x f32;
lightmap vertex (20 bytes) incident direction 3 x f32, coordinate 2 x f32.
Same order: all rendered, then all lightmap vertices. The data is inline in
the BSP region (address inside it), not in the map's model data region;
the region header's two vertex blocks are zero. `StructureBsp::lightmaps`
packs each vector 11:11:10 (`bsp::pack_normal`, components clamped to
[-1, 1] and rounded) and keeps the float coordinates. V on the six Halo PC
levels (build 609): all 1,348 materials have `d8` size exactly
`56 x b4 + 20 x c8` with `c8` 0 or `b4` and `ec` empty; on dangercanyon and icefields, normals unit to
1e-7; some binormals and tangents are zero vectors; incident directions are
not unit (up to 0.47 short); lightmap coordinates in [0.002, 0.997].

### Collision BSP (`0x60`)

Eight blocks `{count, address, unused}`:

| Block | Element | Layout | Evidence |
|---|---|---|---|
| `00` 3D nodes | 12 | i32 plane, back, front. Child: `-1` solid, bit 31 a leaf, else a node | V: every spawn (raised 0.3 m) reaches a leaf under "front when `n.p - d >= 0`" with solid within 1 m below; swapped children make all 133 spawns solid |
| `10` planes | 16 | `nx, ny, nz, d` | V: unit normals |
| `20` leaves | 8 | u16 flags, u16 2D reference count, i32 first reference | V |
| `30` 2D references | 8 | i32 plane (bit 31 flips), i32 node (bit 31: surface) | V |
| `40` 2D nodes | 20 | `a, b, d`, i32 back, front (bit 31: surface) | V |
| `50` surfaces | 12 | i32 plane (bit 31 flips), i32 first edge, u8 flags, i8 breakable, u16 material | V |
| `60` edges | 24 | start, end vertex, forward, reverse edge, left, right surface (i32, `-1` none) | V |
| `70` vertices | 16 | `x, y, z`, i32 first edge | V |

Ring rule (as [collision.md](../../../../formats/tags/collision.md)): from a
surface's first edge, an edge whose right surface is this one gives its end
vertex and continues at its reverse edge; otherwise its start vertex and
forward edge, until the first edge returns. V on both maps: every ring
closes and every vertex is within 1 cm of the surface's flipped plane,
which confirms the plane, flip, surface, edge and vertex layouts together
(`CollisionBsp::validate`). It is Halo 2's layout with every index widened
to i32.

**The converted collision answers as Halo 1's** (V,
`crates/games/h1-convert/tests/collision_engine.rs`). All 81 collision BSPs of
the 19 multiplayer maps and 10 campaign levels, converted
(`h1_convert::collision`) and read back with `Bsp::decode_structure`, match
Halo 1's own BSP on the engine's queries ([collision.md](../../../../formats/tags/collision.md),
"What the engine does with a BSP"): 1,620,000 random point lookups and
3,710,774 rays (every surface centroid and edge midpoint, straight down onto
every floor, random) agree on leaf, hit fraction, plane, surface and every
solid entry.

Halo 1's data also follows Halo 2's rules: every surface
reached through a 2D reference is found at its centroid by Halo 2's
projection and tie rule (2,413,786 of 2,413,786), leaf flag bit 0 is set
exactly on leaves reaching a two-sided surface, surface flag bits 0 to 3
match Halo 2's, and no ring exceeds 8 vertices. Rays that enter solid with
no surface are 0.30 % on Halo 1 and 0.16 % on retail Halo 2. The converted
MOPP code returns each surface to a 1 cm sphere at its centroid and every
corner (5,231,511 queries, no miss).

## Scenario: multiplayer parts

`H1Map::multiplayer` (`scenario.rs`).

| Offset | Block | Element | Evidence |
|---|---|---|---|
| `030` | skies | `0x10` | V |
| `210`, `21c` | scenery placements, palette | `0x48`, `0x30` | V |
| `240`, `24c` | vehicle placements, palette | `0x78`, `0x30` | S: neither checked map has vehicles; follows the pattern `2dc`/`2e8` confirm |
| `354` | player starting locations | `0x34` | V |
| `378` | netgame flags | `0x94` | V |
| `384` | netgame equipment | `0x90` | V |
| `390` | starting equipment | `0xcc` | V |
| `3a8`, `3b4` | decals, decal palette | `0x10` | V |

- Starting location (`0x34`): position `00`, facing `0c` (radians), u16 team `10`, u16 BSP `12`, four u16 game types `14`..`1a`. V: inside BSP bounds, facing within +-pi, game types 12 and 13.
- Netgame flag (`0x94`): position `00`, facing `0c`, u16 kind `10`, u16 team (teleporter channel) `12`, `itmc` reference `14` (null). Kinds 0 CTF flag, 1 CTF vehicle, 2 oddball, 3 race track, 4 race vehicle, 5 Vegas bank, 6 teleport from, 7 teleport to, 8 hill flag (names unverified). V: kinds 0..=8, teleporter pairs share a channel.
- Netgame equipment (`0x90`): u32 flags `00`, four u16 game types `04`, u16 team `0c`, u16 respawn seconds `0e`, position `40`, facing `4c`, `itmc` reference `50`. V.
- Game types (u16): 0 none, 1 CTF, 2 slayer, 3 oddball, 4 king of the hill, 5 race, 12 all, 13 all except CTF, 14 all except race and CTF (S; 12 and 13 seen).
- `itmc`: permutations block at `00` (`0x54` each: weight f32 at `20`, `weap`/`eqip` reference at `24`), u16 default respawn seconds at `0c`. V.

## Custom Edition

`H1Map::version()` is `Version::Xbox` or `Version::CustomEdition`.
`H1Map::open(path)` looks for resource maps beside the map; `open_ce(path,
dir)` names the directory; `from_bytes(..).with_resources(ResourceMaps::..)`
takes them in memory. A resource map loads on first need (`bitmaps.map` is
118 MB); a read that needs a missing one fails naming the file. Every fact
below is CE-V.

| Part | Custom Edition |
|---|---|
| Body | not compressed |
| Layout | header, structure BSPs, model vertex and index data, tag data |
| Tag data base | `0x40440000`; index header `0x28` bytes (`tags` at `24`) |
| Tag array `18` | non-zero for indexed `bitm`, `snd!`, `font`, `ustr`, `hmt ` |
| `bitm`, `font`, `ustr`, `hmt ` | entirely external: `14` is the resource's table index (`Tag::resource`), in `bitmaps.map` for `bitm`, `loc.map` for the rest; the resource name is the tag name; block addresses are offsets from the resource start (`H1Map::tag_view`, `tag_data`) |
| `snd!` | header (`0xa4` bytes) in the tag data with block address 0; pitch ranges, permutations and mouth data in the `sounds.map` resource of the tag's name, after a copy of the header, addressed from the end of that copy (`H1Map::sound_blocks`) |
| Bitmap pixels | an image with flag `0x100` (`FLAG_EXTERNAL`) has `+0x18` as an offset in `bitmaps.map` (`H1Map::image_pixels`) |
| Sound samples | a data reference with flags bit 0 has `+8` as an offset in `sounds.map` |

A resource map has a `0x10`-byte header (type, name block offset, table
offset, count; type 1 `bitmaps.map`, 2 `sounds.map`, 3 `loc.map`) and
`0xc`-byte entries (name offset, size, file offset), all inside the file.
`bitmaps.map` and `sounds.map` hold two resources per tag: the data
(`<name>__pixels` or `<name>__permutations`) then the structure (`<name>`).
A `bitm` resource is the `0x6c` header, the sequences, then the images
(`0xdc` bytes for a one-image bitmap).

On `dangercanyon` and `timberland` every tag reads, every `bitm` image is
external and every permutation is flagged external (`dangercanyon`: 461
`bitm`, 340 `snd!` with 981 permutations, 104 text tags). The `ustr` and
`hmt ` readers in `h1-assets` read CE text through `tag_view`.
