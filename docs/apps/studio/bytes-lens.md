# The Bytes lens

Status: Built. Not yet seen in a window: no build or run checked it.
Code: `crates/apps/studio/src/app/byte_map.rs` (the model, `ByteMap::build`, `bytes_json`), `crates/apps/studio/src/app/field_addr.rs` (`FieldAddr`), `crates/apps/studio/src/ui/bytes_view.rs` (the lens, `draw`), `crates/apps/studio/src/ui/tags.rs` (`hex`). Tests: `crates/apps/studio/src/app/byte_map_tests.rs`, `crates/apps/studio/src/app/tag_data_tests.rs` (`hash_data_*`), `bytes_view.rs`'s `tests`, `crates/apps/studio/src/api/tests.rs` (`tag_bytes_*`).
Switch: none.

A tag's Bytes lens is a hex editor that knows the tag's fields. The bytes
are tinted by the field they belong to, a field tree stands beside them,
and the inspector reads the cursor as every type. The selection is the
Tag data tab's selected row, both ways. Every edit is the tag editor's own
write (`TagAction::Write`), so it is an undo step, it is saved, and it goes
to a paired game like any field edit.

## Layout

```
 [Go to 0x40, +10 or a path] │ [as hex ▾][⌕ Find…      ][˄][˅] 3 of 12 │ [± Changes 2][‹][›] │ [Big-endian][⊕]
 Parts 2 › 1 › Value  ⎘                                   Showing ( Descriptor │ Data 20 bytes )
┌ Structure ────────────┬┬─ 00 01 02 03 … 0f   0123…f ─────────────┬┬ Inspector ─────────────────┐
│ ■ speed  2.5          ││ 0000 │ 00 00 20 40 01 00 … │ ..@..      ││ ▾ Field                    │
│ ■ flags  ["loud"]     ││ 0010 │ 63 6d 74 69 03 00 … │ cmti.      ││   parts[1].value           │
│ ▾ parts  2 elements   ││ 0020 │ ff ff ff ff 09 00 … │ ....       ││   u32 · +0x24 · 4 bytes    │
│   ▸ 0                 ││      (a quiet tint per kind, a      ││   Value              9  ⎘  │
│   ▾ 1                 ││       hairline where a field        ││   Disc / Saved / Draft  ⎘  │
│     ■ item  none      ││       starts, an accent rule where  ││   [Copy value][Show in …]  │
│     ■ value 9         ││       an element starts)            ││ ▾ Interpretations          │
│                       ││                                     ││   i8 … string    value  ⎘  │
└───────────────────────┴┴─────────────────────────────────────┴┴────────────────────────────┘
 64 bytes · +0x24..+0x27, 4 bytes       <note>            ■ number ■ reference ■ block, data
```

- **Toolbar.** One row of equal-height controls in groups a hairline
  apart, a group that would cross the edge on a line of its own
  (`bytes_view::toolbar`, `Flow`): navigate (**Go to**), find (what the
  query is, the query, previous and next match, the count), and the
  display: **Changes** with its count and the change steps, **Big-endian**
  and the bookmark button. Changes and Big-endian are toggle buttons with
  the word inside, lit while on (`controls::toggle_button`).
- **Path row.** The crumbs, **Copy path**, and for a data reference the
  Descriptor / Data switch at the right (on its own line where it would
  crowd the crumbs). Middle crumbs fold into `…` where the row is short.
- **Panes** (`fit_panes`). Each pane has a head strip and a body that
  scrolls on its own; their tops line up. The grid keeps its own width;
  the field tree (240 pt until its splitter is dragged, 160 to 420) and
  the inspector (260 to 440) share the rest. Where both do not fit, one
  side pane shows beside the grid with a **Structure │ Inspector** switch in
  its head; narrower still the grid shows 8 bytes a row, then stands
  over the side pane.
- **Grid.** The code font, every row the same height with a faint
  stripe on every other row, the offset column as wide as the tag needs
  (`offset_digits`, at least four digits), the column heads (`00` to `0f`
  over the cells, `0` to `f` over the text) with the column under the
  pointer lit. Rules part the offset, the cells and the text.
- **Status strip.** The size and the selection, a note in amber (a
  refused edit, a bad Go to, a cut map), and at the right the legend: a
  swatch and a word for each kind of field this tag has
  (`tones_of`), the ones that do not fit counted as `+N`, named on
  hover. Read-only is the header's to say.

## How it works

- **The map.** `ByteMap::build` walks the tag's root layout as the Tag data
  tab does: every field is a node; a block's pair has its elements as
  children and each element its fields; a data reference has its bytes
  as a child. Fields and data bytes are the leaves a byte belongs to
  (`leaf_at`). A map holds at most `MAX_NODES` nodes and stops blocks
  `MAX_DEPTH` deep; past that the rest is unclaimed and the status strip
  says so. A tag with no layout shows every byte unclaimed; a structure BSP
  with no layout keeps its plain dump (`tags::bsp_hex`).
- **Tints.** Each leaf takes a quiet tint of its kind (`Tone`),
  neighbouring fields alternating in strength. Bytes nothing claims are
  faint, zero bytes dim. The selection is an accent fill, the cursor an
  accent outline (its nibble underlined while the grid has the keys), the
  byte under the pointer a light outline in both columns.
- **One selection.** The selection is one address, a `FieldAddr`
  (`app/field_addr.rs`: tag, path, region, byte range), the same the
  Tag data row, search, Changes and Back use (`BytesView::selected_addr`,
  `ByteMap::addr`). A path picks it (`BytesView::select_path`); a data
  reference's bytes are `path#data` (`ByteMap::by_field_path`).
- **Path bar.** The crumbs down to the selection (`ByteMap::crumbs`): a
  list by its name and count (`Sequences 59`), an element by its index and
  title (`12 reticle_sniper`), the field by its label. A crumb selects its
  node; the copy button copies the `FieldAddr` path. The tree names
  elements the same way (`ByteMap::words`).
- **Float values.** Structure shows the shortest decimal that reads
  back to the stored float, for example `0.4125` for a radius. The
  Inspector shows the full-precision value and copies it in full.
- **Descriptor / Data.** A data reference has two places: its descriptor
  (size and pointer) and its bytes. **Showing ( Descriptor │ Data N
  bytes )** moves the selection between them (`ByteMap::data_pair`).
- **Change steps.** The **‹** and **›** after **Changes** go to the change
  run before or after the cursor and select its field
  (`byte_map::step_change` over `byte_map::change_runs`); the count on
  **Changes** is the runs'.
- **Selection.** A click selects a byte, Shift+click or a drag extends,
  and arrows, Page Up/Down, Home and End move (Shift extends). A tree row
  selects its field's bytes. Either one selects that row in Tag data
  (`select_in_fields`, opening its lists with `PanelState::focus_field`);
  a row selected in Tag data moves the cursor and the tree to its bytes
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
  field's whole value, Disc, Saved and Draft are rows of one key/value
  table, each value wrapped where long, never cut, with a copy button;
  **Copy value** copies all of it and **Show in Tag data** selects its row
  there.
- **Interpretations.** The cursor read as i8, u8, i16, u16, i32, u32, i64, u64,
  f32, angle (radians shown in degrees), string ID (the map's string),
  tag reference (`group:name`), tag datum, fourcc and text, little-endian
  unless **Big-endian** is on (`byte_map::read_in`), a key/value row
  each, the value right-aligned in the code font with a copy button. A
  click on a value opens it for typing; Enter writes it (`byte_map::write_in`: a string ID
  by its string, a reference by `group:name` or `none`).
- **Edits.** Hex digits typed in the grid write the cursor's nibble; the
  digits typed without moving the cursor are one undo step (`TagWrite`'s
  `merge`). Cmd+C copies the selection as hex, Cmd+V writes hex at the
  cursor, **Copy as C** copies a C array. A tag that may not be written
  (a read-only tag) says why and takes no edit; a browsed map's tag is
  edited as the open map's is.
- **Find and Go to.** Find looks through the whole tag for hex, text or a
  value (i32, u32, f32, string ID, tag reference, datum), as the menu
  before the query says; Enter finds, hits are highlighted, and the up
  and down buttons step through them (finding first when nothing is
  found yet), at most 10,000. Go to
  takes a hex offset (`40`, `0x40`), a move (`+10`, `-10`), an address in
  the tag or a field path (`parts[1].value`).
- **Bookmarks.** The bookmark button marks the selection for the
  session; a click on its row in the inspector goes back.
- **Changes.** **Changes** marks each byte that differs from the loaded
  file and lists the changed runs by field, each with **Revert**, which
  writes the file's bytes back as one undo step.

## Interfaces

`tag.bytes` gives an agent what the lens shows
([Bytes and reset](agent-api/agent-api-methods-tags.md#bytes-and-reset)).
The method and the lens share `app::byte_map`.

| Param | What it adds |
|---|---|
| `path` | an element or a field (`tag_api::bytes_of`), the default; `path#data` is a data reference's bytes (at most 64 KiB), not its descriptor |
| `offset`, `len` | a range from the tag's start instead (to the end, at most 64 KiB) |
| `structure` | `fields: [{offset, len, path, tone, type, value, target?, tag?}]`, `fields_truncated` |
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
