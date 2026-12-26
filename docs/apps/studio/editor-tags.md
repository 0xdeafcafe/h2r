# The editor for developers: tags

Status: Built.
Switch: none.

The Tags tool: field names, the field registry, the document, bundles, and the windows and panel. The index is [editor.md](editor.md).

## Tags

Every field of any tag of the open map (a disc map, a package, a
converted Halo 1 map), labelled, with a widget per type. Edits save with
the map. **Save** and **Export map...** write them
through the same lossless `MapEditor` path as the scenario's. Any other map of
the source (the shared caches among them) can be browsed and edited the
same way, its edits saved as patches over it and never into its file, and
tags go out to and come back from tag bundles (below).

### Field names

The editor reads names and `doc="..."` descriptions from the checked-in tag
definitions. Hold the pointer over a field to see its description, offset and evidence. The
detail row shows the same description, and `tag.data` exposes it to
scripts.

Offset labels identify fields whose purpose is still unknown. See [the field-name research note](../../tools/workspace/notes/tag-field-names.md).

### The field registry

`tags::registry` (`crates/formats/tags/src/registry.rs`) gives every group's root
and block elements as fields tiling every byte, merged from:

- the **schema** (`tags::schema`, `schema/layouts.txt`, inferred from
  retail data): every group's structure (element sizes, blocks, data
  references, tag references, datums, string IDs, raw pointers), no names;
- the **definitions** (`tags::defs`, `defs/*.txt`): typed, named fields
  for groups used by the editor and converters, with their evidence.

A `char[n]` definition gives the registry one text field of exactly
`n` bytes. A `u8[n]` field holds numbers, even when its bytes happen to
spell a word. The registry also keeps the original indices of named
enum values and flag bits across gaps in a definition.

A definition's field is used where its size matches the schema's
element; its name counts as a name unless it is only its type and offset
(`string_1c`). A schema field no definition covers keeps the schema's
type, labelled by type and offset (`tagref +0x3c`). Every byte nothing
describes becomes an unnamed span labelled by its offset (`+0x14`), in
words where the alignment allows; the panel shows it as its value
suggests (a float, an integer, hex) and its context menu switches. Float
arrays get a hint from their name and note: colours (`colour`/`color`,
3 floats), angles (`angle`, `field_of_view`, `_yaw`, `_pitch`, or
"radians" in the note; shown in degrees), bounds (`bounds`, `_range`, 2
floats).

The opt-in test in `crates/formats/tag-repo-build/tests/tag_defs.rs` decodes disc
tags and reports byte coverage. `coverage_counts_every_byte_once` in
`crates/formats/tags/src/registry/tests.rs` reports named, typed,
padding and unknown bytes for the built-in layouts. The editor reads
each field label directly from those layouts.

### The document

`app/tag_doc.rs` (`TagDoc`) holds the open map's tags, ordinary metadata
and BSP regions. `App::sync_tags` loads them when the tool first opens
for a map revision. The BSP buffers use file offsets as keys because
their virtual addresses can overlap.

Three layers, each the one below with changes on top:

```
 Draft   what the tabs show: the overlay of unsaved writes, with undo
   │      (`TagDoc` overlay, undo steps, element origins)
 Saved   the disc with the patches the enabled local packages apply on
   │      the map, folded in on open (`App::apply_saved_baseline`,
   │      `TagDoc::fold_base`); never undo steps
 Disc    the map as shipped (`Loaded::disc` keeps the bytes Saved covers)
```

The overlay and undo stack track each write by region and address. Writes
from a drag merge by key within the region until `TagAction::Seal`. Undo
and redo in the Tags tool step through tag edits.

| Step | What happens |
| --- | --- |
| Open | The disc loads; each enabled local package's patches that its build receipt applies on the map (load order, then the write target) are applied and folded into Saved. The map is not dirty for them. |
| Write, undo, redo | The draft changes. The draft's lines (`app/edit_lines.rs`) go to the recovery file `<data>/drafts/<map>.yaml`, in a patch's line format, with the checkpoints and the lines for every map named in comments. The session's changed runs (`Session::set_tag_patches`, `set_bsp_patches`) are against the disc, so map files and packages include Saved and the draft. |
| Next open after a run that did not end | The recovery file is set aside under `<data>/drafts/recovered/`; `App::restore_draft` applies its lines as the draft, `App::discard_draft` drops it. |
| Save (`App::save_tags`) | The draft's lines are filed in the write target, else `scratch` (`workspace::patch_layers::file_layers`): each tag's `block` lines as one new patch, each `set` line for every map or for this one alone, as its edit was made ([Everywhere, or one level](#everywhere-or-one-level)). A field back at the disc's value comes out of the package unless another package gives it. Save reads the package's build receipt for the map: lines it applies are Saved (`TagDoc::settle_tag`); one it skips, that is off or misses the map, or whose write failed is named with why and stays in the draft; a change no line says needs Export map. |
| Choosing another package | Moves nothing: the next Save files the whole draft there. |

What a line says (`app/edit_lines.rs`, the draft against Saved; the format
is [tag-workspace.md](../../tools/workspace/tag-workspace.md), "Edits are
data"):

| Change | Line |
| --- | --- |
| A named field | `set <path>` with the value `tag.read` shows; `from` the disc's value where the path reaches the same element on the disc |
| A flag with no name | `set` of the flag list, the bit as `bit<N>` |
| Bytes no field names (`+0x<offset>`, and `unknown` fields) | `set <element>.+0x<offset>`, hex |
| A data reference's payload (a curve) | `set <field>#data`, hex at any length; `from` the disc payload's SHA-256 |
| A list's elements removed, added, moved | `block` lines in that order (`remove index`, `add`, `move index to`), from the element origins (`TagDoc::origins_at`); a new element's fields are `set` lines |
| A raw pointer, a word, a BSP descriptor, bytes no walk reaches | none: **Needs export** |

Every change has an address (`app/field_addr.rs`, `FieldAddr`: tag, path,
region, bytes). A path names a field by its sections (`object.flags`,
`item.flags`), `+0x<offset>` where the definition has no name or two
fields share one, and `#data` for a payload. The Changes account
(`App::tag_records`, `app/tag_changes.rs`) gives each change its Disc,
Saved and Draft values, its state (unsaved, saved, skipped, needs export,
off, failed), the package and patch that hold it, and its owners; the
write chip's count is `Counts::not_clean`. `tag.changes` answers the same
records.

**Owners** (`TagDoc::owners`): the tag, and every other tag whose own
bytes hold some of the edited bytes (a block or data the map stores once
for two tags). The first write into another tag's bytes is refused,
naming it; **Edit both** (`TagDoc::allow_shared`, `tag.set` with
`shared: "both"`) answers for the tab, and the write is then both tags'
change. A write through a tag's fields into bytes no tag's payload holds
(a list stored past its index entry's size) is that tag's change
(`TagDoc::is_changed`).

**Checkpoints** (`app/tag_checkpoint.rs`): a named copy of a tag's draft
(its bytes that differ from Saved and its lists' origins,
`TagDoc::snapshot`). **Restore** is one undo step (`TagDoc::restore`).
They last while the map is open.

**Copy changes** (`App::copy_changes`, `tag.copy_changes`) writes a tag's
saved patches from one package to another and verifies them in its
receipt; the first keeps them.

What can be written, and what not (the reason shows in the panel and as
the refusal's text):

| What | Why |
| --- | --- |
| Fields of any tag in the ordinary metadata whose group has a layout | Editable: fixed-length patches in place. |
| Counts, addresses, raw pointers and sizes, BSP descriptors | Shown only: changing them by hand corrupts the map. Blocks change through add / remove / duplicate / move. |
| The scenario tag | The field panel shows the source values through `scnr.txt`. The Scenario tool owns edits. Placement and palette blocks link to Scene. |
| A block or data that lies in another tag's own bytes (the map stores it once for two tags, such as two shaders' parameters) | Refused, naming the other tag, until the tab answers **Edit both**: the write is then both tags' change in the dirty marks, the Changes account and the package, and reaches both tags in the game. |
| Tags in a structure BSP region (`sbsp`, `ltmp`) | Editable in place through their layouts. Child block addresses resolve in the same region. The tree row identifies the BSP. |
| Tags with no data in the map (shared-map tags) | Nothing to show here; the tree names the shared cache that has their data (`[in shared]`), and **Show it in ...** browses it there. |
| Tags of a browsed map | Editable as the open map's are: a draft of its own, saved as patches over that map ([Browsing other maps](#browsing-other-maps-and-where-tags-live)). Its physics shapes, sky, variants, mouth curves and bundle imports are the open level's tools and refuse it, saying so. |
| A group with no layout, a tag shorter than its layout | Read-only (hex only without a layout). |
| String IDs | Any string the map's string table has, picked from a searched list, or new text added on **Add as new string ID** ([string-ids.md](string-ids.md)). |
| Data references | Their bytes, in place (same length) or resized (a curve), up to 4 KiB shown and edited. |

**Blocks** (`BlockOp`, each one undo step; a move is `TagDoc::move_element`):

| Command | What it does |
|---|---|
| `Add` | appends a blank element (zero, null references) |
| `Insert(i)` | puts a blank element at index `i`; the element there and the later ones move up one, and `i` equal to the count appends |
| `Duplicate(i)` | inserts a copy of element `i` after it |
| `Remove(i)` | removes element `i`; later elements move down (the last slot keeps its bytes, dead until re-added) |
| `Clear` | removes every element: the count goes to zero, the slots keep their bytes and the block keeps its room |
| move `from` → `to` | element `from` takes slot `to`; the ones between shift one; each element keeps its origin |

Within the elements it had in the source (and while it still points where it
did) a block changes in place. BSP blocks use their source capacity. Blocks in
ordinary metadata grow past that capacity while **Edit > Allow growing full
blocks** is on (the session's switch, shared with the Scenario tool; off by
default because the engine's headroom for more tag memory is not established,
[scenario-editor.md](../../tools/scenario-edit/scenario-editor.md) §6).

A grown block's elements are copied, with the new one, to room past the end of
the metadata (provisional addresses only the document uses, with room for
twice the elements so the next adds fit there) and its pair points there; undo
points it back. On save each grown block is appended to the metadata through
`MapEditor::append_metadata` and its `(count, address)` pair patched to the
real address (`scenario_edit::TagGrown`, `Changes::tag_grown`); the old
elements stay as dead bytes, and the elements' own child blocks keep pointing
where they did.

A block written whole with the blocks inside it, at any depth, is a
`scenario_edit::TreeGrown` (`Session::set_tag_trees`): the save puts the copy
at the end of the metadata and adds its address to each nested pair. One pair
is written by a tree or by a grown block, never by both: each set refuses a
pair the other holds, and `Session::set_tag_blocks` replaces the two at once,
so a block can move between them.

A block inside grown elements does not grow until the map is saved and
reopened. Growth needs the metadata to end the file (as on retail maps) and
the engine's size limits to hold; the save refuses otherwise. An element with
nonempty child blocks or data is not duplicated: the copy would share them.
Elsewhere in the map, indices into a block are not updated when its elements
move.

**String IDs** are picked from a searched list or added as new text on
**Add as new string ID**, then saved into the map's string tables: see
[string-ids.md](string-ids.md).

### Everywhere, or one level

A tag belongs to every map that uses it, and a map can have a value of its
own over the one every map has (`app/level_values.rs`):

```
 7.5   only on coagulation     set line, maps [coagulation]
 7.0   everywhere else         set line, maps all
 6.0   the disc                (each map's own)
```

| What | How |
| --- | --- |
| The reach in force | `App::reach_in_force`: the last choice for the map (`App::set_reach`), else the bench's maps. It is for the edits that follow, never for those already made. |
| An unsaved edit's reach | Noted by the bytes the edit wrote (`ReachNotes`), so an undo and a redo need nothing. The recovery file names the lines for every map in comments. |
| A field with a value of the level's own | An edit changes that value, whatever the header says; `App::level_move` moves it. |
| An entry of a list the level alone changes | Always the level's: its number there is not its number elsewhere, so what it is everywhere cannot be told, and the reason says so. |
| Reading both | `App::field_values`: here, everywhere, the disc, whose value it is. `App::level_values` lists every one of the level's own; `LevelIndex` keeps what the packages give, by layer, until one changes. |
| Taking the level's away | `App::level_clear`: an edit back to the value everywhere, one undo step. |
| Moving one | `App::level_move`: an unsaved value is filed in the other layer at Save; a saved one moves in its package at once, a change its history takes back. |

Save writes each value to its own layer (`workspace::patch_layers`): the
other layer's line is never changed for it. A level's line sits after the
one for every map, and goes when it says what the map has without it. A
value for everywhere goes before the lines other maps have of their own,
and a patch that names several maps comes apart when one of them moves a
value out of it. `tag.save` with `reach` files them all for every map, or for
this one alone, instead.

Tests: `api/tests/level_values_tests.rs`, `app/level_values.rs` and
`crates/tools/workspace/src/patch_layers.rs`.

### Browsing other maps and where tags live

A retail map holds the metadata of every tag it uses; a tag whose data
is all in a shared cache has an index entry and no data. Its raw data
(bitmap pixels, geometry, sound) is reached by raw pointers whose top two
bits name the file: the map itself, `mainmenu`, `shared` or
`single_player_shared` (`assets::ResourceFile`).

The inspector shows one document at a time: the open map's (the session's,
editable) or a **browsed** map's (`app/tag_browse.rs`). Browsing opens
another map of the source (`MapSource::open_map`) into a `TagDoc` of its
own, so the open map's edits and undo are untouched; picking the open map
again leaves it. A browsed map is edited as the open map is (`TagsOf`,
`app/edit_target.rs`): the same three layers, its Saved being what the
enabled packages give that map, folded in as it is browsed
(`App::fold_saved`); its own draft and undo; the Changes account, the
write chip (**<map> only**) and `tag.changes` read it. **Save**
(`App::save_browsed`) files its draft in the edit target (else
`scratch`) through `App::save_tags`, each new patch scoped to that map
alone, and the build receipt for that map settles what it applies; the
map file and its Disc values are never written. A browse left with
unsaved edits is kept aside whole (`App::keep_browse`) until Save files
it, the next browse of its map shows it again, or Discard drops it; the
unsaved-edits list counts it as the Tags tool's row (**Tags · shared**),
for Quit and for leaving the map.
`shared` and `single_player_shared` are not levels: picking one in
**Maps** browses it in the Tags tool and leaves the open map as it is
(`App::select_map`). A map that fails to open as a level is browsed
instead. `App::shown_tags` supplies the inspected fields and resources.

Two marks say where a tag lives, both computed from the maps alone:

- **elsewhere**: for a tag with no data in the shown map, the first
  shared cache (`shared`, `single_player_shared`, `mainmenu`) that has
  the same group and name with data (`TagEntry::elsewhere`, set once per
  document by `App::mark_elsewhere`).
- **homes**: the tag's raw pointers counted by file
  (`shared_refs::Homes`, `TagDoc::homes`), cached until the document's
  shape changes (`TagDoc::shape_rev`: load, block changes, undo, redo).

`app/tag_tree.rs` builds the open scenario's tree from its structure
BSPs and lightmaps, skies, object palettes, globals and other references.
Palette counts and scenario-owned reference fields use the current
placements. The reference walker follows layout fields, reads BSP-region
payloads, and scans aligned group and datum pairs for unlabelled tags.

The reachability walk starts from the scenario and globals. The tree
shows an incomplete walk in place of the unreachable list.

**Disc** lists tags across the mounted maps, including shared caches.
The map picker limits the catalogue. Selecting a result inspects its
map.

Each row shows the tag's leaf name, its group chip and its map.
For a missing path, Studio reads the tag's name or string ID and falls
back to its type. The tag sheet's path row holds the full path, and its
**Links** section the references.
The naming rules live in `app/tag_api/names.rs`.

| Find a tag | Use |
| --- | --- |
| Browse a collection | Choose **Folders**, **Kind**, **Level / map** or **Used by**. Folders follow the tag paths. |
| Narrow the list | Type part of a name, path or group. `blstr group:weap in:example` matches the blaster in the example map. **AND** requires every word. **OR** accepts any word. Both apply the filters. |
| Return to a tag | **Tag > Add favourite** on the tag sheet saves a bookmark. Open **Favourites** or **Recent** in the tree. Studio stores bookmarks for the source under the data root in `studio/tag-bookmarks.json`. |
| Jump from another tool | Cmd+P (Ctrl+P on other platforms) opens the command bar in **Quick open** mode. Prefix a query with `#` to see only tags. Names, paths and filters use the same fuzzy search. |
| Find a field value | Enter a value in the same box and choose **Find values**. Studio searches decoded fields and nested list elements in the background, including unsaved tag edits. A result opens its map, tag and field. A reference hit also opens its target. Narrow searches that reach the 200-hit limit. |
| Follow a reference | The tag sheet's **Links** lists **Uses** and **Used by**, each row with the field it goes through. Open a target or its referring tag. A typed incoming link also focuses the source field. |
| Check for unused tags | Expand **Unreferenced tags**. The scan looks for incoming references from other tags in the same map and identifies maps with an incomplete walk. |

The socket exposes the same destinations. `disc.search` accepts `query`,
`any`, `grouping` and `limit`. Its `tags` are ranked, and `groups`
arranges the returned page.

Pass a result's numeric `tag` and `map` to
`disc.open`. For a hit from `disc.values`, also pass its `field`.
`disc.references`, `disc.unreferenced`, `disc.favourite` and `disc.saved`
serve the reference and bookmark views.

`tag.list` lists only the
inspected map. See `app/disc_search.rs`, `app/disc_values.rs` and
`api/disc.rs`.

The inspector lists a tag's **data and resources** (`tag_api::resources`):
every data reference (path, size, address) and raw pointer (path, file,
offset, size). A bitmap previews its first image, decoded from the map
and the shared caches as stored in the source (`App::tag_picture`; field
edits not reflected); `App::tag_media` lists a bitmap's images or a
sound's pitch ranges, permutations and chunks.

### Tag bundles

A tag bundle (`.h2tag`, `editor_core::tag_bundle`) is one or more tags
written as a self-describing JSON file:

```
{ "format": "h2recomp.tag-bundle", "version": 1,
  "origin": { "map": "ascension", "build": "<map header build string>" },
  "tags":  [ { "group": "weap", "name": "objects\\...", "layout": "<fingerprint>",
               "root": { "bytes": "<base64>", "fixups": [ ... ] },
               "fields": { ... } } ],
  "blobs": [ { "file": "shared", "offset": 1234, "bytes": "<base64>" } ] }
```

- `root` is the tag's root element: its bytes and **fixups**, each at a
  byte offset of the element: `tag` (a reference, by `group:name`, or
  null), `string_id` (by its text), `block` (its elements, each an
  element in turn), `data` (the bytes it points at) and `raw` (a raw
  pointer: file, offset, size, and the index of its blob if copied).
  Addresses, indices into the map and string table indices are never
  carried.
- `layout` is a hash of the group's registry layout (sizes and structural
  fields, `tag_bundle::fingerprint`); an import into a build whose layout
  differs is refused.
- `fields` is the tag read by name (`tag_api::read_tag`), for reading
  only; import ignores it.
- `blobs` holds raw resources copied with **resources** on (up to 256
  MiB a bundle).

`app/tag_bundle.rs` writes and applies bundles over a `TagDoc`.
**Export** walks the tag's layout into fixups; with **dependencies** it
also writes every tag it references, and theirs (up to 256 tags; tags
with no data or no layout are named in `left_out`). Bundles hold bytes
from the disc, so they are user output: the editor refuses a path inside
a Git checkout, and an agent export with no path goes to
`<data>/tag-bundles/<group>-<name>.h2tag` (the name's separators as
dots: `weap-objects.weapons.rifle.h2tag`).

**Import** replaces tags of the open map, each with the bundle's tag of
the same group and name (or, for a bundle of one tag, a chosen tag of
the same group). `MapEditor` patches and appends metadata but does not
add tags, so a tag the map lacks refuses the import (or is skipped, with
`skip_missing`). Everything is checked before anything is written, and a
failure part way rolls the document back; a whole import is one undo
step (`TagDoc::squash`) and saves with the map like any edit.

| Part | On import |
| --- | --- |
| Element bytes | Written over the tag, except the fields shown only (counts, addresses, raw pointers and sizes, BSP descriptors), which follow the rules below. |
| Blocks | Resized to the bundle's count first (removed from the end, added blank), growing only while growing full blocks is allowed; then each element applied. |
| Tag references, datums | Resolved by `group:name` in the map, and checked against the field's groups; a name the map lacks refuses the import. One with no name in the bundle (none, or an ID the bundle's map could not name) is copied into the same map and set to none in another (listed in `nulled`). |
| String IDs | Resolved by text; text the map's table lacks is added as a new string ID. One with no text keeps the map's value in another map. |
| Data | Written in place when the length matches; another length is refused. |
| Raw pointers | Carried when they point into a shared cache and the build matches, or into the map itself and it is the same map; otherwise the map's own pointer and size stay (counted in `raw_kept`). Blobs are not written into maps. |
| `snd!`, `ugh!` | Imported only into the map they came from: they index the map's sound gestalt. |

### The side inspector

Beside the World, the side panel's Inspector edits the tags of the
selection in place (`ui/inspector.rs` `tags`): a placement's **Referenced
tag** chain, or a tag selected there. Its fields are the Tags page's
panel (`fields::panel_with_marks`, `PanelRoot::Inspector`) over the same
document, `App::tags`, so both views show one draft.

| Part | Rule |
|---|---|
| Edit | `Action::InspectorTag` runs as the Tags page's `Action::Tag` does (`App::run_map_tag`): one draft, one undo stack per tag (`Doc::Tag`, the row's Undo and Redo), one Save |
| Live | Each write reaches the paired game as it is made, by the same diff of the document (`play/edits.rs` `refresh_pending`) |
| Focus | No edit changes the page, the tab, the focus or the selection. A reference followed goes along the inspector's trail, with Back to the field |
| Shared data | A write into bytes another tag holds asks here: **Edit both** or **Cancel** (`App::shared_ask`, `App::answer_shared`), as on the tag's page |
| Refused | Any other refusal (scenario-owned bytes, a layout too short, a read-only tag) is said under the chain, whole (`App::tag_refusal`); the next edit made clears it. A raw Halo 1 map's Inspector says **read only** in its own head (`ui.rs` `halo1_inspector`) |
| World pick | A click in the World on a cluster, instance, water, light, flare or decal selects its tag here, under a **Picked in the World** head ([world-pick.md](world-pick.md)) |
| Open in Tags | The one way to the full page: the tag's tab through `App::go` (`tag:<group>:<path>`), the World kept beside it ([frame.md](frame.md#docking)) |

### The side

The tag library is a sidebar. In **Everything**, a click on a folder
expands or folds its branch. Click a tag to preview it in the editor,
or double-click to keep its tab. The fields and links belong to that tab.

The tree names every tag type from `app/kinds.rs` `GROUP_WORDS`
through `kinds::group_label`: one word per group, whatever case the stored
code arrived in, with the code as a faint caption on a View by Type folder
and a lower-case code for a group with no word ([The tag library sidebar](frame.md#the-tag-library-sidebar),
[Tag browser](frame-content.md#tag-browser)).

[`tags.side`](agent-api/agent-api-workspace.md) reads the selection
(`app/tags_side.rs` `TagsSide::view`) and recent levels.
Its `view` is `empty`, `folder` or `tag`. A folder selection lasts until
a tag is picked, the front tag changes or the caller clears the selection.
The API lists the folder's tags as `gallery` data, with direct children
first and the cached picture state for each tag.

**Levels.** `RecentLevels` keeps the last 12 levels opened, newest first and
once each, in `<data root>/studio/recent-levels.json`. `App::run_action`
records an `Action::OpenContent`, `SelectMap` or `SelectHalo1Map` (the
`SelectMap` an `OpenContent` makes is not a second one). A level is shown
through the Open level picker's own card (`level_catalog`: its title, line
and `picture` from the game's files), found by its source and map or else
by its map name; one whose source is gone is left out. **Open** and a
card's click dispatch the same action as the picker.

#### Empty and first-run states

The sidebar shows library setup and indexing messages in **Everything**
(`ui/library.rs`, `app/tags_side.rs`). **No tag library yet** offers
**Set up tag library**, which opens the setup form on Home.
With a level open, **This scenario**
can list the level's tags while the library builds.

Over and in place of a tag's form:

| State | Where | Says | Actions |
|---|---|---|---|
| Read only | a blue band over the form | the whole reason, never cut (`ui/tags.rs` `access_band`) | **Editable tags beside it** when the layout is the reason |
| No layout for the group | the form | **Studio has no field names for this tag** · Bytes shows it raw. A structure BSP keeps its own dump | **Open Bytes** |
| Lost tag | a Tag data or Bytes tab whose tag the open map does not hold | **This tag is not in ascension** · Its map was closed, or it was never in this one. (`ui/frame.rs` `lost_tag`) | **Close tab** · **Find by name**, the command bar on its name |

#### Previews

A preview in a well (the stacked sheet, the aside) says under the picture
what it draws and what it does not (`tag_preview::coverage`): a bitmap its
first image at the top mip, a model its default variant, no shader
animation. A preview that cannot draw shows **No preview** and the reason
as a sentence inside the well, never an empty box (`tag_preview::no_preview`);
a shader's failed render is a Failed band with the reason where the picture
goes, and its textures, colours and vectors stay under it
(`fields/shader.rs` `preview`). A count of what draws the tag names its
scope (`tag_preview::drawn_by`: **Drawn by 3 objects in ascension**), so
it is not read as a count of placements or references. While the draft
holds a list grown since the last save, which the edited map cannot place
yet, a Stale band **Behind the draft** stands over the picture
(`tag_preview::behind_draft`); every other edit is drawn at once.

### The windows and the panel

`ui/tags.rs` draws the selected tag's fields, Export and Import, and the
Bench's Bytes lens (`tags::hex`), which follows the selected row. `ui/disc.rs`
reads the map's reference graph for the sheet's **Links** (**Uses** and
**Used by**, each with its field). There is
no panel of tags by type: browsing by type is the Library's Type filter
([frame.md](frame.md), "Content").
A click on a row's label (or any of its widgets)
selects it (`fields::PanelState::selected`). The window has three folding
headers. **Field details** gives the label, description, type and unit,
the value in the file with **Reset to file value** when it differs, when
a change takes effect and why the field is read-only; under **Developer
details** it gives the path for `tag.set`, the offset, address, bytes and
evidence text. The bytes themselves are a structured hex editor: the
field tree, the grid tinted by field and the inspector of typed values,
sharing the selected row with Tag data ([bytes-lens.md](bytes-lens.md));
**Field details** and **Data and resources** (the tag's data and
resources, with a bitmap preview) fold below the inspector. `tag.bytes`
and `tag.reset` are the window's bytes and its reset
(`byte_map::bytes_json`, `tag_api::reset`).

The file value, **Reset to file value** and the changed mark compare a
field with its own element's value in the file. `TagDoc` keeps where
each element of a list changed by an insert, a removal, a copy or a grow
lay in the file (`TagDoc::element_origin`), and each step's undo and
redo put that back, so an element that moved to another slot keeps its
own file value. A new element has none: its fields show as changed and
Reset is off with the reason.

The fields' header (`tags::header_top`; `tag.view` returns its lines)
is the kind and name (`Weapon  blaster`: the group's `title=`, else its
code), the tag's path with the unsaved count (`objects\test\blaster ·
1 unsaved change`: in the window the tag's Changes count, `tags::changes::unsaved`; `tag.view` counts the changed fields, `fields::row::unsaved`), notes for a browsed map, a BSP and a shared map, how a
change reaches the game for a tag edited here (`tags::link_lines`: `Changes
are saved with the map.`; viewing, `Changes wait in Pending until you
turn Edit on.`; with Edit on, `Changes are sent as you make them.` and
what an unmarked field means), and why the tag is read-only. The datum,
address, size and the layout's coverage are the tooltip of the size on
the sheet's path row. Section rules read the embedded struct's `title=`
(`fields::row::section_title`).

`fields.rs` is the field panel, reusable by any tool:
`fields::panel(ui, &app.tags, tag, path, &mut PanelState, &mut actions)`
draws the element at `path` (per step, a block field's offset and the
element index; empty is the root) and pushes `Action::Tag` commands.

The panel draws the rows of `fields::rows` (`fields/row.rs`), which makes
no UI calls; `tag.data` returns the same rows
([tag-editing.md](tag-editing.md), "One row model"). A change bar leads
the row. The label uses the definition's `label=` or the name in words,
with acronyms such as LOD, HUD and FOV in capitals.

An unnamed label gives the type and offset, such as `Value at +0x14`.
The [row cursor](tag-editing.md#keys) shows help under the toolbar. The well holds the value
and any unit (`wu` for world units or `°` for angles). A connected game
can add a live chip at the right.

A changed field's chip is its state in the game instead
(`fields::row::Sending`): `Waiting` while viewing, `Not sent` with a
refusal or a mismatch (the reason in the tooltip), `Waiting for reload`,
else `Sent` with when the game reads it (`Sent · Not known`). The tooltip gives the type in words, the description, the
read-only reason, the effect sentence with a game connected, and the
evidence.

A read-only row always has a sentence: the tag's refusal,
`Edited in Scene.` for the scenario's placement lists, `Set by the
editor. Add or remove list items to change it.` for internal values
(`tag_doc::STRUCTURAL`). `PanelState::drawn` keeps what the last frame
drew, for tests.

An element's named rows come first. Its unnamed ones (`named == false`)
and its reserved ones (cache data the editor keeps as it is), in offset
order, sit in one folded **Unnamed fields (N)** row whose summary counts them by type
(`1 tag reference, 8 values`; `fields::row::summary`). Padding is not a
row: it holds nothing, and the Bytes tab shows it (`fields::row::split`). The group opens by
itself (`fields::row::opens`) when **Show unnamed fields** is on, when
nothing in the element has a name (under the line `No field of this kind
of tag has a name yet.`), on the focused field, and once when it holds a
changed field or a field with a mark, so it can be folded again.

An unnamed value has **Show as** (Decimal, Whole number, Hex), kept per
group, element path and offset (`fields::show_as_key`, `weap:parts+0x8`)
in `App::tag_fields`; without a choice it reads as its bits suggest
(`fields::guess`). **Show unnamed fields** sits over the rows in the
Tags tool. A field named by the navigation (`nav.go`, `tag.view`) is
focused in the Tags tool as in the inspector.

Numbers drag. A `char[n]` field edits one string, with a byte counter
while typing.

Up to four named options appear as segments and longer lists open beneath
the value. A choice with no named options opens a number box. Unknown
values stay intact until edited.

A switches field shows a checkbox grid. Grids with more than twelve
switches fold to a count and the active names. See
[Choices, switches and references](tag-fields.md#choices-switches-and-references)
for filtering, bulk edits and unnamed bits.

A reference well shows the name, type and an arrow to open the tag.
Click the name to pick another target or use **Clear** in the row menu.
The [tag hover card](frame.md#tag-hover-card) gives the full path and
the kinds the field takes. See `fields/reference.rs`.

| Action | What it does | Off when |
|---|---|---|
| **Choose tag...** | a click on the value, or More: opens the pick dialog with **No tag** and the tags of the allowed groups (including child groups), searched by group, path and kind name, scrolled to the field's tag, with **Recent** (the map's recently visited tags it takes) and the kinds as tabs when the field takes several ([Choices, switches and references](tag-fields.md#choices-switches-and-references)) | the row is read-only |
| **↗** | opens the tag it names in its tab, through the one resolver (`App::go` with `tag:<group>:<path>`), as any other link to it does; in the inspector, follows the reference along its trail with Back to the field; on a browsed map, shows it in place | it names no tag, or one the map lacks |
| **Import...** | replaces the tag it names with a bundle's (`Action::TagImport` with that tag as the target), one undo step. The Tags tool only | it names no tag, the tag it names is read-only, or no file dialog can open |
| **Clear** | the row menu clears the reference and keeps its kind in one undo step | the row is read-only, or it names no tag already |

An unavailable action says why on hover (`fields::reference::buttons`).
`tag.reference` returns the row and its actions, and can clear the target.
[Colour and curve editors](rich-editors.md) open from their previews.
[String IDs](string-ids.md) offer suggestions as you type.

#### The form

The Tags tool draws a tag on one scroll (`fields.rs`, `PanelRoot::Tags`).
The [summary](tag-fields.md#tag-data-summary) leads the root form.
Each struct has its own section, with the tag's own fields first by default.
When the tag has its own fields, inherited sections start folded until a
click or a jump to a field opens them.

```text
 [Find a field]   [Changed] [Unnamed]   Compare [Off | Saved | Disc]
 v Weapon                                  5 fields   1 changed  ⋯
 ─────────────────────────────────────────────────────────────────
   Speed               [ 2.50 wu/s]                          ↺   ⋯
   Spread              [    0.25 °]                              ⋯
   Mode                [ Auto  v]                                ⋯
   Position            [ 1.00 ][ 2.00 ][ 3.00 ]                  ⋯
   > Parts             2 of 2                        + Add       ⋯
   > 3 unnamed · 1 reserved · 5 bytes of padding

 > Item                                              22 fields   ⋯
 > Object                                            38 fields   ⋯
```

| Piece | Behaviour | Code |
|---|---|---|
| Value width | A single number takes 96 pt. A short run, colour or name uses up to 280 pt. A choice fits its longest option and current value plus the chevron within the same limit. A reference, curve or data uses up to 560 pt | `sheet::Size`, `Cx::value_width`, `choice_width` |
| Well | A 1 pt line and 2 pt corners surround the panel fill. Set values use `TEXT`, unset values use `DIM`. Numbers align right in Mono with a faint unit inside the right edge | `theme::form_well` |
| Label column | The [Sheet row](design-standards.md#the-sheet-row) keeps 220 pt for labels, 180 below 720 pt of form width. Nested indents come out of the column. Only a value that needs more than the remaining space goes under its label | `sheet::Grid::inset`, `Cx::label` |
| Row menu | Every row ends with a faint `⋯`, bright on hover or selection. Right-clicking anywhere on the row opens the same commands, including copy, paste and reset. The slot before it holds reset on changed editable rows | `Cx::row_menu`, `Cx::reset_button` |
| Selection | a 2 pt accent bar and a fill mark the selected row (and every picked row) and the selected list's header; the rail of the element the selected field is in is drawn in the accent. A row under the pointer is filled faintly. The selected row keeps its field when a list changes under it: an insert, duplicate or removal before its element moves it with the element, an undo, redo or load finds the element again by where it lay in the file, and a removal of the element itself (or a new element those cannot follow) clears it. The keys' pick (what Cmd+C, Cmd+X, Cmd+V and Cmd+D act on), the picked rows and the picked elements move or clear with it, so a paste goes where the form shows the selection | `fields/hierarchy.rs`, `PanelState::keep_selection`, `TagDoc::block_ops_since`, `fields::refound_path`, `ui::interact::moved_field` |
| Section header | A 26 pt row above a hairline holds the fold chevron, 13 pt SemiBold title, field count, changed count and a menu with **Copy section**, **Paste into section**, **Reset section to saved**, **Fold all others** and **Show unnamed here** | `Cx::section`, `sheet::Section` |
| Section body | One run of 24 pt controls at 28 pt pitch, inset 8 pt all round. The foot reveals unnamed fields, reserved values and padding | `Cx::section_rows`, `hierarchy::foot` |
| List line | A 30 pt head with a fold arrow, title, occupied slots and capacity (`2 of 4`), **+ Add** and one faint `⋯`. After growth past capacity it reads `5 elements`. The open body has a rail and one 12 pt inset, shared by deeper lists | `fields/block_bar.rs`, `tag_structure::count_words` |
| Opens by count | One element shows its fields directly, two to eight show tabs, nine or more show a table | `table::Opens` |
| Element table | The grip reorders. The index, title, up to four default columns and one menu per element share a 32 pt pitch including the 8 × 4 pt cell inset. **Columns** picks scalar and fixed text fields. A list of names uses one editable name column | `fields/table.rs`, `fields/titles.rs` |
| Titles | Use the definition's title, fixed text, string ID, reference leaf or index, in that order. Equal titles gain the first differing field where possible | `row::element_title`, `titles::read` |
| Table tools | **Filter** matches the index, title and cells (`=0.65` for a value). **Go to #** jumps by index. **Changed** shows edits. Click a heading to sort without changing the indices | `table::order`, `table::jump` |
| Table editing | Enter sets a number, choice or text cell. The remaining fields open under the table when the cells cannot edit the whole element. Up and Down select, Cmd+Up and Cmd+Down jump to the ends, Alt+Up and Alt+Down move an element. The table starts at eight rows, draws only visible rows and resizes by its lower edge or the maximise button | `Cx::element_table` |
| Compare | **Compare with element** *n* (the element menu) shows the two elements side by side in the element's place: a bar on each field that differs, **Only differing**, **Back to element** | `fields/compare.rs` |
| Scope line | over an open list's element, on its fields' inset a row gap under the list's line, a faint hint: `Parts 0  kit · edits need Export map`, with each element it is inside (`Parts 1 › Bones 0`, indices as in `parts[1]`) and, with a chunk picked, how many. The tooltip gives the `tag.set` path | `Cx::scope_line`, `hierarchy::scope_words` |
| Empty lists | An empty list has one line with **+ Add** and **Paste elements** in its menu. Three or more empty lists fold behind **Show empty (n)**. A focused empty list stays visible | `fields::EMPTY_FOLD`, `Cx::empty_toggle` |
| Element strip | Underlined tabs wrap below the head. **Duplicate** and **Delete** sit at the right, or below when narrow. Drag a tab to reorder. Shift-click picks a range and Cmd/Ctrl-click toggles a picked element | `Cx::element_strip`, `ui::interact::pick_element` |
| List commands | **+ Add** stays visible and gives the reason on hover when off. The head's `⋯` and right-click offer **Paste elements**, **Delete all**, **Copy all**, **Open alone** and **Show bytes**. Reset individual fields inside the list | `Cx::block_bar`, `Cx::list_menu` |
| Element menu | **Duplicate** and **Delete** stay beside the shown element. Right-click a tab or table row, or use the element's `⋯`, to insert before or after, copy, cut, paste before, after or over, move up, down or to an index, or compare with a peer | `Cx::element_menu` |
| Moving elements | Indices count from zero. The move box shows the valid range. Duplicate, Delete and moves act on a picked chunk in list order as one undo step | `Cx::move_box`, `form::moved_order`, `app/tag_structure.rs` |
| Copy and paste | copied elements paste into any list of the same element, in this tag or another: before or after an element, at the end, or into an empty list with **Paste elements**. Pasted elements start with empty nested lists and data. **Paste over** replaces the values of the element and the ones after it (as many as were copied; none is added) and keeps their own nested lists | `app/interact.rs` (`paste_elements`, `paste_over`, `copy_elements`, `remove_elements`) |
| Copy several fields | **Copy section** copies the named, non-list fields in a visible section. For a custom group, Cmd/Ctrl-click a row's label adds or drops it and Shift-click picks the range from the last row (lists are excluded); Cmd+C or **Copy N fields** copies the selection. The system clipboard includes the full source tag and element path, each field's relative path, label, kind and value. Cmd+V or **Paste N fields** shows the source and destination above wrapping Field, Old and New columns. Hover a field for both full paths. The review counts unchanged values and explains skipped fields. **Paste** applies the changes in one undo step, subject to the destination's edit scope. A plain click or Esc clears the selection. Fields match by name and kind, else by label and kind, so they can be pasted onto another element or tag | `fields.rs` (`Cx::element`, `Cx::click`, `Cx::row_menu`), `fields/paste.rs`, `app/field_clip.rs` |
| Position | The table and inspector have a stepper. Its button shows the position (`1 of 2`) and opens a picker with a filter past 12 elements | `Cx::element_picker`, `form::position` |
| **Add** | a blank element at the end, which becomes the one shown | `BlockOp::Add` |
| **Insert** | a blank element before the one shown | `BlockOp::Insert` |
| **Duplicate** | a copy of the one shown, after it. The copy is deep: its nested lists and data are new room with the same bytes, never shared; the tooltip counts them (`copies 1 list, 2 elements`). An element with nested elements needs room in the list as it is and growing on, and nested elements with no lists of their own; else Duplicate is off and says which | `tag_structure::copy_plan` |
| **Delete** | removes the one shown; the element that moved down is shown, else the last | `BlockOp::Remove` |
| Index fields | a field that names an entry of the list by its number ([Numbers that point at entries](tag-form-actions.md#numbers-that-point-at-entries)). Every list command and paste renumbers them in the same undo step; one that named a deleted element becomes -1 when signed | `tag_structure::index_refs`, `tag_structure::remapped`, `app/index_links.rs` |
| **More → Delete all** | removes every element | `BlockOp::Clear` |
| **More → Open alone** | the drill-down: the element as the whole panel under breadcrumbs (below). On the open map only | `NavAction::Go` |
| **More → Show bytes** | the element's bytes in the Bytes lens | `PanelState::bytes` |
| Section note | a section whose embedded struct has `doc="..."` shows that text in a box under the section's rule | `Layout::section_notes`, `form::note` |
| Open-all and fold-all icon buttons | at the right end of the toolbar: open every list of the element shown; fold them and the lists inside them | `PanelState::apply_expand`, `Cx::form_head` |

See [Tag form actions and tests](tag-form-actions.md) for navigation,
the agent API and the tests for the tag editor.
