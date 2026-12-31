# Studio tag fields

Status: Design. The field model, search, editing and save controls share one set of tag definitions.
Code: `crates/apps/studio/src/fields.rs`, `crates/apps/studio/src/ui/tags.rs`, `crates/apps/studio/src/app/field_units.rs`.
Switch: none.

[Tag editing](tag-editing.md) covers the page and the editor API.
The form is drawn with the kit's parts ([component-kit.md](component-kit.md), "Tag forms"),
on [one grid](design-standards.md#the-sheet-row).

## Sections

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

Rows stand in the form's one grid: a name on the left, then one value
column 400 pt wide that starts at the same place in every section and at
every depth ([The Sheet row](design-standards.md#the-sheet-row)). A nested row
spends its indent from its name. A field with less than 96 pt beside its
name goes under it. The entire row darkens under the pointer.

A row shows a change by a 2 pt bar in front of its name, blue, or gold when
the edit is kept for one level alone, and by the value it had after the
field (`was 1.20`). A press on that value puts it back in one undo step.
Outside a change the same place says what a run's numbers are (`min, max`).

The [row cursor](tag-editing.md#keys) puts the description, storage,
range, default and Disc and Saved values of the current row in the page's
status bar (`Cx::help_body`, `row::baseline`): a row a
key moved to, or one clicked. Pointing at a name shows the same in its
tooltip. Saved includes the enabled packages. Disc reads the map as
shipped.

Open the row menu with a right-click anywhere on the row, ⌥Enter or the
menu key. It offers **Copy value**, **Copy path**, **Copy field** (or the
picked fields), **Paste**, **Reset to saved** (`tag.reset`) and **Reset to
disc**. References add **Choose tag**, **Clear** and **Import**, float runs
add **View as** and unnamed values offer **Show as**. **Show in Bytes**
comes last. Drag a changed row's name to another row to give it the value.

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
default to `min` and `max`. The words follow the field (`min, max`), an
axis is told by the tint of its box, and pointing at a box names it. `tag.data` returns these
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

| Link | Changed row | Game status in the foot |
|---|---|---|
| No game | No chip | Not in a game |
| Connected, View | Waiting | Not sent to the game |
| Connected, Edit | Sent, Waiting for reload or Not sent, with the reason on hover | Shown in the game as you type, Waiting for the game, Shown once the level loads again or The game refused an edit |

An unchanged field describes its effect in help, its tooltip and
`tag.data`. For an unknown effect the changed row reads `Sent · Not known`
and the details pane and `tag.data` give `not_known`. The API includes
the game connection and unknown effects in `tag.view`'s `header` facts.
On desktop, click the game status to open **Running game → Objects**
filtered to the tag (`ui/screens/tag/mod.rs`).

The share of `not_known` falls through data, not UI: `applies` is
inherited. An `applies=` on a `group`, `struct` or `block` line gives
that effect to every field below it that has none of its own, with the
evidence in that line's meaning text
([tag-definitions.md](../../formats/tags/tag-definitions.md)). A block whose
engine reader runs on each use is marked once.

Block and data rows have the `reload` effect when a game is connected,
and show a chip only once changed.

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
the tag's kind name uses the group's (`Weapon`). A group or struct without a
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
| The form | the range in the help line (`0 to 1`, `-90 to 90 degrees`); a whole number's box takes only whole numbers inside it (`row::int_bounds`); a typed number outside is refused, the box outlined in the error tone and `1.5 is out of range: must be 0 to 1.` under the row; while that stands the row's menu (⌥Return, a right click) starts with **Keep 1.5 anyway**, which writes it as one undo step (`fields::Keep`), but for a number the storage cannot hold; a stored value outside reads `Outside its range (0 to 1): kept as it is.` in amber |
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

The form's box is shorter: `units` for world units, `%` for a percent, and a
fraction as it is stored (`row::suffix`).

`tag.data` gives a row's guide as `drag`, and `tag.units {group, query?}`
lists a whole kind's with no map open. A drag in the form moves by the
guide's step.

An angle is stored in radians and shown in degrees to four places in the
API and two in the form. Setting it to the degrees shown keeps the stored
single bit for bit, each number of a pair by itself
(`row::radians_keeping`). A few are stored in degrees, as a vehicle's
**Maximum left turn** and **Turn rate**: `Entry::in_degrees` marks them, and
they are shown and set as they stand.

Tests: `app/field_units.rs` and `api/tests/tag_units_tests.rs`.

A row whose numbers mean a place, a size, a range, an angle, a time or a chance
also opens as a picture ([field-pictures.md](field-pictures.md)).

## Unnamed fields

A line at the foot of each section or list element opens its unnamed
fields, reserved values and padding (`fields::row::split`,
`Cx::unnamed` in `fields/rows.rs`). It counts fields and padding bytes separately.

```text
> 3 unnamed · 1 reserved · 5 bytes of padding
```

Rows appear in offset order. A value without a name shows its type and
offset, such as `Value at +0x14`. **Show as** offers Decimal, Whole number
and Hex. The editor keeps the choice per group and offset and reports it
in `tag.view`.

Reserved fields and padding are read only. Focus, an edit, a Pending
mark or a search hit opens the foot. **Fields with no name** in the path
bar's menu opens the storage rows of every expanded section and stays with
the layout. Where no field has
a name, unnamed values appear under `No field of this kind of tag has a
name yet.`

Raw hex is on demand, never the default view: the Field details pane
shows the selected field's bytes, and **Show bytes** on an element's
header opens the element's bytes there with the selected field lit.

## Lists (blocks)

The [kit list](component-kit.md#lists-of-entries) shows one entry's
fields in the same box as its title (`fields/block_bar.rs`).

```text
 v Seats [1  warthog_p    Passenger v]  <  2 of 8  >     [+] […]
 ┃ Label           [ warthog_p             ]
```

| Part | Does |
|---|---|
| Title | Click the name to fold. **Add** appends an entry. Hover for the count and what changed |
| Side | A list of 2–40 entries outside other entries has a resizable side when the box is at least 720 pt wide. **Show all** expands the first four entries into a scrolling list. **Find in list** filters by name, fact or number. Enter a number in **Go to** to select its entry |
| Drop-down | In other boxes, pick by number, name or fact. Enter picks the highlighted row, Escape closes. A single entry has plain text: its number and name, or 1 when it has no name |
| Picking | Shift picks a range, Command or Ctrl toggles one. The menu and keys act on the pick |
| Dragging | Drag a grip to move the pick, hold Option to copy or drop on a compatible list's title. See [Keys](tag-editing.md#keys) |
| **More** or right click on the bar or row | Insert, duplicate, cut, copy, paste, delete, move, **Copy all**, **Paste at the end**, **Paste over**, **Delete all**, **Show as a table**, **Sort by name**, **Open alone**, **Show in Bytes** and **Compare with** |

An empty list shows **None** and **Add**. Its title also takes paste.

Element titles use the definition's `title=`, then a fixed text field,
a string ID, a referenced tag's leaf name or the index. In the table, equal titles
gain the first differing field when one exists.

**Show as a table** replaces the compact list for this block
(`fields/table.rs`). Only the rows in view draw. **Filter** matches the
index, title and cells, with `=0.65` for a value. Jump by index, sort
without changing the real indices and choose fields in **Columns**.
Drag a grip to reorder, drag a number beside its unit to edit it and
hover a reference for its picture. The list title stays above the table and the selected entry's fields.

A list opens as its kind was last left until the tab chooses a fold state
(`Settings::open_lists`, by group and path without indices, such as
`weap:parts.bones`). An element with three or more empty lists folds them
behind **Show empty (n)**.

The inspector and other panels that show fields draw the same block, without
the table and Compare.

## Choices, switches and references

The controls use the names and indices from `fields::picker`, shared
with `tag.choices`. Each edit is one undo step.

- **Choice (enum).** One combo, however few its names, with a filter above
  twelve. Its list opens over the field.

  A group code such as `weap` reads as its kind name, `Weapon`. An
  unnamed value reads `Unknown (7)` in amber and stays intact until edited.
  A choice with no named options takes a number. The row menu offers
  **Enter a number…** for any choice. Type decimal or hexadecimal with
  `0x`. The dialog shows validation beside the input and offers **Set**
  and **Cancel**.

- **Switches (flags).** One bordered list of rows, two to a line where
  their names fit (`ui/kit/flags.rs`). A press flips the switch and a
  drag applies the same value to the rows it passes. Arrows walk the
  shown rows and Space flips a switch or presses the fold.
  With more than ten named flags the compact view shows eight, with
  every named flag that is on or changed included even if there are
  more than eight. The box keeps the definition's order. A flag turned
  off stays put until the box changes folds or the tag is left.
  **Show all** opens search and the unnamed bits (`Bit N`) at the end.
  The row menu turns every bit on or off, and copies or pastes the
  whole value.

- **Tag reference.** One line holds the class icon, path and controls to
  open, pick, clear and link. Hover for the full path, kind and picture
  where available. Press the path to choose a tag or drop one of an allowed
  kind. The row menu adds **Import...**. The [link picker and drag handle](link-fields.md)
  also accept a tag from the Library, a tab or a thing in the level.

  **Clear** stores `0xffffffff` and keeps the kind word. An empty reference
  says what kind it takes, or **Any tag** when its kind is unspecified.
  A reserved zero reads `Unused (0)` and cannot be changed. A
  missing target keeps its id, with the reason below the field.

  An empty field's picker opens beside the field and puts **Likely** and
  **Recent** above the full list. A click or Return links the candidate.
  When the field takes several kinds the full list has a heading for each,
  and the kinds of what is likely come first (`picker::link::by_kind`): a
  field that suggests two effects lists the level's effects next. A search
  is one list, best matches first.
  A weapon or a grenade has its own picture beside its name: here, in a tag
  field, the Library, a search, **Used by** and on a weapon placed in the
  level (`ui/kit/weapon_mark.rs`). It is the glyph the game's pick-up line
  shows (`app/item_glyph.rs`): out of Halo 2's font, or the one the import
  drew for a Halo 1 or Halo 3 item. A weapon with none has its outline, made
  from its model. An item collection has the picture of its first weapon.
  **Choose tag** on a filled field searches by group, path and kind name. Matches at
  the start of the name come first, followed by matches elsewhere in
  the name, then in the path or kind (`picker::tags`). Narrow by kind
  or choose a recent tag.

  A click or the arrow keys select a candidate for preview. With little
  room, the dialog gives the full path and shows the picture on hover.
  **Use it**, Return or a double click commits the selection, including
  **No tag** to clear the field. An empty result, **Cancel** and
  **Open in tab** leave the reference alone.

- **Data.** The value well describes the payload. See [Data fields](#data-fields).
- **Name (string ID).** One field that finds the map's strings as you type
  and says how many fields use the one it has
  ([string-ids.md](string-ids.md)). Text the map lacks is new until **New
  string** writes it.

## Data fields

`fields/data.rs` reads each `data` reference through the tag document, including
draft edits. Form and `tag.data` share the summary. The Bytes tab and
`tag.bytes` with `#data` show the stored payload.

| What the field holds | What the form shows |
|---|---|
| Zero length, or every byte is zero or `CD` | Dim **Empty**. Hover for the exact number of bytes set aside. Press the well or Return to open Bytes. |
| Readable NUL-terminated strings | The count and up to three examples, such as **214 strings: door_open, squad_a, …**. Press the well or Return to open or close the searchable, read-only list. Left closes it and Right opens it. The Bytes button opens the stored payload. |
| A decoded mapping function | Its curve type, sparkline and output range where numeric. Press the well to open Curve. |
| Known binary data | The type and its measured size, or a count or dimensions supplied by the format. |
| Other binary data | The size in bytes, KB, MB or GB and up to six dim hex bytes. Press the well for Bytes or use the fold control to view or edit hex inline under the field's usual permissions. |

**Open Scripts** on scenario string and recording rows opens the level's
Scripts page. The compiled node list counts live HaloScript nodes as
steps. **Script source** counts the scenario's source references. Both
list headers also open Scripts. **Open Strings** on HUD text opens the
level's string tables.

Lists of external resources use their descriptors for the summary.
Sound chunks show their encoded byte size, animation resources show their
byte size, bitmap images show their dimensions and first stored mip chain's
size, and vertex buffers show their byte size. The Picture and Animation
list headers link to their editors. A sound tag's Wave tab opens Sound.

### Data declarations in the tag definitions

The empty rule applies to every declaration below. Curve rows use the
mapping-function decoder. An unreadable curve or text payload uses the
binary summary. A size by itself includes the dim hex preview.

| Definition | Declarations | Summary for populated data |
|---|---|---|
| [MGS2.txt](../../../crates/formats/tag-defs-data/defs/MGS2.txt#L10) | `offset_function`, `radius_function`, `brightness_function`, `color_function`, `facing_function`, `along_axis_scale_function`, `away_from_axis_scale_function` | Curve |
| [_fx_.txt](../../../crates/formats/tag-defs-data/defs/_fx_.txt#L7) | `low_frequency_sound_function` | Curve |
| [coll.txt](../../../crates/formats/tag-defs-data/defs/coll.txt#L70) | `mopp_code` | Collision code and size |
| [effe.txt](../../../crates/formats/tag-defs-data/defs/effe.txt#L10) | `function`, `colour_function`, `alpha_function`, `width_function`, `length_function`, `yaw_function`, `pitch_function` | Curve |
| [gldf.txt](../../../crates/formats/tag-defs-data/defs/gldf.txt#L9) | `primary_light_function`, `secondary_light_function`, `ambient_light_function`, `lightmap_shadows_function` | Curve |
| [hmt_.txt](../../../crates/formats/tag-defs-data/defs/hmt_.txt#L16) | `text` | UTF-16LE string count and examples |
| [hmt_.txt](../../../crates/formats/tag-defs-data/defs/hmt_.txt#L58) | `pixels` | Picture pixels and ARGB4444 dimensions, or size if they differ from the stored length |
| [jpt_.txt](../../../crates/formats/tag-defs-data/defs/jpt_.txt#L52) | `low_frequency_vibration_function`, `high_frequency_vibration_function`, `effect_scale_function` | Curve |
| [lens.txt](../../../crates/formats/tag-defs-data/defs/lens.txt#L39) | `function` at lines 39, 41 and 43 | Curve |
| [ligh.txt](../../../crates/formats/tag-defs-data/defs/ligh.txt#L50) | `function` at lines 50 and 52, `horizontal_function`, `vertical_function` | Curve |
| [ltmp.txt](../../../crates/formats/tag-defs-data/defs/ltmp.txt#L97) | `visibility_mopp_code` at lines 97 and 187 | Visibility code and size |
| [nhdt.txt](../../../crates/formats/tag-defs-data/defs/nhdt.txt#L48) | `horizontal_scale_function`, `vertical_scale_function`, `rotation_function`, `horizontal_offset_function`, `vertical_offset_function` in the bitmap and text effects (lines 48–64 and 107–123) | Curve |
| [obje.txt](../../../crates/formats/tag-defs-data/defs/obje.txt#L34) | `default_function` | Curve |
| [phmo.txt](../../../crates/formats/tag-defs-data/defs/phmo.txt#L241) | `mopp_codes` | Collision code and size |
| [pmov.txt](../../../crates/formats/tag-defs-data/defs/pmov.txt#L15) | `function` | Curve |
| [prt3.txt](../../../crates/formats/tag-defs-data/defs/prt3.txt#L84) | `function` | Curve |
| [recorded_animation.txt](../../../crates/formats/tag-defs-data/defs/recorded_animation.txt#L10) | `stream` | Recorded animation and ticks from the recording reader, or size if the version or stream cannot be read |
| [sbsp.txt](../../../crates/formats/tag-defs-data/defs/sbsp.txt#L56) | `cluster_data`, `cluster_distances`, `machine_door_mapping` | Size |
| [sbsp.txt](../../../crates/formats/tag-defs-data/defs/sbsp.txt#L168) | `visibility_mopp_code` at lines 168 and 446 | Visibility code and size |
| [sbsp.txt](../../../crates/formats/tag-defs-data/defs/sbsp.txt#L206) | `instance_mopp`, `mopp_code`, `collision_mopp_code`, `breakable_surface_mopp_codes` | Collision code and size |
| [scnr.txt](../../../crates/formats/tag-defs-data/defs/scnr.txt#L464) | `script_strings` | UTF-8 string count and examples |
| [scnr.txt](../../../crates/formats/tag-defs-data/defs/scnr.txt#L909) | `interpolators[].function` | Curve |
| [sfx_.txt](../../../crates/formats/tag-defs-data/defs/sfx_.txt#L48) | `function` at lines 48 and 57 | Curve |
| [sfx_.txt](../../../crates/formats/tag-defs-data/defs/sfx_.txt#L52) | `template_override_descriptors` | Sound effect overrides and size |
| [shad.txt](../../../crates/formats/tag-defs-data/defs/shad.txt#L53) | `function` | Curve |
| [tdtl.txt](../../../crates/formats/tag-defs-data/defs/tdtl.txt#L21) | `horizontal_range_function`, `vertical_range_function`, `roughness_function`, `thickness`, `color`, `brightness_time`, `brightness_facing`, `along_axis_scale`, `brightness_collision_scale` | Curve |
| [tdtl.txt](../../../crates/formats/tag-defs-data/defs/tdtl.txt#L47) | `displacement` | Size |
| [ugh_.txt](../../../crates/formats/tag-defs-data/defs/ugh_.txt#L72) | `runtime_permutation_flags` | Sound permutation flags and size |
| [vrtx.txt](../../../crates/formats/tag-defs-data/defs/vrtx.txt#L10) | `compiled_shader` | Vertex shader and size |

## Number runs

A number fills the value column, its unit in words inside the field's right
edge (`2.50 units a second`, `1.00 °`). A field whose range is known
fills behind the number by how far along it is. Zero and default values use
`DIM`. Other numbers use `TEXT`. At rest a decimal trims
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
`tag.set` takes degrees unless `raw: true`. A run shares the value
column, its boxes equal. A range whose min is above its max is saved as it is,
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

The popover (`Cx::math_popover`) opens at the field and fits the values
and the available room. It holds a working copy (`view_as::Draft`).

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

On a weapon, searching for **spread** finds firing error, projectile
distribution and aim-assist angles under their field names.

**Find a field** stands at the right of the tag's bar
([The path bar](tag-editing.md#the-path-bar)). The menu beside it says what
the search looks in and what the form shows (`bar::view_menu`): **Names and
values**, **Values** or **References**; **Changed fields only**, **Fields
with no name**, what each value is set beside ([Compare](#compare)), and
**Open every list** or **Fold every list**. Its button stays lit while any of
them is on.

While it holds words (or **Changed fields only** is on) what was found stands
at the form's left (`ui/screens/tag/find.rs`); under 560 pt in the form's
place. The form keeps its rows and scrolls to a hit. Following a result
that matches a flag name opens that field's list with the words in its
search well.

```text
 9 fields with spread                 x   FORM (unchanged, scrolls to the hit)
 Barrels
  Error angle        2 entries            one row for a field that several
  Damage spread      primary     0.2°     entries hold
 5,000 of 19,365 entries
```

Right-click the results or press Menu or Shift+F10 there for the search
scope, **Continue**, **Search all** and **Search every tag**.

| Part | Does |
|---|---|
| Names and values | The schema (`fields::find::Schema`): every field of every layout once, with its flag names, the lists it lives in and how many entries hold it. Complete and instant on any tag; built once per tag revision and scope. Then the values, as **Values** |
| Values | The value walk (`fields::find::ValueWalk`): each entry's value text (a number, an angle in degrees, a choice, the switches on, the referenced tag's name). Words that start with `=` ask for values only (`=auto`, `=0.5`) |
| References | The values of references |
| Changed | The tag's change records (`fields::find::changed` over `App::tag_records`), not a walk: complete on a structure BSP |
| Where it looks | The whole tag, or the entry the form shows with its lists. A search begun inside an entry starts there, and **Search the whole tag** in the results menu leaves it |
| How far | The values are walked 4 ms a frame and shown as found. After 5,000 entries the walk waits for **Continue** (5,000 more) or **Search all**; it never stops on its own short of the last entry |
| A row | Under its section or its lists: the field, the entry it is in, dim, and its value at the right. The field's name is cut before the value is |
| Picking one | A click takes the form there (a field several entries hold, to its first) and selects it; the words and the list stay. Where the list has the form's place, the form comes back in it |
| Keys | Up and Down walk the list from the search box and the form follows; Cmd+G and Shift+Cmd+G walk it from anywhere on the page. Return goes to the form, Escape puts the list away |
| Search every tag | The same words in the values of every tag of every level (`app::disc_values`), 200 at the most. A value that is the same in several levels is one row. `group:weap` keeps to a class, `in:lockout` to a level and `field:error_angle` to a field; a field with no words lists every tag that sets it |
| Nothing found | "No field with that word", and **Search every tag** |
| Per tab | The words, what the search looks in, the list and the selection are the tab's (`TagView::find`); another tab starts empty. New words or a new tag revision drop the older walk |

A field's right-click menu has **Find who else sets it**: the search of every
tag for that field, in tags of its class. **Copy to other tags** beside it
sets the picked fields in the tags ticked in a dialog
(`ui/screens/tag/copy_to.rs`, `ClipAction::Spread`), as one undo step; a tag
with no such entry, or with those values, is left as it is.

`tag.find` answers the same three with `mode`: `names` (`fields`, each with
its `pattern`, first `path`, `lists` and `elements`), `values` or `refs`
from a cursor (`from`, `budget`; answers `searched`, `total` and `next`,
null past the last element) and `changed`. Without `mode` it answers the
panel walk `tag.view` and the command pane use: every element of every list
from the element shown, to depth 12 and 5,000 elements, cut with `Search
stopped after 5,000 list items. Open a list and search there.`

Back and Forward (`nav.back`, `nav.forward`) step
through tags and elements.

## Details and bytes

**Bytes** follows the selected row, not the mouse. A click on a row's label
selects it. The Bytes pane says where the field is, how long it is, what its
bytes read as and what the disc's are, and lists the tag's resources
([bytes-lens.md](bytes-lens.md)). The menu beside **Find bytes** copies the
path for `tag.set`.

## Save and live

**Save** (Cmd+S) writes the draft to the package chosen in **Saves to**.
The document bar's **…** menu counts this tag's unsaved changes
(`Counts::not_clean` in `ui/tags/changes.rs`). **Sent** describes delivery
to a running game on the same map with Edit on. Sending does not save,
and saving does not send ([live-mirror.md](../live-mirror/live-mirror.md)).

A brief notice and the foot count what was saved, skipped, left for export
or failed. Select the result in the foot to open Changes. **Last save**
gives the journal name, package, levels affected and any other packages
that change the tag (`ui/tags/receipt.rs`).

| Action | Does |
|---|---|
| **Show in History** | Opens the entry in [the package's history](design/history.md#saved-entries) |
| **Rename…**, **Move…** | Rename the entry or move the rows written by this save to another package |
| **Show skipped** | Filters Changes to skipped rows across tags |
| **Export map…** | Writes the whole map including changes a package cannot hold. In the browser choose **Save a patched copy…** |
| **Save again** | Retries the remaining edits after a failure |
| **Close** | Closes the menu and keeps the result in Changes |

A level whose changes were lost to a crash, a kill or an end without an answer
has a **Recovered draft** cell in its status bar at its next open. Changes let
go with **Don't save** or **Discard** are not offered. Its menu
shows the change count. **Restore draft** restores one undo step per change
(`App::restore_draft`). **Discard draft** leaves the packages alone
(`App::discard_draft`).

An edit to shared data asks about the field and the tags that share it
(`App::shared_ask`). Opening another affected tag keeps the edit pending.
**Edit both** or **Edit all** applies the edit and remembers permission
for this tab. Cancel, Escape or closing the question drops the edit.
A refused edit shows one warning with the reason on hover.

### Changes

The Changes pane beside the form (`ui/screens/tag/changes.rs`) is one account
of the tag (`ui/tags/changes.rs`): the change records of `App::tag_records`,
never a walk of the form. The API's `changes` tab opens Form with
this pane in front. A row is a field, a list element or a data payload. An entry the draft adds
is one row, without a row for each of its fields, and one that moved says
where it was (`was 2`). A saved list whose entries changed is one row for the
patch (`2 added, 1 removed`).

```text
 [<-] [copy v] [filter v]
 v warthog                                    3
 |   Bounding radius               0.15 -> 0.21
 |   Seats 0, Flags           Driver -> none
 :   Friction                      0.4 -> 0.6
 | Changed for every level
 : Changed for coagulation only
```

| Part | Does |
|---|---|
| A row | Its field, the old value and the new one. A blue mark is a change for every level, a gold one for the open level alone. Where it stands (not saved, saved in a package, turned off, left out here and why) is in its tooltip. A click takes the form to the field |
| Put it back | On the row under the pointer, over the list for the picked row, and in the row's menu: an unsaved value to the saved one, a saved one to the disc's, a level's own to what it is everywhere |
| **On in** a package | In the menu of a saved row: off, the package keeps the change and no level takes it (`patches.toggle`) |
| **Copy to another package** | Writes the tag's saved changes from one package to another, verified (`App::copy_changes`), then offers to take them out of the first |
| **Show** | This tag or every changed tag, and which changes: not saved, saved, left out here, only in an exported level, each with its count |

Right-click a saved row and choose **Levels it is for** to change its
reach (`patches.rescope`). Choose all levels with the tag, campaign,
multiplayer or individual levels in the searchable list. **Edits apply to**
in the document bar sets the reach of future edits. For the whole package
see [the package's page](design/package.md#what-it-changes).

Undo and conflicts follow [live-mirror.md](../live-mirror/live-mirror.md), "Undo and
sync". The Pending tab's headings are the effect sentences, and each row
reads `tag · breadcrumb · reason`, without addresses.

### Compare

The form menu's **Set each value beside** picks what the form reads each row
against (`fields::Compare`, kept with the tab's view): **Nothing**, **The
saved tag** (the packages' value, `TagDoc::read_origin`) or **The disc's
tag** (the map as shipped, `TagDoc::read_disc`). A row that differs shows
`was` and the other value after its field (`Cx::tail`).

A press on it restores Saved for an unsaved edit and Disc for a package
edit. With the disc's tag picked it restores Disc in either case. Both
targets use one undo step (`Cx::reset_row`, `tag_api::reset_to`).

```text
 ▌ Weight          [ 0.85  ]    was 1.2
 ▌ Zoom levels     [ 2     ]    was 1
```

Read-only rows only say it.
**Changed** still means changed from Saved.
