# Tag editing: the field panel in plain words

Status: Design. T1 (effect words, `play::tag_sync::Effect`), T2 (the row model, `fields::rows`, and the extended `tag.data`), T3 (the Unnamed fields group, **Show unnamed fields**, **Show as** and `tag.view`), T4 (`label=`, `unit=`, `title=`, `axes=` and section titles in the definitions), T6 (the pick dialog, `fields::picker`, the switches summary and unnamed bits, and `tag.choices`), T7 (the filter row, the hit list, the budget message and `tag.find`), T8 (the Bytes lens following the selected row, **Reset to file value**, **Show bytes**, `tag.bytes` and `tag.reset`), T9 (the header's kind title, path and unsaved count, the link lines, the changed rows' `Sent`, `Waiting`, `Not sent` and `Sent · Not known`, the developer facts folded, and section titles), T10's `tag.names` (`api/tag_names.rs`) T5 (element rows with titles, one open at a time, the filter, **Open alone** and breadcrumbs, `element` in `nav.*`, `tag.elements`) T11 for `shad` (a bitmap slot's `image` and `lod_offset` with the `bitmap` datum; every other group has no `applies` yet) and T13 (`theme::panel_body`, `theme::bounded_list` and every panel in "Panels on short windows") are built; the rest is not. A switches field's hex word is in Field details, under Developer details. `tag.view` takes `tag`, `path`, `field`, `search`, `changed`, `unnamed` and `show_as`. "The built panel" describes the panel before T1, the code the slices replace.
Code: `crates/apps/studio/src/fields.rs` (`panel_with_marks`), `crates/apps/studio/src/fields/row.rs` (`rows`), `crates/apps/studio/src/fields/find.rs` (`find`), `crates/apps/studio/src/ui/tags.rs` (`fields`, `hex`), `crates/apps/studio/src/play/tag_sync.rs` (`effect`), `crates/apps/studio/src/api/tag_fields.rs`. Tests: `crates/apps/studio/src/app/tag_tests.rs`, `headless::tests::the_tags_tool_edits_a_field_through_its_widgets`.
Switch: none.

The field panel shows a tag as rows a person can read: a name in words, a
value with its unit, and, only while a game is connected, when the change
takes effect. Fields nobody has named are folded away per element and
stay reachable. The panel, the inspector and the agent API read one row
model, so what a person sees and what `tag.data` returns are the same
rows. The one rule that must hold: the panel never hides that something is
unknown, read-only or unsent; it says so once, in plain words, in a place
that does not repeat on every row.

The editor is Dear ImGui (`dear_imgui_rs`) on wgpu, native Rust
([editor.md](editor.md)). Nothing here needs a web view.

## The built panel

Each finding names the code that produces it. Labels are **Code** unless
marked.

| # | What a user meets | Where it comes from |
|---|---|---|
| 1 | A pill reading `Poke, unknown` under almost every field name. The four pill texts (`Poke, unknown`, `Poke, each frame`, `Poke, next use`, `Poke, next creation`) name the transport, not the outcome. | `play/tag_sync.rs` `class`, drawn by `fields.rs` `Cx::label` through `theme::link_badge` |
| 2 | The pill shows with no game connected. `Cx::label` asks only whether the tag is editable, never whether a game is paired. | `fields.rs` `Cx::label` (`if self.editable`) |
| 3 | Every editable row is two lines: the name, then the pill with the widget beside it. `ui.text` is followed by the pill's `ui.dummy` with no `same_line`. | `fields.rs` `Cx::label` |
| 4 | Almost every field reads "unknown" because 3 of about 4,850 definition field lines carry `applies=`, all in `shad.txt`. | `rg -c 'applies=' crates/formats/tag-defs-data/defs/*.txt` |
| 5 | Unnamed fields sit between named ones, labelled `+0x14`, `tagref +0x3c`, `f32 +0x1c`, `block +0x98`. All retail groups have definitions. Use `tag.names` to count unnamed fields and list their paths by group. | `registry.rs` `fill`, `unnamed_label`; `defs.rs` `FieldDef::typed_only` |
| 6 | A field with a written description but a typed-only name (`scalar_20`) shows as `f32 +0x20`; the description is only in the tooltip. | `registry.rs` `merge` (`named = !f.typed_only() && ...`) |
| 7 | Names are identifiers: `lod_offset`, `base_map`. Section rules read `unit.obje`. Type words in tooltips are `? 4`, `enum16`, `block 0x50`. | `fields.rs` `Cx::element`, `registry.rs` `Kind::label` |
| 8 | No units. A float is `%.4f` with nothing after it; only angles get `deg`, chosen from the field's name. | `fields.rs` `Cx::float`, `registry.rs` `hint` |
| 9 | A block shows one element at a time behind an `element` number box. Elements have no titles, so finding "the second barrel" means stepping and reading. The header reads `parts  · Reload  [2]`. | `fields.rs` `Cx::block` |
| 10 | An enum shows `2: weap` in a combo. Unnamed values are left out of the list, so a value outside the names cannot be picked. | `fields.rs` `Cx::field`, `Kind::Enum` arm |
| 11 | A flag set is a raw hex word, then one checkbox row per named bit. An unnamed bit shows only when set, so it cannot be turned on from the panel. | `fields.rs` `Cx::field`, `Kind::Flags` arm |
| 12 | The tag picker is a combo listing `group: name` rows, cut at 400 with `... type to narrow the list`. Groups are four-character codes. | `fields.rs` `Cx::picker`, `PICKS` |
| 13 | There is no search inside a tag. The only filter (`TagsUi::filter`) narrows the tag tree. | `ui/tags.rs` `all_tags` |
| 14 | The bytes pane follows the mouse: `PanelState::hovered` is cleared each frame, so moving toward the pane changes what it shows. | `fields.rs` `panel_with_marks`, `ui/tags.rs` `hex` |
| 15 | "Show as float / integer / hex" for an unnamed span is a right-click menu with no sign that it exists; the choice is not kept and the API cannot reach it. | `fields.rs` `Cx::unknown`, `PanelState::views` |
| 16 | The header leads with the datum, the address and the byte size, then `layout weap: N named fields, M by offset` and a `padding` checkbox. | `ui/tags.rs` `fields` |
| 17 | Nothing on a row says whether the value differs from the file, and nothing puts one field back. Whether a change is saved, sent or waiting is in the tree's `*` and `[Pending]` marks and the Game panel. | `ui/tags.rs` `RowView::marked`, `ui/play.rs` |
| 18 | `tag.data` rows carry `name, offset, kind, size, value, description`: not whether a field is named, editable, changed, or when it applies. | `api/tag_fields.rs` `fields` |

Before, for an editable tag with no game running (invented tag and
values, the fixture of `app/tag_tests.rs`):

```text
weap  objects\test\blaster
0xe1230045  at 0x00001200, 64 bytes  *edited
[Export...] [ ] references [ ] resources [Import over this tag...]
layout weap: 4 named fields, 9 by offset  [ ] padding
----------------------------------------------------------------
kind
(Poke, unknown)           [          1          ]
flags
(Poke, unknown)           0x0003
                          [x] loud
                          [x] quiet
+0x8
(Poke, unknown)           [       0.4500        ]
+0xc
(Poke, unknown)           [     0x8123ab00      ]
tagref +0x10
(Poke, unknown)           [ none              v] [o]
+0x18
(Poke, unknown)           [          0          ]
v parts  · Reload  [2]
    element [ 0 ] [-] [+]  [+ Add] [Duplicate] [Remove]
    +0x0
    (Poke, unknown)       [          0          ]
    datum +0x4
    (Poke, unknown)       [ none              v] [o]
    shape
    (Poke, unknown)       [ 0: box            v]
    +0xa
    (Poke, unknown)       [          0          ]
```

## How it works

### One row model

`fields::rows` (new, `crates/apps/studio/src/fields/row.rs`) turns one
element into `Vec<Row>` with no UI calls. `panel_with_marks` draws rows;
`api/tag_fields.rs` serialises the same rows. A tag root's rows come in
display order (`registry::display_order`): a field with `beside=` follows
the field it names, and a tag not in Halo 3's format (`TagEntry::format`,
Halo 2's unless the map's format table marks it, `TagDoc::set_formats`)
hides the extension ([tag-definitions.md](../../formats/tags/tag-definitions.md),
"Engine extensions"). A block element's rows are in byte order. A `Row` has:

| Part | Content | Source |
|---|---|---|
| `label` | The name in words: `Bounding radius`, `LOD offset`. | `Field::label` (below) |
| `name` | The path token, unchanged: `bounding_radius`, `+0x14`. | `Field::name` |
| `named` | Whether a definition names the field. | `Field::named` |
| `type_words` | One of the words in the type table. | `Kind`, `Hint` |
| `unit` | A unit word or none. | `Field::unit` (below) |
| `value`, `file_value` | The value, and the value in the loaded file when they differ. An angle's are degrees, its stored radians in `raw` (`raw_unit: "radians"`). | `tag_api::value`, `TagDoc::read_source`, `row::degrees_json` |
| `mark` | The change bar: `unsaved` (the draft differs from Saved), `edited` (Saved differs from Disc: a package changes it), `unknown` (a choice value nothing names), or none. | `row::mark` |
| `read_only` | None, or the reason as a sentence. | `TagDoc::refusal`, `Kind::is_structural`, the scenario owner rule |
| `effect` | When a change takes effect (below). | `tag_sync::effect` |
| `live` | With a game connected and the field changed: sent, waiting, or refused, with why. | `play::issues::IssueIndex` |
| `description`, `evidence` | The definition's `doc` and its meaning text. | `Field::doc`, `Field::meaning` |

Each section starts with a 26 pt title row and a hairline. Its
[Sheet rows](design-standards.md#the-sheet-row) have a change bar,
a label with `?`, a typed control and space for a note. The label column
is 220 pt across all sections, 180 below 720 pt of form width. A form
under 480 pt puts every control below its label.

The 24 pt wells sit 2 pt apart. They use the panel fill, a 1 pt line
and 2 pt corners. Set values use `TEXT` and unset values use `DIM`.

Every row ends in a faint `⋯` that brightens on hover or selection.
Changed editable rows have a reset in the slot before it.

The description, type, storage and range, path, offset and length,
the Disc and Saved values (`row::values`) and the evidence are in the `?`
popover and the Field details pane, not on the row; a field the preview
reads (`row::fed_by`: an object's model, a model's render model) carries
an eye there. Saved is the loaded file's value (`row::saved_bytes`, the
seam the change records fill), so Edited and **Reset to disc** wait on
packages that change a field.

The row menu (`⋯`, or a right-click on the label) holds **Copy value**
(the whole value, an angle in degrees), **Copy path**, **Copy n fields**
and **Paste**, **Reset to saved** (`tag.reset`), **Reset to disc**, **View
as** for a float run, **Show as...** for an unnamed value and **Show in
Bytes**.

Type words, shown in tooltips, details and `tag.data`:

| `Kind` | Words |
|---|---|
| `Int` | `Whole number` (with `0 to 65535` style range in details) |
| `Float`, plain | `Decimal number` |
| `Float`, `Hint::Angle` | `Angle` |
| `Float`, `Hint::Colour`; any field with a colour `view=` word | `Colour` |
| `Float`, `Hint::Bounds` | `Range` |
| `Enum` | `Choice` |
| `Flags` | `Switches` |
| `StringId` | `Name` |
| `TagRef`, `Datum` | `Tag reference` |
| `Block` | `List` |
| `Data` | `Bytes` |
| `Raw`, `RawSize`, `Bsp`, `Word` | `Internal value` (always read-only or raw) |
| `Unknown` | `Unnamed value` |
| `Pad` | `Padding` |

A `u8[32]` or `u8[256]` (Halo's `string` and `long string`) that holds
printable ASCII up to its first NUL, and only NULs after, is one text box
(`fields::row::fixed_text`), written back NUL padded with one NUL at least
(`fixed_text_bytes`); other runs and bytes that are not text stay a box a
number.

Numeric arrays use the definition's `axes=` labels. Two-value bounds
default to `min` and `max`. Each label is faint inside its box's left
(`X Y Z`, `min max`), never a coloured bar. `tag.data` returns these
names in `axes`.

### When it takes effect

`tag_sync::class` becomes `tag_sync::effect`, returning an `Effect` and
the reason. The Poke strings are deleted. Each effect has an id for the
API, a short chip for the row, and a sentence for tooltips, details and
the Pending tab:

| Id | Chip | Sentence | From |
|---|---|---|---|
| `now` | `Now` | `Applies now.` | `applies=frame` |
| `next_use` | `Next use` | `Applies the next time the game uses it.` | `applies=use` |
| `next_spawn` | `Next spawn` | `Applies when the object next spawns.` | `applies=creation` |
| `reload` | `After reload` | `Applies after reload.` then the reason | the reload rules in `tag_sync::class` |
| `not_known` | `Not known` | `Not known; reload to be sure.` | no `applies` |

What a row shows depends on the game link (`app.pairing.published`):

| Link | Row | Header line |
|---|---|---|
| No game, or a game on another map | No chip. | `Changes are saved with the map.` |
| Connected, View | A changed field shows `Waiting`; an unchanged one has no chip, its effect in its help and tooltip. | `Game connected, viewing. Changes wait in Pending until you turn Edit on.` |
| Connected, Edit | The same chips. A changed field shows `Sent`, `Waiting for reload` or `Not sent`, with the reason in the tooltip. | `Game connected. Changes are sent as you make them.` |

No row has a chip until it is changed: a chip on every row says
nothing. The effect of an unchanged row is in its help, its tooltip and
`tag.data`. The unknown is still named in three places: the
header adds `Fields with no mark are sent at once; when the game reads
them is not known. Reload the map to be sure.`, the changed row reads
`Sent · Not known`, and the details pane and `tag.data` give the
`not_known` effect for every such field.

The share of `not_known` falls through data, not UI: `applies` is
inherited. An `applies=` on a `group`, `struct` or `block` line gives
that effect to every field below it that has none of its own, with the
evidence in that line's meaning text
([tag-definitions.md](../../formats/tags/tag-definitions.md)). A block whose
engine reader runs on each use is marked once.

Block and data rows have the `reload` effect when a game is connected,
and a chip only once changed. The word `Reload` leaves the block header.

### Names, labels and units

`registry::Field` gains `label` and `unit`; `defs::FieldDef` gains the
attributes that feed them. The parser refuses an unknown word in each, as
it does for `applies`.

| Attribute | On | Meaning |
|---|---|---|
| `label="..."` | a field | The label when the derived one is wrong. |
| `unit=<word>` | a numeric field | One of `seconds`, `ticks`, `world_units`, `world_units_per_second`, `degrees`, `degrees_per_second`, `fraction`, `percent`, `pixels`, `count`, `index`. |
| `min=<n>`, `max=<n>`, `step=<n>` | a numeric field | Its range and slider step ([Ranges](#ranges)). |
| `axes=<a\|b\|...>` | an array | Component letters. |
| `title="..."` | a `group` or `struct` line | The kind in words: `Weapon`, `Object`. |
| `title=<field>` | a `block` line | The element field whose value titles each element. |
| `applies=` | field, `block`, `struct`, `group` | As above, inherited. |

The derived label is the name with underscores as spaces, the first
letter upper case, and the words of a short list in upper case (`LOD`,
`HUD`, `AI`, `BSP`, `ID`, `FOV`, `UV`). `degrees` means stored in radians
and shown in degrees; it replaces the name match in `registry::hint` for
fields that carry it. A typed-only name with a `doc` (finding 6) is a
naming gap, closed by giving the field a name, not by a UI rule.

Section rules use the struct's `title` (`Object`, `Unit`, `Weapon`), and
the tag header uses the group's (`Weapon`). A group or struct without a
title shows its code.

### Ranges

`min=`, `max=` and `step=` on a field line give `registry::Field::range`
(`defs::Range`). The range is inclusive and in the shown unit: degrees for
an angle stored in radians. Every component of an array shares it. A
field without a range takes its storage type's.

| Where | What it does (`app/field_range.rs`) |
|---|---|
| `tag.data` row | `range: {min, max, step, unit, words}` or null; `out_of_range` true when a component of the value lies outside |
| `tag.set` | refuses a number outside: `<field>: <value> is out of range: <words> (force: true writes it anyway)`; `force: true` writes it |
| The form | the range in the row's `?` (`0 to 1`, `-90 to 90 degrees`); a whole number's box takes only whole numbers inside it (`row::int_bounds`); a typed number outside is refused, the box outlined in the error tone and `1.5 is out of range: must be 0 to 1.` under the row; a stored value outside reads `Outside its range (0 to 1): kept as it is.` in amber |
| `step` | a slider hint; no value is refused for it |

A value out of range is flagged, never clamped: a retail value outside
the range reads back as it is and shows `out_of_range`. A float compares
at four places after the stored single is read back, so a typed `0.3`
is not refused at `max=0.3`.

The definitions give a range only where it is certain
([tag-definitions.md](../../formats/tags/tag-definitions.md), "Editor
attributes"); the panel's sliders and inline errors read the same
`range`.

### Unnamed fields

A link at the foot of each section or list element reveals its unnamed
fields, reserved values and padding (`fields::row::split`,
`fields::hierarchy::foot`). It counts fields and padding bytes separately.

```text
> 3 unnamed · 1 reserved · 5 bytes of padding
```

Rows appear in offset order. A value without a name shows its type and
offset, such as `Value at +0x14`. **Show as** offers Decimal, Whole number
and Hex. The editor keeps the choice per group and offset and reports it
in `tag.view`.

Reserved fields and padding are read only. Focus, an edit, a Pending
mark or a search hit opens the foot. The toolbar's **Unnamed** chip opens
the storage rows of every expanded section and stays with the layout. Where no field has
a name, unnamed values appear under `No field of this kind of tag has a
name yet.`

Raw hex is on demand, never the default view: the Field details pane
shows the selected field's bytes, and **Show bytes** on an element's
header opens the element's bytes there with the selected field lit.

### Lists (blocks)

Each list starts with its name, its count and its commands at the right
in a fixed order (`Cx::bar_cluster`). Tag data uses the field row's
background. The inspector gives the list a header band.

```text
v Parts   2 elements · 0–1  of 4   [0  kit] [1]       [+][⧉][🗑][↑][↓][…][⋯]
|   Parts 0  kit  ·  edits need Export map
|   Item        [kit · Item collection        ] [Open] [Clear] […]
```

| Button | Does | Label |
|---|---|---|
| **+** | Add a blank element at the end | `##block-add` |
| **⧉** | Duplicate the element shown | `##block-duplicate` |
| **🗑** | Delete the element shown, or the picked chunk | `##block-delete` |
| **↑** **↓** | Move the element shown, or the chunk, one place | `###block-up`, `###block-down` |
| **…** | **More** for the shown element. The form offers insert, copy, cut, paste, moves, delete, list commands, comparison with other tabs, **Show bytes** and **Open alone** on the open map. The inspector offers **Show bytes** | `…###block-more` |
| **⋯** | Field actions, including **Copy list** and **Paste at end**. Reset individual fields inside the list | `##row-more` |

The field menu stays visible. An open list shows the element commands
always, a folded one while its line is hovered. An empty list has **+**
and, on the form, **Paste**. A disabled command says why on hover.

The icon buttons are
`theme::icon_button` squares one control high, 2 points apart
(`theme::SEGMENT_GAP`). A list too long for tabs has the stepper
(`< 2 of 5 >`) after the count, whose button lists the elements, with a
filter past 12.

A list a tab has not opened or folded yet opens as the last list of its
kind was left (`Settings::open_lists`, by group and path without indices,
`weap:parts.bones`, saved with the layout); opening or folding one
remembers it for the next tag of the group.

The list line reads the count, the indices and the room apart
(`893 elements · 0–892   of 2,048`). An open list shows by its count
(`fields::table::Opens`):

| Elements | Opens as |
|---|---|
| 0 | `No elements`, with **Add** and **Paste** on its line |
| 1 | the element's rows, no strip |
| 2 to 8 | tabs, a chip each (`0  kit`), on the line when they fit, else under it, and the element's rows; a strip too long for its own line adds the stepper |
| 9 and up | the element table, 8 rows tall, with the element's rows under it |

The element table builds only the rows in view, so a list of 19,365
costs what 8 rows do. It has a filter (`=0.65` matches a value), a jump
box, header sorts that keep the real indices, changed marks, picked
rows and typed cells. Equal titles are told apart by the first field
that differs (`fields::titles`). The line over the element says where a list change is
kept, a full list's Add and Duplicate say `(full)` on hover, and runs each command
as one undo step that copies nested lists deep and renumbers the fields
holding an index into the list (`app/tag_structure.rs`).
[The form](editor-tags.md#the-form) lists each control.

Embedded tool panels show elements in rows labelled `index  title`.

- The title is the value of the block's `title=` field. Without one it is
  the first named `Name` or `Tag reference` field's value. Without either
  the row shows the index alone.
- A list of one element shows that element's fields directly.
- With more, one element is open at a time, below its row. A long list is
  clipped (`ListClipper`) and has a filter box over titles once it has
  more than 12 elements.
- **Open alone** on an element shows that element as the whole panel and
  adds it to the breadcrumbs. This is `fields::panel`'s existing `path`
  argument, which the Tags tool passes as empty.
- The Tags form also offers reorder and clipboard commands.
  [The form](editor-tags.md#the-form)
- **Add**, **Duplicate** and **Remove** stay, on the list's header row and
  on each element's row. A disabled one says why in its tooltip
  (`TagDoc::block_refusal`).

Empty lists fold to one line, `Parts    empty`, and do not expand.

### Choices, switches and references

A choice opens a picker dialog: a modal with a search box, the list, and
Cancel. In the search box, Up and Down highlight matches and Enter
applies the highlighted result. An empty result never clears a reference.
Choose **No tag** explicitly to clear it.

- **Choice (enum).** The well fits the longest named option and current
  value plus the chevron, up to 280 pt or the available width.
  The picker lists every named value. A value named by a tag group's code
  (`weap`) shows the group's kind name (`Weapon`). A value with no name
  reads `Unknown (7)` with an amber bar, kept until it is changed (the row
  model's text, and the picker's, is `Value 7 (not named)`), and **Enter a
  number...** sets any value the field's width holds.
- **Switches (flags).** The row is an L well that counts named and
  unnamed apart (`2 of 13 on: Does not cast shadow, Hidden +1 unnamed`,
  `row::flags_well_text`); a click opens the check list under the row,
  from the control's x, and closes it again. Named bits are checkboxes in
  two columns, then **Unnamed bits (n)** folded (`3 on`), with every
  remaining bit as `Bit 7`, set or not. Over 16 switches the list leads
  with a filter box. The row model's `summary` keeps the long text for
  `tag.data`. The hex word is in details.
- **Tag reference.** The row is an L well: the kind's glyph, the tag's
  name and kind, the whole path in the tooltip, then **Open** and
  **Clear** at fixed x. Click the well for the picker, **Open** to follow
  the reference with Back, or **Clear** to set it to the format's empty
  value (`0xffffffff`, its kind word kept). A tag dragged from the tag
  list onto the well sets it when the field takes its kind. The row menu on Tag data
  (`⋯`) holds **Choose tag...**, **Open in new tab**,
  **Copy name** and **Import...** ([editor-tags.md](editor-tags.md), "The
  windows and the panel"). A reference is in one of four states (`reference::State`,
  `tag.reference`'s `state`): a tag; `None`; `Unused (0)`, a reserved zero
  the format keeps where a definition has a bare datum over an empty
  block's address, shown only, with no Clear (`clear` refuses it); or a
  tag the map lacks, a red well naming its kind and id with **Copy** in
  Open's place. The picker is one dialog, no second step:

  ```text
  Now   itmc:objects\test\kit
  [All kinds | Item collection | Equipment]        (tabs, or a menu when they don't fit)
  [Search · ↑ ↓ to choose · Enter to apply      ]
  Recent  [▣ kit] [▣ frag_grenade]
  No tag
  itmc:objects\test\kit                           (the field's tag, scrolled to)
  ...
  [Open in tab]  Cancel
  ```

  It lists the map's tags of the allowed groups with no cap (clipped),
  **No tag** first, and opens scrolled to the tag the field holds. The
  search matches every word against the tag's group, path and kind name
  (`weapon rifle`); a tag whose name starts with the first word comes
  first, then one whose name holds a word, then the rest, each in the
  map's order (`picker::tags`, which `tag.choices` answers too). The kinds
  are tabs in place (`controls::choice`, `pick-kind-n`). With no search,
  **Recent** offers up to 8 of the open map's recently visited tags the
  field takes (`App::saved_tags`, `picker::recent`, `pick-recent-n`), one
  click each. A click or Enter picks; **Open in tab** opens the
  highlighted tag, else the field's, in a tab beside and leaves the field
  as it is.
- **Name (string ID).** An M text box. Text the map lacks says `New
  string` inside the box before it is committed; **Add as new string
  ID** writes it.

### Number runs

A number sits flush right in a 96 pt well in 12 pt Mono
with a faint unit inside the right edge (`1.00 °`). Zero and default
values use `DIM`. Other numbers use `TEXT`. At rest a decimal trims
trailing zeros to two places, with zero and large integers shown as
`0` and `10000`.

Click to type at full precision, use Up and Down to step (Shift for
ten) or drag sideways past 3 pt to scrub.
A whole number refuses a fraction: `2.75` stays in the box,
outlined in the error tone, with `2.75 is not a whole number` under the
row, and is never stored as `2` (`sheet::integer`); `tag.set` refuses it
too. Its range is the storage type's (`row::int_range`, shown in `?`).

An angle is stored in radians and shown in degrees with the `°` unit;
`tag.data` answers `value` in degrees and `raw` in radians, and
`tag.set` takes degrees unless `raw: true`. A run of two or three shares
the value width, its boxes equal with the axis letter inside; a longer
run takes the wide width. A range whose min is above its max is saved as it is,
with an amber note under it.

### View as and the math popover

Any run of 2 to 6 floats (a vector, `Position bounds` of 6, `Texcoord
bounds` of 4) has a **View as** submenu in its row menu, never a button
on the row (`fields/view_as.rs`, `fields/view_as_ui.rs`):

| View | Fits | Reads as |
|---|---|---|
| Vector 2, 3, 4 | 2, 3, 4 | `(x, y, z) . length L` |
| Bounds | even | min and max per axis, interleaved `x0 x1 y0 y1 z0 z1`: `x -151.4...151.3 . y ... . size 302.7x...` |
| Rect | 4 | `x y width height` |
| Colour RGB, RGBA | 3, 4 | `#rrggbb[aa]`, channels 0 to 1 |
| Angle (degrees), (radians) | any | stored in radians; shown in degrees or radians |
| Quaternion, Euler angles | 4, 3 | `x y z w`; three angles in degrees |

The choice is kept per tag type and field path (the element path without
its indices and the field's name, `mode:sections.bounds`,
`fields::view_as_key`) in the editor's settings file, the
`[Studio][Tags]` section, as `ViewAs=<key>=<id>`; it holds for every tag of
the kind and every element of a list. **Numbers** clears it. A viewed row
shows the summary line in a field in place of the boxes; a click on it
opens the math popover, as **Math...** in the row menu does.

The popover (`Cx::math_popover`) holds a working copy of the run
(`view_as::Draft`):

- The view chips, the **Metres** switch for lengths (one world unit is
  3.048 m; the numbers are shown and typed in metres and written back in
  world units), and one box per component under its name (`x0 x1 y0 y1`).
- The summary and the derived numbers: length and normalised; bounds' centre,
  size, area (two axes) or volume (three); a rect's edge, centre and area;
  a colour's hex, bytes and luminance; angles in the other unit; a
  quaternion's length and Euler angles.
- A vector arrow, bounds or rectangle preview, angle dial or interactive
  RGB picker. The RGBA view edits alpha last. A pick stays in the draft
  until **Apply**. **Math...** opens on the angle or bounds view for
  fields with those hints unless the user has chosen a different view.
- Operations: **Scale** (bounds and a rect about their centre), **Offset**,
  **Normalise** (a vector to length 1, a colour into 0 to 1, an angle into
  half a turn either side), **Swap min/max**, **Reset**, and an
  **expression** per component (empty keeps it). An expression reads the
  old values by name (`x y z w`, `x0 x1 y0 y1`, `r g b a`, or `c0 c1 ...`)
  and has numbers, `+ - * / ^`, brackets, `pi`, and `abs sqrt sin cos tan
  floor round rad deg min max pow`: `x*2`, `x+0.5`, `max(x0, 0)`.
- **Apply** writes the run through the field panel's own edit
  (`Cx::write`, then a seal): one undo step, refused with the tag's own
  refusal on a tag that cannot be written.

### Finding a field

The search field leads the toolbar under the tabs ([The tag sheet](#the-tag-sheet)),
280 wide or half the toolbar if that is less (`tags::toolbar`, `FIND_W`).
After a hairline come two chips, lit while on: **Changed** (`Changed 3`,
the unsaved count, while the tag has changes) and **Unnamed** (show the
unnamed fields). After another hairline, **Compare** (Off, Saved, Disc;
[Compare](#compare)); at the right end, two chevrons open or fold every
list when the element has lists. Where they do not all fit, **Unnamed**,
**Compare** and the lists' buttons go into `⋯` at the right
(`tag-toolbar-more`) and the search keeps at least 160.

| Toolbar at 1440 | |
|---|---|
| `[ Find a field  Cmd+F ] │ (Changed 3) (Unnamed) │ Compare [Off│Saved│Disc]      ⌄ ⌃` | search, filters, compare, open and fold all |

While it holds a query (or **Changed** is on) the results stand beside the
form, in the outline column (`ui/tags/search.rs`); on a narrow page, in the
form under the search. The form keeps its rows and scrolls to a hit.

```text
 OUTLINE COLUMN, searching                FORM (unchanged, scrolls to the hit)
 [Names] Values  Changed  Refs
 In: Whole tag v
 FIELDS . 1
 Strip index          19,365 elements    one hit for a field 19,365
 Collision BSP > Leaves > Triangles      elements hold
 VALUES . 0
 Searched 5,000 of 19,365 . Triangles . 0 hits
 [ Continue ]  Search all
```

| Part | Does |
|---|---|
| **Names** | the schema (`fields::find::Schema`): every field of every layout once, with the lists it lives in and how many elements hold it. Complete and instant on any tag; built once per tag revision and scope. Then the values, as **Values** |
| **Values** | the value walk (`fields::find::ValueWalk`): each element's value text (a number, a choice, the switches on, the referenced tag's name). A query starting `=` asks for values only (`=auto`, `=0.5`) |
| **Changed** | the tag's change records (`fields::find::changed` over `App::tag_records`), not a walk: complete on a structure BSP. The **Filter** menu's **Changed only** is the same switch |
| **Refs** | the values of references |
| **In:** | **Whole tag**, or **This element**: the element the form shows, its lists included. A search begun inside a list element starts there |
| Frontier | the walk runs 4 ms a frame, shows hits as found and prints `Searched 5,000 of 19,365 . Triangles . 0 hits`. At 5,000 list items it waits for **Continue** (5,000 more) or **Search all**; it never stops on its own short of the last element |
| A result | two lines: the label and the value on the first, each cut to its own column with an 8 pt gutter between (`search::columns`), so a value never stands over its label; the lists or crumbs on the second, folded in the middle; the whole text on hover |
| Picking one | a click or Enter takes the form there (a name hit to its first element) and selects it; the list stays. Up and Down step the list, Cmd+G and Shift+Cmd+G step it from anywhere on the page, Escape gives the outline back with the query kept |
| Nothing found | `No field matches "xyz" in Whole tag` with **Clear** and **Search values instead** |
| Per tab | the query, chips, scope, results and selection are the tab's (`TagView::find`); another tab starts empty. A new keystroke, scope, chip or tag revision drops the older walk |

`tag.find` answers the same three with `mode`: `names` (`fields`, each with
its `pattern`, first `path`, `lists` and `elements`), `values` or `refs`
from a cursor (`from`, `budget`; answers `searched`, `total` and `next`,
null past the last element) and `changed`. Without `mode` it answers the
panel walk `tag.view` and the command bar use: every element of every list
from the element shown, to depth 12 and 5,000 elements, cut with `Search
stopped after 5,000 list items. Open a list and search there.`

Breadcrumbs sit under the header: `Weapon blaster > Parts > 1 barrel`.
Each crumb goes there. Back and Forward (`nav.back`, `nav.forward`) step
through tags and elements.

### Details and bytes

The **Bytes** lens follows the selected row, not the mouse. A
click on a row's label selects it. The pane shows the label, the
description, type words and unit, the value in the file when it differs
with **Reset to file value**, the effect sentence, the read-only reason,
then, under **Developer details**, the path for `tag.set`, the offset,
the address, the bytes and the evidence text. With no row selected it
shows the tag's resources as built.

### Save and live

Two facts, kept apart everywhere:

- **Saved** is about the packages. An edit changes the tag's draft and is
  an undo step ([editor-tags.md](editor-tags.md), "The document"); Save
  (Cmd+S) writes the draft to the package chip's package and reads the
  package's build receipt back. The head's **3 unsaved**, the Changes tab's
  mark, the outline's foot and the drawer's **Changes** button count the tag's changes the draft holds that
  no package does (`● 3 unsaved`): one number, `Counts::not_clean` of the
  tag's change records (`ui/tags/changes.rs`, `changes::unsaved`).
- **Sent** is about a running game. It needs a game connected on the same
  map with Edit on ([live-mirror.md](../live-mirror/live-mirror.md), "How an edit
  applies"). Sending does not save, and saving does not send. A change
  sent to a game is gone when that game exits unless it was saved.

Bands under the head, each until it is answered or closed
(`ui/tags/receipt.rs`; drawn in `headless/glyph_shots.rs`, with the
inspector's shared-data ask, a checkpoint on the Changes tab and a sorted
element table, as `glyph-*.png` in `<temp>/studio-frame-shots/`):

| Band | Says | Offers |
|---|---|---|
| Receipt | The name of the change and its package, such as `Saved “battle_rifle · 3 fields” to Reach BR` (`Unsorted` when no package is chosen). Outcomes list skipped fields, fields that need Export map, failures and other packages that change the tag | **Rename**, **Move…**, **Show in Changes**, **Show skipped**, **Export map…**, **Save again**, **Applies to ▾**, **Close** |
| Recovered draft | a run that did not end left a draft of the map | **Restore 3 unsaved changes** (`App::restore_draft`), **Discard** (`App::discard_draft`) |
| Shared data | an edit into bytes other tags share, naming them (`App::shared_ask`) | **Edit both**, remembered for the tab, then the edit is made; **Cancel**; **Open the other** |

**Rename** changes the journal entry's name. **Move…** files the rows
written by the Save in another package and takes those rows out of the
source package. **Show in Changes** opens the entry in
[the History tab](changes-page.md#the-history-tab).

After a save that applied, **Applies to** shows where the tag's saves
apply. A pick moves the tag's patches in the package to the chosen reach
(`App::reach_saved`) and the tag's next saves follow it. A browsed map's
tag shows no receipt.

#### Changes

The tag's **Changes** lens (the `changes` tab id), the narrow page's
**Changes** drawer and, on a page 1700 points wide and up, the second pane
beside the form are one account (`ui/tags/changes.rs`): the change records
of `App::tag_records`, never a walk of the form. A row is a field, a list
element or a data payload.

```text
 [This tag 3]  All tags   Unsaved 2  Saved 1  Skipped 1      Checkpoint…  Copy to…
 ◆ before recoil pass · 5 min ago · 24 bytes changed · Restore
 Field                       Disc     Saved    Draft    State              Where
 ▌ Object › Bounding radius  0.1500   0.1500   0.2100   Unsaved            → tag-a
 ▌ Object › Effect size …    Small    Medium   Medium   Saved p-0001       tag-a
 ▌ ⧉ Parameters 0 › … · also banshee_oil_cab.shad   #FF8000  Unsaved      → tag-a
```

| Part | Does |
|---|---|
| Scope | **This tag**, or **All tags** grouped by tag, each heading opening its tag |
| State chips | **Unsaved** (with failed), **Saved** (with off), **Skipped**, **Needs export**, each with its count; a chip keeps that state |
| Columns | Field, Disc, Saved, Draft, State, Where in the lens and the pane; Field, Draft, State in the drawer, a row opening to its three values. The mark is amber for unsaved, the accent for saved, red for one a package could not take |
| A row | takes the form to the field |
| **Checkpoint…** | names the tag's draft as it is now (`App::checkpoint_add`); the strip's **Restore** puts it back in one undo step |
| **Copy to…** | writes the tag's saved changes from one package to another, verified (`App::copy_changes`), then offers **Remove from …** |
| Beside the form | the pane comes beside the form while the tag has changes; **Hide** gives the room back for the tab, **Show beside the form** in the lens brings it again |
| Package patches | folded under the lens: the write target's patches ([frame-content.md](frame-content.md#scoped-patches)) |

Undo and conflicts follow [live-mirror.md](../live-mirror/live-mirror.md), "Undo and
sync". The Pending tab's headings are the effect sentences, and each row
reads `tag · breadcrumb · reason`, without addresses.

#### Compare

The toolbar's **Compare** sets a layer the form reads each row against
(`fields::Compare`, kept with the tab's view): **Off**, **Saved** (the
packages' value, `TagDoc::read_origin`) or **Disc** (the map as shipped,
`TagDoc::read_disc`). The other value appears in faint text
in the room after the well. Reset writes the comparison value in
one undo step (`Cx::compared`, `Cx::reset_button`).

```text
 Weight          [ 0.85 kg]    was 1.2    ↺  ⋯
 Zoom levels     [       2]    disc 1     ↺  ⋯
```

Read-only rows omit reset. The comparison text drops when space runs out.
**Changed** still means changed from Saved.

### The tag sheet

The tag page is the whole tab: six docked bands, the head, the tabs, the
toolbar, the path bar, the body and the status bar (`ui/tags.rs` `fields`,
`ui/frame/tag_header.rs`, `ui/frame/tag_tabs.rs`, `ui/tags/status.rs`;
[design-standards.md](design-standards.md#the-tag-document-grid)). Back,
Forward, the history menu and the tag library (Cmd+L) find the next tag.

With no notice above the toolbar, the first section starts 150 pt down
the page, or 184 pt when the commands wrap below 560 pt of page width.
The title and top inset put the first field 32 pt below that
(`headless.rs`, `headless/tag_page.rs`).

| Zone | Height | Holds |
|---|---|---|
| Head | 56 (90 under 560 wide) | The kind tile, the title, the kind chip, the scope chip and the unsaved count, the path with **Copy**; Back and Forward (a right-click lists the chain's last 12 places, `battle_rifle › Tag data`), Ask, **Tag actions** and **Save** |
| Tabs | 32 | The kind tab, Tag data, Bytes, Live and Changes ([Tabs](#tabs)); at the right a kind tab's views, the drawer's buttons (narrow) and the side panel's fold |
| Toolbar | 34 | The tab's tools: on Tag data the search, the **Changed** and **Unnamed** chips, **Compare**, and open and fold all ([Finding a field](#finding-a-field)) |
| Path bar | 28, pinned | Where the form is (`ui/tags/path_bar.rs`) |
| Body | the rest | The outline, the form, the second pane and the aside by width; each scrolls on its own and the page never does |
| Status bar | 24 | The selection, the problems, the live state (a click opens Live), the format, the size and the maps holding the tag |

The body follows the space left for the page after the library, rail,
page insets and any World beside it (`ui/tags/layout.rs`).

| Page width | Outline | Form | Second pane | Aside |
|---|---|---|---|---|
| under 960 | **Jump to** in the path bar | up to 800 | none | a drawer, 320 wide, over the form's right edge |
| 960 to below 1700 | 200, dragged 160 to 320 | up to 800 | none | 320, dragged 240 to 400, plus spare room |
| 1700 and up | 240 | up to 800 | at least 320 when shown | 400 plus spare room |

A tag with fewer than two places to go among its sections and lists (a
sound: one section, no list) has no outline: the form takes its column
(`outline::navigable`). The panes have no inset and stand on the
document grid ([design-standards.md](design-standards.md#the-tag-document-grid)).

```text
Narrow Weapon  Tag data  Bytes  Live  Changes                 Preview  Links 67   >
       [Search][Filter]
       Sections v | Object > Flags                                              [copy]
       +---------------------------------------------------+.........drawer......+
       | form, up to 800                                   :  Links (320)        :
Medium +--outline--+------------------form----------------+------aside---------+
       | v Weapon 61|                                     | preview            |
       |   > Parts 2|                                     | USES 60            |
       | v Item  22 |                                     | USED BY 7          |
```

Tag data stays against the left edge of its space. Its sections take the
room up to 800 pt (`grid::fit_form`). The open aside gets any surplus
after the second pane.

The folded aside leaves a rail 28 pt wide at the right edge
(`layout::RAIL`, `tags::aside_rail`). The fold `⟩` is on
the aside's head, on the body's top edge; the rail's `⟨` and its icons
(the preview or a sound's player, Links, History) open it again, as
Alt+Cmd+0 and `tag.view {aside_folded}` do. The fold is the user's for
every tag, kept in the layout's file (`frame::aside_ini`).

| Part | What it holds |
|---|---|
| Identity | From the grid's edge, on the title's centre line: the kind tile (the group's glyph on its colour), the title, the kind chip (the group code; `· Halo 1` for another game's tag), then the package chip and **3 unsaved**. Under them the path, cut in its middle (whole on hover), and **Copy**, which takes `group:path` |
| Package chip | Where saves go: `● Package: <name> ▾` ([The package chip](frame.md#the-package-chip)), the dot amber while the draft holds unsaved changes, green once a package holds the tag's. A click opens its menu: **Package** (Unsorted, each local package, **New package…**), with a sentence under them saying what Save writes. Where a save applies (this map or every map) is the receipt's **Applies to**, not the chip's. **Read only** with an eye glyph for a tag nothing here may change, the whole reason its tooltip; **Save** is off with the same reason |
| Commands | At the right: Back and Forward (a right-click lists the chain's links, newest first, `tag_header::history_menu`), a divider, [Ask Agent](studio-chat.md), **Tag actions** and **Save** (`Action::Save`; the primary button while something is unsaved, off saying **Nothing to save** otherwise). Under 900 wide Ask and Tag actions are icons; under 560 the commands take a second row |
| Tag actions | Plain rows in groups (`ui/frame/tag_actions.rs`): **Open** (in a new tab, reveal in the tag tree, the tag in the World, [World beside](frame.md#docking)), **Copy** (the path, the tag id, a reference `tag:group:path`), **Make** (**New from this…**, **Bring into <map>…**, favourite), **Files** (**Export…**, **Import over this tag…**, off with the reason on a read-only tag), **Draft** (**New checkpoint…**, off with **No changes to keep**, and each checkpoint's **Restore**), then the tag's facts: its size, BSP and a shared map's note. A row that needs more opens a dialog |
| Read-only band | Only when the tag cannot be edited here (`tags::access_band`): a band (`controls::view_state`, Read only) with the whole reason, never cut, under it, when the reason is the layout (`tag_doc::TOO_SHORT`), **Editable tags beside it**: up to 8 editable tags of the open map with the same leaf name, a leaf that extends it or the same folder (`tags::related_path`), each opening as a tag list click does. A browsed map's tag is edited as the open map's is, with no band |
| Path bar | See [The path bar](#the-path-bar) |
| Outline | See [The outline](#the-outline). While a search or **Changed** is on, the column holds the search's results (`outline::results`, [Finding a field](#finding-a-field)); a page with no outline column shows them in the form's place |
| Form | The rows, editable as soon as the tag opens. It scrolls on its own |
| Second pane | A host for Compare, the Changes table or a pinned tag (`tags::SecondPane`, `tags::second_pane`); the Changes stand there while the tag has changes ([Changes](#changes)); empty, its room is the form's |
| Preview | Under the aside's head (**Preview**, **Sound** for a sound, and the fold `⟩`): the tag's picture in a well. A tag with no picture has no well: a group with no preview draws nothing, and one whose preview failed reads a dim `No preview` line with the reason as its tooltip |
| Links | One section: chips (**All links**, then each kind with its count, the one place the total shows) over the kinds that have rows, each under a caption naming its kind: **Uses** and **Used by** (each row names the field it is linked through, from the map's reference graph, `ui/disc.rs`; the Index's rows stand in until the graph is read), **Holds**, **Held by**, **Placements**, **In maps**. One row per destination, its fields under it (`predicted_resources[1, 5, 9]`, `tags::by_destination`), with a count (`name ×3`); a name that repeats in a kind is shortened before its field, so the field that tells the rows apart stays. A kind shows 8 rows in the aside, 4 in the drawer, then **Show all**. A click previews the target in a tab, a double-click keeps the tab, a Cmd/Ctrl-click or a middle click opens it in a tab beside; an incoming link opens its source at the field. A row of a tag or another node goes through `App::go` (`Dest::Hop`), the one resolver of deep links |
| History, Resources | Folded lists under Links. **History** lists journal changes that touched this tag across local packages, newest first. Each row opens that package and change in [the History tab](changes-page.md#the-history-tab). Empty lists are hidden |
| Drawer | On a narrow page, **Preview** and **Links 67** open drawers on the form's right edge (`ui/tags/drawer.rs`). They use icons when the words would reach the tabs. **Preview** also holds History and Resources. The same button or Escape closes the drawer |
| Status bar | `ui/tags/status.rs`: the selected field's place, offset and size, the problems' count, the live state in a word (**Draft**, **Live edits**, **View only**, **Pending**, **Reload needed**, **Blocked**; its sentence on hover, a click opens Live), the format, the size and the maps holding the tag. Under 720 wide the format and the size drop |

#### Tabs

A tag's page has one kind tab, then **Tag data**, **Bytes**, **Live** and
**Changes**, in that order (`app::frame::tag_tabs`, `kind_tab`). The kind
tab draws the kind its own way and is the tab the tag opens on; a kind
with none opens on Tag data. Alt-open (an Alt-click or Alt+Enter in a
tag list) opens Tag data.

| Kind | Kind tab | Views inside it |
|---|---|---|
| `snd!`, `lsnd`, `udlg` | Wave, Music, Lines | |
| `bitm` | Bitmap | |
| `hlmt`, `mode` | Model | |
| `shad` | Shader (its Program) | |
| `jmad` | Animation | |
| `scnr`, `sbsp` | Scenario | |
| `weap` | Weapon (its model) | Overview, VR poses |
| `vehi`, `bipd` | Vehicle, Biped (the model) | |
| `effe`, `prt3`, `deca`, `lens`, `ligh` | Effect | |
| `sky `, `clds` | Sky | |
| `nhdt`, `hudg` | HUD | |
| `wgit`, `wgtz`, `wigl`, `skin` | Screen | |
| `unic` | Strings | |
| any other | none: Tag data first | |

A tab's id is its word in lower case (`wave`, `data`, `bytes`, `live`,
`changes`); a view's is its words with `_` (`vr_poses`). The chain link
keeps `primary` for the kind tab and a view's own lens (`vr`) for a view
(`frame::tab_of`, `frame::lens_of`). A kind tab drawn by the field panel's
tag view (`fields::rich`: a shader's Program, a model) and Tag data are
kept in step with it both ways (`frame::sync_sheet_tab`).

Changes carries an amber dot and the unsaved count; Live a green dot
while a game takes the tag's edits, blue while one is on its way.
Alt+Cmd+1 to 5 pick the tabs in order (`keys::TAG_PAGE`). `tag.view
{tab, view}` and `tag.open {tab, view}` show one and answer the tab
shown; `tag.view` lists them with their marks.

#### One view per tab

Each tag tab keeps its own view (`app/tag_view.rs` `TagView`): the
search, **Changed only**, **Compare**, the tab and the open bars (`fields::ViewSettings`),
the open elements, the selection and the lists' folds
(`fields::PanelView`), each pane's scroll, the outline's open nodes and
order, the drawer and the dragged widths. Bringing another tag to the
front parks the view with its tag and puts back the new tag's, or a fresh
one (`TagsUi::show_view`, `TagViews::switch`); a view brought back puts
its panes back at their scroll. Back after following a reference so
restores the tag, its lens, the selected row and the scroll. `tag.view`'s
`location` reads the view: its lens, the selected field's `FieldAddr`,
the path bar, the top row, the scroll, the width class and the panes.

### The outline

A tree of the tag's schema, not of its bytes (`ui/tags/outline.rs`):
the sections (Weapon, Item, Object) with their field counts, then each
block with its element count, then the element the form shows and its
own blocks, one level per open node. `tag.outline` answers it a level at
a time.

| Rule | Detail |
|---|---|
| Order | The type's own section first (Weapon before Item before Object), **Own fields first** in the outline's menu, per tab and on by default; off lists them as the tag stores them |
| Counts | Fields on a section, elements on a block |
| Marks | An amber dot: unsaved changes inside |
| Click | Opens or folds the node and takes the form there (`NavAction::Go`); a list's node opens or folds the form's list with it; an element shows that element |
| Head | **Outline** as a section head, `⋯` at its right opening the outline's menu |
| Place | Only while the author has selected a field: the node holding it is selected, the deepest list or element shown that holds it, else its section (`outline::holding`). With nothing selected no node is |
| Shown | Only where the tag has two places to go among its sections and lists (`outline::navigable`); folding a node never folds the form |
| Unnamed | One **Unnamed (n)** node per section; a click opens every Unnamed fields group |
| Empty lists | Three or more empty blocks fold to **Empty lists (n)** |
| Foot | `n unsaved changes` and **Show**, which filters the form to the changed rows |

### The path bar

Pinned under the toolbar, from the grid's edge, it names where the form
is (`path_bar::trail`).

| State | Shows |
|---|---|
| A field selected | Its section, each list and element it is in, then the field: `Item › Predicted resources 23 › 4 battle_rifle_lod › Weight`, and `⎘` (**Copy path**, the `tag.set` path) at the right |
| Nothing selected | The tag's kind name alone in faint text (`Weapon`): no crumbs and no Copy, never a place nobody picked |

The last crumb is plain emphasised text, the ones above it dim; none
carries a tab's underline. A list's crumb goes to the list; an element's
opens that list's element picker. Too long, the middle crumbs fold to
`…`, whose menu lists them; the first and the last two always show.

On a narrow page **Jump to** leads the bar when the outline has at least
two destinations. For a single section without lists, the section title
row starts at the path bar's edge.

### The designed panel

The same tag, a game connected with Edit on, one flag changed (invented
values; the labels assume the fixture's definition has titles and a
unit):

```text
Weapon  blaster                          [Export...] [Import...]
objects\test\blaster · 1 unsaved change
Game connected. Changes are sent as you make them.
Fields with no mark are sent at once; when the game reads them is
not known. Reload the map to be sure.
Weapon blaster
[ Find a field           ] [ Filter v ]
----------------------------------------------------------------
  Kind             [ Rifle                ]
* Flags            2 of 2 on: Loud, Quiet  [v]      Sent · Next use
  Range            [   0.4500 ] wu
  Model            [ blaster · Model ] [Open] [Clear] […]
v Parts            2 items   [0  kit] [1]   After reload   [+][⧉][🗑][↑][↓][…]
    Parts 1  ·  edits need Export map
        Shape      [ Box                  ]
        Owner      [ None ] [Open] [Clear]
      > Unnamed fields (2)    2 values
> Unnamed fields (3)    3 values
```

With no game the two `Game` lines are one, `Changes are saved with the
map.`, and no row has a chip.

## Panels on short windows

This rule covers every studio panel, not only the Tags tool (**Design**):

1. **A panel scrolls as a whole.** A panel has one scroll region, its
   body. Headings, lists, trees and tables draw straight into it, and
   long lists clip with `ListClipper` against that one scroll.
2. **A list never gets the leftover height.** No `child_window` is sized
   by what is left under other content, and none by a fraction of it. Two
   lists in one panel are two folding headers in the one body, their
   open state saved with the layout.
3. **Filters and commands sit at the top.** A filter covers every list
   under it. The buttons that act on a list come before it. At most two
   fixed rows of them may stay pinned above the body.
4. **A list with its own scroll has a height from its rows.** Only a
   dialog or a popup has one: `min(rows, cap)` rows, the cap clamped to
   the viewport.

`theme::panel_body`, `theme::bounded_list`, the tag page's panes (`theme::placed_pane`, `tags::fields`) and `theme::scroll_region` (a canvas, column or rail of its own) are the only callers
of `child_window` in `ui/`. A panel whose whole content is one surface
(the log, the map grid, a preview picture) is a body with nothing above
it and passes rule 2.

The panels against the rule (**Code**; `rg -n 'child_window' crates/apps/studio/src`
lists the callers, and `headless::tests::child_windows_come_from_the_panel_helpers`
fails on any outside `theme.rs`):

| Panel | Built | Rule |
|---|---|---|
| UI Screens outliner, `ui_screens::tree` | one filter at the top, both lists under folding headers, no child | 2, 3 |
| HUD outliner, `hud::tree` | HUDs and Widgets as folding headers (`##hud-huds-header`, `##hud-widgets-header`) in the body | 2 |
| Scene outliner, `Studio::outliner_window` | filter and the Duplicate and Delete row pinned over `##outliner-body` | 2, 3 |
| Tags fields, `tags::fields` | a read-only band only when one is due and the pinned path bar, then the outline, the form, the second pane and the aside as panes side by side, each its own scroll (`##tag-outline`, `##tag-form`, `##tag-second`, `##tag-aside`); narrow, the form alone and the drawer (`##tag-drawer`) over its right edge | 1, 3 |
| The Bytes lens, `tags::hex` | Field details, Bytes, then Data and resources, each a folding header | 2 |
| Pending, `PlayUi::pending_window` | Send, Reload map and Respawn now come before the pending rows | 3 |
| Variant pages, `variants::settings` | the header and the pages are one scroll | 1, 2 |
| Variants list, Playlists list, Halo 1 outliner | `##variant-list`, `##playlist-list`, `##h1-outliner-body` are `theme::panel_body` under the pinned rows | 3 |
| Command palette, `palette.rs` | `##palette-results` is `theme::bounded_list` | 4 |

`##log-lines`, `##map-grid` and `##bsp-bytes` are whole-surface bodies
and pass. The field panel's pickers use `theme::bounded_list`; the search's results scroll in the outline column's pane.

## Interfaces

### Where names come from

Names, descriptions, units, titles and effects live in
`crates/formats/tag-defs-data/defs/*.txt`, with any evidence in the line's
meaning text ([tag-definitions.md](../../formats/tags/tag-definitions.md),
"Where the names come from"). The sources, in order of weight:

1. **E**: the engine's reader, by guest address.
2. **V**: a check on the owner's disc.
3. **Assembly's retail layouts**: the retail Halo 2 Xbox plugins, or the
   retail Halo 2 Vista plugin Assembly reads for an Xbox map when
   `Halo2Xbox` has none, read as a reference under the permission and at
   the revision recorded in [notes/tag-field-names.md](../../tools/workspace/notes/tag-field-names.md).
   A name is our own `snake_case` word and a description is our own
   sentence. Neither the definition nor the editor labels a name with its
   source. No plugin file, name list, option list or comment text is
   committed.
4. **D**: a choice made here.

Projects built from leaked builds are not a source for anything.
`tag_names::assembly` refuses a pre-release or leak-derived plugin
folder (`REFUSED`). Other retail games' plugins (`HINTS`) give hints
only: `tag_names::hints` names a field from one where the layout around
it lines up, and the name carries its game.

Each retail group has a definition. `tag.names` counts the fields in each
block layout once, skips padding and includes inherited fields.
The `reserved` count is a subset of `named`. These rows show a read-only
hex preview of cache storage, including compiled values, inactive
descriptors and data whose use is still uncertain.

A named vector or range occupies one row even when it spans several raw words.
The change in row count can therefore differ from the number of names
added to the definitions.

To add names to a group, follow these steps.

1. `tag.names {"group": "weap"}` lists the group's unnamed fields by
   offset, largest lists first.
2. With a local checkout of the reference outside the repository,
   `H2_FIELD_NAMES=<dir> cargo test -p tag-names -- --ignored
   every_plugin_merges_against_our_definitions` prints, per group, the
   fields the reference describes and ours does not, every
   disagreement in width, stride or type, and how many hints each other
   retail game gives.
3. For each field whose offset and width agree, write the line in
   `defs/<group>.txt`: our name, `doc="..."`, `unit=`, and any E or V
   evidence. Fields tile the span they replace exactly. A disagreement keeps our layout and gets a row
   in the note's table.
4. `cargo test -p tags defs registry` checks tiling, agreement with the
   schema and each attribute's words.
5. Add the group's counts to the note.

Evidence **Code**: the note's entry "the Halo 2 fallback folder and
other retail games" finds the weapon, equipment, biped, scenery,
machine, crate and damage plugins in Assembly's `Halo2` folder, which
Assembly's engine table names as the retail Xbox build's fallback. A
field a converter writes is named like any other: the converter writes
its raw words over the typed fields
([tag-definitions.md](../../formats/tags/tag-definitions.md), "Raw bytes into
typed fields"), so its output does not change.

### The editor's socket API

Every behaviour above is reachable through `api/tag_fields.rs`, listed
by `session.methods` and documented in [agent-api.md](agent-api/agent-api.md).

| Method | Params | Result |
|---|---|---|
| `tag.data` (extended) | `{tag, path?, unnamed?}` (`unnamed` default true) | each row gains `label`, `named`, `type`, `unit`, `range`, `out_of_range`, `editable`, `read_only`, `edited`, `file_value`, `effect: {id, text, why}`, `live`, `path`, `choices` or `bits` or `groups`; a `List` row gains `count`, `capacity` |
| `tag.elements` | `{tag, path, filter?, offset?, limit?}` | `{count, capacity, elements: [{index, title, path}], truncated}` |
| `tag.find` | `{tag, query?, path?, changed?, unnamed?, ranked?, limit?, mode?, from?, budget?}` | `{hits: [{path, breadcrumbs, label, type, value, value_text, matched, on}], truncated, why}`; with `mode`: `names` adds `fields`, `values` and `refs` add `searched`, `total`, `next`, `changed` adds `changes` ([Finding a field](#finding-a-field)) |
| `tag.choices` | `{tag, path, query?, kind?, limit?}` | what the picker lists: `{values: [{value, name}]}`, `{bits: [...]}` or `{kinds, tags: [{id, group, name}], truncated}` |
| `tag.bytes` | `{tag, path?}` (an element or a field), or a range and the lens's extras ([bytes-lens.md](bytes-lens.md)) | `{address, offset, size, hex, file_hex, spans: [{offset, size, name, named}], changed}` |
| `tag.reset` | `{tag, path}` | `{value}`; one undo step that writes the file's bytes back |
| `tag.view` | `{tag?, path?, field?, search?, changed?, unnamed?, show_as?, compare?}` (all optional; none reads) | `{tag, path, breadcrumbs, field, search, changed, unnamed, compare, rows, unnamed_hidden, header: [string]}` |
| `tag.names` | `{group?}` | per group: `{title, named, unnamed, reserved, described, with_unit, with_effect, unnamed_fields: [{path, type, size}], reserved_fields: [{path, offset, type, size, evidence}]}` |
| `mirror.pending` (changed) | | a row's `class` is replaced by `effect` (an id of the table above, or `object`) and `text` |

`tag.view` drives the panel itself: it sets the element shown, the
selected field, the search and the two toggles, and returns what the
panel then shows, `header` being the header's lines as drawn. A test
asserts the UI through it without reading pixels. `nav.go` and
`nav.status` carry the element path with the tag.

`tag.set`, `tag.read` and `tag.block.*` keep their paths: a label is
never a path token. `tag.set` takes `force` to write a value outside the
field's range ([Ranges](#ranges)).

## Rules and limits

- No row shows a transport word. `Poke` appears nowhere in the UI, the
  API or the Pending tab.
- No effect is shown with no game connected.
- Unnamed is never silent: the folded row gives the count and what is
  inside; search finds its fields; a change, a Pending mark or a focus
  opens it.
- Unknown is never guessed: a field with no `applies` is `not_known` in
  the API, in details, in the header and on a changed row. The UI does
  not infer an effect from a field's type or group.
- Read-only always has a sentence: the tag-level reason in the header
  (`TagDoc::refusal`), a lock with the reason on an internal value
  (`tag_doc::STRUCTURAL`, reworded: `Set by the editor. Add or remove
  list items to change it.`), and `Edited in Scene` with **Open in
  Scene** on the scenario's placement lists.
- A search or a picker that stops at a budget says so and says what to
  do.
- Every definition attribute has a closed word list and its evidence. A
  unit or an effect written without evidence fails review, as a name
  does.
- Every panel follows "Panels on short windows": one scrolling body, no
  list sized by the leftover height, filters and commands at the top.
- Copy is sentence case, one space between words, no double spaces
  around marks, `·` with one space each side, `...` only on a button
  that opens a dialog. `headless` tests compare the strings exactly.
- Fixtures are invented (`app/tag_tests.rs`, `map::build::TagSet`). No
  test or doc uses a retail tag name or value.

Known gaps this design leaves: data references edit as hex in place, as
built; the scenario tag's fields outside placements stay read-only; list
indices held by other tags are not updated when elements move
([editor.md](editor.md), "The document").

## Slices

A lane takes them in order. Each slice updates the docs it changes
([editor.md](editor.md) "The windows and the panel",
[agent-api.md](agent-api/agent-api.md), [live-mirror.md](../live-mirror/live-mirror.md) "How an
edit applies", [tag-definitions.md](../../formats/tags/tag-definitions.md)).
Paths are under `crates/apps/studio/src` unless they start with `crates`
or `docs`.

| # | Slice | Size | Depends | Files | Tests | Accepted when |
|---|---|---|---|---|---|---|
| T1 | **Effect words.** `tag_sync::Effect` replaces the class strings; pending rows carry `effect` and `text`; the Pending tab uses the sentences | S | none | `play/tag_sync.rs`, `play/edits.rs`, `play/issues.rs`, `play/playtest.rs`, `play/objects/drive.rs`, `ui/play.rs`, `ui/inspector.rs`, `api/mirror.rs`, `api/pair.rs` | `tag_sync` unit test: each `applies` word and each reload rule gives its id, chip and sentence; `api::tests`: `mirror.pending` rows have `effect`, none has `class` | no string containing `Poke` is left in `crates/apps/studio` |
| T2 | **Row model.** `fields::rows`; one-line rows; labels derived; type words; edited dot; chip only when connected; `tag.data` extended | M | T1 | `fields.rs`, `fields/row.rs` (new), `api/tag_fields.rs`, `app/tag_api.rs` | `fields::row` tests on an invented layout: one row per field, labels, type words, read-only reasons; `api::tests`: `tag.data` rows equal the panel's; headless: no chip unpaired, chip with the fake game connected | the panel draws nothing `tag.data` does not return |
| T3 | **Unnamed fields.** The folded group, its summary, auto-open rules, padding inside it, the toggle, `Show as` picker, `tag.view` | S | T2 | `fields.rs`, `fields/row.rs`, `ui/tags.rs`, `api/tag_fields.rs`, `crates/apps/studio-proto/src/lib.rs` | row tests: grouping and summary counts; headless: the group is folded, opens on a changed unnamed field and on focus; `tag.view {"unnamed": true}` raises `rows` by `unnamed_hidden` | a tag with no definition shows the named line and its fields |
| T4 | **Definition attributes.** `label`, `unit`, `axes`, `title`, inherited `applies`; `Field::label`, `Field::unit` | M | none | `crates/formats/tags/src/defs.rs`, `crates/formats/tags/src/registry.rs`, `crates/formats/tags/src/defs/tests.rs`, `docs/formats/tags/tag-definitions.md` | parse and round-trip of each attribute; a refused word for each; inheritance with a field's own value winning; an invented group through the registry | `defs` text round-trips byte for byte; no retail definition changes meaning |
| T5 | **Lists.** Element rows with titles, one open at a time, the filter, Open alone, breadcrumbs, element paths in `nav.*`; `tag.elements` | M | T2, T4 | `fields.rs`, `ui/tags.rs`, `app/navigation.rs`, `api/nav.rs`, `api/tag_fields.rs` | `tag.elements` titles from `title=`, from the first name field, and bare; headless: open element 1, Open alone, the breadcrumb returns; Back restores the element | the `element` number box is gone |
| T6 | **Pickers.** The modal picker for choices, references and `Show as`; switches summary and unnamed bits; `tag.choices` | M | T2 | `fields.rs`, `fields/picker.rs` (new), `api/tag_fields.rs` | headless: pick an enum value and a tag through the dialog, set an unnamed bit, enter a number outside the names; `tag.choices` equals the dialog's list; a 5,000-tag invented map lists without a cap | no `begin_combo` is left in `fields.rs` |
| T7 | **Search and Changed only.** The filter row, the hit list, the budget message; `tag.find` | M | T2, T5 | `fields.rs`, `fields/find.rs` (new), `ui/tags.rs`, `api/tag_fields.rs` | `tag.find` by label, description, choice name and referenced tag; `changed` after an edit and after its undo; the budget on an invented 6,000-element list gives `truncated` and `why` | choosing a hit focuses the field inside nested lists |
| T8 | **Details and bytes.** The pane follows the selected row; Reset to file value; Show bytes; `tag.bytes`, `tag.reset` | S | T2 | `ui/tags.rs`, `fields.rs`, `app/tag_api.rs`, `api/tag_fields.rs` | `tag.reset` is one undo step and clears `edited`; `tag.bytes` spans tile the element; headless: the pane keeps its field while the mouse moves | `PanelState::hovered` no longer drives the pane |
| T9 | **Header and status.** Kind title, name, unsaved count, the link lines, `Sent`, `Waiting`, `Not sent` on rows; developer facts move to details | S | T1, T2 | `ui/tags.rs`, `fields.rs`, `play/issues.rs` | headless with the fake game (`play/testing/fake`): the three link states give the three header lines; a changed `not_known` field reads `Sent · Not known`; `tag.view` `header` equals the drawn lines | no address or datum is on screen until Developer details is opened |
| T10 | **Names for a group** (repeatable, one group per run). `tag.names` lands with the first run | S each | T4 | `crates/formats/tag-defs-data/defs/<group>.txt`, `docs/tools/workspace/notes/tag-field-names.md`, `api/tag_fields.rs` (first run) | the `defs` and `registry` suites; `tag.names` counts on an invented group | the group's unnamed count falls and the note has its row |
| T11 | **Effects and units for a group** (repeatable) | S each | T4 | `crates/formats/tag-defs-data/defs/<group>.txt`, `docs/platform/hot-render/hot-iteration.md` | the `defs` suite; each `applies` line cites its reader | the group's `with_effect` count rises |
| T13 | **Short windows.** `theme::panel_body`, `theme::bounded_list`; each row of the table in "Panels on short windows" fixed (the UI Screens row is fixed apart from this slice) | M | none; after T2 for `tags::fields` | `theme.rs`, `ui.rs`, `ui/hud.rs`, `ui/layers.rs`, `ui/tags.rs`, `ui/play.rs`, `ui/variants.rs`, `ui/playlists.rs`, `ui/palette.rs`, `probe.rs`, `headless.rs` | `probe` records each child window's id and size; headless `every_panel_scrolls_as_a_whole_on_a_short_window`: each tool drawn at 1000 by 420 has no child but a body or a bounded list, and every filter is above the first list row; a source test fails on `child_window(` in `ui/` outside `theme.rs` | at 1000 by 420 every list of every tool is reachable by scrolling its panel |
| T12 | **Guide.** Section 9 of the guide rewritten to the panel; scripted screenshots regenerated | S | T3, T5 to T9 | `docs/apps/studio/guide/editor-guide.md`, `docs/images` (Git LFS) | `cargo xtask docs-check docs/editor` | the guide names no control that is gone |

T4 touches only the formats crate and can run beside T1 to T3. T6, T7
and T8 are independent of each other once T2 (and for T7, T5) is in. T13
is independent of the tag slices except for `tags::fields`.

## Evidence

- **Code**: the counts in "The built panel" are greps over
  `crates/formats/tag-defs-data/defs/*.txt`: field lines `^\s+0x[0-9a-f]+ `,
  `unknown` spans, `applies=`. They count definition lines, not registry
  fields; `coverage_counts_every_byte_once` in
  `crates/formats/tags/src/registry/tests.rs` prints the registry's own
  totals.
- **Code**: the two-line row is read from the call order in
  `fields.rs` `Cx::label`.
- **Design**: the chip rule for `not_known`, the type words, the unit
  list, the label derivation, the search budget and all copy.
- **S**: that titles from the first name or reference field read well on
  retail lists. A look at five groups on the owner's disc through
  `tag.elements` verifies it.

## Not verified

- Whether the folded group leaves any retail group with nothing useful on
  screen. `tag.names` over the owner's disc shows it per group.
- Whether a picker over every tag of the largest map opens without a
  visible pause.
- Which fields the engine caches at map load although their type suggests
  otherwise. Each `applies` line needs its reader; until then the field
  is `not_known`.
- Whether one line per row fits the longest labels at the inspector's
  narrowest docked width.

## Related

- [editor.md](editor.md): the Tags tool as built, the registry and the
  document.
- [live-mirror.md](../live-mirror/live-mirror.md): how edits reach a game, Pending, undo
  and conflicts.
- [click-to-edit.md](click-to-edit.md): the inspector that shares this
  panel.
- [editor.md](editor.md): the editor shell and live editing this design
  builds on.
- [agent-api.md](agent-api/agent-api.md): the socket API.
- [tag-definitions.md](../../formats/tags/tag-definitions.md): the definition
  file format and its evidence rules.
- [notes/tag-field-names.md](../../tools/workspace/notes/tag-field-names.md): the name
  reference, its permission and the mapped groups.
