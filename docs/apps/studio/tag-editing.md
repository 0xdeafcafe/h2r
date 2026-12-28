# Tag editing: the field panel in plain words

Status: Design. T1 (effect words, `play::tag_sync::Effect`), T2 (the row model, `fields::rows`, and the extended `tag.data`), T3 (the Unnamed fields group, **Show unnamed fields**, **Show as** and `tag.view`), T4 (`label=`, `unit=`, `title=`, `axes=` and section titles in the definitions), T6 (choice controls, the reference picker, switch grids and `tag.choices`), T7 (the filter row, the hit list, the budget message and `tag.find`), T8 (the Bytes lens following the selected row, **Reset to file value**, **Show bytes**, `tag.bytes` and `tag.reset`), T9 (the header's kind title, path and unsaved count, the link lines, the changed rows' `Sent`, `Waiting`, `Not sent` and `Sent · Not known`, the developer facts folded, and section titles), T10 (`tag.names` in `api/tag_names.rs`, and a name for every field of all 83 groups), T5 (element rows with titles, one open at a time, the filter, **Open alone** and breadcrumbs, `element` in `nav.*`, `tag.elements`), T11 for `shad`, `nhdt`, `prt3`, `effe`, `ligh`, `proj` and `jpt!` and for some fields of `clds`, `wrld`, `trak`, `pgcm`, `obje` and `matg`, T12 (the guide's text) and T13 (`theme::panel_body`, `theme::bounded_list` and every panel in "Panels on short windows") are built. `applies` for the other groups (T11) and the guide's screenshots (T12) are not. A switches field's hex word is in Field details, under Developer details. `tag.view` takes `tag`, `path`, `field`, `search`, `changed`, `unnamed` and `show_as`. "The built panel" describes the panel before T1, the code the slices replace.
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
| 14 | The bytes pane follows the mouse: `PanelState::hovered` is cleared each frame, so moving toward the pane changes what it shows. | `fields.rs` `panel_with_marks` |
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
| Form | The rows, editable as soon as the tag opens, up to 792 wide. Over them, only when due: why it is read only, a draft of a run that did not end, what the last Save did, a tag that is not in the open level (**Bring it in**), an edit that was not made | `screens/tag/form.rs`, `tags::form` |
| Search results | At the form's left while a search or **Changed fields only** is on, 200 to 480 wide; under 560 in the form's place | `screens/tag/find.rs` |
| Library | The tags of every level, of this level, those changed or the favourites; a row drags to a reference | `screens/library.rs`, `ui/library.rs` |
| Preview | A model turned round, with the materials it wears; a sound's player; a picture, a shader's picture, an effect. **Show in the game** sends the tag to the running game. No pane for a tag with nothing to preview | `screens/tag/preview.rs` |
| Curve | The curve that is open | `fields::curve::panel` |
| Changes | [Changes](tag-fields.md#changes) | `screens/tag/changes.rs` |
| Used by, Uses | The levels and the tags it is linked to, grouped by kind, one row for each with the fields that link them in its tooltip. The fields are the open level's own links (`ui/disc.rs`); the Index's rows stand in until those are read. A group shows 4, then **Show all**. A double click opens one at the field, with Cmd or Ctrl in a tab beside, through `App::go`, the one resolver of deep links | `screens/tag/links.rs` |
| History | The points the tag was kept at: a click lists what differs from one, field by field, and **Put back** makes the tag as it was then in one undo step. Then the journal changes that touched the tag across local packages, newest first, each opening [the package's history](design/changes.md#history-of-a-package) | `screens/tag/history.rs` |
| Status bar | What the cursor's row holds; the problems' count, how the game takes the edits (a click opens Live) | `screens/tag/mod.rs` |

Alt+Cmd+0 and `tag.view {aside_folded}` fold the panes at the right away and
bring them back, for every tag, kept in the layout's file
(`Frame::ini`).

A sound, a picture, an animation, a level, a string table, a HUD and a
screen have a page of their own: a head, the tabs and the kind's editor
(`ui/kit/form/header.rs`, `ui/kit/tabs/marked.rs`;
[design-standards.md](design-standards.md#the-tag-document-grid)). Its Tag
data, Bytes and Live tabs are the Tag screen, and its Changes tab is the
form with the Changes pane in front.

| Part | What it holds |
|---|---|
| Identity | From the grid's edge, on the title's centre line: the kind tile (the group's glyph on its colour), the title, the kind chip (the group code; `· Halo 1` for another game's tag), then the package chip and **3 unsaved**. Under them the path, cut in its middle (whole on hover), and **Copy**, which takes `group:path` |
| Package chip | Where saves go and which maps they affect, for example `● Package: Unsorted · Lockout only ▾` ([Saves to](frame.md#saves-to)). The chip shortens the package name first to keep the scope visible. The dot is amber while the draft holds unsaved changes and green once a package holds the tag's changes. Click to choose a package, or hover over **Read only** to see why **Save** is off |
| Commands | At the right: Back and Forward (a right-click lists the chain's links, newest first, `tag_header::history_menu`), a divider, [Ask Agent](assistant.md#ask-agent), **Tag actions** and **Save** (`Action::Save`; the primary button while something is unsaved, off saying **Nothing to save** otherwise). Under 900 wide Ask and Tag actions are icons; under 560 the commands take a second row |
| Tag actions | Plain rows in groups (`ui/frame/tag_actions.rs`), on the Tag screen's bar too: **Open** (in a new tab, shown in the Library, the tag in the World, [World beside](frame.md#docking) from a kind's editor), **Copy** (the path, the tag id, a reference `tag:group:path`), **Make** (**New from this…**, **Bring into <map>…**, favourite), **Files** (**Take out as a file…**, **Read over this tag…**, off with the reason on a read-only tag), **Draft** (**Keep it as it is…**, off with no changes to keep, and the way back to each kept one), then the tag's facts: its size, BSP, number and a shared map's note. A row that needs more opens a dialog, which is the window's, not the page's (`Studio::tag_action_dialogs`, `ui/bring.rs`) |
| Read only | Only when the tag cannot be edited here (`tags::access_band`): a line with the reason and, when the reason is the layout (`tag_doc::TOO_SHORT`), up to 8 editable tags of the open map with the same leaf name, a leaf that extends it or the same folder (`tags::related_path`), each opening as a tag list click does. A browsed map's tag is edited as the open map's is, with no line |
| Status bar | the window's own ([frame.md](frame.md#the-status-bar)): what the row the keys are on is, the problems' count, and what the game does with an edit (a press opens Live) |

**New from this** and **Bring into** show the source tag, the new path
or donor level and the destination package. **Count** shows what comes
with the tag. Hover over the count for the full report. Problems appear
under the field or beside the count. Changing the field clears the
preview. **Write** takes the place of **Count** only when the preview
passes.

#### Tabs

A tag's page has one kind tab, then **Tag data**, **Bytes**, **Live** and
**Changes**, in that order (`app::frame::tag_tabs`, `kind_tab`). The kind
tab draws the kind its own way and is the tab the tag opens on; a kind
with none opens on Tag data. A vehicle, a biped and a weapon open on Tag
data too, and have it before their kind tab: the model is a view of the tag
(`KindTab::lens` is `model`). Alt-open (an Alt-click or Alt+Enter in a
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
keeps `primary` for the tab the tag opens on, `model` for the kind tab of a
vehicle, a biped or a weapon, and a view's own lens (`vr`) for a view
(`frame::tab_of`, `frame::lens_of`). The Tag screen draws these views under
its own bar (`screens/tag/views.rs`); a sound, a picture, a level, an
animation, a string table, a HUD and a screen have pages of their own. The
field panel's tag view (`fields::rich`: a shader's Program, a model) follows
the view in front (`Tag::ready`).

Changes carries an amber dot and the unsaved count; Live a green dot
while a game takes the tag's edits, blue while one is on its way.
Alt+Cmd+1 to 5 pick the tabs in order (`keys::TAG_PAGE`). `tag.view
{tab, view}` and `tag.open {tab, view}` show one and answer the tab
shown; `tag.view` lists them with their marks.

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

The bar over the form (`screens::tag::bar::draw`, `screens/tag/path.rs`). At its left the class's
icon and the way down to where the form is (`path::trail`):

| State | Shows |
|---|---|
| A field selected | The tag, its section, each list and element it is in, then the field: `warthog › Vehicle › Seats 3 › 2 warthog_d › Flags` |
| Nothing selected | The tag's name alone: no crumbs, never a place nobody picked |

Each level has the colour of its rail in the form. A press goes there: the
tag's name to the top of the form, a list's to the list, an element's opens
that list's element picker. A right click lists what stands beside a step: the
tag's sections, a section's lists, a list's entries. Too long, the middle crumbs fold to `…`, which
names them in its tooltip and goes to the last of them.

At its right:

| Part | Does |
|---|---|
| **Edits apply to** | **Only here**, **Everywhere on this map** or **In every map** ([click-to-edit.md](click-to-edit.md#only-here-everywhere-on-this-map-in-every-map)). It is gold while it is not every map. Between the last two it is the last choice made for the level, on every tag of it (`App::set_reach`), and is for the edits that follow (`TagsUi::set_scope` keeps the link in step); the receipt's **Applies to** moves what is saved already. Its words go when the crumbs have under 260 pt |
| **Find a field** | [Finding a field](tag-fields.md#finding-a-field) |
| What the form shows | Its menu: changed fields only, fields with no name, what values are set beside, the tag's own fields first, open or fold every list, copy the field's path (`tag.set`'s), jump to a section or field, every key |
| The view | **Form**, the kind's own editor where it has one, a weapon's **VR poses** and **Bytes** (Shift+Cmd+B goes between Form and Bytes), the one the tag opens on first |
| `…` | **Tag actions** ([The tag sheet](#the-tag-sheet)) |

Under 520 the view is one list, and the search and the level choice shrink to
leave the crumbs their room.

### The designed panel

The same tag, a game connected with Edit on, one flag changed (invented
values; the labels assume the fixture's definition has titles and a
unit):

```text
blaster  weap                                       [Save] [Tag actions v]
objects > test > blaster · 1 unsaved
blaster > Weapon      Edits apply to [In every map v] [Find a field] [v]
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

Tag data opens with no cursor row, and the status bar holds the row keys. The first row key puts a 1 pt accent outline on the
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
| ⌥↑, ⌥↓ | Move the element up or down | |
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
4. **A list with its own scroll has a height from its rows.** Only a
   dialog or a popup has one: `min(rows, cap)` rows, the cap clamped to
   the viewport.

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
field's range ([Ranges](tag-fields.md#ranges)).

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
| T1 | **Effect words.** `tag_sync::Effect` replaces the class strings; pending rows carry `effect` and `text`; the Pending tab uses the sentences | S | none | `play/tag_sync.rs`, `play/edits.rs`, `play/issues.rs`, `play/playtest.rs`, `play/objects/drive.rs`, `ui/play.rs`, `ui/issue_marks.rs`, `api/mirror.rs`, `api/pair.rs` | `tag_sync` unit test: each `applies` word and each reload rule gives its id, chip and sentence; `api::tests`: `mirror.pending` rows have `effect`, none has `class` | no string containing `Poke` is left in `crates/apps/studio` |
| T2 | **Row model.** `fields::rows`; one-line rows; labels derived; type words; edited dot; chip only when connected; `tag.data` extended | M | T1 | `fields.rs`, `fields/row.rs` (new), `api/tag_fields.rs`, `app/tag_api.rs` | `fields::row` tests on an invented layout: one row per field, labels, type words, read-only reasons; `api::tests`: `tag.data` rows equal the panel's; headless: no chip unpaired, chip with the fake game connected | the panel draws nothing `tag.data` does not return |
| T3 | **Unnamed fields.** The folded group, its summary, auto-open rules, padding inside it, the toggle, `Show as` picker, `tag.view` | S | T2 | `fields.rs`, `fields/row.rs`, `ui/tags.rs`, `api/tag_fields.rs`, `crates/apps/studio-proto/src/lib.rs` | row tests: grouping and summary counts; headless: the group is folded, opens on a changed unnamed field and on focus; `tag.view {"unnamed": true}` raises `rows` by `unnamed_hidden` | a tag with no definition shows the named line and its fields |
| T4 | **Definition attributes.** `label`, `unit`, `axes`, `title`, inherited `applies`; `Field::label`, `Field::unit` | M | none | `crates/formats/tags/src/defs.rs`, `crates/formats/tags/src/registry.rs`, `crates/formats/tags/src/defs/tests.rs`, `docs/formats/tags/tag-definitions.md` | parse and round-trip of each attribute; a refused word for each; inheritance with a field's own value winning; an invented group through the registry | `defs` text round-trips byte for byte; no retail definition changes meaning |
| T5 | **Lists.** Element rows with titles, one open at a time, the filter, Open alone, breadcrumbs, element paths in `nav.*`; `tag.elements` | M | T2, T4 | `fields.rs`, `ui/tags.rs`, `app/navigation.rs`, `api/nav.rs`, `api/tag_fields.rs` | `tag.elements` titles from `title=`, from the first name field, and bare; headless: open element 1, Open alone, the breadcrumb returns; Back restores the element | the `element` number box is gone |
| T6 | **Pickers.** Segments and dropdowns for choices, a checkbox grid for switches, dialogs for references and **Show as**, `tag.choices` | M | T2 | `fields/choice.rs`, `fields/flags.rs`, `fields/picker.rs`, `api/tag_fields.rs` | Pick a segment, a dropdown option and a tag, set an unnamed bit and enter a number outside the names | `tag.choices` agrees with the names and indices the controls show |
| T7 | **Search and Changed only.** The filter row, the hit list, the budget message; `tag.find` | M | T2, T5 | `fields.rs`, `fields/find.rs` (new), `ui/tags.rs`, `api/tag_fields.rs` | `tag.find` by label, description, choice name and referenced tag; `changed` after an edit and after its undo; the budget on an invented 6,000-element list gives `truncated` and `why` | choosing a hit focuses the field inside nested lists |
| T8 | **Details and bytes.** The pane follows the selected row; Reset to file value; Show bytes; `tag.bytes`, `tag.reset` | S | T2 | `ui/tags.rs`, `fields.rs`, `app/tag_api.rs`, `api/tag_fields.rs` | `tag.reset` is one undo step and clears `edited`; `tag.bytes` spans tile the element; headless: the pane keeps its field while the mouse moves | `PanelState::hovered` no longer drives the pane |
| T9 | **Header and status.** Kind title, name, unsaved count, the link lines, `Sent`, `Waiting`, `Not sent` on rows; developer facts move to details | S | T1, T2 | `ui/tags.rs`, `fields.rs`, `play/issues.rs` | headless with the fake game (`play/testing/fake`): the three link states give the three header lines; a changed `not_known` field reads `Sent · Not known`; `tag.view` `header` equals the drawn lines | no address or datum is on screen until Developer details is opened |
| T10 | **Names for a group** (repeatable, one group per run). `tag.names` lands with the first run | S each | T4 | `crates/formats/tag-defs-data/defs/<group>.txt`, `docs/tools/workspace/notes/tag-field-names.md`, `api/tag_fields.rs` (first run) | the `defs` and `registry` suites; `tag.names` counts on an invented group | the group's unnamed count falls and the note has its row |
| T11 | **Effects and units for a group** (repeatable) | S each | T4 | `crates/formats/tag-defs-data/defs/<group>.txt`, `docs/platform/hot-render/hot-iteration.md` | the `defs` suite; each `applies` line cites its reader | the group's `with_effect` count rises |
| T13 | **Short windows.** `theme::panel_body`, `theme::bounded_list`; each row of the table in "Panels on short windows" fixed (the UI Screens row is fixed apart from this slice) | M | none; after T2 for `tags::fields` | `theme.rs`, `ui.rs`, `ui/hud.rs`, `ui/layers.rs`, `ui/tags.rs`, `ui/play.rs`, `ui/variants.rs`, `ui/screens/playlists/`, `ui/palette.rs`, `probe.rs`, `headless.rs` | `probe` records each child window's id and size; headless `every_panel_scrolls_as_a_whole_on_a_short_window`: each tool drawn at 1000 by 420 has no child but a body or a bounded list, and every filter is above the first list row; a source test fails on `child_window(` in `ui/` outside `theme.rs` | at 1000 by 420 every list of every tool is reachable by scrolling its panel |
| T12 | **Guide.** Section 9 of the guide rewritten to the panel; scripted screenshots regenerated | S | T3, T5 to T9 | `docs/apps/studio/guide/editor-guide.md`, `docs/images` (Git LFS) | `cargo xtask docs-check docs/editor` | the guide names no control that is gone |

T4 touches only the formats crate and can run beside T1 to T3. T6, T7
and T8 are independent of each other once T2 (and for T7, T5) is in. T13
is independent of the tag slices.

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
