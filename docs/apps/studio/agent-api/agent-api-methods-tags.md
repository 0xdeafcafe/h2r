# The editor's agent API: tags

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

[Method index](agent-api-methods.md).

| Namespace | Methods |
|---|---|
| `tag` | `list {group, name, query, path, limit, homes}`, `browse {map}`, `resources {tag}`, `export {tag, out, dependencies, resources}`, `import {path, tag, skip_missing}`, `read {tag, depth, elements, hex}`, `fields {tag, path?}`, `tree {root?, depth?}`, `refs {tag, limit?}`, `kinds {group?}`, `units {group, query?}`, `follow {tag, ref}`, `set {tag, path, value, for?}`, `level.read`, `level.list`, `level.reach`, `level.choose`, `level.clear`, `level.move`, `block.add`, `block.remove`, `block.duplicate`; `search {query, game?, type?, placeable?, limit?}`: tags by plain words across every game ([Finding content by name](#finding-content-by-name)) |
| `string_id` | `list {query, from, used, sort, offset, limit}`, `uses {name}`, `new {name}`, `rename {from, to, tag, path, preview}`, `merge {from, into, preview}`: the names that join tags |

Notes on some:

- **Tags.** A `tag` param is an id (`"0xe1230045"` or a number), a full
  name, `name.group`, or a group alone when the map has one tag of it
  (`"scnr"`, `"matg"`).
  `tag.read`, `tag.set` and `tag.block.*` are the Tags tool's
  (`api/tag_fields.rs` over `app::tag_api`, the registry
  `tags::registry`): every field by its label, paths from the root
  (`parts[1].speed`, `+0x14` for an unnamed field, and for each of two
  fields of one element that share a name, such as a weapon's Object and
  Item `flags`: the bare name is refused with both offsets, and
  `tag.read` keys and every row's path use the offset, `tag_api::step_name`),
  values as `tag.read`
  shows them (`"group:name"` for references), each edit one undo step on
  the `tags` document and a patch the map save writes. A `tag` may also be
  `group:name` as the Tags tool writes it. `tag.read {"raw": true}` gives
  the schema's structural view instead. The scenario tag's edits stay with
  the Scenario tool: `tag.set` paths `netgame_flags[0].position` and
  `tag.block.*` on `netgame_flags` run as the matching `scenario.*` calls.
- **Field rows.** `tag.data {tag, path?, unnamed?}` returns `{fields:
  [...]}` for the root or a block element such as `parts[1]`. Offsets
  such as `+0x8[1]` also select a block element. The rows are the field
  panel's (`fields::rows`, [tag-editing.md](../tag-editing.md)), in its
  order: the named rows, then the Unnamed fields group's (unnamed and
  reserved fields; padding is not a row);
  `unnamed: false` leaves those out. Each row has `name`, `offset` in
  bytes, `kind`, `size` in bytes, `value`, `description` (the
  definition's `doc` text, or null), `evidence` (its meaning text),
  `section`, and:
  - A fixed text field has `kind: "char[32]"` for a 32-byte slot,
    `type: "Text"` and a JSON string for `value` and any `file_value`.
    `tag.set` accepts up to 31 printable ASCII characters for that slot
    and fills the rest with NULs. A numeric byte array stays an array.
  - A flags value is a list of active names, including `bitN` for a
    bit without a name. For example, `weapon_flags` reads and writes
    a list of strings through `tag.data` and `tag.set`.
  - `label` (the name in words), `named`, `type` (the type in words:
    `Whole number`, `Decimal number`, `Angle`, `Colour`, `Range`,
    `Choice`, `Switches`, `Text`, `Name`, `Tag reference`, `List`, `Bytes`,
    `Internal value`, `Unnamed value`, `Padding`), `unit` (or null) and
    `view` (the definition's `view=` word, such as `rgb` or `function`,
    else null; [rich-editors.md](../rich-editors.md)); a `function` view's
    row also carries `function: {type, ranged, range, length}`, its
    curve's shape (null when the data is not a function blob, and the
    row says why); a colour row (a colour `view=` word, or three floats
    whose name says colour) carries `colour: {form, by, hex, rgba,
    intensity?}`: the stored form (`rgb`, `argb`, `rgb8`, `argb8`,
    `xrgb8`, `hdr_rgb`), `by` (`view` or `name`), the colour as
    `#aarrggbb`, its channels in 0 to 1, and an `hdr_rgb` colour's
    intensity (the hex and channels are at intensity 1);
  - `axes` for named array components, in stored order, including
    `min` and `max` for two-value bounds;
  - `editable`, and `read_only`, the reason as a sentence when not;
  - `edited` (the value differs from the loaded file) and `file_value`
    (the file's value when edited, else null);
  - `effect: {id, text, why}` (an id of the effect table in
    [live-mirror.md](../../live-mirror/live-mirror.md), "How an edit applies"), always
    given; `chip`, what the row shows at its right edge, null with no
    game connected (when a change takes effect, or for a changed field
    its state: `Waiting`, `Not sent`, `Waiting for reload`, `Sent · Not
    known`); `sending`, a changed field's state with a game connected
    (`sent`, `waiting`, `waiting_for_reload`, `not_sent`, else null);
    `live: {kind, text}`, a changed field's `mismatch` or `refused` mark
    with a game connected;
  - `path`, the `tag.set` path from the root by field names
    (`parts[1].value`, also for an offset path); `summary`, what the row
    shows on its line: `2 items` or `16 bytes` for a list or data, the
    value's name for a choice (`Value 7 (not named)` when none names
    it), `2 of 9 on: Loud, Quiet` for switches, and the kind and last
    path segment for a tag reference (`No tag` when it is empty);
  - `choices: [{value, name}]` for a choice, `bits: [{bit, name}]` for
    switches, `groups` for a tag reference, `count` and `capacity` for a
    list, and `show_as` (`decimal`, `whole_number` or `hex`) for an
    unnamed value.

  A colour field's `tag.set` value may also be `"#aarrggbb"`,
  `"#rrggbb"` or `{rgba: [r, g, b, a], intensity?}`, converted to the
  field's form as the colour picker writes it (a form without alpha drops
  it, a packed form without alpha keeps its top byte, an `hdr_rgb` field
  keeps its intensity unless one is given); channels outside 0 to 1, an
  intensity below 0 or on another form are `INVALID_PARAMS`.
  `tag.colours {tag}` lists every colour row of the tag, every element of
  every list walked as `tag.find` walks: `{colours: [{path, label, form,
  by, hex, rgba, intensity?}], truncated}`
  ([rich-editors.md](../rich-editors.md), "Colours"; `api/colours.rs`).
  `colour.found` and `colour.shift` list and change many together, and
  `colour.sets`, `colour.make`, `colour.change` and `colour.read_game` are
  the picker's sets ([colour.md](../design/colour.md#for-agents);
  `api/colour_sets.rs`).

  An offset path in `tag.set` addresses the typed field that starts
  there. Its row gives the width accepted for an integer or enum value.
  A block's value is its element count.

  Scalar values follow
  `tag.read`. The rows use the open or browsed tag document and include
  its pending edits (`api/tag_fields.rs`).
- **The field panel.** `tag.view {tag?, path?, field?, search?, find_pick?,
  changed?, unnamed?, show_as?, tab?, view?, compare?, aside_folded?}` drives the Tags tool's panel and
  returns what it shows. `tag` selects a tag in the Tags tool. `path`,
  a list element (`parts[1]`, or by offset `+0x8[1]`), shows that
  element as the whole panel, as its **Open alone** does; empty shows
  the root. `field`, a `tag.set` path, focuses that field through the
  navigation (as `nav.go`), which opens its lists and its Unnamed
  fields group; on its own it is shown from the root, and it clears the
  filters. `search` sets the toolbar's **Find a field** (empty
  clears it). `find_pick` selects a **Names** result by its exact caption
  or schema pattern. The form goes to that result and keeps the query.
  `changed` sets the **Changed** chip; with either on, the
  hit list replaces the rows, as `tag.find` describes. `unnamed` sets
  the **Unnamed** chip. `compare` (`off`, `saved`, `disc`) sets the
  toolbar's **Compare**: a row whose value differs from that layer shows
  it after the unit, with a Revert. `show_as: {path, as}` sets how an unnamed
  value is shown (`decimal`, `whole_number`, `hex`, or null for the
  guess from its bits), kept for that field of every tag of the group
  and saved with the layout. `aside_folded` puts the panes beside the form
  away, or brings them back: the user's setting for every tag, saved with
  the layout, as Alt+Cmd+0 sets it.
  With no params it only reads. The result
  is `{tag, tabs, tab, view, default_tab, scope, state, read_only, path,
  breadcrumbs, field, search, find_pick, changed, unnamed, rows, unnamed_hidden,
  header, aside_folded, compare, location}`. `tabs` lists the views in
  shortcut order as `[{id, label, mark}]`. The kind view and `data` (Form)
  come first, with the default first of the two. A tag without a kind
  view starts with Form. Then come `bytes`, `live` and `changes`
  ([tag-editing.md](../tag-editing.md#tabs)); `mark` is
  `{kind: "unsaved", count}` on Changes while the draft holds unsaved
  changes, `{kind: "live"}` (or `"sending"`) on Live while a game takes
  the edits, else null. `tab` and `view` are the tab shown and the view
  inside it (a weapon's `overview`, `vr_poses`), `default_tab` the one the
  tag opens on. The `tab` param shows a tab and `view` a view of the kind
  tab (a view alone is the kind tab's), each refused naming the ones the
  tag has; the page in front takes the tab when it is the tag's, and the
  field sheet shows the kind view or the form. The document bar switches
  views. Changes opens a pane. Live opens Running game on desktop.
  `scope` gives `{package, label, reach, maps}`. **Saves to** names the
  package and **Edits apply to** sets the reach of new edits. For example,
  `reach` can be `every map (4)`. `maps` is null until the index is ready.
  `state` is
  `ready`, `missing` or `no_definition` (no layout: Bytes shows it);
  `read_only` the reason nothing here can be changed, null when it can.
  `path` is the element shown (by field
  names, empty for the root), `breadcrumbs` its crumbs as drawn
  (`weap: objects\test\blaster`, then `Parts 1 scope` per list step),
  `rows` the element's `tag.data` rows the panel shows - with a
  search or **Changed only** on, the hit list's rows, each a
  `tag.data` row of the field it found - `unnamed_hidden` the
  unnamed rows in a folded group (`unnamed: true` adds them to `rows`;
  0 with a filter on), `field` the focused path, `search` the panel's
  search text (empty when none) and `changed` its **Changed only**, and
  `header` the tag facts independent of layout, including the kind and
  name, the path with the unsaved count, any browsed, BSP, shared-map
  and read-only notes, how a change reaches the game (`Changes are
  saved with the map.` with no game), and the search budget's sentence
  last when the walk stopped. The datum and address are not in it.
  `location` is the tab's view of the tag (`app/tag_view.rs`), null for
  a tag no tab has shown: `{address, tab, selected, path_bar, top_row,
  scroll, class, own_first, widths, panes}`, `selected` the
  selected row's address `{tag, path, at, len}`, `path_bar` the path
  bar's crumbs as drawn (the tag's name first, alone while nothing is selected),
  `top_row` the path of the form's topmost visible row, `scroll` the form's
  (`form`), `class` the width class (`narrow`, `medium`, `wide`), and
  `panes` each pane's rectangle as last drawn (`path_bar`, `found`,
  `form`)
  ([tag-editing.md](../tag-editing.md#one-view-per-tab)).
- **Shapes.** `tag.steer.read {tag, entry?}` lists the numbers that are
  shapes over the model: a seat's look limits and entry, a target, a
  light, the bounds. Each has its fields, what it hangs from and its
  `parts`, the balls. `tag.steer.set {tag, path, part, value, raw?}`
  changes one in one undo step, in degrees for an angle, and refuses past
  where the ball goes. `tag.view {tag, field, preview: "shape"}` opens the
  Preview's Shape view with that field drawn whole
  ([field-shapes.md](../field-shapes.md)).
- **The outline.** `tag.outline {tag?, at?, own_first?}` answers one
  level of the tag page's outline (`ui/tags/outline.rs`): with no `at`
  the sections, what the type is built on first, or the type's own first
  while `own_first` (the tab's switch by default, which starts off);
  with `at`, a node's `key` (`s:item`, `b:parts`,
  `el:parts`), its children: a section's blocks and its folded
  `Empty lists` and `Unnamed` nodes, a block's shown element, an
  element's own blocks. The result is `{tag, own_first, at, nodes}`,
  each node `{key, depth, kind, label, count, open, marked, path}`:
  `kind` one of `section`, `block`, `element`, `unnamed`, `empty`;
  `count` the fields of a section or the elements of a block; `marked`
  unsaved changes inside; `path` where a click takes the form. It only
  reads; a key not in the outline is refused.
- **Field search.** `tag.find {tag, query?, path?, changed?, unnamed?,
  ranked?, limit?}` returns the fields the panel's filter row finds
  (`fields::find`): `{hits: [{path, breadcrumbs, label, type, value,
  value_text, matched, on}], truncated, why}`. `query`'s words
  (case-insensitive) match the label, the name, the path, the
  description, the type words, the choice and switch names, and the
  value text (`value_text`: a number, a choice, the switches on, the
  referenced tag's row text, a list's size); a query that starts with
  `=` matches the value text only. Every word must match somewhere;
  `matched` is the best candidate that alone holds them all and `on`
  its class: `label`, `name` (the name or path), `value`, `text` (the
  description, type words, choice and switch names), or `spread` when
  the words are split (the label for an empty query and in **Changed
  only**). `ranked` orders the hits by `on` (an exact label first),
  the walk's order within a class. The [command pane](../command-pane.md)
  ranks labels, paths and values across kinds. The walk covers every element of every list from `path` (a
  list element to search within; the root by default), to 12 lists
  below it and 5,000 list items, in the panel's order; reaching the
  budget sets `truncated` with the sentence in `why`. `changed` keeps
  only the fields that differ from the loaded file, lists included
  (with `query`, both must hold). `unnamed` leaves the unnamed rows
  out; `limit` cuts the hits and sets `truncated`, with `why` only for
  the budget. A `path` that names no element is refused with
  `INVALID_PARAMS`. `mode` asks as the tag page's search does
  ([tag-editing.md](../tag-editing.md#finding-a-field)): `names` adds
  `fields: [{label, pattern, path, lists, elements, on}]`, each field of
  the schema once with how many elements hold it; `values` (or `refs`,
  references only) walks `budget` list elements (default 5,000) from
  `from` (default 0) and adds `searched`, `total` and `next` (the `from`
  that continues, null past the last element); `changed` adds
  `changes: [{path, words, draft, state, why}]` from the change records.
- **Names.** `tag.names {group?}` returns `{groups: [{group, title,
  named, unnamed, reserved, described, with_unit, with_effect}]}`, one line per tag
  group (`api/tag_names.rs`): the fields the definitions name, the typed
  or unknown fields they do not (padding is excluded), the subset of named
  fields preserved as read-only storage (`reserved`), and how many
  fields have a description, a `unit=` and an `applies=`. A block's
  element is counted once. With `group` (a group code) the one line also
  has `unnamed_fields: [{path, type, size}]`, the largest first, with each
  path from the root (`+0x14`, `parts[].+0x6`). The group also includes
  `reserved_fields: [{path, offset, type, size, evidence}]` in layout
  order. Offsets are relative to the containing element. A code that is not a
  group is refused with `INVALID_PARAMS`.
- **List elements.** `tag.elements {tag, path, filter?, offset?, limit?,
  around?}` returns a list's entries as rows to read: `{count, capacity,
  offset, elements: [{index, title, path, facts: [{field, label, text}]}],
  truncated}`. The title is a name, string ID, reference or palette name,
  else the element's type. `facts` is up to two things that tell the entry
  from the others ([Lists of entries](../tag-form-actions.md#lists-of-entries)).
  `filter` keeps the entries whose index, title and facts hold every word
  of it; `offset` and `limit` page the hits and `truncated` says more
  follow. `around` is an entry's index: the page holds it in the middle
  (`limit` 50 by default, no filter). A page reads its own rows only. A
  `path` that is not a list is refused with `INVALID_PARAMS`.
- **The form.** The Tags tool's one-page form
  ([editor-tags.md](../editor-tags.md), "The form") has five methods of its
  own; Add, Duplicate and Delete are `tag.block.add`, `.duplicate` and
  `.remove`. `.duplicate`, `.remove` and `.move` take a chunk in place of
  one element: `indices` (in any order) or, but for `.move`, the range
  `from` to `to`, as one undo step, all of it or none. A removed chunk
  answers `{count, removed}`; a copied one `{count, index}`, its copies
  together after its last element, from `index` on.

  | Method | Params | Result |
  |---|---|---|
  | `tag.block.insert` | `{tag, path, index, count?}` | `{count, index}`: `count` blank elements (1 by default, 4096 at most) from `index` on, the later ones moved up; `index` equal to the count appends |
  | `tag.block.clear` | `{tag, path}` | `{count, removed}`: every element removed in one undo step |
  | `tag.block.move` | `{tag, path, from, to}` or `{tag, path, indices, to}` | `{count, index}`: element `from` takes slot `to`, the ones between moved one slot towards where it was; a chunk goes together in the list's order, its first to `to`; one undo step |
  | `tag.reference` | `{tag, path, clear?}` | `{target: {id, group, name}\|null, missing, text, placeholder, kinds, buttons: {pick, open, import, clear}, cleared?}` |
  | `tag.form` | `{tag, path?, open?, close?, all?, element?}` | `{tag, path, in_project, blocks, notes}` |
  | `tag.table` | `{tag, path, columns?, filter?, changed?, sort?, from?, count?, at?, compare?}` | `{count, capacity, matched, opens, columns, rows, head, destination, full, commands, index_fields, compare?}` |

  `tag.block.insert`, `tag.block.clear` and `tag.block.move` are refused
  with the reason (`REFUSED`) on a full block while growth is off, past
  the count, on an empty block, where a moved element already is, and on
  the scenario's placement lists, which `scenario.add` and
  `scenario.delete` change. A refused call changes nothing (a step made
  before the refusal is taken back, `App::roll_back_tags`). A list's adds,
  moves and removes are the tag's `block` lines at Save; a change no edit
  line can say is done and answered as done, and the log's notice says it
  needs Export map (`App::notice`).

  `tag.block.add`, `.insert`, `.duplicate`, `.clear`, `.move` and
  `.remove` run as one list command (`app::tag_structure`): one undo
  step, the same refusals as the form's list commands. Duplicate copies
  an element's nested lists and data as new storage; the reply's `copied`
  is `{lists, elements, data}` when it copied any. Every one of them, and
  `clipboard.cut`, `.paste` and `.duplicate` of elements, renumbers the
  fields that name an entry of the list by its number
  ([Numbers that point at entries](../tag-form-actions.md#numbers-that-point-at-entries));
  `renumbered` counts them when any changed. A paste answers `unchecked`,
  the numbers in the pasted elements left as copied, when they counted
  another tag's or list's entries. In a list the game searches by name
  ([Every name, and what uses it](../string-ids.md#every-name-and-what-uses-it))
  a new entry goes in where its name does, answered as `sorted` with its
  `index`, `.move` is refused, and `tag.set` on a name answers the `path`
  its entry went to.

  `tag.table` reads a page of the element table
  ([editor-tags.md](../editor-tags.md), "The form") without drawing
  it. `filter` matches the row words, or `=value` a cell's value.
  `changed: true` keeps the changed elements. `columns` are field names
  of the element, by default its first four scalar or fixed text fields.

  `sort` is `index`, `title` or a column name, with `-` first for descending.
  Rows keep their real `index`. `from` and `count` (default 50) page
  the matched rows.

  Each row is `{index, title, changed, cells}`. A title falls back to
  the index as text. Fixed strings appear as text in `cells`.

  `opens` is `empty`, `element` or `list` by the count.
  `head` gives the count and room (`893 of 2,048`, or `2,049 elements`
  after growth). `destination` is `package` or `export_map`. `full` means
  the list is at capacity with no room to grow.

  `commands` gives each list command's refusal or null
  (`{add, insert, duplicate, delete}`, the last three on element `at`,
  0 by default). `index_fields` lists the fields that index this list
  as `[{path, value}]`.

  `compare: [a, b]` adds `{differing, rows}` for
  those two elements, each row `{field, label, left, right, differs}`.
  A bad column, sort or index is `INVALID_PARAMS`. `tag.form`'s blocks
  carry `opens` too.

  The element menu's clipboard commands are
  `clipboard.copy` and `clipboard.cut` with `what: element` (`path:
  parts[1]`) or `what: elements` (a chunk: `path` the list, `indices` or
  `from` and `to`; the clip is a block of them in the list's order), and
  `clipboard.paste` with `to: element` (before `path`), `to: after`,
  `to: over` (the element at `path` and the ones after it take the
  copied values and keep their own nested lists; nothing is added) or
  `to: field` (the list's end). Copied elements paste into any list of
  the same element, in this tag or another.

  `tag.reference` reads a reference row. Each entry in `buttons` is null
  when the action is available and otherwise gives the reason.
  `clear: true` keeps the kind and `cleared` reports an undo step.

  `placeholder` says what kind fits an empty field. Use [the linker](../link-fields.md)
  through `drop.check` and `drop.apply` to take the tag from a Library
  address, another field, or a placement.

  `tag.form` reads the page of the element at `path` (the root by default) after
  the changes asked: `open` and `close` are list paths of that element,
  `all` is `open` or `closed`. Give `element: {path, index, picked?, search?}`
  to open a list and show its zero-based entry. Optional `picked` is an
  array of valid indices including `index`. On the next drawing of the form,
  `search` opens the drop-down with that text (`""` for all entries). It
  requires at least two entries. A wide, short list keeps its side view.
  Use `shell.capture` after the request to see the picker. Each of `blocks` is
  `{path, label, count, capacity, open, element, element_text, position,
  buttons: {add, insert, duplicate, delete, delete_all}, level}`; `level`
  is `{values, entries, text}` for a list that holds values of the open
  level's own (`2 values only in this map`), else null; `notes` is
  `[{section, title, text}]`; `in_project` is whether the first edit has
  brought the tag into the project. A path that is not a list of the element, or an index past
  the list, is `INVALID_PARAMS`.
- **Draft and Save.** Tag edits are the map's draft until Save
  ([editor-tags.md](../editor-tags.md), "The document"; `api/tag_draft.rs`
  over `app/edit_target.rs` and `app/tag_checkpoint.rs`). `tag.set` takes
  `<field>#data` for a data reference's payload (hex, any length) and
  `shared: "both"`, the tab's answer **Edit both**, for a write into data
  another tag holds (refused naming it otherwise).

  | Method | Params | Result |
  |---|---|---|
  | `tag.changes` | `{tag?, state?, saved?}` | `{changes: [{tag, path, words, at, len, disc, saved, draft, state, why, package, patch, for, owners}], counts: {unsaved, saved, skipped, needs_export, off, failed}, unsaved}`: the draft's changes against Saved, then (`saved`, default true) the lines the enabled local packages give the map; `unsaved` is the write chip's count |
  | `tag.owners` | `{tag, path}` | `{path, at, len, owners, shared, world, read_only, edit_both}`: the tags whose bytes the field's are |
  | `tag.save` | `{tag, package?, reach?}` | `{package, reach, applied, skipped, needs_export, failed, elsewhere, clean, line, change}`: one tag's draft filed in `package` (else the write target, else `scratch`), checked in the package's build receipt for the map; `reach` `"all"` files every value for every map and the map's own name for it alone, a list of others gives new patches those maps; without it each value goes to the maps its edit was for; `change` is `{package, id, name}` of the change the Save recorded in the package's journal (`change.read`), null when it wrote nothing |
  | `tag.copy_changes` | `{tag, from, to}` | the receipt `tag.save` answers, for the tag's saved patches written to `to` and checked there; `from` keeps them |
  | `tag.checkpoint.add` | `{tag, name}` | `{name, tag, at, changed}`: the tag's draft named |
  | `tag.checkpoint.list` | `{tag?}` | `{checkpoints: [{name, tag, at, changed}]}`, oldest first |
  | `tag.checkpoint.restore` | `{tag, name}` | `{changed}`: the draft put back to the checkpoint, one undo step |

  A field with a saved value for the open level and one for every map has
  a row of each in `tag.changes`, told apart by `for`.
  A value of a payload in `tag.changes` is `{length, sha256}`; a list
  element's is `{element: "added"|"removed"}` or `{index}` for a move.
  States: `unsaved` (the draft differs from Saved), `saved`, `skipped`
  (the build skips the line on the map: why), `needs_export` (no line can
  say it), `off` (its patch is off) and `failed` (Save could not write
  it). `tag.save` and `tag.copy_changes` write packages: the owner's while
  a request waits for review.

- **Everywhere, or one level.** A field's value on the open level beside its
  value on every other map ([editor-tags.md](../editor-tags.md#everywhere-or-one-level);
  `api/level_values.rs`).

  | Method | Params | Result |
  |---|---|---|
  | `tag.level.read` | `{tag, path}` | `{tag, path, words, here, everywhere, disc, for, text, why, unsaved, package, patch}`: `for` is `level`, `everywhere` or null (the disc's); `text` is the row's grey words (`7.0 everywhere else`); `everywhere` is null, with `why`, where it cannot be told |
  | `tag.level.list` | `{tag?}` | `{map, values, tags}`: every value of the level's own, saved or not, and how many each tag has |
  | `tag.level.reach` | `{tag?}` | `{map, reach, label, choices}` gives the scope of new edits and the map choices |
  | `tag.level.choose` | `{reach}` | the same: `everywhere` or `level` for the edits that follow |
  | `tag.level.clear` | `{tag, path}` | the field as `tag.level.read` answers it: the level's value is gone, one undo step |
  | `tag.level.move` | `{tag, path, to}` | the field, `saved` and `change`: an unsaved value is filed there at Save, a saved one moves in its package at once (the owner's while a request waits for review) |

  The globals by what each value does, and the level beside what a game holds
  ([globals-editor.md](../globals-editor.md); `api/globals.rs`). `home` is
  `globals` (the default), `multiplayer`, `biped`, `model` or `fall`.

  | Method | Params | Result |
  |---|---|---|
  | `globals.areas` | `{}` | `{areas: [{part, id, name, body, changed, lists}]}` |
  | `globals.read` | `{area, element?, show?}` | `{area, name, rows: [{group, name, does, home, path, part, unit, value, why, was}]}`: `was` is `{value, level, disc}` for a changed value, else null. `show` turns the open page to the area |
  | `globals.set` | `{home?, path, part?, value}` | the value as `globals.read` answers it. A fall's landing speed writes its drop too. It is for what `tag.level.choose` says |
  | `globals.back` | `{home?, path, part?}` | the same: put back as it is everywhere, or as the disc has it |
  | `limits.list` | `{}` | `{limits, playing, measured}`: each with what the level has, the original Xbox and this game |
  | `limits.pick` | `{id, last?}` | `{id, picked, users}`: picks what uses a limit, or the last placed of it |
  | `limits.measure` | `{}` | `{measured}`: reads the running game ick started; `limits.list` has the numbers |

  `tag.set` with `for` says whose the one value is. Without it, a field
  with a value of the level's own keeps it its own, and the reply has
  `for` when it differs from the document setting. A `tag.data` row with a
  value of the level's own has `level: {everywhere, text, why, unsaved}`.

- **Only here.** A tag of its own for one use on the open level, and back to
  the shared one ([click-to-edit.md](../click-to-edit.md#only-here-everywhere-on-this-map-in-every-map);
  `api/own_tags.rs`). `here` is a list of `{block, index}`, for a placement,
  or `{structure, names, list?}`, for the faces of a structure with the
  shader `names`. Without it the uses are those selected on the level, or the
  only one there is.

  | Method | Params | Result |
  |---|---|---|
  | `tag.own.read` | `{tag, here?}` | `{tag, shared, count, uses, plan, refused, room}`: every use of the tag with `says`, `here` and `takes_own`; what a copy takes, or why there can be none; the tag memory it needs, with what is left here and on the original Xbox |
  | `tag.own.list` | `{}` | `{tags: [{tag, shared, uses, built}]}`: every tag the level has for itself |
  | `tag.own.make` | `{tag, here?, dry_run?}` | `{dry_run, tag, like, alone, others, copies, points, room}`: `tag` is the one to edit from here on. With `alone` nothing else uses it, so nothing is copied and the next edits are the level's |
  | `tag.own.share` | `{tag, dry_run?}` | `{dry_run, tag, to, drops, stays, placed, points}`: `stays` are copies a build put in the level's file |

  `dry_run` answers the same as the call and changes nothing. Both are one
  undo step, and neither saves. A request open for review refuses them: they
  change more than its one tag.

- **Pick lists.** `tag.choices {tag, path, query?, kind?, limit?}`
  returns the options available to the field at
  `path` (`fields::picker`). A choice gives `{values: [{value, name}]}`,
  its named values. Switches give `{bits: [{bit, name, label, on}]}`,
  every bit of the word, `name` null for a bit nothing names. A tag
  reference gives `{kinds: [{group, name}], tags: [{id, group, name}],
  truncated}`. A `kind` group code narrows the tags, and `limit` cuts the
  list and sets `truncated`.

  `likely` gives same-field picks with their `uses` counts
  and `off` when the tag cannot be linked. `likely_ready` and
  `likely_why` describe the scan, and `recent` lists recently linked tags.
  Where English text is available, a text list's contents also match
  `query`. `text_why` gives the reason when that text search is unavailable.

  An unnamed value
  gives `{views: [{id, name}], shown}`, the **Show as** choices and the
  one in use. `query` narrows values and tags by matching every word in
  the name, or in `group:name` for a tag. A string ID
  gives `{strings: [{text, value, added, close}], total, truncated,
  exact, new}`: the strings matching `query` as the field's box lists
  them (near misses first, `close`), at most `limit` (default 50);
  `exact` the value of `query` as typed or null; `new` null, or
  `{text, value}` when `tag.set` would add it, or `{text, refused}` with
  why it cannot (docs/apps/studio/string-ids.md). Any
  other field is refused with `INVALID_PARAMS`.
- **Names.** `string_id.*` (`api/string_ids.rs`) is about the string IDs
  that join tags to each other; `strings.*` is the text players read.
  `string_id.list {query?, from?, used?, sort?, offset?, limit?}` answers
  `{game, yours, matched, names: [{name, value, from, uses}], truncated}`.
  `string_id.uses {name}` answers each field that holds it (`tag`, `path`,
  the `place` in words, `read_only` with why) and `joins`, the kinds of
  field it ties together. `string_id.new {name}` adds one.
  `string_id.rename {from, to, tag?, path?, preview?}` and
  `string_id.merge {from: [name], into, preview?}` change every use in one
  undo step and answer `{changed, tags, added, uses, kept, sorted,
  warnings, unread}`; a rename to a name the map has is `REFUSED`, and so
  is a merge into one it lacks
  ([string-ids.md](../string-ids.md#every-name-and-what-uses-it)).
- **Scenario tree.** `tag.tree {"root":"scenario","depth":2}` reads the
  open scenario and returns `{root, unreachable, incomplete, truncated}`.
  The root's children are Structure (BSPs with their lightmaps), Skies,
  Objects (grouped by palette), Globals and Other references.
  Each row has `label`, `tag` (ID), `group`, `name`, `placed` (the
  count for a palette entry), `via`, `cycle`, `edited`, `cache` and
  `children`. Section labels can include a count. `root` defaults to
  `"scenario"`. `depth` limits references below palette entries
  (default 3, maximum 8). `unreachable` uses the full walk from the
  scenario and globals, including BSP-region links and unsaved
  scenario reference edits. `incomplete` marks a partial reachability
  walk and leaves `unreachable` empty. `truncated` indicates that an
  object chain hit its display walk budget.
- **Units.** `tag.units {group, query?}` lists a kind's number fields with
  no map open: `{path, label, unit, word, from, scale, min, max,
  range_from, fills, step}`. `from` and `range_from` say whether the
  definition gives it, the table of sensible ranges, or only the field's
  name or the unit; `min`, `max` and `step` are for sliding and refuse
  nothing. A `tag.data` row has the same as `drag`, null when it is not a
  number. `tag.set` of an angle to the degrees a row shows keeps the
  stored radians as they are
  ([tag-fields.md](../tag-fields.md#units-sliders-and-drags)).
- **Pictures.** `tag.picture {tag, path, open?}` says which picture a
  field's numbers have: `{picture, caption, words, shows: [{path, value}],
  open}`. `picture` is `position`, `radius`, `range`, `cone`, `box`,
  `times`, `chance`, `shares` or null. `open` opens or closes it under the
  field's row; a field with none is refused. A drag in one is `tag.set` of
  the fields in `shows` ([field-pictures.md](../field-pictures.md)).
- **Kinds.** `tag.kinds {group?}` reads the kind registry
  ([live-editors.md](../live-editors.md), "The registry";
  `app::kinds::KINDS`). It returns `{kinds, default, groups, target}`:
  `kinds` has one row per kind with `label`, `groups`, `editor`
  (`tag_data_panel`, `scenario`, `modeling`, `textures`, `audition`,
  `hud`, `ui_screens`, `scripts`, `animation`), `preview` (`none`, `viewport`,
  `model_render`, `thumbnails`, `waveform`, `tool`, `reports`),
  `subject` (`none`, `level`, `placement`, `swatch`, `loop`, `play`),
  `classes` (`field`, `raw`, `shape`, `host`) and `missing`; `default`
  is the row a group without one gets (the field panel, no preview,
  `field` and `shape`); `groups` lists every group the registry or the
  open map has, each with `group`, `kind`, `default`, `editor`,
  `preview`, `subject` and `classes`; `target` is where the game view's
  changes go now (`off`, `own`, `attached`, `attached_edit`). With
  `group` (up to four characters, as `tag.list` writes it) the reply is
  that group's line alone; a group no row names gets the default. It
  needs no open map.
- **Subject.** `tag.open {tag, bay?, pad?, yaw?, tab?, view?}` opens the tag in the editor its kind
  gets (as `shell.open` does) and makes it the subject
  ([live-editors.md](../live-editors.md), "The subject"). On the content
  stage `bay` (`flat`, `day`, `dark`: the lighting), `pad` (0 the subject
  pad, 1 to 8 the numbered row) and `yaw` (degrees from +x, default facing
  the player's spawn) say where it stands; a bay or pad the layout lacks
  is `INVALID_PARAMS`, and an object already standing is taken off and
  made again where asked. A `tag.open` without them clears the choice
  ([content-stage.md](../content-stage.md), "Looking at one object"). `tab` opens the
  page on one of its tabs and `view` on a view of its kind tab, as
  `tag.view` takes them; without them the page opens where its last visit
  left it, else on its kind tab. It returns `tag`, `group`, `name`,
  `kind`, `editor`, `preview`, `front`, `tab`, `view` (the tab shown) and
  `subject`,
  the place the subject has in the scene Studio's play last saw:
  `{rule, show, scene, at, yaw, note}`. `scene` is `level` (an own game
  runs the open level; `at` is the viewport camera's focus), `stage` (the
  own game runs the content stage; `at` is its flat bay's subject pad and
  `yaw` faces the spawn) or `nowhere`; `show` is `object`, `swatch`,
  `loop`, `play` or `nothing`; `note` says what is missing. The own game
  stands an object subject at its next frame and plays a sound subject.
  `tag.subject` reads what the own game holds: `own`, `tag`, `place`,
  `object` (the standing object's id), `owed` (`respawn`, `retrigger`:
  follow-ups waiting for the write's batch), `unread` (fields written
  that no definition says when the game reads), `refusal` (why no object
  stands), `failure` (the last call the game refused), `busy` (the call
  in flight) and `calls` (the spawns, deletes, respawns and retriggers
  made). With no own game `own` is false and the rest is the registry's.
- **References.** `tag.refs {tag, limit?}` lists direct links in the
  open map, including in-memory tag edits and current scenario-owned
  reference fields. Each result has `to` (the target ID),
  `via` (the field path or scanned tag offset),
  and `found` (`"field"` or `"scan"`), alongside `path`, `id`, `group`,
  `name` and `missing` when the target is absent. The aligned scan covers
  a group without a layout and supplements the scenario's structural
  schema. Tags whose payload lives in a separate BSP region use the
  source schema. `tag.follow` accepts a result's offset path
  (`"0x98[0].0x0"`), `via`, or its position in the list. The list has
  a default limit of 500.
- **Tag chains.** `tag.chain {"block":"weapons","index":0}` follows a
  placement's palette or item reference in the open map.
  `tag.chain {"tag":"weap","depth":2}` starts at a tag in the document
  shown by the Tags tool. Both read current tag edits. `depth` counts
  references below the root (default 3, maximum 8). The response is
  `{root, truncated}`, with a null root for a placement without a tag.
  Each node has `tag` (ID), `group`, `name`, `via` (the field path),
  `label` (a named shortcut, or null), `where` (`here` or `shared`),
  `cache` (the shared cache name, or null), `variant` (model variant
  name or ID, if known), `cycle`, `uses` (the placements and tags that
  use it, as `tag.uses` counts them) and `children`. A missing target
  keeps its ID and path with null tag metadata. Cycles stop the current
  branch.
  `truncated` means a traversal limit beyond the requested depth cuts
  the result short. Live handles belong to the [click-to-edit design](../click-to-edit.md).
- **Where a tag is used.** `tag.uses {tag, highlight?}` answers from the
  reverse reference index of the open map's tags, cached in the document
  (a reference edit rebuilds it): `{tags, placements, objects}`. `tags`
  are the tags that refer to it, transitively, so the object tags whose
  chains run through it are named, in the map's tag order, each with
  `via`, the field path one step closer to it (the scenario's own
  references are not a tag's; they are the placements'). `placements`
  are the placements whose palette entry reaches it, in block-name order
  then index. `objects`, the live objects whose definition reaches it,
  is empty until a game is paired (the click-to-edit design, C5).
  `highlight: true` outlines the placements in the viewport (a square on
  the ground each) until the next highlight or selection;
  `highlight: false` clears them. `tag.chain`'s nodes carry the count as
  `uses: {placements, tags}`.
- **Disc catalogue.** `disc.search` applies a fuzzy query and grouping to the
  Disc browser. `disc.values` searches the decoded fields of all source maps; `field:name`
  in its query keeps to a field, and with no words lists every tag that sets it.
  Both return map-qualified tags for `disc.open`. `disc.references` returns
  incoming and outgoing links. `disc.unreferenced` scans for tags without
  known incoming links. `disc.favourite` pins or unpins a tag, and
  `disc.saved` lists favourites and recent visits. [Tag browsing](../editor-tags.md)
- **Other maps and tag bundles.** `tag.browse {"map": "shared"}` shows
  another map of the source in the Tags tool (`shared`,
  `single_player_shared`, `mainmenu`, any level); `tag.browse {}` goes
  back to the open map. `tag.list`, `tag.read`, `tag.set`, `tag.reset`,
  `tag.block.*`, `tag.reference {clear}`, `tag.changes`, `tag.save`,
  `tag.resources` and `tag.export` then work on the browsed map: its
  edits are a draft of its own, and `doc.save` (File > Save) files them
  in the edit target (else `scratch`) as patches over that map alone,
  never into its file ([editor-tags.md](../editor-tags.md#browsing-other-maps-and-where-tags-live));
  `tag.tree`, `tag.refs` and `tag.read {"raw": true}` use the open map.
  `tag.list` searches the inspected map (`query`: words each in
  `group:name`; `path`: a folder) and marks each tag with `elsewhere`
  (the shared cache that has the data of a tag with none here) and, with
  `homes`, its raw pointers counted by file. `tag.resources` lists the
  data references and raw pointers, and a bitmap's images or a sound's
  permutations. `tag.export` writes a tag bundle (`.h2tag`,
  [editor.md](../editor.md#tag-bundles)) to `out`, else under
  `<data>/tag-bundles/`, refused in a Git checkout and
  for a map [built from the player's disc](../structure-pack.md#built-from-your-disc); `tag.import`
  replaces the open map's tags with a bundle's as one undo step of the
  `tags` document. It does not add tags: one the map lacks refuses the
  import unless `skip_missing`.

## Bytes and reset

- **Bytes and reset.** `tag.bytes {tag, path?, offset?, len?, structure?,
  at?, big?, find?, find_as?}` returns the bytes of an element (the root
  by default, or a block element such as `parts[1]`), of one field, or of
  a range from the tag's start (`offset`, `len`; to the tag's end by
  default, at most 64 KiB; `path` and `offset` are not taken together):
  `{address, offset, size, hex, file_hex, spans: [{offset, size, name,
  named}], changed: [{offset, len}]}`. `offset` is `address` from the
  tag's start. `hex` is the bytes now and `file_hex` the loaded file's,
  null when the file has none; `changed` is the runs that differ. The
  spans are the element's fields at offsets from `address` and tile it,
  or the one field; a range has none. `structure: true` adds `fields:
  [{offset, len, path, tone, type, value, target?, tag?}]`, the fields
  over the bytes as the Bytes lens tints them (`tone` one of `number`,
  `choice`, `string_id`, `reference`, `pointer`, `payload`, `pad`,
  `unknown`; `target` a block's or data's `{offset, count}`; `tag` a
  reference's `group:name`), at most 2000, and `fields_truncated`. `at`
  (an offset from the tag's start) adds `readings: {at, big, field,
  values}`, the bytes there as `i8`, `u8`, `i16`, `u16`, `i32`, `u32`,
  `i64`, `u64`, `f32`, `angle`, `string_id`, `tag_ref`, `tag_id`,
  `fourcc` and `string`, big-endian with `big: true`. `find` adds `find:
  {hits, truncated}`, every offset in the tag where it is, read as
  `find_as` (`hex` by default, `text`, `i32`, `u32`, `f32`, `string_id`,
  `tag_ref`, `tag_id`), at most 1000. A bad range, offset or query is
  `INVALID_PARAMS` ([bytes-lens.md](../bytes-lens.md)).
  `tag.reset {tag, path}` puts a field back to its value in the loaded
  file, as **Reset to file value** does: one undo step, and none when it
  already has that value. The value is the one the field's own element
  had in the file, wherever list inserts and removals since moved it
  (`TagDoc::element_origin`). It returns `{value}`. Lists, data and a
  field of an element the edits made are refused with `INVALID_PARAMS`, and the scenario's fields and a browsed
  map's are refused with `REFUSED`.

## Finding content by name

`tag.search {query, game?, type?, placeable?, limit?}`
(`api/tag_search.rs`) finds tags by plain words across every game
Studio holds: the open level's tags, every mounted map's (the Disc
index), the tags tree and the converted Halo 1 and Halo 3 levels, whose
tags sit under `halo1\` and `halo3\` (`app/cross_game.rs`, `Converted`,
read from each game's `index`, `levels/` and `errors.txt` in the tags
tree, [asset-store.md](../../../games/h1/asset-store.md)).

| Word | Read as |
|---|---|
| `halo 1`, `h1`, `ce`, `halo 2`, `h2`, `halo 3`, `h3` | The game (`game` says the same) |
| biped, weapon, gun, vehicle, scenery, equipment, powerup, machine, device, sound, bitmap, texture, shader, model, effect (and plurals) | The group (`type` says the same, or names a group: `bipd`) |
| Numbers, and place, put, add, some, around, here and the like | Nothing |
| Any other | A term: each must match the tag's last path part, a whole part of its path or any of it, best in that order; a plural matches its singular |

Hits rank by their terms, then objects (bipeds, weapons, vehicles,
scenery, equipment, machines) above models, bitmaps and sounds, then a
tag the open level can place, then the shorter path. Each hit is
`{tag, group, path, name, game, maps, map_count, here, palette,
placeable, availability, reason, provenance, score}`:
`tag` is `tag:<group>:<path>`, what `place.scatter`'s `item.tag`,
`drop.apply` and `doc.open` take; `here` says the open level holds it;
`palette` is `{block, index}`, the palette entry that places it
(`App::palette_slot`), or null when no palette lists it; `placeable` says
the open level can place it: a palette lists it, or takes its kind and
gets the entry with the placement. The `placeable` param keeps only those
hits. `limit` defaults to 10, at
most 50. A source that cannot be read (no tags tree) is a line in
`problems`, not a refusal. A query naming Halo 1 or Halo 3 reads only
the open level's tags and the converted stores, not the Halo 2 manifests
or mounted maps, so their problems are not listed.

A converted level is in `maps` as the game and stem (`halo3_guardian`),
and `provenance` lists the converted levels holding the tag as `{game,
map, source, variant, converter}`. `availability` and its `reason` say
whether the tag can be used:

| `availability` | Means |
|---|---|
| `in_scenario` | The open level holds it |
| `available` | An extracted Halo 2 map holds it as main content; `tag.take`'s preflight counts what it brings |
| `check_required` | A converted level holds it cleanly; `tag.take`'s preflight checks it against the map, and its write takes it ([Taking from a converted map](#taking-from-a-converted-map)) |
| `blocked` | The reason: the converter's named error or refusal for that level, a level with no entry, only variants in the extracted maps, or not in the extracted tree |

The window's pickers read the same list (`App::cross_search`). Tests:
`api::tag_search::tests`, `app::cross_game::tests`.

## Taking from a converted map

`tag.take {tag, from?, maps?, preflight?, label?}` takes a `halo1\` or
`halo3\` tag from the converted level that holds it as it takes any tag:
the same preview, the same write, one patch
([tag-workspace.md](../../../tools/workspace/tag-workspace.md#taking-from-a-converted-level)).
`from` is the level's map name (`halo3_guardian`) or its stem
(`guardian`); with none, a Halo 2 map that holds the tag as main content,
else the converted level that holds it cleanly. The patch's `from` is the
map name. The reply is the take's preview with `donor`: `{game, map,
map_name, source, variant, converter, copy, sandbox, revision, label}`,
where `copy` is the variant the level reads (null for the main file) and
`label` is the patch's label unless `label` is given.

The closure is the level's own copies over the tags each destination
holds. Each of these blocks the write, named: a conversion error or
refusal of the tag, or of a tag the closure adds (the store's
`errors.txt`), a converted key the destination holds at another copy, and
a variant file that is not there. A Halo 2 tag the destination keeps where
the level reads its own variant, and a level converted for another
sandbox, are `notes` of the closure.

A converted level is never a destination: `maps` naming one lacks the
tag. A write after the converted store's revision moved is refused (count
again). `ok` says the take can be written, not that the tag behaves or
looks as in its game: check it on a game.

Code: `app/patch_store/bring.rs`, `app/cross_game.rs`
(`Converted::donors`, `clean_donor`, `closure_problems`, `Donation`),
`workspace::donor`. Tests: `api::tests::bring_tests`. The edit strip's
**Bring into** takes the same path.
