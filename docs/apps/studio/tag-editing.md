# Tag editing: the field panel in plain words

Status: Design. The field panel, the tag views and the agent API share the row model. Coverage of `applies` varies by group.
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

Follow the [path bar](#the-path-bar) to the current block and entry.
Numbers drag in place with their units beside them. A reference occupies
one line and shows its picture on hover. The [field controls](tag-fields.md)
share a value column and darken the whole row under the pointer.

The [tag sheet](#the-tag-sheet) keeps the form and specialist views in one
document. Its bar sets the reach of the next edit. The foot reports what
Save did and opens Changes for the saved record.

## How it works

### One row model

[One row model](tag-fields.md#one-row-model).

### When it takes effect

[When it takes effect](tag-fields.md#when-it-takes-effect).

### Names, labels and units

[Names, labels and units](tag-fields.md#names-labels-and-units).

### Ranges

[Ranges](tag-fields.md#ranges).

### Unnamed fields

[Unnamed fields](tag-fields.md#unnamed-fields).

### Lists (blocks)

[Lists (blocks)](tag-fields.md#lists-blocks).

### Choices, switches and references

[Choices, switches and references](tag-fields.md#choices-switches-and-references).

### Data fields

[Data fields](tag-fields.md#data-fields) describes the summaries, searchable
strings and shortcuts to the field's editor.

### Number runs

[Number runs](tag-fields.md#number-runs).

### View as and the math popover

[View as and the math popover](tag-fields.md#view-as-and-the-math-popover).

### Finding a field

[Finding a field](tag-fields.md#finding-a-field).

### Details and bytes

[Details and bytes](tag-fields.md#details-and-bytes).

### Save and live

[Save and live](tag-fields.md#save-and-live).

#### Changes

[Changes](tag-fields.md#changes).

#### Compare

[Compare](tag-fields.md#compare).

### The tag sheet

A tag's form is the Tag screen's (`ui/screens/tag/`,
[design/tags.md](design/tags.md)): the bar, the form over the whole
document, the Library at its left and its panes at its right. The bar's
switch goes to Bytes, and to the editor of the tag's kind where it has one.

| Part | Holds | Code |
|---|---|---|
| Bar | [The path bar](#the-path-bar) | `screens/tag/bar.rs` |
| Form | The rows, editable as soon as the tag opens, up to 792 wide. Above them, when relevant, the reason for read-only access, an unsaved draft, **Bring it in** or a refused edit | `screens/tag/form.rs`, `tags::form` |
| Search results | At the form's left while a search or **Changed fields only** is on, 200 to 480 wide; under 560 in the form's place | `screens/tag/find.rs` |
| Library | The tags of every level, of this level, those changed or the favourites; a row drags to a reference | `screens/library.rs`, `ui/library.rs` |
| Preview | A model turned round, with the materials it wears; a sound's player; a picture, a shader's picture, an effect. **Show in the game** sends the tag to the running game. No pane for a tag with nothing to preview | `screens/tag/preview.rs` |
| Curve | The curve that is open | `fields::curve::panel` |
| Changes | [Changes](tag-fields.md#changes) | `screens/tag/changes.rs` |
| Used by, Uses | The levels and the tags it is linked to, grouped by kind, one row for each with the fields that link them in its tooltip. A level is one row under **Levels**: the scenario of its name is the same thing. The fields are the open level's own links (`ui/disc.rs`); the Index's rows stand in until those are read. A group shows 4, then **Show all**. A double click opens one at the field, with Cmd or Ctrl in a tab beside, through `App::go`, the one resolver of deep links | `screens/tag/links.rs` |
| History | The points the tag was kept at: a click lists what differs from one, field by field, and **Put back** makes the tag as it was then in one undo step. Then the journal changes that touched the tag across local packages, newest first, each opening [the package's history](design/history.md#saved-entries) | `screens/tag/history.rs` |
| Status bar | The cursor's row, the problem count, the last save and how the game takes edits. Select the save result for Changes or the game state for Running game | `screens/tag/mod.rs` |

Alt+Cmd+0 and `tag.view {aside_folded}` fold the panes at the right away and
bring them back, for every tag, kept in the layout's file
(`Frame::ini`).

The main toolbar owns **Save**, [Saves to](frame.md#saves-to), **Back**
and **Forward**. Choose Unsorted, a local package or a new package there.
History identifies each visit by its view.

The document bar's **…** menu shows the unsaved count, **Changes**,
**Running game**, [Ask Agent](assistant.md#ask-agent) and actions for the
whole tag (`ui/frame/tag_actions.rs`). Open or reveal the tag, copy its
path, id or reference, make a favourite or a copy, import or export a
file, keep or restore a checkpoint, or inspect the tag's file details.

A read-only line explains the reason. If the tag is too short for its
layout, **Related tags** offers editable tags of the open map with the
same or an extended leaf name, or in the same folder. Hover for a picture
or search a long list (`tags::related_path`).

**New from this** and **Bring into** show the source tag, the new path
or donor level and the destination package. **Count** shows what comes
with the tag. Hover over the count for the full report. Problems appear
under the field or beside the count. Changing the field clears the
preview. **Write** takes the place of **Count** only when the preview
passes.

#### Tabs

The bar switches between **Form**, **Bytes** and the kind's views.
With little room it offers the same choices in a menu. A tag opens in
its own editor where it has one, except that weapons, vehicles and bipeds
open on Form. Alt-click or Alt+Enter in a tag list always opens Form.

| Kind | API tab | Views inside it |
|---|---|---|
| `snd!`, `lsnd`, `udlg` | `wave`, `music`, `lines` | Wave and Lips for a sound, Music for a loop, Lines for dialogue |
| `bitm` | `bitmap` | Picture |
| `hlmt`, `mode` | `model` | Model |
| `shad` | `shader` | Material |
| `jmad` | `animation` | Animation |
| `scnr`, `sbsp` | `scenario` | Scenario or Structure |
| `weap` | `weapon` | Overview, VR poses |
| `vehi`, `bipd` | `vehicle`, `biped` | Vehicle or Biped |
| `effe`, `prt3`, `deca`, `lens`, `ligh` | `effect` | Effect |
| `sky `, `clds` | `sky` | Sky |
| `nhdt`, `hudg` | `hud` | HUD |
| `wgit`, `wgtz`, `wigl`, `skin` | `screen` | Screen |
| `unic` | `strings` | Strings |
| any other | `data` | Form |

`tag.view {tab, view}` and `tag.open {tab, view}` use the identifiers in
`app::frame::tag_tabs`. Form is `data`, Bytes is `bytes`. A sound takes
`wave` or `lips` and a weapon takes `overview` or `vr_poses` as its view.
Vehicles, bipeds and weapons keep **Form** and **Bytes** together on the
bar. The whole-tag menu opens the model and, for weapons, the VR poses.
Alt+Cmd+1 to 5 follow the same order as the API, with the opening view
first. `tag.view` reports the unsaved count on `changes` and the game
and sending marks on `live`.

`changes` brings the Changes pane forward beside Form. On desktop,
`live` opens **Running game → Objects** filtered by the tag's path,
keeping the selected object. Back returns to the previous tag view
(`ui/frame/tag_tabs.rs`, `ui/screens/tag/views.rs`).

#### One view per tab

Each tag tab keeps its own view (`app/tag_view.rs` `TagView`): the
search, **Changed only**, **Compare**, the tab and the open bars (`fields::ViewSettings`),
the open elements, the selection and the lists' folds
(`fields::PanelView`), the form's scroll and the order of its sections. Bringing another tag to the
front parks the view with its tag and puts back the new tag's, or a fresh
one (`TagsUi::show_view`, `TagViews::switch`); a view brought back puts
its panes back at their scroll. Back after following a reference so
restores the tag, its lens, the selected row and the scroll. `tag.view`'s
`location` reads the view: its lens, the selected field's `FieldAddr`,
the path bar, the top row, the scroll, the width class and the panes.

### The outline

A tree of the tag's schema, not of its bytes (`ui/tags/outline.rs`
`nodes`): the sections (Weapon, Item, Object) with their field counts, then
each block with its element count, then the element the form shows and its
own blocks, one level per open node. `tag.outline` answers it a level at a
time, and **Jump to** lists its sections with every field. The form draws no
column of it: its own folds are the tree.

| Rule | Detail |
|---|---|
| Order | As the tag stores them: what the type is built on first and folded (Object, Unit), its own last and open (Vehicle). **Its own fields first** in the bar's menu turns them round, per tab |
| Counts | Fields on a section, elements on a block |
| Marks | Unsaved changes inside |
| Unnamed | One **Unnamed (n)** node per section |
| Empty lists | Three or more empty blocks fold to **Empty lists (n)** |

### The path bar

The bar over the form (`screens::tag::bar::draw`, `screens/tag/path.rs`). Its left end shows
the path to the selected row (`path::trail`).

| State | Shows |
|---|---|
| A field selected | The section, tag, lists, entries and field, as in `Vehicle › warthog › Seats › 2 warthog_d › Flags` |
| A list selected | The path ends with the list name and, when open, the entry being edited |
| Nothing selected | The kind and the tag’s name stay at the top as the form scrolls |

Earlier steps use the link colour. The last step uses plain text. Press the
tag's name to return to the top, a list's name to jump to it or an entry to
open its picker. A right click lists what stands beside a step: the
tag's sections, a section's lists, a list's entries. Too long, the middle crumbs fold to `…`, which
names them in its tooltip and goes to the last of them.

At its right:

| Part | Does |
|---|---|
| **Edits apply to** | **Only here**, **Everywhere on this map** or **In every map** ([click-to-edit.md](click-to-edit.md#only-here-everywhere-on-this-map-in-every-map)). It is gold while it is not every map. Between the last two it is the last choice made for the level, on every tag of it (`App::set_reach`), and is for the edits that follow (`TagsUi::set_scope` keeps the link in step). For a saved change use **Levels it is for** in Changes. Its words go when the crumbs have under 260 pt |
| **Find a field** | [Finding a field](tag-fields.md#finding-a-field) |
| What the form shows | Its menu: changed fields only, fields with no name, what values are set beside, the tag's own fields first, open or fold every list, copy the field's path (`tag.set`'s), jump to a section or field, every key |
| The view | **Form**, the kind's own editor where it has one, a weapon's **VR poses** and **Bytes** (Shift+Cmd+B goes between Form and Bytes), the one the tag opens on first |
| `…` | **Tag actions** ([The tag sheet](#the-tag-sheet)) |

Under 520 the view is one list, and the search and the level choice shrink to
leave the crumbs their room.

### The designed panel

An example weapon with one changed flag and a game connected in Edit
mode. The tag and values are invented.

```text
Weapon > blaster   [Every level v] [Find a field] [v] [Form | Weapon | Bytes] […]
----------------------------------------------------------------
v Weapon
  Kind             [ Rifle                                  v ]
| Flags            [x] Loud                [x] Quiet              was Loud
                   > 14 unnamed
  Range            [ 0.45                         world units ]
  Model            [ objects\test\blaster             > ... x ]
v Parts  2         [+] [insert] [duplicate] [delete] [copy] [paste]
    0  kit         Box
    1  1           Box
    v 1
      Shape        [ Box                                    v ]
      Owner        [ None                             > ... x ]
      > 2 unnamed
> 3 unnamed
```

With a game connected a changed row also says how the game has it (`Sent`).

## Keys

Form opens with no cursor row, and the status bar holds the row keys. The first row key puts a 1 pt accent outline on the
cursor's row and its description, storage, range, Disc and Saved in the
status bar. The outline follows the cursor through the rows the form
draws, including folded heads, the line over the fields nothing names and
**Show empty**. Return or → opens one of those, ← closes it.

A row can have several parts: the numbers of a run (`x`, `y`, `z`), a
colour's alpha, then its buttons (a reference's **Open** and **Clear**, a
string ID's **Open**, **Show as**, **Steer in 3D**). ← and → go along them,
with a ring on the one the keys are on, and Return types in it or presses it
(`Cx::parts` in `fields/cursor.rs`).

A click moves the cursor to the row clicked and takes the outline off:
the help line keeps that row, and the next key moves on from it. Enter
starts an edit. Tab commits to the draft and starts editing the next
number of the row, then the next row.

| Key | On a row | In a control |
|---|---|---|
| ↑ ↓ | From no row, the first or last field; then the previous or next row | Step a number or move in a list or grid |
| ← → | Fold or open a section or list, or go along the parts of the row | Move the caret or move across a grid |
| Enter | Edit the value, open a picker or toggle a head | Commit and return to the row |
| Space | Toggle a switch or play a sound reference. With no row outlined, peek the row under the pointer, as Space does everywhere | Type a space in text |
| Tab, ⇧Tab | Edit the next or previous field. From no row Tab edits the first field and ⇧Tab the last | Commit and move the same way |
| ⌘Enter | Open the tag a reference names in a new tab. On any other row, preview in the game | |
| Esc | Clear the cursor | Cancel and return to the row |
| ⌥Enter | Open the row menu | |
| ⌘⌫, ⌥⌘⌫ | Reset to Saved or Disc | |
| ⌥⌘↑, ⌥⌘↓ | Previous or next section | |
| ⇧⌘B | Show the form or the bytes | |
| ⌥⌘E | Open **Edits apply to** | |
| ⌘J | Filter sections, lists and fields in **Jump to** | |
| ⌘F, ⌘G, ⇧⌘G | Find a field, next hit, previous hit | |
| +, ⌫, ⌘D | Add, delete or duplicate on a list or element. On a reference ⌫ clears it | |
| ↑, ↓, Tab on a list | Show the previous or next entry, or edit the first field | Type a name to jump on the side |
| Enter, ⌥↓ on a list | Open the picker | Move with arrows, Page Up, Page Down, Home or End. Enter picks and Esc cancels |
| Insert, ⇧Insert | Insert below or above | |
| ⌥↑, ⌥⇧↓ | Move picked entries up or down | |
| ⌥⇧C, ⌥⇧V, ⌥⇧P | Copy all, paste at the end, paste over | |
| ⌥⇧T, ⌥⇧S | Toggle the table or sort it by name | |
| ⌥⇧O, ⌥⇧B, ⌥⇧Delete | Open alone, show in Bytes or delete all | |
| ? | Open the page of every key | Type a question mark in text |

Use Ctrl for ⌘ and Alt for ⌥ outside macOS. Buttons and
menus use `ui/tags/keys.rs` (`TAG_PAGE`). The bindings come from
`app/shortcuts.rs`, also read by `shortcut.list` with context `data`.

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
4. **A list with its own scroll has a height from its rows.** A dialog,
   popup or side list shows up to its cap, limited by the viewport.
   The side of a tag list shows at most 12 rows.

`theme::panel_body`, `theme::bounded_list`, the tag page's panes (`theme::placed_pane`) and `theme::scroll_region` (a canvas, column or rail of its own) are the only callers
of `child_window` in `ui/`. A panel whose whole content is one surface
(the log, the map grid, a preview picture) is a body with nothing above
it and passes rule 2.

The panels against the rule (**Code**; `rg -n 'child_window' crates/apps/studio/src`
lists the callers, and `headless::tests::child_windows_come_from_the_panel_helpers`
fails on any outside `theme.rs`):

| Panel | Built | Rule |
|---|---|---|
| HUD outliner, `hud::tree` | HUDs and Widgets as folding headers (`##hud-huds-header`, `##hud-widgets-header`) in the body | 2 |
| Scene outliner, `Studio::outliner_window` | filter and the Duplicate and Delete row pinned over `##outliner-body` | 2, 3 |
| The Tag screen, `ui/screens/tag/` | the notices, then the form (`##tag-form`) and, while searching, the results at its left (`##tag-found`), each its own scroll; its panes are the shell's | 1, 3 |
| A tag's bytes, `ui/screens/tag/bytes/` | the fields (`##tag-bytes-tree`), the grid (`##tag-bytes-rows`) and the Bytes pane (`##tag-bytes-side`), each its own scroll | 1, 3 |
| Pending, `PlayUi::pending_window` | Send, Reload map and Respawn now come before the pending rows | 3 |
| Variant pages, `variants::settings` | the header and the pages are one scroll | 1, 2 |
| Variants list, Halo 1 outliner | `##variant-list`, `##h1-outliner-body` are `theme::panel_body` under the pinned rows | 3 |
| Command palette, `palette.rs` | `##palette-results` is `theme::bounded_list` | 4 |

`##log-lines` and `##map-grid` are whole-surface bodies
and pass. The field panel's pickers use `theme::bounded_list`; the search's results scroll in a pane at the form's left.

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
| `tag.data` (extended) | `{tag, path?, unnamed?}` (`unnamed` default true) | each row gains `label`, `named`, `type`, `unit`, `range`, `out_of_range`, `drag`, `editable`, `read_only`, `edited`, `file_value`, `effect: {id, text, why}`, `live`, `path`, `choices` or `bits` or `groups`; a `List` row gains `count`, `capacity` |
| `tag.elements` | `{tag, path, filter?, offset?, limit?, around?}` | `{count, capacity, offset, elements: [{index, title, path, facts}], truncated}` |
| `tag.find` | `{tag, query?, path?, changed?, unnamed?, ranked?, limit?, mode?, from?, budget?}` | `{hits: [{path, breadcrumbs, label, type, value, value_text, matched, on}], truncated, why}`; with `mode`: `names` adds `fields`, `values` and `refs` add `searched`, `total`, `next`, `changed` adds `changes` ([Finding a field](tag-fields.md#finding-a-field)) |
| `tag.choices` | `{tag, path, query?, kind?, limit?}` | the available options, `{values: [{value, name}]}`, `{bits: [...]}` or `{kinds, tags: [{id, group, name}], truncated}` |
| `tag.bytes` | `{tag, path?}` (an element or a field), or a range and the lens's extras ([bytes-lens.md](bytes-lens.md)) | `{address, offset, size, hex, file_hex, spans: [{offset, size, name, named}], changed}` |
| `tag.reset` | `{tag, path}` | `{value}`; one undo step that writes the file's bytes back |
| `tag.view` | `{tag?, path?, field?, search?, changed?, unnamed?, show_as?, compare?, tab?, view?, aside_folded?}` (all optional; none reads) | `{tag, path, breadcrumbs, field, search, changed, unnamed, compare, rows, unnamed_hidden, tabs, tab, view, default_tab, scope, state, read_only, aside_folded, location, header: [string]}` |
| `tag.names` | `{group?}` | per group: `{title, named, unnamed, reserved, described, with_unit, with_effect, unnamed_fields: [{path, type, size}], reserved_fields: [{path, offset, type, size, evidence}]}` |
| `mirror.pending` (changed) | | a row's `class` is replaced by `effect` (an id of the table above, or `object`) and `text` |

`tag.view` sets the element, selected field, search, filters and view.
Its `header` array reports facts about the tag and its connection to
the game. The bar, status and Changes pane present those facts where
they apply. `nav.go` and `nav.status` carry the element path with the tag.

`tag.set`, `tag.read` and `tag.block.*` keep their paths: a label is
never a path token. `tag.set` takes `force` to write a value outside the
field's range ([Ranges](tag-fields.md#ranges)).

## Rules and limits

- No row shows a transport word. `Poke` appears nowhere in the UI, the
  API or the Pending tab.
- No effect is shown with no game connected.
- Unnamed is never silent: the folded row gives the count and what is
  inside; search finds its fields; a change, a Pending mark or a focus
  opens it.
- Unknown is never guessed: a field with no `applies` is `not_known` in
  the API, in details and on a changed row. The UI does
  not infer an effect from a field's type or group.
- A read-only tag gives the reason above its fields (`TagDoc::refusal`).
  An internal value has a lock with the reason (`tag_doc::STRUCTURAL`).
  A scenario placement list says `Edited in Scene` with **Open in Scene**.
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

Scenario fields outside placements are read-only. Moving list elements
leaves indices stored in other tags at their original values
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
| T1 | **Effect words.** `tag_sync::Effect` replaces the class strings; pending rows carry `effect` and `text`; the Pending tab uses the sentences | S | none | `play/tag_sync.rs`, `play/edits.rs`, `play/issues.rs`, `play/playtest.rs`, `play/objects/drive.rs`, `ui/play.rs`, `ui/issue_marks.rs`, `api/mirror.rs`, `api/pair.rs` | `tag_sync` unit test: each `applies` word and each reload rule gives its id, chip and sentence; `api::tests`: `mirror.pending` rows have `effect`, none has `class` | no string containing `Poke` is left in `crates/apps/studio` |
| T2 | **Row model.** `fields::rows`; one-line rows; labels derived; type words; edited dot; chip only when connected; `tag.data` extended | M | T1 | `fields.rs`, `fields/row.rs` (new), `api/tag_fields.rs`, `app/tag_api.rs` | `fields::row` tests on an invented layout: one row per field, labels, type words, read-only reasons; `api::tests`: `tag.data` rows equal the panel's; headless: no chip unpaired, chip with the fake game connected | the panel draws nothing `tag.data` does not return |
| T3 | **Unnamed fields.** The folded group, its summary, auto-open rules, padding inside it, the toggle, `Show as` picker, `tag.view` | S | T2 | `fields.rs`, `fields/row.rs`, `ui/tags.rs`, `api/tag_fields.rs`, `crates/apps/studio-proto/src/lib.rs` | row tests: grouping and summary counts; headless: the group is folded, opens on a changed unnamed field and on focus; `tag.view {"unnamed": true}` raises `rows` by `unnamed_hidden` | a tag with no definition shows the named line and its fields |
| T4 | **Definition attributes.** `label`, `unit`, `axes`, `title`, inherited `applies`; `Field::label`, `Field::unit` | M | none | `crates/formats/tags/src/defs.rs`, `crates/formats/tags/src/registry.rs`, `crates/formats/tags/src/defs/tests.rs`, `docs/formats/tags/tag-definitions.md` | parse and round-trip of each attribute; a refused word for each; inheritance with a field's own value winning; an invented group through the registry | `defs` text round-trips byte for byte; no retail definition changes meaning |
| T5 | **Lists.** Element rows with titles, one open at a time, the filter, Open alone, breadcrumbs, element paths in `nav.*`; `tag.elements` | M | T2, T4 | `fields.rs`, `ui/tags.rs`, `app/navigation.rs`, `api/nav.rs`, `api/tag_fields.rs` | `tag.elements` titles from `title=`, from the first name field, and bare; headless: open element 1, Open alone, the breadcrumb returns; Back restores the element | the `element` number box is gone |
| T6 | **Pickers.** Segments and dropdowns for choices, a checkbox grid for switches, dialogs for references and **Show as**, `tag.choices` | M | T2 | `fields/choice.rs`, `fields/flags.rs`, `fields/picker.rs`, `api/tag_fields.rs` | Pick a segment, a dropdown option and a tag, set an unnamed bit and enter a number outside the names | `tag.choices` agrees with the names and indices the controls show |
| T7 | **Search and Changed only.** The filter row, the hit list, the budget message; `tag.find` | M | T2, T5 | `fields.rs`, `fields/find.rs` (new), `ui/tags.rs`, `api/tag_fields.rs` | `tag.find` by label, description, choice name and referenced tag; `changed` after an edit and after its undo; the budget on an invented 6,000-element list gives `truncated` and `why` | choosing a hit focuses the field inside nested lists |
| T8 | **Details and bytes.** The pane follows the selected row; Reset to file value; Show bytes; `tag.bytes`, `tag.reset` | S | T2 | `ui/tags.rs`, `fields.rs`, `app/tag_api.rs`, `api/tag_fields.rs` | `tag.reset` is one undo step and clears `edited`; `tag.bytes` spans tile the element; headless: the pane keeps its field while the mouse moves | `PanelState::hovered` no longer drives the pane |
| T9 | **Bar and status.** Path, unsaved count, game state and changed rows | S | T1, T2 | `ui/screens/tag/`, `fields.rs`, `play/issues.rs` | Headless with the fake game (`play/testing/fake`), check the game state and `tag.view` facts. A changed `not_known` field reads `Sent · Not known` | The bar and foot leave raw addresses in details |
| T10 | **Names for a group** (repeatable, one group per run). `tag.names` lands with the first run | S each | T4 | `crates/formats/tag-defs-data/defs/<group>.txt`, `docs/tools/workspace/notes/tag-field-names.md`, `api/tag_fields.rs` (first run) | the `defs` and `registry` suites; `tag.names` counts on an invented group | the group's unnamed count falls and the note has its row |
| T11 | **Effects and units for a group** (repeatable) | S each | T4 | `crates/formats/tag-defs-data/defs/<group>.txt`, `docs/platform/hot-render/hot-iteration.md` | the `defs` suite; each `applies` line cites its reader | the group's `with_effect` count rises |
| T13 | **Short windows.** `theme::panel_body`, `theme::bounded_list`; each row of the table in "Panels on short windows" fixed (the UI Screens row is fixed apart from this slice) | M | none; after T2 for `tags::fields` | `theme.rs`, `ui.rs`, `ui/hud.rs`, `ui/layers.rs`, `ui/tags.rs`, `ui/play.rs`, `ui/variants.rs`, `ui/screens/playlists/`, `ui/palette.rs`, `probe.rs`, `headless.rs` | `probe` records each child window's id and size; headless `every_panel_scrolls_as_a_whole_on_a_short_window`: each tool drawn at 1000 by 420 has no child but a body or a bounded list, and every filter is above the first list row; a source test fails on `child_window(` in `ui/` outside `theme.rs` | at 1000 by 420 every list of every tool is reachable by scrolling its panel |
| T12 | **Guide.** Section 9 of the guide rewritten to the panel; scripted screenshots regenerated | S | T3, T5 to T9 | `docs/apps/studio/README.md`, `docs/images` (Git LFS) | `cargo xtask docs-check docs/editor` | the guide names no control that is gone |

T4 touches only the formats crate and can run beside T1 to T3. T6, T7
and T8 are independent of each other once T2 (and for T7, T5) is in. T13
is independent of the tag slices.

## Evidence

- `coverage_counts_every_byte_once` in
  `crates/formats/tags/src/registry/tests.rs` prints registry totals.
  `tag.names` gives the coverage of each group.
- `ui/screens/tag/bar.rs` draws the path and view switch.
  `ui/tags/receipt.rs` supplies the save result and draft actions.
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
