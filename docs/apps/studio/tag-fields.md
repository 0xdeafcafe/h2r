# Studio tag fields

Status: Design. The field model, search, editing and save controls share one set of tag definitions.
Code: `crates/apps/studio/src/fields.rs`, `crates/apps/studio/src/ui/tags.rs`, `crates/apps/studio/src/app/field_units.rs`.
Switch: none.

[Tag editing](tag-editing.md) covers the sheet layout and the editor API.
The [field grid](design-standards.md#the-sheet-row) sets the size and position of each control.

## Tag data summary

The root form starts with a read-only summary (`fields/summary.rs`).
Click a tile to select its field and scroll there, or reach it with Tab
(from no row, or ⇧Tab off the form's first row) and press Enter. The
form opens the layer and list element on the way. Edit the value on its
row ([Keys](tag-editing.md#keys)).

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
a label, a typed control and space for a note. The label column
is 220 pt across all sections, 180 below 720 pt of form width. Each control stays beside its label if it fits before the action slots.

At 380 pt the section leaves 108 pt for the control. A 96 pt number
fits from 368 pt of form width. A choice needs the width of its segments
or dropdown, and a switch grid needs 64 pt per column.
A wider control starts below its label.

The 24 pt wells sit 4 pt apart on a 28 pt pitch. Each has 2 pt corners,
a `PANE` fill and a 1 pt `LINE` border. Set values use `TEXT` and unset
values use `DIM`.

Every row ends in a faint `⋯` that brightens on hover or selection.
Changed editable rows have a reset in the slot before it.

The [row cursor](tag-editing.md#keys) puts the description, storage,
range, default and Disc and Saved values of the current row under the
toolbar (`Cx::help_body`, `row::baseline`): a row a key moved to, or one
clicked. Field details holds the evidence.
Saved includes the enabled packages. Disc reads the map as shipped.

Open the row menu with `⋯`, ⌥Enter or a right-click anywhere on the row.
It offers **Copy value**, **Copy path**, **Copy field** (or the picked
fields), **Paste**, **Reset to saved** (`tag.reset`) and **Reset to disc**.
References add **Choose tag**, **Clear** and **Import**, float runs add
**View as** and unnamed values offer **Show as**. **Show in Bytes**
comes last.

Type words, shown in tooltips, details and `tag.data`:

| `Kind` | Words |
|---|---|
| `Int` | `Whole number` (with `0 to 65535` style range in details) |
| `Float`, plain | `Decimal number` |
| `Float`, `Hint::Angle` | `Angle` |
| `Float`, `Hint::Colour`; any field with a colour `view=` word | `Colour` |
| `Float`, `Hint::Bounds` | `Range` |
| `Text` | `Text` |
| `Enum` | `Choice` |
| `Flags` | `Switches` |
| `StringId` | `Name` |
| `TagRef`, `Datum` | `Tag reference` |
| `Block` | `List` |
| `Data` | `Bytes` |
| `Raw`, `RawSize`, `Bsp`, `Word` | `Internal value` (always read-only or raw) |
| `Unknown` | `Unnamed value` |
| `Pad` | `Padding` |

A `char[n]` field uses one text box. While it has focus, the counter
shows the typed bytes and the field size, for example `3 / 32`.
Writing allows up to `n - 1` printable ASCII characters and fills the
rest with NULs (`tags::registry::text_bytes`). A `u8[n]` array stays
numeric regardless of its contents.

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
| The form | the range in the help line (`0 to 1`, `-90 to 90 degrees`); a whole number's box takes only whole numbers inside it (`row::int_bounds`); a typed number outside is refused, the box outlined in the error tone and `1.5 is out of range: must be 0 to 1.` under the row; a stored value outside reads `Outside its range (0 to 1): kept as it is.` in amber |
| `step` | a slider hint; no value is refused for it |

A value out of range is flagged, never clamped: a retail value outside
the range reads back as it is and shows `out_of_range`. A float compares
at four places after the stored single is read back, so a typed `0.3`
is not refused at `max=0.3`.

The definitions give a range only where it is certain
([tag-definitions.md](../../formats/tags/tag-definitions.md), "Editor
attributes"); the panel's sliders and inline errors read the same
`range`.

## Units, sliders and drags

`field_units::guide` (`app/field_units.rs`) says how a number field is
shown and dragged. It takes the field's definition, its group and its place
(`barrels.fire_recovery_time`) and asks these in turn:

| Asked | Gives |
|---|---|
| the definition | `unit=`, `min=`, `max=`, `step=`; the ends hold for the slider too |
| `field_units::TABLE` | the fields people change most: a unit the definition leaves out, a sensible range and a step |
| the field's name | seconds for a time, a duration or a delay, world units for a radius or a distance, percent for a chance, a probability or a fraction. A guess, marked `name`; a speed tells nothing, for it may be a turn or a move |
| the unit | a span to start a drag from, marked `unit`: the field is not known to have it, so `fills` is false |

A row of the table is read from what the field does. It is not evidence, so
its unit stays out of the definitions, and its range refuses nothing: a
value past it moves the slider's end out (`Guide::span_over`). Only the
range above limits a value.

| Unit | `word` |
|---|---|
| `degrees`, `degrees_per_second` | `°`, `° a second` |
| `world_units`, `world_units_per_second` | `world units`, `units a second` |
| `seconds` | `seconds` |
| `fraction`, `percent` | `percent`; a fraction is shown times 100 (`scale`) |

`tag.data` gives a row's guide as `drag`, and `tag.units {group, query?}`
lists a whole kind's with no map open. A drag in the form moves by the
guide's step.

An angle is stored in radians and shown in degrees to four places in the
API and two in the form. Setting it to the degrees shown keeps the stored
single bit for bit, each number of a pair by itself
(`row::radians_keeping`).

Tests: `app/field_units.rs` and `api/tests/tag_units_tests.rs`.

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

A 30 pt head keeps the name, count, **+ Add** and one `⋯` visible
whether the list is open or folded. The count shows occupied slots
and capacity, such as `2 of 4`. After growth past the original allocation
it shows the element count. A full list marks the count in amber and
disables **+ Add** with the reason on hover.

```text
v Parts                 2 of 4                    + Add   ⋯
  0  kit      1                         Duplicate   Delete   ⋯
  Parts 0  kit · edits need Export map
  Item                  [kit · Item collection]           ⋯
```

| Elements | Tag data opens the list as |
|---|---|
| 0 | A single line. **Paste elements** is in the head menu |
| 1 | The element's fields without tabs |
| 2 to 8 | Underlined tabs that wrap as needed, with **Duplicate** and **Delete** for the shown element |
| 9 and up | A filter and a scrolling table, initially eight rows tall. The shown element's fields follow when the table cannot edit them all |

The head menu offers **Paste elements**, **Delete all**, **Copy all**,
**Open alone** and **Show bytes**. Right-clicking the head opens the
same menu. Right-click a tab or table row, or use the element's `⋯`,
for insert, copy, cut, paste, move and compare.
[The form](editor-tags.md#the-form) lists the commands.

Element titles use the definition's `title=`, then a fixed text field,
a string ID, a referenced tag's leaf name or the index. Equal titles
gain the first differing field when one exists. Drag a tab or a table
grip to reorder. Shift-click picks a range and Cmd/Ctrl-click toggles
an element in the selection.

The table draws only the rows in view. **Filter** matches the index,
title and cells, with `=0.65` for a value. Sorting keeps the real indices.
**Columns** chooses named scalar and fixed text fields.

The form spends a single 12 pt inset from the label column for all
nested lists. A list opens as its kind was last left until the tab
chooses a fold state (`Settings::open_lists`, by group and path
without indices, such as `weap:parts.bones`).

The inspector has a position picker and a direct **Show bytes** button.
Other embedded panels show one open element among rows labelled
`index  title`. Past 12 elements a filter stays pinned while the rows
scroll. When the commands would squeeze the title they share one menu,
and a single remaining command has its own button.

## Choices, switches and references

The controls use the names and indices from `fields::picker`, shared
with `tag.choices`. Each edit is one undo step.

- **Choice (enum).** Up to four named options share a segmented control.
  Click a segment or move left and right with the arrow keys. Five or more
  open a dropdown beneath the value, with a filter above twelve options.
  The well fits the longest name and current value plus the chevron,
  up to the column width or 280 pt.

  A group code such as `weap` reads as its kind name, `Weapon`. An
  unnamed value reads `Unknown (7)` in amber and stays intact until edited.
  A field with no named options opens numeric entry directly.

- **Switches (flags).** Up to twelve named bits appear as checkboxes
  in two columns, three at a form width of 720 pt. Narrow columns can
  reduce the grid to one checkbox per line. Arrow keys move between
  switches and Space toggles the focused switch. **Unnamed bits** holds
  the remaining bits, or the grid shows every bit as `Bit N` when none
  has a name.

  Longer grids have three columns where space permits. The count opens
  and folds the grid, with active names on the folded line and a separate
  count of unnamed bits. A section with more than six long grids starts
  them folded. A filter appears above sixteen switches, and **All on**
  and **All off** affect the switches visible in the main grid.

- **Tag reference.** One well holds the kind glyph, name, type and
  `↗` to follow the tag. Click the name to choose a tag or drop one of
  an allowed type onto the well. Hover for the full path. The row menu
  offers **Choose tag...**, **Clear** and **Import...**.

  **Clear** stores `0xffffffff` and keeps the kind word. An empty well
  shows `None` with a **Choose…** hint. A reserved zero reads
  `Unused (0)` and cannot be changed. A missing target keeps its id,
  with a red border and a reason below the well.

  The picker lists matching tags as you type. Up and Down move the
  highlight and Enter picks a result. An empty result leaves the value
  alone. Choose **No tag** to clear it.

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

  The list starts with **No tag** and scrolls to the current tag.
  Search matches words against the group, path and kind name.
  Matches at the start of the name come first, followed by matches
  elsewhere in the name, then matches in the path or kind
  (`picker::tags`).

  Use the kind tabs to narrow the results. **Recent** offers up to
  eight recently visited tags when the search is empty. **Open in tab**
  opens the highlighted or current tag alongside the form and leaves
  the field unchanged.
- **Data.** The well shows the length and, where space permits, the first
  four bytes. **View** opens Bytes. Expand the row for the hex editor.
  A recognised function has a sparkline inside the well and opens its
  curve editor.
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
too. Its range is the storage type's (`row::int_range`, shown in the help line).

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
list when the element has lists.

On narrow pages **Unnamed** and the list buttons move to `⋯`.
**Compare** stays on the toolbar and wraps to a second line when needed.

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
`TagDoc::read_disc`). Each row shows `was` and the other value beside
the well or underneath when space is short (`Cx::compared`).

The reset arrow restores Saved for an unsaved edit and Disc for a
package edit. With **Disc** selected it restores Disc in either case.
Both targets use one undo step (`Cx::reset_button`, `tag_api::reset_to`).

```text
 Weight          [ 0.85 kg]    was 1.2    ↺  ⋯
 Zoom levels     [       2]    was 1      ↺  ⋯
```

Read-only rows omit reset.
**Changed** still means changed from Saved.
