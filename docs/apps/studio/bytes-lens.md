# The Bytes lens

Status: Built. Not yet seen in a window: no build or run checked it.
Code: `crates/apps/studio/src/app/byte_map.rs` (the model, `ByteMap::build`, `bytes_json`), `crates/apps/studio/src/app/field_addr.rs` (`FieldAddr`), `crates/apps/studio/src/ui/bytes_view.rs` (the lens, `draw`), `crates/apps/studio/src/ui/tags.rs` (`hex`). Tests: `crates/apps/studio/src/app/byte_map_tests.rs`, `crates/apps/studio/src/app/tag_data_tests.rs` (`hash_data_*`), `bytes_view.rs`'s `tests`, `crates/apps/studio/src/api/tests.rs` (`tag_bytes_*`).
Switch: none.

A tag's Bytes lens is a hex editor that knows the tag's fields. The bytes
are tinted by the field they belong to, a field tree stands beside them,
and the inspector reads the cursor as every type. The selection is the
Fields lens's selected row, both ways. Every edit is the tag editor's own
write (`TagAction::Write`), so it is an undo step, it is saved, and it goes
to a paired game like any field edit.

## Layout

```
 Go to [0x40, +10, parts[1]]  [hex ▾][find…] Find Previous Next  ◯ Changes ◯ Big-endian  Bookmark
 ■ number ■ enum, flags ■ string id ■ reference ■ block, data ■ data bytes ■ padding ■ unknown
 64 bytes · selected +0x24..+0x27 (4 bytes) · read-only: <why>
 Parts 2 › 1 › Value                                         ⎘  2 changes  ‹ change  change ›
 Showing ( Descriptor │ Data 20 bytes )            (a data reference only)
┌ field tree ───────────┬ grid ─────────────────────────────────────────────┬ inspector ──────────┐
│ ■ speed  2.5          │ 00000000  00 00 20 40 01 00 02 00  02 00 00 00 … │ parts[1].value      │
│ ■ flags  ["loud"]     │ 00000010  63 6d 74 69 03 00 …                    │ u32 · +0x24 · 4     │
│ ■ mode   auto         │ 00000020  ff ff ff ff 09 00 00 00  00 00 …       │ i8 … tag ref, text  │
│ ▾ parts  2 elements…  │           (tinted per field, a rule where a       │ Disc 9 Saved 9 Draft│
│   ▸ 0                 │            field starts, an accent rule where     │ Copy hex  Copy as C │
│   ▾ 1                 │            an element starts)                     │ Bookmarks           │
│     ■ item  none      │                                                   │ Field details       │
│     ■ value 9         │                                                   │ Data and resources  │
└───────────────────────┴───────────────────────────────────────────────────┴─────────────────────┘
```

## How it works

- **The map.** `ByteMap::build` walks the tag's root layout as the Fields
  lens does: every field is a node; a block's pair has its elements as
  children and each element its fields; a data reference has its bytes
  as a child. Fields and data bytes are the leaves a byte belongs to
  (`leaf_at`). A map holds at most `MAX_NODES` nodes and stops blocks
  `MAX_DEPTH` deep; past that the rest is unclaimed and the legend says
  so. A tag with no layout shows every byte unclaimed; a structure BSP
  with no layout keeps its plain dump (`tags::bsp_hex`).
- **Tints.** Each leaf is tinted by its kind (`Tone`), neighbouring
  fields alternating in strength. Bytes nothing claims are faint.
- **One selection.** The selection is one address, a `FieldAddr`
  (`app/field_addr.rs`: tag, path, region, byte range), the same the
  Fields row, search, Changes and Back use (`BytesView::selected_addr`,
  `ByteMap::addr`). A path picks it (`BytesView::select_path`); a data
  reference's bytes are `path#data` (`ByteMap::by_field_path`).
- **Path bar.** The crumbs down to the selection (`ByteMap::crumbs`): a
  list by its name and count (`Sequences 59`), an element by its index and
  title (`12 reticle_sniper`), the field by its label. A crumb selects its
  node; the copy button copies the `FieldAddr` path. The tree names
  elements the same way (`ByteMap::words`).
- **Descriptor / Data.** A data reference has two places: its descriptor
  (size and pointer) and its bytes. **Showing ( Descriptor │ Data N
  bytes )** moves the selection between them (`ByteMap::data_pair`).
- **Change steps.** **‹ change** and **change ›** go to the change run
  before or after the cursor and select its field (`byte_map::step_change`
  over `byte_map::change_runs`); the count beside them is the runs'.
- **Selection.** A click selects a byte, Shift+click or a drag extends,
  and arrows, Page Up/Down, Home and End move (Shift extends). A tree row
  selects its field's bytes. Either one selects that row in Fields
  (`select_in_fields`, opening its lists with `PanelState::focus_field`);
  a row selected in Fields moves the cursor and the tree to its bytes
  (`BytesView::sync`). **Show bytes** on a list goes to its shown element.
- **Jumps.** A double click on a block or data pair, or **Go to the N
  elements**, goes to where they start. A double click on a reference, or
  **Open <name>**, opens the tag it names (`TagAction::Select`).
- **Disc, Saved and Draft.** The inspector reads the field under the cursor
  three ways (`byte_map::values`): **Disc**, the map as shipped (the
  element's own file bytes, `TagDoc::read_origin`); **Saved**, with the
  enabled packages (the loaded file until change records give it per
  field); **Draft**, what the tab shows. Saved is in the accent where it
  differs from Disc, Draft in amber where it differs from Saved. The
  field's whole value wraps under its path, never cut, and **Copy value**
  copies all of it; **Show in Fields** selects its row there.
- **Inspector.** The cursor read as i8, u8, i16, u16, i32, u32, i64, u64,
  f32, angle (radians shown in degrees), string ID (the map's string),
  tag reference (`group:name`), tag datum, fourcc and text, little-endian
  unless **Big-endian** is on (`byte_map::read_in`). A click on a value
  opens it for typing; Enter writes it (`byte_map::write_in`: a string ID
  by its string, a reference by `group:name` or `none`).
- **Edits.** Hex digits typed in the grid write the cursor's nibble; the
  digits typed without moving the cursor are one undo step (`TagWrite`'s
  `merge`). Cmd+C copies the selection as hex, Cmd+V writes hex at the
  cursor, **Copy as C** copies a C array. A tag that may not be written
  (a read-only tag) says why and takes no edit; a browsed map's tag is
  edited as the open map's is.
- **Find and Go to.** Find looks through the whole tag for hex, text or a
  value (i32, u32, f32, string ID, tag reference, datum); hits are
  highlighted, Previous and Next step through them, at most 10,000. Go to
  takes a hex offset (`40`, `0x40`), a move (`+10`, `-10`), an address in
  the tag or a field path (`parts[1].value`).
- **Bookmarks** mark the selection for the session; a click goes back.
- **Changes.** **Changes** marks each byte that differs from the loaded
  file and lists the changed runs by field, each with **Revert**, which
  writes the file's bytes back as one undo step.

## Interfaces

`tag.bytes` gives an agent what the lens shows
([agent-api-methods.md](agent-api/agent-api-methods.md), "Bytes and
reset"); it and the lens share `app::byte_map`.

| Param | What it adds |
|---|---|
| `path` | an element or a field (`tag_api::bytes_of`), the default; `path#data` is a data reference's bytes (at most 64 KiB), not its descriptor |
| `offset`, `len` | a range from the tag's start instead (to the end, at most 64 KiB) |
| `fields` | `fields: [{offset, len, path, tone, type, value, target?, tag?}]`, `fields_truncated` |
| `at`, `big` | `readings: {at, big, field, values: {i8 … string}}` |
| `find`, `find_as` | `find: {hits, truncated}` over the whole tag, at most 1000 |

Every answer has `address`, `offset` (from the tag's start), `size`,
`hex`, `file_hex`, `spans` (an element's or field's; empty for a range)
and `changed: [{offset, len}]`.

## Rules and limits

- A write through the lens is refused where `TagDoc::refusal` refuses it
  and on a browsed map.
- The grid shows the tag's own bytes (`address` to `address + size`); a
  block or data target outside them is listed in the tree but not jumped
  to.
- A map with more than 4096 nodes is rebuilt when the tag's shape changes
  (`TagDoc::shape_rev`) or this lens writes a pair, not on every edit.
- Bookmarks last for the session only.

## Not verified

No window has drawn the lens yet: the layout, the tint colours and the
keys are unchecked by eye.

## Related

[editor-tags.md](editor-tags.md) (the Tags tool and its lenses),
[tag-editing.md](tag-editing.md) (the field panel and its selected row).
