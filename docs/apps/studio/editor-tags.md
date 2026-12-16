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
| Write, undo, redo | The draft changes. The draft's lines (`app/edit_lines.rs`) go to the recovery file `<data>/drafts/<map>.yaml`, in a patch's line format, with the checkpoints named in comments. The session's changed runs (`Session::set_tag_patches`, `set_bsp_patches`) are against the disc, so map files and packages include Saved and the draft. |
| Next open after a run that did not end | The recovery file is set aside under `<data>/drafts/recovered/`; `App::restore_draft` applies its lines as the draft, `App::discard_draft` drops it. |
| Save (`App::save_tags`) | The draft's lines are filed in the write target, else `scratch` (`workspace::patches::file_draft`): each tag's `block` lines as one new patch, each `set` line in the patch that holds its field over the map or a new one scoped to the bench's maps. A field back at the disc's value comes out of the package unless another package gives it. Save reads the package's build receipt for the map: lines it applies are Saved (`TagDoc::settle_tag`); one it skips, that is off or misses the map, or whose write failed is named with why and stays in the draft; a change no line says needs Export map. |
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

A block inside grown elements does not grow until the map is saved and
reopened. Growth needs the metadata to end the file (as on retail maps) and
the engine's size limits to hold; the save refuses otherwise. An element with
nonempty child blocks or data is not duplicated: the copy would share them.
Elsewhere in the map, indices into a block are not updated when its elements
move.

**String IDs** are picked from a searched list or added as new text on
**Add as new string ID**, then saved into the map's string tables: see
[string-ids.md](string-ids.md).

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

On the tag library the tree stands at the left and the **side** fills the
rest. The tree names every tag type from `app/kinds.rs` `GROUP_WORDS`
through `kinds::group_label`: one word per group, whatever case the stored
code arrived in, with the code as a faint caption on a View by Type folder
and a lower-case code for a group with no word ([The tag library sidebar](frame.md#the-tag-library-sidebar),
[Tag browser](frame-content.md#tag-browser)). What the side shows follows
what the tree has selected (`app/tags_side.rs` `SideView`, `TagsSide::view`):

| The tree has | The side shows |
|---|---|
| nothing selected | the Tags tab's state below ("Empty and first-run states"): **Pick a tag** and the recent tags once the library is listed |
| a folder (a click on its row) | the folder's **gallery**: a card for each tag under it, its own first |
| a tag (a click on its row, a double-click on a gallery card) | the tag's editor; with Alt, its fields |

A folder's gallery gives way once another tag is in front, or a tag is
clicked. Search results as a list (the default) or by type have no folders and so no
gallery; a filtered tree by folder keeps its folders and their galleries.

**Levels.** `RecentLevels` keeps the last 12 levels opened, newest first and
once each, in `<data root>/studio/recent-levels.json`. `App::run_action`
records an `Action::OpenContent`, `SelectMap` or `SelectHalo1Map` (the
`SelectMap` an `OpenContent` makes is not a second one). A level is shown
through the Open level picker's own card (`level_catalog`: its title, line
and `picture` from the game's files), found by its source and map or else
by its map name; one whose source is gone is left out. **Open** and a
card's click dispatch the same action as the picker.

**Gallery cards** are the picker's level cards (`theme::map_card`): the
tag's name, its group and its glyph. By group (`CardKind::of`):

| Group | Picture |
|---|---|
| bitmap | the first image's base level, shrunk |
| model, render model, object (weapon, vehicle, biped, scenery, ...) | the model drawn at 336 by 168 with the preview's framing (`tag_preview::model_thumbnail`) |
| sound (`snd!`) | its waveform, when the map the Tags tool shows holds it (the decode needs the map's sound reader); else the glyph |
| anything else | the group's glyph and name |

A picture is made lazily and off the UI thread: the cards on view ask
(`ThumbCache::request`, at most 24 a frame), one worker thread opens the
map that holds the tag (`tag_browse::locate_tag`), draws it and hands back
the pixels; a card shows its glyph until then. Pictures are kept by the
holding map's header **checksum** and the tag's **id** (`ThumbKey`): in
memory for the run and as `<checksum>-<tag id>.png` under `<cache
dir>/studio/tag-thumbs`, so a restart, or the same map under another name,
draws nothing again. A new view drops the jobs not yet started. A thumbnail reads the map's
file, so an unsaved edit is not in it.

A click on a card selects its tag; a double-click opens it. `tags.side`
([agent-api-workspace.md](agent-api/agent-api-workspace.md)) answers the
view, Home’s recent levels and the cards with each picture's state.

#### Empty and first-run states

With no tag open the Tags tab draws one state across the list and the
centre: the bench holds it and the list stays quiet, so the two never
disagree (`app/tags_side.rs` `TagsEmpty`, drawn by `ui/frame.rs`
`tags_empty`). With a tag open the list says the same words from its top
left (`ui/library.rs`). The setup task has one name everywhere: **Set up
tag library**.

| State | Title · hint | Actions, primary first |
|---|---|---|
| No level, no library | **No tags to browse** · Open a level, or set up the tag library to browse every map's tags. | **Open level…** · Set up tag library |
| Level open, no library | **ascension's tags are ready** · 4,505 tags in this level. The library adds every other map. | **Browse ascension's tags** · Set up tag library |
| Library building | **Building the tag library** · 3 of 31 maps read, and with a level open that its tags are browsable meanwhile | **Browse ascension's tags** with a level open |
| Index failed | **Tags are unavailable** · the reason | Set up tag library |
| Listed, no tag open | **Pick a tag** · the five recent tags as rows (`App::saved_tags`) | a row opens its tag |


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
([tag-editing.md](tag-editing.md), "One row model"). A row is one line:
a dot when the value differs from the loaded file, the label in words
(the definition's `label=`, else the name with underscores as spaces,
the first letter upper case, and `LOD`, `HUD`, `AI`, `BSP`, `ID`, `FOV`
and `UV` upper case; an unnamed field by its type and offset, `Value at
+0x14`), a faint **?** for the field tooltip, the widget and a compact unit
suffix (`wu` for world units, `°` for angles). A pane at least 480 pt wide
also shows the type beside the value. The right edge shows when a change takes effect
(`play::tag_sync::Effect`). That chip shows only with a game connected
on the open map (`fields::Link`, set by `PanelState::follow`), never on
a read-only row, and for a field whose effect is not known only once it
is changed.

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

Numbers drag. Choices, tag references and **Show as** open the pick
dialog (`fields::picker`): a modal with a search box, the list (never
capped; clipped as it scrolls) and Cancel, each pick one undo step. A
choice's row shows its value's name (`Value 7 (not named)` when none
names it); the dialog lists the named values and **Enter a number...**
sets any value the field's width holds.

A switches row shows `1 of 2 on:
Loud` and opens to the named bits as checkboxes in two columns from
the value column (one column where two would leave either under 120 pt),
then the rest folded as **Unnamed bits**, each `Bit N` (shown directly
when no bit is named). A list's, switches' or data's summary sits at the
section's value column as a field's value does, and under its label when
the label is wider than the column.

A tag reference or datum shows its full group and path. When space is
tight, the button shows a short name and kind, with the full path wrapped
below. Right-click that line to copy it. The [tag hover card](frame.md#tag-hover-card)
shows the kinds the field takes and why it cannot be changed.

Click the value to choose a tag. **Open** and **Clear** wrap together
in a narrow pane. **More** holds **Choose tag...**, **Open in new tab**, **Copy name** and **Import...** in the Tags tool; an empty reference keeps its slot blank, so **Open** and **Clear** stay in one column down the form.
See `fields/reference.rs`.

| Button | What it does | Off when |
|---|---|---|
| **Choose tag...** | a click on the value, or More: opens the pick dialog with **No tag** and the tags of the allowed groups (including child groups), searched by group, path and kind name, scrolled to the field's tag, with **Recent** (the map's recently visited tags it takes) and the kinds as tabs when the field takes several ([tag-editing.md](tag-editing.md#choices-switches-and-references)) | the row is read-only |
| **Open in new tab** | More: the tag it names in a tab beside this one, as a Cmd-click on **Open** | it names no tag, or one the map lacks |
| **Copy name** | More: the tag's group and path | it names no tag |
| **Open** | opens the tag it names in its tab, through the one resolver (`App::go` with `tag:<group>:<path>`), as any other link to it does; in the inspector, follows the reference along its trail with Back to the field; on a browsed map, shows it in place | it names no tag, or one the map lacks |
| **Import...** | replaces the tag it names with a bundle's (`Action::TagImport` with that tag as the target), one undo step. The Tags tool only | it names no tag, the tag it names is read-only, or no file dialog can open |
| **Clear** | sets the reference to no tag and keeps its kind, one undo step | the row is read-only, or it names no tag already |

A button that is off says why on hover (`fields::reference::buttons`).
`tag.reference` returns the row and its buttons, and presses Clear.
Colours pick; angles show degrees; bounds drag as a pair;
string IDs are a searched text box ([string-ids.md](string-ids.md)); data is hex. `tag.choices` returns the dialog's
lists.

#### The form

The Tags tool draws a tag as one page (`fields/form.rs`,
`PanelRoot::Tags`): every list is a header line on the page, so a tag reads
top to bottom on one scroll.

```
 [Find a field]   [ ] Changed only   [ ] Show unnamed fields   [v^] [^v]
 Speed  wu/s [ 2.5000 ]
 Spread  deg [ 0.2500 ]
 Mode        [ Auto            v]
 Position    [ 1.0 ][ 2.0 ][ 3.0 ]
 Item        [kit · Item collection                    ] [Open] [Clear] […]
 v Parts     2 elements · 0–1   of 4  [0  kit] [1]        [+][⧉][🗑][↑][↓][…]
 |  Parts 0  kit  ·  edits need Export map
 |  Item     [kit · Item collection                ] [Open] [Clear] […]
 |  Value    [ 7 ]
 > Sounds    3 items
   Decals    No elements                         [+] Paste
 Show empty (14)
 Size class  ·  1 ----------------- [Copy section]
 | Tells the lightmapper the wanted size.     |
 Size class  [ 1024x1024 ]
```

| Piece | Behaviour | Code |
|---|---|---|
| Value width | a value's box is as wide as its type needs: 120 pt a number (a vector, a box per component), 220 pt a choice, 260 pt a string ID. A tag reference, a colour and text use the row. The type is in the row's tooltip, not on the row | `fields::natural_width`, `Cx::value_width` |
| Label column | the data-view kit's field row ([design-standards.md](design-standards.md#data-views)): each section measures its own label column, its widest label and unit held to 45 % of the width, and its values start at that column's edge. The unit sits faint at the column's end. Where the value would be under 120 pt, or a label is longer than the column, the value goes under the label, which wraps rather than being cut. A nested element measures its own column at its depth | `controls::FieldPlace`, `Cx::column_of`, `Cx::label` |
| Row menu | a label's right-click: **Copy N fields**, **Paste N fields** and **Reset to file value** (off, with why, when the field has its file value or cannot be put back), one undo step | `Cx::row_menu`, `tag_api::reset` |
| Selection | a 2 pt accent bar and a fill mark the selected row (and every picked row) and the selected list's header; the rail of the element the selected field is in is drawn in the accent. A row under the pointer is filled faintly. The selected row keeps its field when a list changes under it: an insert, duplicate or removal before its element moves it with the element, an undo, redo or load finds the element again by where it lay in the file, and a removal of the element itself (or a new element those cannot follow) clears it. The keys' pick (what Cmd+C, Cmd+X, Cmd+V and Cmd+D act on), the picked rows and the picked elements move or clear with it, so a paste goes where the form shows the selection | `fields/hierarchy.rs`, `PanelState::keep_selection`, `TagDoc::block_ops_since`, `fields::refound_path`, `ui::interact::moved_field` |
| Section header | the section's title, the number of its rows and **Copy section**; a rule marks where the element's own fields resume | `hierarchy::section_words` |
| List line | a banded header: the name folds the list on a click; then its count, range and room (`893 elements · 0–892   of 2,048`; a list with no room that may not grow reads `17 elements · full (17 of 17)`) then the tabs (2 to 8 elements that fit) or the element stepper; at the right end the list's commands, in one place on every list: **+** Add, **⧉** Duplicate, **🗑** Delete, **↑**, **↓** and **…** More, shown while the list is open or its line hovered (an empty list: **+** and **Paste**). An open list's element is indented under it beside a rail; a folded one is the header alone. A list a tab has not set opens as its kind was last left (`Settings::open_lists`, saved with the layout) | `fields/block_bar.rs` (`Cx::bar_cluster`), `tag_structure::count_words` |
| Opens by count | an open list shows: 1 element, its rows alone; 2 to 8, the chip strip and the element's rows; 9 and up, the element table and the element's rows under it | `table::Opens` |
| Element table | 9 elements and up: a table 8 rows tall, built only as its rows scroll into view. `#` is the index the path and the API use, as narrow as the last index, centred on the row's line like the cells; the title is the element's, an equal one told apart by the first field that differs (`7 · item[kit]`), and the column goes when no element has one; then the first four one-value fields, or those **Columns** picks, each column's share following its header's words, a header too long cut with `…` and whole in its tooltip. **Filter** matches the index, title and columns (`=0.65` a value) and reads `3 of 893`; **Go to #** jumps to an index and refuses one past the end; a header click sorts (a view: the indices stay the list's); a bar marks a changed element and **Changed** lists only those; Shift- and Cmd-click pick elements; a number or choice cell takes a typed value (Enter); Up, Down, Cmd+Up and Cmd+Down select, Alt+Up and Alt+Down move the element shown; the lower edge drags the height and the maximize button gives it the form's. A row gap under the list's line; under the table the element's fields are headed by the table's name for their element, dim, then where a change of the list is kept, faint (`Row 1 · edits need Export map`), on the fields' inset | `fields/table.rs`, `fields/titles.rs` |
| Compare | **Compare with element** *n* (the element menu) shows the two elements side by side in the element's place: a bar on each field that differs, **Only differing**, **Back to element** | `fields/compare.rs` |
| Scope line | over an open list's element, on its fields' inset a row gap under the list's line, a faint hint: `Parts 0  kit · edits need Export map`, with each element it is inside (`Parts 1 › Bones 0`, indices as in `parts[1]`) and, with a chunk picked, how many. The tooltip gives the `tag.set` path | `Cx::scope_line`, `hierarchy::scope_words` |
| Empty lists | an empty list is one line, `No elements` with **Add** and **Paste**. An element with three or more folds them behind **Show empty (n)** (their names its tooltip), which **Hide empty (n)** puts back; a focused field among them shows them | `fields::EMPTY_FOLD`, `Cx::empty_toggle` |
| Element strip | a list of 2 to 8 elements, under its line: a chip per element (`0  kit`), as many as fit about the one shown, with `…` and `+n` for the rest. A click shows the element. Shift-click picks the elements from the one shown, Cmd/Ctrl-click adds or drops one: the chunk that Copy, Cut and Delete act on (Cmd+C and Cmd+X too). A chip dragged onto another takes its place | `Cx::element_strip`, `ui::interact::pick_element` |
| List commands | the list line's right end, icon squares one control high: **+** (Add at the end), **⧉** (Duplicate the element shown), **🗑** (Delete it), **↑** and **↓** (one place), **…** (More: the element menu, then **Move element** *n* **to** an index, Enter or **Move**). Where its changes are kept sits at the end of the scope line (**edits need Export map** while a package says field values only; `tag_structure::destination` is where package `block` and `data` ops make it **edits save to the package**). Each command is checked before it runs (`tag_structure::refusal`): an off one says why on hover, and a full list's Add and Duplicate say `(full)`. Delete, Insert and the moves name the index fields they renumber on hover. Indices count from 0, as the chips and `parts[0]` paths do, and the range that fits is beside the box. With a chunk picked, Delete and the moves take the whole chunk, in list order, so its first element lands at the index; Duplicate is off (copy and paste the chunk). Each is one undo step | `Cx::bar_cluster`, `Cx::move_box`, `form::move_index`, `form::moved_order`, `app/tag_structure.rs` |
| Element menu | a chip's right-click, and **More** for the element shown: **Insert before**, **Insert after**, **Duplicate**; **Copy**, **Cut** (the element, or the picked chunk when it is one of it); **Paste before**, **Paste after**, **Paste over**; **Move up**, **Move down**, **Move to first**, **Move to last**; **Delete**; **Copy list**, **Paste at end**, **Delete all**; **Compare with element** *n*; **Show bytes**, **Open alone**. Each is one undo step | `Cx::element_menu` |
| Copy and paste | copied elements paste into any list of the same element, in this tag or another: before or after an element, at the end, or into an empty list's **Paste**. Pasted elements start with empty nested lists and data. **Paste over** replaces the values of the element and the ones after it (as many as were copied; none is added) and keeps their own nested lists | `app/interact.rs` (`paste_elements`, `paste_over`, `copy_elements`, `remove_elements`) |
| Copy several fields | **Copy section** copies the named, non-list fields in a visible section. For a custom group, Cmd/Ctrl-click a row's label adds or drops it and Shift-click picks the range from the last row (lists are excluded); Cmd+C or **Copy N fields** copies the selection. The system clipboard includes the full source tag and element path, each field's relative path, label, kind and value. Cmd+V or **Paste N fields** shows the source and destination above wrapping Field, Old and New columns. Hover a field for both full paths. The review counts unchanged values and explains skipped fields. **Paste** applies the changes in one undo step, subject to the destination's edit scope. A plain click or Esc clears the selection. Fields match by name and kind, else by label and kind, so they can be pasted onto another element or tag | `fields.rs` (`Cx::element`, `Cx::click`, `Cx::row_menu`), `fields/paste.rs`, `app/field_clip.rs` |
| Element drop-down | the button names the element shown (`0  kit`, `fields::row::element_text`); it opens a popup of the list's element rows, with a filter past 12 elements; a pick shows that element and opens the bar | `Cx::element_picker` |
| Position | the tab of the element shown, or `1 of 2` on the stepper's button where there are no tabs (`Empty` in `tag.form`); the list's size and room on hover | `form::position` |
| **Add** | a blank element at the end, which becomes the one shown | `BlockOp::Add` |
| **Insert** | a blank element before the one shown | `BlockOp::Insert` |
| **Duplicate** | a copy of the one shown, after it. The copy is deep: its nested lists and data are new room with the same bytes, never shared; the tooltip counts them (`copies 1 list, 2 elements`). An element with nested elements needs room in the list as it is and growing on, and nested elements with no lists of their own; else Duplicate is off and says which | `tag_structure::copy_plan` |
| **Delete** | removes the one shown; the element that moved down is shown, else the last | `BlockOp::Remove` |
| Index fields | a field whose definition note says `index into <list>` holds an index into that list (the nearest element holding a list of that name). Insert, Duplicate, Delete, Delete all and the moves renumber them in the same undo step; one that named a deleted element becomes -1 when signed | `tag_structure::index_refs`, `tag_structure::remapped` |
| **More → Delete all** | removes every element | `BlockOp::Clear` |
| **More → Open alone** | the drill-down: the element as the whole panel under breadcrumbs (below). On the open map only | `NavAction::Go` |
| **More → Show bytes** | the element's bytes in the Bytes lens | `PanelState::bytes` |
| Section note | a section whose embedded struct has `doc="..."` shows that text in a box under the section's rule | `Layout::section_notes`, `form::note` |
| Open-all and fold-all icon buttons | at the right end of the toolbar: open every list of the element shown; fold them and the lists inside them | `PanelState::apply_expand`, `Cx::form_head` |

An open list shows the fields of its element, lists and all, indented under
it. A command that cannot run is off and says why on hover (`form::buttons`
over `TagDoc::block_refusal`). Which bars are open and the element each
shows is `form::Shown`, by tag and list path (`parts[0].bones`), kept in
`App::tag_fields` for the session, so the window and `tag.form` drive the
same state. A field named by the navigation opens the bars over it on its
element.

**The first edit brings a disc tag into the project.** Nothing is asked
per tag: the edit is an undo step and an edit line like any other
(`app/edit_target.rs`), and `TagDoc::in_project` is true from then on,
which `tag.form` reports as `in_project`; the head's scope chip and the Changes tab show its edits. Undoing to the disc's
bytes takes the tag out again, its edit lines with it.

The inspector uses the same list line, stepper and commands, with
**More → Show bytes** and no strip. Embedded tool panels
(`fields::panel`) draw lists in rows:

A list (block) row reads `Parts    2 items` (`2 items, room for 4`) with
**Add**. An empty one is that one line and does not open. A list of one
element shows its fields directly. A longer one shows a row per element,
`1  scope` (`fields::row::element_text`), titled by the block's `title=`
field, else by its first named name or tag reference, else the index
alone (`fields::row::element_title`); one element is open at a time,
below its row, the rows are clipped, and past 12 elements a filter box
narrows them by their words (`fields::row::matching`). While the list
scrolls past its head with rows of it still in view, the filter stands
pinned at the top of the view over the rows, a rule under it
(`fields::Cx::filter`). Each element row
is one line, so the clipper keeps one row height: Duplicate, Remove and
**Show bytes** sit at its end while its title keeps 120 pt (or its own
width), else behind **More** (`fields::element_title_room`). The list
line's commands wrap at the row's edge. Add, Duplicate and Remove are
disabled with the reason as tooltip.

**Open alone** (the form's, on the open map) navigates to the element (`NavAction::Go` with `element`,
kept in `NavLocation::element`, so Back returns to it): the panel shows
it as the whole element (`fields::panel`'s `path`) under breadcrumbs,
the tag then each list step (`Parts 1  scope`, `fields::row::breadcrumbs`),
each a button back. `tag.elements` returns a display title for each row,
using its name field, string ID, palette or element type where needed.
`tag.view path` shows one element alone.

`app/tag_api.rs` is the same editor as plain functions, for scripts and
the agent API: `read_tag(doc, tag)` (the fields as JSON by name),
`resolve(doc, tag, "parts[1].speed")`, `set_field(doc, tag, path, json)`
and `block(doc, tag, path, BlockOp)` build the `TagAction` to dispatch,
`find_tag(doc, "weap:objects\\...")`.

| Form action | Method |
|---|---|
| Add, Duplicate, Delete | `tag.block.add`, `tag.block.duplicate`, `tag.block.remove` |
| Insert before, Insert after | `tag.block.insert {tag, path, index}` (`index + 1` for after) |
| Delete all | `tag.block.clear {tag, path}` |
| Delete a chunk | `tag.block.remove {tag, path, indices}` or `{from, to}` |
| Move up, down, to first, to last; a dragged chip | `tag.block.move {tag, path, from, to}` |
| Copy, Cut an element or a chunk | `clipboard.copy`, `clipboard.cut` with `what: element` (`path: parts[1]`) or `what: elements` (`path: parts`, `indices` or `from` and `to`) |
| Copy list | `clipboard.copy {what: field, path: parts}` |
| Paste before, after, over, at end | `clipboard.paste` with `to: element`, `after`, `over` (`path: parts[1]`) or `to: field` (`path: parts`) |
| Fold or open a bar, pick its element, read the bars and notes | `tag.form {tag, path?, open?, close?, all?, element?}` |
| A reference row's buttons, and Clear | `tag.reference {tag, path, clear?}` |
| **Choose tag...** on a reference | `tag.choices` lists the dialog, `tag.set` picks |
| **Import...** on a reference | `tag.import {path, tag}` |
| Open alone | `tag.view {path}` |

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
`fields::reference::tests` (the four buttons on a set, an empty and a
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
