# Halo 2 Vista and MCC tag layouts (`vista-mcc-tags`)

Status: Partly built. The table, the Vista/MCC schemas, element and whole-tag conversion, Vista raw-resource conversion, reading a map into tag trees and laying tags out as a map are built and checked on the owner's Vista maps; the MCC edits are not verified, MCC raw resources are refused, and no laid-out map has been loaded by a Vista/MCC engine.
Code: `crates/formats/vista-mcc-tags/src/lib.rs` (`schema`, `Table`, `convert_element`, `revert_element`), `crates/formats/vista-mcc-tags/src/source.rs` (`VistaMccSource`), `crates/formats/vista-mcc-tags/src/convert.rs` (`to_vista_mcc`, `to_xbox`), `crates/formats/vista-mcc-tags/src/raws.rs` (`to_vista_mcc`, `to_vista_mcc_with_palettes`, `to_xbox`, `to_xbox_with_lightmap`, `lightmap_pages`), `crates/formats/vista-mcc-tags/src/lay.rs` (`to_vista_mcc_set`, `vista_mcc_groups`), table `crates/formats/vista-mcc-tags/src/edits.txt`. Tests: `crates/formats/vista-mcc-tags/src/tests.rs`, `crates/formats/vista-mcc-tags/src/source_tests.rs`, `crates/formats/vista-mcc-tags/src/convert_tests.rs`, `crates/formats/vista-mcc-tags/src/raws_tests.rs`, `crates/formats/vista-mcc-tags/src/lay_tests.rs`, `crates/formats/vista-mcc-tags/src/disc_tests.rs`.
Switch: none.

Halo 2 Vista and Halo 2 in MCC keep most Xbox tag layouts. `vista-mcc-tags` writes
each difference as an edit over the Xbox layouts of
[tag-schema.md](tag-schema.md), so one table serves reading Vista/MCC tags
(`schema(VistaMccKind)`) and moving tag bytes either way (`convert_element`,
`revert_element`). A group with no entry is the same on all three.

```text
layouts.txt (Xbox) --vista edits--> Vista schema --mcc edits--> MCC schema
   Xbox element  <-- revert_element --  -- convert_element -->  Vista/MCC element
```

## The table

`src/edits.txt` holds two kinds of entry. Paths are block offsets from the
root, `/`-separated, in the source layout's offsets (`vista` edits name Xbox
offsets, `mcc` edits name Vista offsets).

```text
edit <vista|mcc> <group> <path|root> <source size> -> <new size>
  copy <source offset> <length> -> <new offset>
  <field lines in layouts.txt syntax: fields the Vista/MCC side adds>
replace <vista|mcc> <group> <root size> align <n>
  <the whole Vista/MCC layout in layouts.txt syntax, for reading only>
```

| Rule | Meaning |
|---|---|
| Spans | ordered; each inside both element sizes; no two overlap on either side (`Table::parse` refuses otherwise) |
| Uncovered bytes | zero in the new element; a runtime pointer that widens to 8 bytes on MCC is not copied |
| Fields | a field moves with the span that holds all of it; a field in no span is dropped; a raw size follows its raw pointer |
| Order | `schema(Vista)` applies `vista` entries to `Schema::builtin()`; `schema(Mcc)` applies `vista`, then `mcc`. Edits apply innermost block first; `replace` entries apply last |
| Size check | an edit whose source size differs from the schema's element is an error |
| Missing block | an edit whose block the Xbox layouts lack (no retail map fills it) is left out of the schema and listed by `unplaced(kind)` |

## Edits

Evidence: **V** the note's row was checked on file on the owner's Vista maps
under `disc/h2pc/` (Vista tags walked with the candidate layouts);
**S** taken from Assembly's plugins and the `halo2_mcc` definitions, not
checked on any file.

### Xbox to Vista

| Group | Path | Size | Edit | Evidence |
|---|---|---|---|---|
| `bitm` | root | 4c → 50 | 4 bytes appended (compression and subsampling settings) | V |
| `shad` | root | 54 → 5c | 8 bytes appended (two depth bias floats) | V |
| `wgit` | root | 68 → 70 | tag reference appended at `+0x68` (mouse cursor) | V |
| `DECR` | root | 6c → 70 | 4 bytes appended | S |
| `PRTM` | root | dc → e0 | 4 bytes appended | V |
| `hudg` | `0x420` | 14 → 1c | two string IDs inserted at `+4`; the rest moves by 8 | V |
| `sbsp` | `0x234/0x10` | 2c → 34 | 8 bytes appended per decorator cache block | V |
| `scnr` | `0x360/0x10` | 2c → 34 | the same struct as `sbsp`'s (unplaced: no Xbox layout) | S |
| `jmad` | replace | bc → ac | animation bytes inline in a data reference per animation | V |
| `spas` | replace | 24 | postprocess implementations 132 → 14a, with a pixel shader block | V |
| `vrtx` | replace | c → 10 | classifications 1c → 14, output swizzles added | V |

### Vista to MCC

| Group | Path | Size | Edit | Evidence |
|---|---|---|---|---|
| `bitm` | `0x44` | 74 → a8 | owner datum to `+0x1c`, native mipmap info block at `+0x20`, LOD words to `+0x38`, six pointers widen | S |
| `bipd`, `crea` | sphere and pill shapes (`bipd 0x284 0x28c 0x294`, `crea 0xf4 0xfc 0x104`) | 80, 50 → a0, 60 | havok headers widen; values 16-aligned | S |
| `phmo` | rigid bodies, spheres, multi spheres, pills, boxes, triangles, polyhedra, lists, list shapes, mopps, phantoms | per block, see `edits.txt` | as above (multi spheres `0x50` and triangles `0x68` unplaced) | S |
| `phys` | root | 74 → 80 | pointer at `+0x34` widens to `+0x38` | S |
| `coll`, `sbsp` | collision BSP physics (`coll 0x1c/0x4/0xc`, `sbsp 0x138/0xb0`) | 70 → a0 | seven pointers widen | S |
| `ltmp`, `sbsp` | geometry sections (`ltmp 0x80/0x20/0x4c`, `0x80/0x30/0x4c`; `sbsp 0x9c/0x4c`, `0x138/0x4c`, `0x214/0x8`) | 44 → 48 | index buffer pointer widens (`sbsp 0x214/0x8` unplaced) | S |
| `char` | root | ec → 104 | three blocks appended | S |
| `lsnd` | root | 2c → 34 | tag reference inserted at `+0`; the rest moves by 8 | S |
| `matg` | `0xc0`; root | 24 → 2c | tag reference inserted at `+0`; a block at root `+0xd8` | S |
| `sncl` | `0x0` | 5c → 78 | data reference at `+0x68`, block at `+0x70` | S |
| `scnr` | root | 3e0 | block at `+0x288` | S |
| `spas` | replace | 24 | pixel shader 2c → 38 | S |
| `vrtx` | replace | 10 → 24 | three classification blocks of 0x18 | S |
| `snd!` | replace | 14 → 1c | codec index into `ugh!` | S |
| `ugh!` | replace | 58 → 78 | codecs and per-language chunk tables | S |

## Rules and limits

- A `replace` layout lists blocks, data references, tag references and
  string IDs only, every block at align 4. It is for reading; those groups
  have no conversion (`jmad` goes through `tags::vista_mcc_anim`, see
  [Converting a tag](#converting-a-tag)).
- MCC havok shape headers keep their size and count words. Code pointers,
  user data and other runtime pointers are not copied, so `revert_element`
  gives zero there.
- `convert_element` and `revert_element` panic on an element of the wrong
  size.

## Reading a Vista/MCC map

`VistaMccSource` (`src/source.rs`) reads a Vista or MCC map into position-free
`LooseTag` trees and is a `TagSource`, as `MapSource` is for an Xbox map
([tag-repo.md](tag-repo.md)). It walks each tag with `schema(map.kind())`
over one region of memory: the metadata at the header's mask.

```text
VistaMccMap --mask, metadata--> Memory --schema(kind)--> walk from the root --> Tree
                                                      |
            tag index (datum -> slot) and names ------+--> Value::Ref
            string ids -------------------------------+--> Value::String
            this file, or a cache from set_cache -----+--> Value::Raw
```

| Field | Reads as |
|---|---|
| Block, data reference | a child node; count (or length) kept, address zeroed |
| Tag reference, datum | `Value::Ref` of the slot's group and name; a reference's group word kept; `-1` and 0 are null |
| String id | its text |
| Raw pointer | `Value::Raw`; the top two bits pick the file (0 this map, 1 main menu, 2 shared, 3 campaign shared) |
| Tag of the shared map | `read` gives `None`; `shared_keys()` lists it (its name is in this map's name table) |
| Tag with no size at another tag's address | `Body::Alias` of that tag: a whole tag the compiler shared |

| Rule | Meaning |
|---|---|
| Arrays | lie in the tag data (past the index) and inside the metadata |
| Errors | a tag with no layout, a root larger than the tag, an array out of bounds, a datum naming no slot, an unknown string id or a raw pointer past its file fails with the tag, the field (`root +0x10`, `block 0x20/0x8 element 3 +0x10`) and the reason |
| Raw length | the paired size field; otherwise up to the next raw start or file region (`matg` and `scnr` sizes are a floor), as in `MapSource`; a `matg` locale table by its descriptor (eight bytes a string for the index, the byte count for the text) |
| A shared cache's own resources | `Origin::External` of its own file, as every other map names them (the main menu's pointers carry selector 1) |
| Cache not given | the pointer is left null and the tree gets a loss line |
| Not checked | undescribed words holding addresses (`MapSource`'s stray-pointer check) |

Tests: `src/source_tests.rs` on maps built with `vista_mcc_map::build::VistaMccSet`
(**Test**). The ignored `every_own_tag_of_the_owners_maps_reads` reads
every own tag of every map in `H2_VISTA_MAPS`
([switches](../../runtime/switches.md)), prints per group how many read
and the first failure, and fails on a group outside its `KNOWN_UNREAD`
list, which is empty: on the three maps of `h2pc/` every own tag reads,
2062 tags of 65 groups (**V** that test).

## Laying out a Vista/MCC map

`to_vista_mcc_set` (`src/lay.rs`) turns Vista/MCC-layout `LooseTag`s into a
`vista_mcc_map::build::VistaMccSet`, as `tag_repo_build::build::to_tag_set` does for an
Xbox `TagSet`. `VistaMccOptions` gives the header fields, the scenario and
globals keys, the starting string ids, and `shared`: the shared map's tags
and their datums (empty for a map that holds every tag).

```text
LooseTag trees --node to Block, field to fixup--> VistaMccSlot::Built  --+
VistaMccOptions::shared (key, datum) ------------------> VistaMccSlot::Shared --+--> VistaMccSet --build--> VistaMccMap
src.raw (local resources, once per hash) --------> VistaMccSet::raws -----+
```

| Value | Becomes |
|---|---|
| `Block`, `Data` | `FixupKind::Block` (count from the bytes), `FixupKind::Data`; the node's alignment kept; a node reached twice is one shared block |
| `Ref` | `FixupKind::TagId` at its offset (a tag reference's group word stays in the bytes) |
| `String` | `FixupKind::StringId` |
| `Raw` | `FixupKind::Raw`: a local resource goes into `VistaMccSet::raws`, as does a resource of the cache being built (a main menu's own); another shared cache's keeps its file and offset |
| `Bsp` | three zero words: Vista/MCC scenarios hold no region for a BSP |

| Rule | Meaning |
|---|---|
| Slots | the globals in slot 0 (unless the shared map holds them), the scenario next, then the rest in the order given; slot `n`'s salt is `0xe174 + n` |
| Shared tags | each `shared` entry is a `VistaMccPayload::Shared` slot at its datum's index, at or past `VistaMccKind::shared_base`; a reference to its key resolves there |
| Aliases | a `Body::Alias` of a whole tag of the set is a `VistaMccPayload::Alias` slot: the owner's address and no size, as the retail maps hold a tag the compiler shared |
| Mask | 0 with `shared` empty; else `0x01400000` for Vista, `0x03200000` for MCC |
| Groups | `vista_mcc_groups()`: the retail table without `fkcu`, with `pixl` and `mcsr` (no parents), sorted as the retail table is |
| Errors | a reference to a key in neither the set nor `shared` (naming both tags), an alias of part of a tag or of a tag outside the set, a group outside `vista_mcc_groups()`, a scenario not in the set, globals in neither, a tag given twice |

Tests: `src/lay_tests.rs` (**Test**) builds invented tags under real group
names, parses the image with `VistaMccMap` and reads it back through `VistaMccSource`
on Vista and MCC: the trees match, a shared reference lands on its slot, a
shared node is placed once, a local raw is in the file at the pointer, and
an alias reads back as one, and a missing reference is refused.
`the_owners_maps_lay_out_again_as_the_same_tags` (`src/disc_tests.rs`,
ignored) reads each map of `H2_VISTA_MAPS`, lays it out, builds, parses and
reads it again: every tag of the three maps comes back the same, with a
valid checksum (**V** that test). The image is not the retail one: tag
data is 1 to 4% larger and resources are in tag order.

## Converting a tag

`convert::to_vista_mcc(tag, kind, raw)` and `convert::to_xbox(tag, kind)`
(`src/convert.rs`) take a whole `LooseTag` between the Xbox layout and
the `kind` layout. Each gives a `Converted`: the tag, and the bytes of the
raw resources the conversion made (an Xbox `jmad`'s resource groups,
otherwise none). `to_vista_mcc_with` and `to_xbox_with` take another `Table`.

```text
to_vista_mcc(Vista)   Xbox --vista edits--> Vista
to_vista_mcc(Mcc)     Xbox --vista edits--> Vista --mcc edits--> MCC
to_xbox(Mcc)   MCC  --undo mcc-----> Vista --undo vista-> Xbox
```

| Case | Result |
|---|---|
| Walk | from the root, with the path of block offsets in the source layout (the table's paths); a node the tree shares is converted once, and refused when it is reached at two paths an edit lies under |
| Edited node | every element through `convert_element` (`revert_element` back), its element size changed |
| Field in a span | moves with it; one in no span is dropped, with the nodes and raws only it reaches |
| Added tag reference | null: group and datum `-1` in the bytes, no `Value` |
| Vista `wgit +0x68` | `Value::Ref` to the `mcsr` tag `cursors\default\default` (group word kept in the bytes) |
| Added datum, raw pointer | `-1` |
| Added block, data, string ID | empty, zero |
| `jmad` | Vista step through `tags::vista_mcc_anim` (`to_vista_mcc`, `from_vista_mcc`); MCC edits after it |
| `replace` group other than `jmad` (`spas`, `vrtx`, `mcsr`; MCC also `snd!`, `ugh!`) | refused, naming the group: the Vista/MCC form is not a conversion, take the tag from the target |
| Group with no entry, alias body | returned unchanged |
| Raw resources | bytes not converted here (bitmap and geometry raws keep their form); `Value::Raw` fields move like any field. [Converting raw resources](#converting-raw-resources) is the step after |

`to_vista_mcc` then `to_xbox` gives the tree back, less what an edit does not
copy (**Test**: `to_vista_mcc_then_to_xbox_restores_the_tree`,
`a_dropped_field_loses_its_subtree`, `jmad_round_trips_through_vista_mcc_anim`
in `src/convert_tests.rs`).

## Converting raw resources

`raws::to_vista_mcc(tag, kind, raw)`, `raws::to_vista_mcc_with_bump_palette(tag, kind,
palette, raw)`, `raws::to_vista_mcc_with_palettes(tag, kind, palette, lightmap, raw)`,
`raws::to_xbox(tag, kind, raw)` and `raws::to_xbox_with_lightmap(tag, kind,
lightmap, raw)` (`src/raws.rs`) take a tag already in the target layout and put its
resource bytes in the target form. `raw` reads a resource the tree names.
The result is a `Resources`: the tag, and each resource made with the
`RawRes` the tree names.

| Group | Resource | Xbox to Vista | Vista to Xbox | Fields written |
|---|---|---|---|---|
| `bitm` | each image's LODs (`+0x44` elements, pointers `+0x1c`, sizes `+0x34`) | `vista_mcc_bitmap::to_vista_mcc` (`to_vista_mcc_with_bump_palette` when a palette is given), then `pack_vista` | `unpack_vista`, then `vista_mcc_bitmap::from_vista_mcc` | each LOD's size; format `+0xc`, flags `+0xe`, `mip_count` `+0x14` from LOD 0 |
| `mode`, `sbsp`, `ltmp`, `PRTM`, `DECR` | each geometry block info (raw pointer, then a table of 16-byte resources `+0x10` after it) whose bytes start `blkh`: model, structure and lightmap sections, decorator cache blocks, particle models and decorator sets, with descriptors in a block or inline ([vista-mcc-geometry.md](vista-mcc-geometry.md#where-a-streams-descriptor-is)) | `vista_mcc_geometry::to_vista_mcc`; `water_to_vista_mcc` for an `sbsp` water definition's (`+0x214` elements, the info `+0x10`) | `vista_mcc_geometry::from_vista_mcc`; `mode` sections (`+0x24`) give `Packing` from their flags `+0x1a`, others `Packing::NONE`; `water_from_vista_mcc` for a water definition's ([vista-mcc-geometry.md](vista-mcc-geometry.md#water-section)) | block size `+4`, section size `+8`, resource area size `+0xc`, the table and its count `+0x10` |

| Case | Result |
|---|---|
| LOD `n` of an image | the chain from level `n`: dimensions halved `n` times, `mip_count - n` |
| Image with no LOD 0 resource | left as it is |
| P8 bump to Vista, palette given (`to_vista_mcc_with_bump_palette`; `ExportOptions::bump_palette`, the scene palette of the disc's `default.xbe`) | `vista_mcc_bitmap::to_vista_mcc_with_bump_palette`: `X8R8G8B8` when every texel takes an opaque entry, else `A8R8G8B8` ([vista-mcc-bitmaps.md](vista-mcc-bitmaps.md#formats)) |
| P8 bump to Vista, no palette (`to_vista_mcc`) | refused, naming the tag and `h2 cache export --disc` |
| Lightmap bitmap to the Xbox, `lightmap` given (`to_xbox_with_lightmap`) | a page named with a palette: `vista_mcc_bitmap::lightmap_from_vista_mcc` through the first palette named, P8; one named only with palette `-1`, or by no render info: the plain conversion, 32-bit. `Resources::pages` says how each went (`PageHow`) ([Lightmap pages](#lightmap-pages)) |
| P8 lightmap page to Vista, `lightmap` given (`to_vista_mcc_with_palettes`) | `vista_mcc_bitmap::lightmap_to_vista_mcc` through the one palette named with it; none, or two, refused naming the page; never the scene palette |
| other P8 to Vista, palette given | widened through the same palette as P8 bump, and listed in `Resources::approximated` (the stage that samples it is not known from the tag; [vista-mcc-bitmaps.md](vista-mcc-bitmaps.md#p8-on-vista)) |
| other P8 to Vista, no palette | refused, naming the tag and `h2 cache export --disc` |
| A vertex kind `vista_mcc_geometry` refuses | refused, naming the tag, the block and the kind |
| Block infos naming one table node or raw (a tree read from a cache file) | each converted against the table and block as read; one whose new table or block differs gets a node or raw of its own ([vista-mcc-geometry.md](vista-mcc-geometry.md#rules-and-limits)) |
| A block info that does not parse against its new block (`LoadedBlock::parse`) | refused, naming the tag, the node and the info's offset |
| A resource `raw` cannot read (a shared cache not given) | refused, naming the tag, the raw and its file |
| A converted resource | a new `RawRes` (`Origin::Local`, length, SHA-256) at the same index of `tree.raws` |
| Unchanged bytes, a raw that is not a geometry block, a group outside the six, a tag with no raws, an alias | left as it is |
| `VistaMccKind::Mcc` with resources in the six groups | refused, naming MCC: MCC's bitmap storage is not settled ([vista-mcc-bitmaps.md](vista-mcc-bitmaps.md)), and `vista_mcc_geometry` is Vista's |
| A raw longer than its size field | cut to the size first |

`to_vista_mcc` then `to_xbox` gives the tree and bytes back for pictures that
need no widening and for every stream `vista_mcc_geometry` converts; a widened
picture (A4R4G4B4 to A8R8G8B8) stays wide on the way back (**Test**:
`src/raws_tests.rs`).

### Lightmap pages

`raws::lightmap_pages(ltmp)` reads an `ltmp` (Xbox and Vista layouts are
the same) into a `LightmapPages` per bitmap it names: each page's palettes
in the order render infos name them (one of the same colours named again
is not repeated), and the pages named with palette `-1`. A palette index
past the group's palettes is an error naming the `ltmp`.
`LightmapPages::merge` joins two groups or `ltmp` tags naming one bitmap.

| `PageHow` (to the Xbox) | When | `approximated()` |
|---|---|---|
| `Palette { group, index, fit, others }` | named with a palette: P8 through the first; `fit` over every LOD, `others` the palettes (and `-1`) named too | when a texel is not its entry or `others > 0` |
| `Colour` | named with palette `-1` only | no |
| `Unnamed` | no render info names it | yes |

Pixels: [vista-mcc-bitmaps.md](vista-mcc-bitmaps.md#lightmap-pages). Tests:
`vista_lightmap_pages_become_p8_through_their_palettes`,
`p8_lightmap_pages_go_back_to_vista_through_the_same_palette` and their
neighbours in `src/raws_tests.rs`; `the_owners_lightmap_pages_become_p8`
in `src/disc_tests.rs` (ignored, `H2_VISTA_MAPS`) takes every own lightmap
bitmap to P8 and back and checks each page comes back as its palette's
entries.

## Checked on the owner's maps

The ignored tests of `src/disc_tests.rs` run on the maps of `H2_VISTA_MAPS`
([switches](../../runtime/switches.md)); results in
[notes/2026-12-14-vista-maps-round-trip.md](notes/2026-12-14-vista-maps-round-trip.md).

| Test | Does | Result on `h2pc/` |
|---|---|---|
| `the_owners_maps_lay_out_again_as_the_same_tags` | read, `to_vista_mcc_set`, build, parse, read | every tag the same (**V**) |
| `the_owners_tags_convert_to_the_xbox_layout_and_back` | `to_xbox` then `to_vista_mcc` on every own tag | none fails; 1911 tags of 2062 convert, 1136 come back the same, 775 lose only the bytes and fields Vista added (`bitm`, `shad`, `hudg`); 150 `spas` and `vrtx` and the `mcsr` are refused (**V**) |
| `the_owners_maps_against_the_xbox_tag_store` | with `H2_TAGS`, the Xbox tag store: the shared tags each map names, and each own tag in the Xbox layout against the store's tag of its name | a measurement, in the note |
| `the_owners_resources_convert_to_xbox` | `convert::to_xbox`, then `raws::to_xbox`, on every own `bitm`, `mode`, `sbsp`, `ltmp`, `PRTM`, `DECR` | prints per group the tags converted, the resources made and the refused with the first reason; fails when an own `sbsp`, `ltmp`, `mode` or `PRTM` is refused. Counts on file: [notes/2026-12-15-vista-inline-streams.md](notes/2026-12-15-vista-inline-streams.md) |
| `the_owners_lightmap_pages_become_p8` | every own lightmap bitmap through `raws::to_xbox_with_lightmap`, then `raws::to_vista_mcc_with_palettes` | prints per map the pages by `PageHow` and the texel fit; fails when a page named with a palette is not P8 or does not come back as its entries. Measured by a probe: [notes/2026-12-15-vista-lightmap-pages.md](notes/2026-12-15-vista-lightmap-pages.md) |

## Left out

| Row | Why |
|---|---|
| `coll`, `sbsp` BSP physics, Xbox to Vista | the same 0x70 on both (checked on file); Assembly's 0x74 is not used |
| `vehi +0x2f8` phantom shapes (Vista and MCC) | no Vista `vehi` on file; Assembly's 0xf0 is suspect |
| `bipd +0x1c8` seats | our 0xb4 is likely an inference error; no biped with seats on file |
| `ltmp +0x80/+0x50/+0x4` section offsets | element width unresolved (4 or 2); Vista tags walk with both |
| `hlmt +0x9c` | likely an inference false positive in our layouts |
| `hmt ` | no Vista or MCC layout to compare |

## Not verified

- Whether Halo 2 Vista draws a picture or section converted by `raws::to_vista_mcc`.
- The geometry `raws::to_xbox` refuses on the owner's maps: blocks whose vertex resources have no descriptor block (`sbsp`, `PRTM`) and Vista vertex type `0x2e` of stride 4 (`ltmp`).
- Every MCC edit: no MCC map has been read.
- `DECR` and the `scnr` decorator cache blocks on Vista.
- Whether the havok size and count words hold the same values on MCC.
- Whether a map laid out by `to_vista_mcc_set` loads in Halo 2 Vista or MCC, and whether those engines accept a mask of 0 for a map with no shared tags.
- Whether a converted tag is right beyond its shape: the Xbox store's tag of the same name is often another build of the tag, so a difference in bytes does not tell a layout error from a content change.
- Raw pointers on MCC, whose resource stores can be outside the map.

## Related

- [tag-schema.md](tag-schema.md): the Xbox layouts and their syntax.
- [vista-mcc-container.md](../map/vista-mcc-container.md): the Vista/MCC cache containers (`vista-mcc-map`).
