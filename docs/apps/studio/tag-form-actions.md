# Tag form actions and tests

Status: Built.
Code: `crates/apps/studio/src/fields/form.rs`, `crates/apps/studio/src/app/tag_api.rs`.
Switch: none.

[The form](editor-tags.md#the-form) and the agent API share the open lists
and the selected element of each list. The inspector uses the same commands.

## Lists and navigation

An open list shows the fields of its element, lists and all, indented under
it. A command that cannot run is off and says why on hover (`form::buttons`
over `TagDoc::block_refusal`). Which bars are open and the element each
shows is `form::Shown`, by tag and list path (`parts[0].bones`), kept in
`App::tag_fields` for the session, so the window and `tag.form` drive the
same state. A field named by the navigation opens the bars over it on its
element.

**The first edit brings a disc tag into the project.** Each edit adds an undo
step and an edit line without asking for confirmation (`app/edit_target.rs`).
`tag.form` reports `TagDoc::in_project` as `in_project`, and the head's scope
chip and the Changes tab show the edits. Undoing to the disc's bytes
removes the tag and its edit lines from the project.

The inspector uses the same list line, stepper and commands, with
**More → Show bytes** and no strip. Embedded tool panels
(`fields::panel`) draw lists in rows.

A list (block) row reads `Parts    2 items` (`2 items, room for 4`) with
**Add**. An empty one is that one line and does not open. A list of one
element shows its fields directly.

A longer one shows a row per element,
`1  scope` (`fields::row::element_text`), titled by the block's `title=`
field, else by its first named name or tag reference, else the index
alone (`fields::row::element_title`). One element is open at a time,
below its row. The rows are clipped. Past 12 elements a filter box
narrows them by their words (`fields::row::matching`).

When the list scrolls past its head with rows still in view, the filter
stays pinned above the rows with a rule under it (`fields::Cx::filter`).

Each element uses a single line so the clipper keeps one row height.
Duplicate, Remove and **Show bytes** sit at its end while the title
keeps 120 pt or its own width (`fields::element_title_room`).
Otherwise the commands sit behind **More**.

The list line's commands wrap at the row's edge. Add, Duplicate and Remove are
disabled with the reason as tooltip.

**Open alone** (the form's, on the open map) navigates to the element (`NavAction::Go` with `element`,
kept in `NavLocation::element`, so Back returns to it): the panel shows
it as the whole element (`fields::panel`'s `path`) under breadcrumbs,
the tag then each list step (`Parts 1  scope`, `fields::row::breadcrumbs`),
each a button back.
`tag.view path` shows one element alone.

## Lists of entries

A row of a long list is its number, its name and the two facts that tell
it from the others (`12  sniper  Magazine 1  Automatic`):
`app/tag_rows.rs`, `tag.elements` over the API.

| Part | Rule |
|---|---|
| Name | the element's name field, string ID, reference or palette name, else its type |
| Which facts | up to four fields of the list, chosen from 48 entries spread over it: choices before switches, then names and references, then numbers, by how many entries they say something of and how much they vary. A field with one value everywhere is left out |
| A row's facts | the first two of those that say something of the entry: a choice of `none`, no switches on, no tag, or -1 says nothing, nor does one that repeats the name |
| Kept | the choice stays while the list keeps its shape, so an edited value does not change which facts are shown |
| Search | every word in the index, the name or the facts; it stops when the page is full |
| Page | reads its own rows only |

One command changes one entry or many, as one undo step
(`app/tag_structure.rs`): insert blank ones, delete, duplicate (the copies
go together after the last one picked), move (together, in the list's
order) and paste. Copied entries paste into any list of the same element,
in the tag or in another, and start with empty nested lists and data. The
clip says which map, tag and list it is from. Entries that name tags or
string IDs are refused in another map, where those numbers mean other
things: copy their fields instead.

A list that is full grows into new room when growing is on. Until the map
is saved and opened again, a list inside an entry in grown room does not
grow, and a full list does not grow while a list inside one of its entries
has grown; each is refused with the reason. A duplicate of an entry with
nested lists therefore needs room in the list as it is.

## Numbers that point at entries

Some fields hold the number of an entry of another list: a trigger's
barrel, a barrel's magazine, a node's parent. Every list command, the
clipboard's included, renumbers them in its own undo step and says how
many. One that named a deleted entry becomes -1, where the field can hold
it.

| Which fields | Where |
|---|---|
| a definition note says `index into <list>` | the nearest element that holds a list of that name (`tag_structure::indexes`) |
| a known link with no such note | `app/index_links.rs`: the group, the field, the list, and the field beside it that says the number is another tag's (an animation's `graph_index`) |

A number that is negative or past the list stays as it is. A copy of an
entry keeps naming what the original names. An entry pasted from another
tag keeps its numbers, and the paste says how many to check.

## Agent API

`app/tag_api.rs` is the same editor as plain functions, for scripts and
the agent API: `read_tag(doc, tag)` (the fields as JSON by name),
`resolve(doc, tag, "parts[1].speed")`, `set_field(doc, tag, path, json)`
and `block(doc, tag, path, BlockOp)` build the `TagAction` to dispatch,
`find_tag(doc, "weap:objects\\...")`.

| Form action | Method |
|---|---|
| Add, Duplicate, Delete | `tag.block.add`, `tag.block.duplicate`, `tag.block.remove` |
| Insert before, Insert after | `tag.block.insert {tag, path, index, count?}` (`index + 1` for after) |
| Delete all | `tag.block.clear {tag, path}` |
| Delete or duplicate a chunk | `tag.block.remove`, `tag.block.duplicate` with `{tag, path, indices}` or `{from, to}` |
| Move up, down, to first, to last; a dragged chip; a chunk | `tag.block.move {tag, path, from, to}`, or `indices` in place of `from` |
| Copy, Cut an element or a chunk | `clipboard.copy`, `clipboard.cut` with `what: element` (`path: parts[1]`) or `what: elements` (`path: parts`, `indices` or `from` and `to`) |
| Copy all | `clipboard.copy {what: field, path: parts}` |
| Paste before, after, over, at end | `clipboard.paste` with `to: element`, `after`, `over` (`path: parts[1]`) or `to: field` (`path: parts`) |
| Fold or open a bar, pick its element, read the bars and notes | `tag.form {tag, path?, open?, close?, all?, element?}` |
| A reference row's actions, including Clear | `tag.reference {tag, path, clear?}` |
| **Choose tag...** on a reference | `tag.choices` lists the dialog, `tag.set` picks |
| **Import...** on a reference | `tag.import {path, tag}` |
| Open alone | `tag.view {path}` |

## Tag editor tests

Tests: `tags::registry::tests` (every schema group's fields tile every
byte of every element at every depth with the schema's fields at their
offsets; the definitions merge with no conflict; named definition fields
sit at their offsets; an invented group), `tests/tag_registry.rs`
(opt-in, `H2_DISC`: every tag of every disc map walks through the
registry with its blocks inside the metadata),
`scenario_edit::tests::other_tags_patches_save_with_the_scenario_s`,
`scenario_edit::tests::another_tags_grown_block_is_appended_and_repointed`,
`scenario_edit::tests::new_string_ids_save_with_the_patches_that_use_them`,
`editor_core::tag_bundle::tests` (the JSON format, base64, refusals of
another format or version, file names), `app::tag_tree::tests` (search,
groups, the path tree), `app::kinds::tests` (one unique word per known
group, lower-case code for an unnamed one), `ui::library::tests` and
`ui::sidebar_tags::tests` (mixed-case groups folded together, search by
code, word and extension), `headless::tag_types_shots` (both Type views),
`map::tests::added_string_ids_follow_the_maps_own`,
`app::tag_tests` (listing and refusals, a field edit saved byte-exactly
then undone, drag merging, blocks within capacity, a full block grown
and saved appended, a new string ID added, saved and undone; opt-in
`disc_a_retail_tag_field_saves_byte_exactly`; tag bundles: a round
trip through a file as one undo step, references by name, a missing
reference rolled back, missing tags refused or skipped, a stale layout
refused, growth only when allowed, exports kept out of Git; a shared
cache browsed and edited beside the open map, undone, kept when left
and selected from Maps; resources and lookups),
`api::tests::edit_target_tests::a_browsed_maps_edit_is_pending_then_saved_over_it_and_the_disc_is_kept`,
`api::tests::tags_browse_a_shared_cache_and_round_trip_through_a_bundle`,
`fields::row::tests` (labels, type words, read-only sentences, paths, a
changed row's file value, chips only with a game, the Unnamed fields
group's order, summary and open rules; choice, switches and reference
summaries), `fields::tests` (Show as keys and the settings' ini section),
`fields::picker::tests` (named values and search, every bit, typed
numbers, a 5,000-tag invented map listed with no cap),
`app::tag_doc::form_tests` (Insert at an index, at the count and past
it, in a grown block; Delete all keeping the block's room; the first
edit bringing a tag into the project and an undo taking it out),
`fields::hierarchy::tests` (the scope line's words, which element's
rail takes the accent), `fields::form::tests` (folded on the first element at first, Collapse
all under one element, the element shown after each command, a bar's
commands on a full and an empty list, a section's note),
`fields::reference::tests` (the actions on a set, an empty and a
missing reference; Clear as one undo step that keeps the kind),
`api::tests::tag_form_tests` (`tag.block.insert`, `tag.block.clear`,
`tag.block.move`, a chunk's `tag.block.remove`, `tag.reference` and
`tag.form`), `api::tests::interact_tests` (a chunk copied, cut, pasted
over and after), `headless::tests::block_toolbar_copies_reorders_and_pastes_into_an_empty_list`
(the strip, **More**'s menu and an empty list's **Paste**),
`headless::tests::a_list_opens_one_element_and_shows_it_alone` (a bar
opened, the drop-down's pick, Open alone and Back),
`api::tests::tag_view_folds_unnamed_fields_and_opens_them_on_request`,
`api::tests::tag_choices_lists_the_pick_dialogs_choices`,
`headless::tests::the_pick_dialog_sets_choices_references_and_unnamed_bits`,
`headless::tests::the_unnamed_fields_group_folds_and_opens_on_focus_and_change`,
`headless::tests::the_tags_tool_edits_a_field_through_its_widgets`,
which clicks the tree and a flag through the test-engine hooks, and
`headless::tests::tag_rows_match_tag_fields_and_chips_need_a_game`
(the drawn rows equal `tag.data`, with no chip unpaired and the
list's chip with the fake game viewing).
