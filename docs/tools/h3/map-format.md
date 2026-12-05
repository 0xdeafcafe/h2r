# Halo 3 cache maps: container, tags and resource pages

Status: Built (slice 1 of [import.md](import.md)): container, tag index, names, zone and play, pages. Tag contents are [tags.md](tags.md).
Code: `crates/tools/h3map/src` (`H3Map::open`, `disc::open_map`, `resource::MapSet`), with `crates/formats/xiso` (`FileSlice`). Tests: `crates/tools/h3map/src/tests.rs`.
Switch: none. The disc tests are the disc tier (`cargo xtask test --disc -p h3map`); they read `H3_ISO`, or `disc/halo3.iso` in the main checkout, and skip without it.

`h3map` reads Halo 3 Xbox 360 retail cache maps (cache version 11, big-endian) straight from `halo3.iso`: header, four sections, tag index, tag names, and the resource pages `zone` and `play` describe. It stops at bytes: what a tag's fields mean is [tags.md](tags.md).

```
halo3.iso (XGD2) --xiso partition--> maps/<name>.map
   header ─ sections (debug | resource | tag | locale), one mask each
   tag section ─ index header ─ groups, tags (group, salt, address)
   debug section ─ tag name table
   tag `zone` ─ resource table      tag `play` ─ pages ─> this map | shared.map | mainmenu.map
```

## How it works

| Step | Code | Rule |
|---|---|---|
| Find the volume | `xiso::Xiso::open` | The game partition is at the XGD2 offset in `PARTITION_OFFSETS`; the volume is the same XDVDFS tree as the Xbox disc |
| Read a map in place | `xiso::FileSlice`, `disc::open_map` | A map is 100 to 540 MB; it is a `Read + Seek` window on the image, never loaded whole |
| Header | `header::Header::parse` | Head and foot tags, version 11, then fields by name below |
| Sections | `header::Section` | `file = vaddr + mask`, 32-bit wrapping, per section |
| Tag memory | `Header::tag_file_offset` | A pointer in a tag is relative to the header's meta base; the tag section's size bounds it |
| Tag index | `H3Map::open` | The index header names the group and tag tables; every table read is range-checked |
| Names | `H3Map::tag_name`, `H3Map::string_id` | One name per tag from the debug section's file-name table; string ids from the debug section's string-id table |
| Tag bytes | `H3Map::read_tag` | The index has no sizes; a tag's extent is the gap to the next tag address, an upper bound |
| Zone, play | `H3Map::zone`, `H3Map::play` | Each is a singleton tag; its tables are read through pointers into tag memory |
| A page | `H3Map::read_page_here`, `MapSet::read_page` | Offset is relative to the owning file's resource section; the result must equal the recorded size |

### Header fields used

| Field | Used for |
|---|---|
| version | refused unless 11 |
| file size | must equal the file's length |
| index address | tag index header; zero in a resource-only map |
| meta base, meta size | the tag address space |
| masks and sections (debug, resource, tag, locale) | file offsets |
| name table (count, data, size, index) | tag names |
| string-id table (count, size, index, data) | string ids: `H3Map::string_id`, set rule in `string_index` ([materials.md](materials.md)) |
| map type | `MapType`: campaign, multiplayer, main menu, shared, campaign shared |
| build, name, scenario | text, for display and tests |

### Which map holds what

| File | Tags | Resources |
|---|---|---|
| a level (multiplayer or campaign) | all of its tags, including shaders and sounds | pages for itself |
| `mainmenu.map` | its own tags | pages for itself and others |
| `shared.map`, `campaign.map` | none: no index, no names | pages only |

A level's `play` names the shared maps its pages use; `disc::open_set` opens those beside the level. A page names its file by index into that list, or by a negative index for the level itself.

### Pages

| Codec | Stored bytes | Check |
|---|---|---|
| stored | the page | stored size and recorded size agree |
| Deflate | one raw Deflate stream (`flate2`, no zlib header) | inflated length equals the recorded size, one byte more or less is an error |

`zone` lists resources (owner tag, type, a segment index); `play` lists externals, pages and segments. `ResourceEntry::parent` is a tag datum, salt high and index low, and resolves in the owning map's tag table. A segment is 16 bytes: a required page and offset, and an optional page and offset (`Segment::required`, `Segment::optional`; [bitmaps.md](bitmaps.md) uses both). The resource entry's three words are kept raw: slice 9 settles them.

`MapSet::read_resource` gathers one resource into a `ResourceData`: its definition bytes (from the zone's data reference at `+0x13c`, the entry's offset `+0x14` and size `+0x18`), its root (entry `+0x24`) and its fixups (entry `+0x28`, 8-byte pairs of definition offset and address). An address's top nibble names its space (`Target`): 2 the definition, 4 the primary page, 6 the secondary page; any other is an error. Pages inflate once per `MapSet`. A block inside a definition is a count and a fixed-up address; [geometry.md](geometry.md) reads geometry and collision through it.

## Interfaces

| Caller | Uses |
|---|---|
| Typed definitions (slice 2) | `H3Map::read_tag`, `tag_group`, `tag_name` |
| Bitmaps, geometry, sound (slices 3, 4, 9) | `Zone`, `Play`, `MapSet::read_page`, `MapSet::read_resource` |
| The importer | `disc::list_maps`, `disc::open_set`, `disc::read_file` |

## Rules and limits

- No game bytes, names or tables are in the crate or its tests: the tests build invented maps (`crates/tools/h3map/src/testing.rs`) in the same container layout.
- A read beyond a section, the tag image or the file is an error (`Error::Bounds`); a count too large to allocate is `Error::Invalid`.
- An unknown codec, a wrong page size or a page in a shared map the caller did not supply is `Error::Page`. Nothing falls back to a guess.
- Strings are lossy UTF-8.

## Evidence

| Claim | Label | Where |
|---|---|---|
| Container, masks, index, names parse for a multiplayer map | V | `disc_guardian_opens` |
| `shared.map`, `campaign.map` have no tags, `mainmenu.map` does | V | `disc_resource_only_maps_open` |
| Every page of a multiplayer map inflates to its recorded size, from itself and both shared maps | V | `disc_every_guardian_page_decompresses_to_its_recorded_size` |
| Resource owners resolve by index and salt | V | `disc_guardian_opens` |
| Fixup spaces, segment fields, definition data | V (script); Test | [geometry.md](geometry.md); `resource_data_follows_blocks_into_definition_and_page` |
| Layout of the synthetic container, page checks, bounds | Test | `crates/tools/h3map/src/tests.rs` |
| XGD2 partition offset | Test, V | `xiso::tests::finds_xgd2_partition`, `disc_lists_the_maps` |

Field layouts were re-derived from the retail files. Assembly's retail Halo 3 plugins and Blamite were read for names only; no code is copied. Leaked-build sources and blam-tags' Xbox 360 cache code are not used.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The meaning of the page flags, the segment's last four bytes, the resource entry's flags, three words and the definition fixups (`+0x34`), and the page salt.
- That a tag's extent is its size: it includes padding to the next tag.
- Locale section contents, string ids, and the zone sets (which resources a level loads together).
- Campaign levels: the container is the same by the shared maps' headers, but no campaign level has been opened.
