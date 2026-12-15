# Halo 3 cache maps: container, tags and resource pages

Status: Built (slice 1 of [import.md](import.md)). `h3-map` reads Halo 3 Xbox 360 cache maps (version 11, big-endian) from `halo3.iso`: header, four sections, tag index, names, and the `zone`/`play` resource pages. It stops at bytes; field meaning is [tags.md](tags.md).
Code: `crates/games/h3-map/src` (`H3Map::open`, `disc::open_map`, `resource::MapSet`, `locale`), `crates/formats/xiso` (`FileSlice`). Tests: `crates/games/h3-map/src/tests.rs`, `crates/games/h3-map/src/locale_tests.rs`; disc tier `cargo xtask test --disc -p h3-map` (`H3_ISO`, or `disc/halo3.iso` in the main checkout; skipped without).
Switch: none. Evidence: [notes/2026-12-05-map-format-evidence.md](notes/2026-12-05-map-format-evidence.md), [notes/2026-12-14-locale-layout.md](notes/2026-12-14-locale-layout.md).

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
| Volume | `xiso::Xiso::open` | Game partition at the XGD2 offset (`PARTITION_OFFSETS`) |
| Map in place | `xiso::FileSlice`, `disc::open_map` | `Read + Seek` window; 100 to 540 MB, never loaded whole |
| Header | `header::Header::parse` | Head and foot tags; version 11 only |
| Sections | `header::Section` | `file = vaddr + mask`, 32-bit wrapping |
| Tag memory | `Header::tag_file_offset` | Pointers are relative to the meta base; the tag section bounds them |
| Tag index | `H3Map::open` | Group and tag tables, every read range-checked |
| Names | `H3Map::tag_name`, `H3Map::string_id` | Debug section's file-name and string-id tables |
| Tag bytes | `H3Map::read_tag` | No sizes in the index: the extent is the gap to the next tag (upper bound) |
| Zone, play | `H3Map::zone`, `H3Map::play` | Singleton tags; tables read through pointers into tag memory |
| A page | `H3Map::read_page_here`, `MapSet::read_page` | Offset in the owning file's resource section; size must equal the record |
| A page of a shared map's own `play` | `MapSet::read_page_of` | A page that map calls its own is read from it, not from the level (`mainmenu.map` has a tag index, zone and `play` of its own; [bitmaps.md](bitmaps.md), "Empty resource rows") |

| Header field | Used for |
|---|---|
| version, file size | refused unless 11; must equal the file length |
| index address | tag index header; zero in a resource-only map |
| meta base, meta size | the tag address space |
| masks and sections | file offsets |
| name table, string-id table | tag names; `H3Map::string_id`, set rule in `string_index` ([materials.md](materials.md)) |
| map type | `MapType`: campaign, multiplayer, main menu, shared, campaign shared |

| File | Tags | Resources |
|---|---|---|
| a level | all its tags, shaders and sounds included | pages for itself |
| `mainmenu.map` | its own | pages for itself and others |
| `shared.map`, `campaign.map` | none: no index, no names | pages only |

A level's `play` names the shared files its pages use. `disc::open_set` opens them beside the level. A page names its file by index into that list, or a negative index for the level. The exporter indexes [populated bitmap rows](bitmaps.md#empty-resource-rows) separately across the source disc.

| Page codec | Check |
|---|---|
| stored | stored and recorded size agree |
| Deflate | one raw stream (`flate2`, no zlib header); inflated length equals the record |

| Resource piece | Where |
|---|---|
| `zone` resource | owner tag, type, segment index; `ResourceEntry::parent` is a datum (salt high, index low) |
| segment, 16 bytes | required page and offset, optional page and offset (`Segment::required`, `Segment::optional`) |
| definition bytes | zone data reference `+0x13c`; entry offset `+0x14`, size `+0x18` |
| root, fixups | entry `+0x24`; entry `+0x28`, 8-byte (definition offset, address) pairs |
| address space | top nibble (`Target`): 2 definition, 4 primary page, 6 secondary page; else an error |
| block in a definition | count and a fixed-up address ([geometry.md](geometry.md)) |

`MapSet::read_resource` gathers a `ResourceData`. Pages inflate once per `MapSet`. The entry's three words stay raw.

| Caller | Uses |
|---|---|
| Typed definitions | `H3Map::read_tag`, `tag_group`, `tag_name` |
| Bitmaps, geometry, sound | `Zone`, `Play`, `MapSet::read_page`, `MapSet::read_resource` |
| The importer | `disc::list_maps`, `disc::open_set`, `disc::resource_index`, `disc::read_file` |

## Locale

`h3_map::locale` reads a map's text. The globals (`matg`) name twelve language tables in the locale section. Each `unic` string list picks a run of rows in each language. Evidence: [notes/2026-12-14-locale-layout.md](notes/2026-12-14-locale-layout.md).

```
matg +0x1bc ─ 12 tables, 0x44 each (en ja de fr es es-mx it ko zh-tw zh-cn pt pl)
   +0x8 rows  +0xc data size  +0x10 index address  +0x14 data address  (+0x18, +0x2c: two 20-byte hashes)
index ─ rows x 8: string id, offset into data   data ─ NUL-terminated UTF-8
unic +0x20 ─ 12 x (first row, row count), u16 each, into that language's index
```

| Piece | Code | Rule |
|---|---|---|
| Tables | `locale::tables` | Addresses are locale-section virtual addresses (`H3Map::read_locale`) |
| Rows | `locale::rows` | A row whose offset is past the data is an error |
| A list | `locale::ranges`, `Locale::list` | Rows named by `H3Map::string_id`; an empty range selects nothing wherever it starts |

Text names buttons with codes from U+E400 (by action) and U+E100 (the pad's buttons); [import.md](import.md#strings) maps them to Halo 2's.

## Font package

`h3_map::font::Package::read` opens `maps/fonts/font_package.bin`. Its headers are little-endian. The first 32 KiB page holds the face directory, logical font slots and the inclusive glyph range for each data page.

| Record | Layout |
|---|---|
| Package | `0xc0000003`, face count, 12-byte face entries from `+8`, 16 slot indices at `+0xc8`, directory bounds and page range table location at `+0x108` |
| Face | `0xf0000005`, 32-byte name, ascent, descent and leading at `+0x24`, pair table and Latin-1 kerning indices |
| Data page | Four `u16` fields for version 8, record count, data offset and length. Sorted entries hold `(face << 16) \| unit` and a page-relative record offset |
| Glyph | Six 16-bit fields for advance, compressed length, width, height, x and y offsets. The inline stream uses `font::decode_pixels` to produce row-major ARGB4444 pixels. Each record aligns to eight bytes |

`Package::face` resolves the `chdt` text font enum through the package slots. In the default package, IDs 0 and 8 map to slots 6 and 8, both selecting `conduit-18`. Its digit cells advance 12 pixels including the horizontal bearing, and the colon advances five. Missing characters return an error.

## Rules and limits

- No game bytes in the crate or tests; tests build invented maps (`crates/games/h3-map/src/testing.rs`).
- A read past a section, the tag image or the file is `Error::Bounds`; a count too large is `Error::Invalid`.
- An unknown codec, wrong page size or unsupplied shared map is `Error::Page`; nothing guesses.
- Strings are lossy UTF-8.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Page flags, the segment's last four bytes, the resource entry's flags and three words, fixups `+0x34`, the page salt.
- That a tag's extent is its size (it includes padding).
- The locale tables' two hashes and their first eight bytes; the `unic`'s first `0x20` bytes. Locale read on `salvation.map` only.
- String ids, zone sets.
- Campaign levels: none opened.
