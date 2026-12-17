# Studio tag fields

Status: Design. The field model, search, editing and save controls share one set of tag definitions.
Code: `crates/apps/studio/src/fields.rs`, `crates/apps/studio/src/ui/tags.rs`.
Switch: none.

[Tag editing](tag-editing.md) covers the sheet layout and the editor API.
The [field grid](design-standards.md#the-sheet-row) sets the size and position of each control.

## Tag data summary

The root form starts with a read-only summary (`fields/summary.rs`).
Click a tile or focus it with Tab and press Enter to select its field
and scroll there. The form opens the layer and list element on the way.
Edit the value on its row.

| Kind | Facts in display order |
|---|---|
| Weapon | Class, magazine, autoaim, zoom levels, triggers, barrels, with the cached model beside them |
| Biped | Model picture, default team, bounding radius, camera FOV, seats, weapons |
| Style | Attitude, decay, behaviours on, special movement |
| Sound | Class, sample rate, encoding, compression, pitch ranges, duration |
| Bitmap | Layout, usage, import format, requested mips, sequences, images |
| Effect | Events, locations, loop start, looping sound, always play distance, never play distance |

The definition supplies each path. A missing path leaves out its tile.
Magazine shows rounds per load times the number of full loads in the
maximum total, plus any remainder. Autoaim pairs the angle with the range.

Other kinds show each list and its count, the number of references set
where there are references, and the first four set scalars. The arrows
page through six facts at a time. The references tile goes to the first
set reference or, when all are empty, the first reference.

The last line counts changes across the tag and set fields among the
named root rows, including inherited rows and excluding storage.
Click **n changed** to clear the query and show [Changed](#finding-a-field)
for the whole tag.

When the kind has fields of its own, its inherited sections start folded.
Each fold shows its field count. Click the title to open it.

## One row model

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

The 24 pt wells sit 2 pt apart on a 26 pt pitch. Each has a square
1 pt line around a `RAISED` fill. Set values use `TEXT` and unset
values use `DIM`.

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

## When it takes effect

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

## Names, labels and units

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

## Ranges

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

## Unnamed fields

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

## Lists (blocks)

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

## Choices, switches and references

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

## Number runs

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

## View as and the math popover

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

## Finding a field

The search field leads the toolbar under the tabs ([The tag sheet](tag-editing.md#the-tag-sheet)),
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

## Details and bytes

The **Bytes** lens follows the selected row, not the mouse. A
click on a row's label selects it. The pane shows the label, the
description, type words and unit, the value in the file when it differs
with **Reset to file value**, the effect sentence, the read-only reason,
then, under **Developer details**, the path for `tag.set`, the offset,
the address, the bytes and the evidence text. With no row selected it
shows the tag's resources as built.

## Save and live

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

### Changes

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

### Compare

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
