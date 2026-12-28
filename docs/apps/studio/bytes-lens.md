# A tag's bytes

Status: Built. Not yet seen in a window: no build or run checked it.
Code: `crates/apps/studio/src/app/byte_map.rs` (the model, `ByteMap::build`, `bytes_json`), `crates/tools/tag-document/src/field_addr.rs` (`FieldAddr`), `crates/apps/studio/src/ui/screens/tag/bytes/` (the page: `Bytes`, `tree`, `find`, and `meaning`, its pane), `crates/apps/studio/src/ui/kit/hex.rs` (the grid). Tests: `crates/apps/studio/src/app/byte_map_tests.rs`, `crates/apps/studio/src/ui/screens/tag/bytes/tests.rs`, `crates/apps/studio/src/headless/tag_page.rs`, `crates/apps/studio/src/api/tests.rs` (`tag_bytes_*`).
Switch: none.

**Bytes** in the Tag screen's switch ([design/tags.md](design/tags.md)) shows
the tag as the bytes the game reads, each in the colour of the kind of field
it belongs to. The field picked is the form's own, both ways. An edit is the
tag editor's own write (`TagAction::Write`), so it is an undo step, it is
saved, and it goes to a paired game like any field's.

## Layout

```
 Weapon > blaster > Parts > 1 > Value        Edits apply to [Every level] [Find bytes] [as] [Form|Bytes]
┌ fields ──────────────┬─ 00 01 02 03 … 0F ─────────────────┬ Bytes  Changes  Used by  Uses  History ┐
│ blaster         0x40 │ 000000  00 00 20 40 01 00 …  .. @.. │ Field    Value                          │
│   Speed         0x00 │ 000010  63 6D 74 69 03 00 …  cmti.. │ At       [0x24        ]                 │
│   Flags         0x04 │ 000020  FF FF FF FF 09 00 …  ...... │ Length   4 bytes                        │
│   Mode          0x06 │                                     │ v Reads as                              │
│ v Parts, 2      0x08 │                                     │   Number        [0             ]        │
│   > 0           0x10 │                                     │   Whole number  [9             ]        │
│   v 1           0x1C │                                     │   Bytes         [09 00 00 00   ]        │
│       Item      0x1C │                                     │ v Compare with                          │
│       Value     0x24 │                                     │   Copy  [The disc v]                    │
│                      │                                     │   There 04 00 00 00  4                  │
│                      │                                     │       [Put this back] [Next difference] │
│                      │                                     │ v Colours                               │
└──────────────────────┴─────────────────────────────────────┴─────────────────────────────────────────┘
 Type to overwrite. Tab goes to the next field …          0x24 to 0x27   4 of 64 bytes   1 change
```

| Part | Is |
|---|---|
| Fields (`tree`) | The tag, then a row for each field with how far in it starts. A list's entries stand under it. A row picks its bytes; a double click goes to what it points at |
| Bytes (`kit::hex`) | Offsets, 16 bytes to a row, their letters. Only the rows in sight are read and drawn |
| Bytes pane (`meaning`) | What the bytes picked are and read as, the same bytes of another copy, and the colours. Right-click **Field** for the reference actions and **Data and resources** |
| Bar (`find`) | **Find bytes**, and what it looks for: bytes, text, a number, a whole number, a name or a tag |
| Status bar | What the keys do, or why something was not done; where the bytes picked are, how many, and how many runs differ from the saved tag |

The fields are 264 points wide until their edge is dragged. Where both do not
fit they shrink to 160, then the grid has 8 bytes to a row, then the grid
stands alone (`bytes::share`).

## Keys and pointer

| Do | What happens |
|---|---|
| Click a byte | Picks its whole field, with the caret on the byte. In data it picks the byte |
| Shift and click, or drag | Picks a range |
| Arrows, Page Up and Down, Home, End | Move the caret; with Shift they pick |
| Hex digits | Overwrite, one digit at a time |
| Tab, Shift Tab | The next field and the one before, past padding |
| Return, or a double click | Goes to a list's entries or to data, or opens the tag that is named |
| Command C, Command V | Copies as hex, and writes hex from the first byte picked |
| Command A | Picks every byte |
| Right click | Copy, **Copy as C**, Paste, **Put back**, and where it points |
| Command F, then Return, Up and Down | Finds as you type, then walks what was found |

## How it works

- **The map.** `ByteMap::build` walks the tag's root layout as the form
  does: every field is a node; a list has its entries as children and each
  entry its fields; a data reference has its bytes as a child. Fields and
  data are the leaves a byte belongs to (`leaf_at`). A map holds at most
  `MAX_NODES` nodes and stops lists `MAX_DEPTH` deep; the fields say when
  the rest are not listed. A tag with no layout has its bytes and no fields.
- **Colours.** Each leaf's bytes are in its kind's ink (`Tone`,
  `theme::BYTES_*`), a zero dim. The bytes picked have the selection's
  ground, those found a gold one and those that differ from the saved tag a
  blue one, as numbers are blue ink.
- **One selection.** `Bytes::sync` follows the row selected in the form, and
  `select_in_fields` selects the field picked here, with its lists open.
  **Show in Bytes** on a row of the form comes here, and so does `tag.view`
  with a `field` while Bytes is in front. A data reference's
  bytes are `path#data` (`ByteMap::by_field_path`).
- **Edits.** Digits typed without moving away are one undo step
  (`TagWrite`'s `merge`). A pointer or a count can be read and not typed
  over (`Bytes::refusal`), nor can a tag that may not be written.
- **Reads as.** The bytes as the field's own kind first (a name, a tag, an
  angle in degrees), then as a number and a whole number, as bytes and as
  text. In a field of several numbers it is the one the caret is in
  (`meaning::part`). What is typed is written on Return or on leaving the
  box (`byte_map::write_in`); a name goes through `TagAction::SetString`.
- **Compare with.** The disc (`TagDoc::read_disc`), the saved tag, a kept
  point (`App::checkpoint_bytes`) or another tag of the class, from the same
  offset. **Next difference** walks the runs that differ
  (`byte_map::diff_runs`) and starts again at the end. Its tooltip shows the count.
- **At.** Takes a hex offset (`40`, `0x40`), a move (`+10`, `-10`), an
  address in the tag or a field path (`byte_map::go_to`).
- **Find.** Looks through the whole tag, at most 10,000 places.

## Interfaces

`tag.bytes` gives an agent what the page shows
([Bytes and reset](agent-api/agent-api-methods-tags.md#bytes-and-reset)).
The method and the page share `app::byte_map`.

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

- The grid shows the tag's own bytes (`address` to `address + size`). A list
  or data kept outside them is listed and not gone to.
- A map with more than 4096 nodes is made again when the tag's shape changes
  (`TagDoc::shape_rev`), a smaller one on every edit.
- Another copy is read field by field (`app/byte_place.rs`): an entry that a
  list's edit moved is set beside itself, one the copy lacks reads "No such
  bytes" and counts as a difference. The marks of what is changed and **Put it
  back** go by the same places. Another tag is read by the field's path; where
  its lists and data start is not compared, only how many entries they have.
- Numbers are little-endian, as the game reads them. `tag.bytes` with `big`
  reads the other way.

## Related

[design/tags.md](design/tags.md) (the Tag screen),
[tag-editing.md](tag-editing.md) (the form and its selected row).
