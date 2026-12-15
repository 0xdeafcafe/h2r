# Halo 2 Vista and MCC cache containers

Status: Partly built. The reader, the builder, the checksum and MCC's compression are built; no tag layout is read or written.
Code: `crates/formats/vista-mcc-map/src/header.rs` (`VISTA`, `MCC`, `VistaMccHeader`), `crates/formats/vista-mcc-map/src/reader.rs` (`VistaMccMap`), `crates/formats/vista-mcc-map/src/build.rs` (`VistaMccSet`), `crates/formats/vista-mcc-map/src/compress.rs`. Tests: `crates/formats/vista-mcc-map/src/tests.rs`, `crates/formats/vista-mcc-map/src/build_tests.rs`.
Switch: none.

| | Xbox v8 | Halo 2 Vista | MCC |
|---|---|---|---|
| Version at `+4` | 8 | 8 | 13 |
| Told apart by | build string at `+0x120` | a Vista build string at `+0x12c` (`VISTA_BUILDS`) | the version |
| Header, `toof` at | `0x800`, `+0x7fc` | `0x800`, `+0x7fc` | `0x380`, `+0x37c` |
| Index header pointers | virtual addresses | offsets from the index header | offsets from the index header |
| Address of the index header | derived | header field (the mask) | header field (the mask) |
| BSP and lightmap | a region each, outside the tag table | ordinary tags | ordinary tags |
| First slot of the shared map's tags | none | 10000 | 17000 |
| Stored compressed | never | never | when flag bit 0 is set |
| Regions aligned to | sectors | `0x200` | `0x80` |
| Checksum | qword XOR with a seed ([map-format.md](map-format.md)) | dword XOR after the header | dword XOR after the header |

Halo 2 Vista and MCC reads two containers this engine does not: Halo 2 Vista's and
the one in The Master Chief Collection. `vista-mcc-map` reads both into a `VistaMccMap`,
which gives the header, the index, tag names, string ids and tag data by
address; `vista_mcc_map::build` writes both. The Vista and MCC export stands on it
([cache-targets.md](cache-targets.md), "Vista and MCC"). The Xbox container is
`map`'s ([map-format.md](map-format.md)).

## Header fields

Offsets are from the file start (`header::Fields`).

| Field | Vista | MCC | Notes |
|---|---|---|---|
| File size | `+0x08` | `+0x08` | MCC: of the uncompressed image, also in a compressed file |
| Index header offset | `+0x10` | `+0x10` | |
| Index size | `+0x14` | `+0x2d4` | bytes from the index header to the first tag's data |
| Tag data size | `+0x18` | `+0x2d8` | |
| Metadata size | `+0x1c` | `+0x14` | index plus tag data; the metadata ends the file |
| Mask | `+0x20` | `+0x2d0` | virtual address of the index header |
| Build string | `+0x12c` | `+0x90` | MCC's is empty |
| Cache type | `+0x14c` | `+0x18` | 16 bits; 0 campaign, 1 multiplayer, 2 main menu, 3 shared, 4 campaign shared |
| Flags, store mask | none | `+0x1c`, `+0x1e` | 16 bits each |
| Creation time | `+0x184` | `+0x48` | 64 bits |
| Internal name | `+0x1a4` | `+0xb0` | 32 bytes |
| Scenario path | `+0x1c8` | `+0xd0` | 256 bytes |
| Tag names: count, data offset, data size, index offset | `+0x2cc` | `+0x20` | the count is the slot count |
| String ids: count, index offset, data offset, data size | `+0x170`, `+0x178`, `+0x17c`, `+0x174` | `+0x30`, `+0x3c`, `+0x34`, `+0x38` | |
| 128-byte string slots | `+0x16c` | none | |
| Locale globals: offset, size | `+0x2dc` | `+0x2e4` | offset `-1` for none |
| Sound gestalt datum | `+0x2e4` | `+0x2ec` | |
| Geometry block region: offset, size | `+0x2e8` | `+0x2f0` | |
| XOR checksum | `+0x2f0` | `+0x2f8` | |
| Compression: chunk size, data offset, table offset, chunk count | none | `+0x308` | |

From the build string to the tag names, a Vista field is `0xc` past its
Xbox twin: Vista adds three words at `+0x20`.

MCC flags: bit 0 the body is compressed (`FLAG_COMPRESSED`), bit 4 set by
the editing kit's maps (`FLAG_TOOL_BUILT`). A store mask bit says a
resource store is outside the map; 0 is a map that holds everything it
uses.

## Index and addresses

```
index header (0x20):  groups offset, group count, tags offset, scenario datum,
                      globals datum, a word no reader uses, slot count, "tags"
group entry (12):     class, parent, grandparent
tag entry (16):       group, datum, virtual address, size

file offset = index header offset + (address - mask)
```

`VistaMccMap::offset_of` is that sum, bounded by the metadata. An address below
the mask is the shared map's memory and is refused. An empty slot has group
and datum `-1`.

| Kind of entry | Address, size | `VistaMccTag` |
|---|---|---|
| A tag of this map | inside the metadata | `tag_bytes` gives its root |
| A tag of the shared map, in slots from `VistaMccKind::shared_base` | 0, 0 | `external()`, `VistaMccMap::is_shared` |

The shared map's tag has the same slot and datum there. A map with no entry
past the shared base and a mask of 0 holds every tag it uses.

Tag names and string ids are each an index of offsets into a blob of
NUL-terminated strings, `-1` for none (`reader::string_table`).

## Compression (MCC)

```mermaid
flowchart LR
  I["image: header + body"] -->|"body in 0x40000-byte chunks"| C{"zlib stream shorter?"}
  C -- yes --> Z["stream, size > 0"]
  C -- no --> R["chunk as it is, size < 0"]
  Z --> F["file: header (flag bit 0), chunks, table of (size, offset)"]
  R --> F
```

`compress::decompress` reads the table at the header's table offset and
appends each chunk; the result's length must be the header's file size. It
reads the deflate data without the zlib trailer, as some files leave it off
(**Test** `a_chunk_without_its_zlib_trailer_still_reads`).
`compress::compress` writes valid zlib streams, not the retail tool's
bytes. The checksum is of the uncompressed image. The header's four
compression words stay in the image a file inflates to.

## Building

`build::VistaMccSet::build` lays a set of tags out as an uncompressed image
that `VistaMccMap::parse` reads back. A tag of this map is a tree of
`map::build::Block`s, the Xbox builder's tag payload
([map-builder.md](map-builder.md)); the layout is this container's.

```
header (template bytes, then every field)
raws, each at region_align         RawRef::Local(i) is its file offset
[Vista: 128-byte string slots]     Fields::string_block
string index, string blob
tag-name blob, tag-name index
metadata (ends the file)
  index header 0x20, group table, tag table, zeros to 0x1000 = index size
  tag data, slot order, zeros to 0x1000 = tag data size
```

Every region starts at `VistaMccKind::region_align`. An address is the mask
plus the offset from the index header.

| Slot | Tag table entry | A reference to it writes |
|---|---|---|
| `VistaMccPayload::Built(block)` | root address; size from the root to the end of its tree | group and datum |
| `VistaMccPayload::Shared`, at or past `shared_base` | address 0, size 0 | group and datum |
| `VistaMccPayload::Alias(owner)` | the owner's root address, size 0 | group and datum |
| `None` | group and datum `-1` | refused |

| Fixup | Writes |
|---|---|
| `Block`, `Data`, `Pointer` | count or length, then the child's address; 0 for an empty child |
| `TagRef`, `TagId` | group and datum, or the datum; null is `-1` |
| `StringId` | `index \| length << 24`, the string interned: an existing one keeps its index, a new one is appended |
| `Raw` | `Local`: the file offset, with the cache's own selector when the set is a main menu, shared or campaign shared cache (the retail main menu names its own resources with selector 1); `External`: the selector (0 this map, 1 main menu, 2 shared, 3 campaign shared) in bits 31 to 30, the offset below; `Null`: `-1` |
| `TagOffset` | count, then the tag's root address plus the offset, once every tag is placed |
| `Bsp` | refused (`Error::Invalid`): Vista/MCC BSPs are ordinary tags |

- A block's children follow it depth first, each at its `align` and
  `phase`. Blocks with one `share` key are placed once.
- `sort_by_string_id` sorts a block's elements by their first word once
  every fixup is written.
- MCC: minor version `0x0201` at `+0xc`, flags `FLAG_TOOL_BUILT`, store
  mask 0, no shared dependency graph (`-1`, 0 at `+0x2dc`), compression
  words 0. Vista: the newest of `VISTA_BUILDS`.
- No locale globals, sound gestalt `-1`. The raw table spans the raws,
  or is the header's end and 0 with none.
- The checksum is written last. `VistaMccMap::to_file(true)` compresses an MCC
  image.
- Refused: a slot whose datum is not its index, a group missing from the
  group table, a shared tag below the shared base or a built one past it,
  a reference to a tag not in the set, a fixup past its block, an
  alignment that is not a power of two, a string id over 255 bytes, a raw
  offset of 2^30 or more, a header template of another length.

## Rules and limits

- `VistaMccMap` holds the whole uncompressed file in memory.
- The reader refuses a cache of version 10 (an older MCC build), an Xbox
  map, and a v8 map whose build string is not one of `VISTA_BUILDS`.
- `VistaMccMap::validate_checksum` is a separate call: parsing accepts a map
  whose checksum is stale.
- Nothing interprets raw resources, locale tables or tag layouts.

## Evidence

| Fact | Label |
|---|---|
| Vista's header fields, index header, group and tag tables, the address sum | **V** `h2 cache info` on the three maps of `h2pc/`: the counts, names and checksum agree with the files |
| Vista's checksum is the dword XOR of the bytes after `0x800` | **V** `h2 cache info` on `h2pc/`: "matches the file" |
| Vista's shared slots start at 10000 | **V** `h2 cache info` on a multiplayer map of `h2pc/` |
| MCC's header fields, compression and shared base 17000 | **S**: from public descriptions of the format (Assembly's layouts, the Halo 2 map converter's notes). An MCC map read by `h2 cache info` would verify them |
| The reader on both layouts, compression both ways | **Test** `crates/formats/vista-mcc-map/src/tests.rs`, on invented maps |
| The builder on both layouts: read back, addresses, references, strings, raws, refusals | **Test** `crates/formats/vista-mcc-map/src/build_tests.rs`, on invented tag sets |
| MCC's minor version word, shared dependency graph field | **S**: from public descriptions of the format; a built map loaded by MCC would verify them |

## Not verified

- No MCC map has been read: the owner's machine has none.
- Whether MCC accepts the streams `compress` writes. Its own maps use a
  fixed-code deflate with a small window.
- Cache version 10.
- Whether Vista or MCC loads a map `VistaMccSet` builds.

## Related

- [cache-targets.md](cache-targets.md): the export this reader serves.
- [map-format.md](map-format.md): the Xbox container.
