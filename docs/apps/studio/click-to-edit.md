# Click to edit: one editor for placements, tags and Halo 1 tags

Status: C1 to C6 are implemented. The remaining slices are design.
Code: C1 lives in studio's `app.rs`, `crates/tools/tag-document/src/tag_api/chain.rs`, `ui/screens/world/properties.rs` and `api/tag_fields.rs`. C2 lives in `app/navigation.rs`, `fields.rs` and `api/nav.rs`. C3 lives in `crates/tools/tag-document/src/tag_api/uses.rs` (the reverse index, cached in `crates/tools/tag-document/src/tag_doc.rs` by the document's revision), `app.rs` and `viewport.rs` (`highlight`), the tag's **Used by** pane and `api/tag_fields.rs` (`tag.uses`, the chain nodes' counts). C4 lives in `app/map_undo.rs` (the timeline) and `crates/tools/scenario-core/src/edit.rs` (`History::share_steps`). C5 lives in `play/select.rs` (the pick), `play/live_object.rs` and `ui/screens/world/properties/placed.rs` (`live_rows`, **In the game**). C6 lives in `app/own_tags.rs`, `ui/screens/tag/reach.rs`, `api/own_tags.rs` and `crates/tools/tag-document/src/tag_doc/copies.rs`. The full design changes `crates/apps/studio/src` (`app.rs`, `crates/tools/tag-document/src/tag_doc.rs`, `fields.rs`, `ui/screens/world/properties`, `ui/tags.rs`, `api`), `crates/tools/editor-core`, `crates/tools/scenario-edit`, `crates/games/h1-map`, `crates/games/h1-objects` and `crates/games/h1-convert`; each slice names its files and tests.
Switch: none.

The Scenario and Tags tools become one Map tool. Clicking anything in the
viewport, a placement or a live object from a paired game
([live-mirror.md](../live-mirror/live-mirror.md)), shows its placement fields and the
whole chain of tags behind it in one inspector, every field editable in
place, with navigation through tag references. The same works for
converted Halo 1 maps, with the Halo 1 source tag beside the converted
one, and for Halo 1 maps in their own format. The rule that must hold: an
edit says what else it changes before it is made, and a Halo 1 field with
no Halo 2 counterpart is shown as that and never mapped quietly.

## What exists

| Part | State | Where |
|---|---|---|
| The World: the Level pane, picking in the picture, Properties | Built | `ui/screens/world`, `viewport.rs`, `scenario_edit::Session` |
| The Tags tool: every field of every tag, blocks, string IDs, its own undo stack, saved with the map | Built | `crates/tools/tag-document/src/tag_doc.rs` (`TagDoc`), `ui/tags.rs`, [editor.md](editor.md), "Tags" |
| A field panel any tool can draw | Built | `fields::panel` over `tags::registry` |
| Object to `hlmt` to `mode`, `coll`, `phmo`, `jmad` | Built | `tags::object` (`Context::resolve_object`, `resolve_model`) |
| A tag's references, and following one | Built | `tag.refs`, `tag.follow` ([agent-api.md](agent-api/agent-api.md)) |
| Other maps and shared caches browsed and edited, saved over them as patches | Built | `app/tag_browse.rs` |
| Tag bundles: export, and import over tags the map has | Built; import does not add a tag | `editor_core::tag_bundle`, `app/tag_bundle.rs` |
| Adding a tag to a map | Built in the map builder (`TagSet::from_map` then `add_tag`), which the Halo 1 converter uses and which finishes the editor's save of a map with tags of its own | `crates/formats/map/src/build.rs`, [map-builder.md](../../formats/map/map-builder.md), "Adding tags to a pinned map" |
| Converted Halo 1 maps opened and edited as Halo 2 maps | Built: a derived package with an `origin` table (`game`, `map`, `sandbox`, `source_sha256`) | `editor_core::packages::halo1_origins`, `Session::open_derived` |
| Halo 1 disc maps opened read-only: structure, lightmaps, multiplayer placements | Built | `h1_view::view` (`H1View`), `h1_view::art` |
| Reading Halo 1 tags | Built for the header, index, scenario placements, BSPs, bitmaps and the object groups the converter carries; no writer | `crates/games/h1-map`, `h1_objects::h1` |
| Which built fields came from a Halo 2 role | Built, for the role audit | `h1_objects::provenance` |

New here: the unified selection and inspector, the tag chain, navigation,
"where is this used", one undo timeline, the paired object's state, tags of
the map's own, the layout migration, provenance for converted tags, Halo 1
overrides, a Halo 1 field registry and a Halo 1 writer.

## One selection, one inspector

The selection is a placement (block and index) or a tag
(`app::Selection`). A live object made from a placement selects that
placement, and the outliner row and the viewport object light together. A
loose one (a projectile, a dropped weapon, a player's unit) selects its
tag, and `play::select::LiveSelection` keeps its handle until the
selection changes, so the same tag chosen in the tree is no one object.
**Properties** (`ui/screens/world/properties.rs`) shows, top to bottom:

1. **Placement**: its typed fields ([editor-scenario.md](editor-scenario.md#properties)).
   A piece or an item is a tag field: its folder opens the tag in a tab,
   where every field of it is.
2. **In the game** (when a game is paired on this map): the object's state
   in the sample the viewport draws (`play/live_object.rs`): its handle,
   tag, place in the world, speed, health and shield; for a player's unit
   the player, team and what they hold; for a carried object who or what
   carries it. The stream has no animation, so none shows. **Put it back**
   beside Moved sends the object to its place in the level
   (`Request::PutBack`, the game's `world.object.set`). The rest is read only:
   the object is moved, removed and remade by editing its placement
   ([editor-play.md](editor-play.md)). An agent reads the same from
   `mirror.objects`.

The chain is computed by `tag_api::chain(doc, root)`, with no UI:

| From | To |
|---|---|
| a placement | its palette entry's object tag (and netgame equipment's item collection, each entry) |
| an object tag | its `hlmt`; for a weapon, its barrels' projectiles and its effects; for a projectile, its detonation and impact effects and damage effects; for a vehicle or biped, its seats and weapons; its attachments and widgets |
| `hlmt` | `mode`, `coll`, `phmo`, `jmad`, with the variant the object uses |
| `mode` | its materials' shaders |
| a shader | its template and bitmaps |
| an effect | its parts' tags: particles, sounds, damage effects, lights, decals |

The named rows are shortcuts with labels. Under them, every tag has
**All references** (`tag.refs`), so nothing is unreachable because the
table lacks a row. A reference to a tag with no data in this map (it
lives in a shared cache) is a node marked "in shared", opened read-only
through the browse path.

A live object with no placement (a projectile, a dropped weapon, a body)
selects by its definition tag, which the `objects` layer carries, so
clicking a projectile in flight opens its `proj` tag.

### Navigation

- **Jump**: a tag reference field has a button that makes the referenced
  tag the inspector's subject. The selection in the viewport does not
  change; a line above the fields says whose tag this is.
- **Breadcrumbs**: the path from the selection to the shown tag
  (`placement > weap > proj > effe`), each crumb a jump.
- **Back and forward** (`app::NavHistory`, mouse buttons and Alt+arrows):
  a stack of (selection, tag, field path) per editor window, as a browser
  keeps. Selecting in the viewport pushes; undo does not move it.

### Where is this used

`tag_api::uses(doc, tag)` answers from a reverse index of the map's
references, cached in the document by its revision (`TagDoc::rev`: a
reference edit changes the index without changing the document's
shape):

- the tags that refer to it, and up through them to object tags;
- the placements whose palette entry reaches it;
- when paired, the live objects whose definition reaches it.

The panel lists them and the viewport outlines them. Each tag node's
header shows the count ("shared by 14 placements, 3 tags"), because that
is what an edit to it changes.

### Only here, everywhere on this map, in every map

A tag belongs to everything that uses it, on every map. **Edits apply to**
says whose the next edits are, in the same words and the same place on a
tag's form, its bytes, and a material's, a model's and an effect's page:

```text
 Edits apply to [Everywhere on this map v]      (invented values)
   Only here                                             ⌥⌘E
 * Everywhere on this map
   In every map
 ------------------------------------------------------------
   Back to shared                a tag of the map's own only
   Open the shared tag
 ------------------------------------------------------------
 3 things use it on coagulation
   [Find]                        when there are over 8
   [x] Weapons 3 battle_rifle              Show in the World
   [ ] Weapons 7 battle_rifle
   [ ] Weapons 9 battle_rifle
   A copy takes 12 KB of tag memory, with 1.2 MB left,
   300 KB on the original Xbox
```

| Scope | What an edit is | Where it is kept |
|---|---|---|
| **Only here** | Of a copy, that the ticked uses alone have | `new` with `like` lines in the map's package, or the map's file |
| **Everywhere on this map** | Of the tag, for this map | A `set` line with `maps: [the map]` ([editor-tags.md](editor-tags.md#everywhere-or-one-level)) |
| **In every map** | Of the tag, for every map that has it | A `set` line for all maps |

The ticked uses are what is selected on the level, until others are ticked.
A use is one of these (`app/own_tags.rs`, `Use`):

| Use | Is | Can have its own |
|---|---|---|
| A placement | A row the level places: a weapon, a vehicle, scenery, a sound, a decal | Yes |
| A structure's | All faces of one structure with one shader, or an entry of another of its lists | Yes |
| The level's | What the level itself names, such as its sky or a squad's character | No, by name |

**Only here** (`App::make_own`) copies the tag and the tags between the use
and it, since each of those has to name the copy below it. Everything else
the chain names stays shared. A copy is named after the map,
`objects\weapons\rifle\battle_rifle\battle_rifle__coagulation`, with `_2` and
on for the next, in the folder of the package it is saved to
([package-paths.md](../../formats/content/package-paths.md)). A copy that the use has already is not made again, and with
one use only there is nothing to copy: the edits are the map's. It is one
undo step.

**Back to shared** (`App::share_again`) gives the uses the shared tag, and
drops the copies that nothing has any more, in one step. A tag above it that
was edited too stays the map's own. In a map file that was built with the
copies they are tags like any other, known by their names. Those stay in the
file unused.

A placement and a picked wall have both in Properties. They are in the Tag
menu, ⌥⌘E opens **Edits apply to**, and an agent has `tag.own.*`
([agent-api-methods-tags.md](agent-api/agent-api-methods-tags.md)).

**What it is saved as.** A map writer cannot add a tag, so a map with copies
is built:

| Save | The copies |
|---|---|
| Into the map's package | `new` tags with `like`, so the package holds none of the game, and `set` lines for what was changed. Given back, they come out of it |
| Save as, Export, the map package | The level is written without them and a build over its bytes adds them (`scenario_edit::save_job`). Only a whole map is written |
| Play | The same build on the play copy |
| Export for the original Xbox | The same document, with its copies and structure lines, goes to the export (`brought_into`), which checks it at its own limit |

On open, `app/level_file.rs` makes the package copies' full paths available
to the saved level, so its placements resolve to the copied tags.

A structure stays where it is in the file: a save changes which tag one of
its lists names, and nothing else of it
([tag-workspace.md](../../tools/workspace/tag-workspace.md#a-structures-references)).

**Limits.** Each is refused by name before anything changes:

| Limit | Is |
|---|---|
| Tag memory | What the map has left, by its kind (`CacheTarget::metadata_limit`). The refusal says the bytes a copy takes, what is left and the limit. The original Xbox's room is said beside it and refused at its export |
| A palette | One entry for each copied object, by the rule for full lists ([scenario-editor.md](../../tools/scenario-edit/scenario-editor.md) section 6) |
| A tag from a file | One file is one tag: it is brought in again for another |
| A reference in bytes no field names, or deep in a structure's lists | It can't name a copy |

A copied `snd!` shares its rows of the level's sound table with the tag it is
of. For one wall of a structure alone, drop the copied material on it with the
Geometry tool.

### Undo, save and live apply

Edits from the inspector are the Tags tool's `TagAction`s and the
Scenario tool's commands, and save as those do.

- **One undo timeline for the map.** The scenario session, the tag
  document, the level's events ([events.md](events.md), "Undo"), the moves
  of its ready-made structures ([structure-pack.md](structure-pack.md#moved-by-hand)),
  the changes of its [picture and words](design/level-picture.md), and its
  colours and pictures changed together
  ([colour.md](design/colour.md#change-many)) number
  their steps on one counter (`TagDoc::step_clock`,
  `Session::share_steps`), and the numbers are the order. Cmd+Z in the
  Scenario or Tags tool undoes the last thing done to the map, in
  whichever of them it was; redo takes the oldest undone step, unless a
  newer one was made after it was undone. Colours and pictures kept together
  are in two histories and one step (`App::pictures_go_with`). With the Fog,
  the Light or the Water tool in hand the edits of that tool's own documents
  are in it too ([environment-state.md](environment-state.md#undo)). A drag stays one step until
  another document of the map takes one. `doc.undo {"doc": "map"}` and
  `{"doc": "tags"}` name the same timeline. A tag's tab steps that tag's
  edits alone, and a browsed map's draft has a stack of its own
  (`app/map_undo.rs`). A model's page steps the timeline with the steps of
  the meshes in it (`EditOwner::Model`, `App::model_step`): the geometry
  session numbers its steps on the same counter. The map's own has them too
  while no mesh is open.
- **Live apply.** With a paired game in Edit, each edit goes to the game
  by its effect (live-mirror.md, "How an edit applies"): the same
  chips, the same pending list, the same session rules. **Only here**
  takes effect after a reload: it adds tags.

The scenario tag keeps one owner. Its placement blocks are the Scenario
commands'; its other fields show in the inspector read-only until a
definition names them, as the Tags tool has it.

## The layout

The bar holds a tab for each open document, the map's among them. The map
keeps the viewport visible while you work with tags.

| Window | Where it docks |
|---|---|
| Scene, Tags and Maps | Tabs in the left column |
| Viewport | Centre |
| Inspector | Right, with placement or tag fields |
| Log and Game | Tabs in the bottom dock |

Opening a tag from the Library shows it in the Bench, including tags
with no placement, such as globals, HUD, UI, sounds and shared caches.
The Map workspace keeps the original three window IDs so a saved layout
loads. `ToolKind::Tags` is the Tags tab's editing context. The `tag.*`,
`scenario.*` and `doc.*` methods keep their parameters.

## Halo 1 tags

Halo 1 content reaches the editor in two forms, and both get the
inspector above.

### Converted maps

A converted map is a Halo 2 map, so clicking and editing work with no
change. What is added is where each tag came from and where an edit is
kept.

**Provenance.** The converter writes a sidecar into the package,
`provenance.json`, listing for each built tag its Halo 1 source tags
(group and name), and for each field a builder notes: the Halo 1 field it
was computed from, or "role" (a Halo 2 value, as `h1_objects::provenance`
records today), or "default". Builders gain `provenance::note_source`
beside `note`; a field no builder notes has no entry.

The inspector shows the Halo 1 source tag beside the converted one, read
from the Halo 1 disc when it is open, and each field's origin:

| Origin | Shown as |
|---|---|
| computed from a Halo 1 field | the Halo 1 field and its value beside it, with a jump |
| a Halo 2 role value | "from Halo 2 (`<base map>`)" |
| a default | "default" |
| not noted | "origin not recorded" |
| a Halo 1 field nothing was computed from | in the Halo 1 tag's panel: "not used by the conversion" |

Nothing is inferred from matching names or values. A field with no
recorded origin says so.

**Where an edit lands.** In a source override, which the converter
applies again on every rebuild. A converted map is rebuilt whenever the
converter changes, so an edit kept only in the built map would be lost
without a word. The override is a file in the data root,
`<data>/h1-overrides/<halo 1 map>.toml`, keyed by the origin's
`source_sha256`, with two kinds of entry:

- **Converted-tag overrides.** An edit made on a built tag: its group
  and name, the field path, the value, and `was` (the converter's value
  when the edit was made). The converter applies them last
  (`h1_convert::overrides::apply`). On a rebuild, an entry whose path does
  not resolve fails the build naming it; an entry whose `was` differs
  from the fresh value is applied and listed in the build report as
  "the conversion changed under this edit", with both values. The editor
  shows that list and lets each entry be kept, dropped or re-pointed.
- **Halo 1 source overrides.** An edit made on the Halo 1 tag (below).
  The converter applies them to the Halo 1 map's bytes in memory before
  converting, so the change goes through the conversion as any source
  value does.

Editing a built tag in the inspector writes the document and a
converted-tag override in one undo step. Saving writes the package and
the override file. Live apply of a built-tag edit is a poke like any
other. Live apply of a Halo 1 source edit is: re-import the level
(`h2 import halo1 --only`), diff the new map against the one the game holds,
send the changed fields as pokes, and put what cannot be poked under
Reload.

The Halo 1 sandbox as a layer over every map
([shared-map.md](../../games/h1-runtime/shared-map.md)) is a design. When it is built,
an override names the layer's build as its target the same way, and an
edit to a layer tag is kept once, not per map.

### Halo 1 maps in their own format

With a Halo 1 source open, its maps open from the Browser, read-only
today. Clicking a Halo 1 placement shows its Halo 1 tag chain: the
object tag, its model, collision, physics and animation tags, its
weapon, projectile, effect and damage tags, its shaders and bitmaps, as
the Halo 1 references name them, with **All references** as above.

It is editable. An edit is a Halo 1 source override, saved in the same
override file, undone on a document of its own (`doc: "h1"`). The map on
the disc is never written. The import (`h2 import halo1`) reads the disc and the
override.

What `h1-map` has: the header, the zlib stream inflated once, the tag
index and tag array, the scenario's BSP list and multiplayer placements,
BSP regions and collision, bitmaps (`H1Map`, `scenario`, `bsp`,
`bitmap`). `h1_objects::h1` reads the object groups the converter carries,
with hand-written offsets. What is missing:

| Missing | Needed for |
|---|---|
| A Halo 1 field registry (`h1_map::registry`): each group's root and block layout, fields tiling every byte, named where [objects.md](../../games/h1/objects/objects.md) and the readers have evidence, typed spans elsewhere | the field panel; walking blocks; `tag.refs` on a Halo 1 tag |
| A patch overlay on `H1Map` (`H1Map::with_patches`): same-length field writes over the decompressed image | Halo 1 source overrides; the converter reading an edited map |
| A reference walk and reverse index for Halo 1 tags | the chain, "where is this used" |
| Readers for the model and sky tags (editor.md, "Packages and Halo 1 in the Maps list") | drawing the object clicked on; until then a Halo 1 placement is its glyph |
| A writer (`h1_map::write`): the patched image deflated behind its header, with whatever the header checks | **Save as a Halo 1 map** |
| Block growth, new tags, new strings | not designed; an edit that needs them is refused with the reason |

**Save as a Halo 1 map** is the last slice and the least needed: nothing
in h2recomp runs a Halo 1 map, so the override file is the save that
matters. It exists for other tools.

## Interfaces

New methods on the editor's socket, through providers
([agent-api.md](agent-api/agent-api.md), "Extension points").

| Method | Params | Result |
|---|---|---|
| `scenario.select` | gains `{object}` (a live handle) and `{tag}` | the selection: placement, object, tag |
| `tag.chain` | `{block, index}`, `{object}` or `{tag}`; `depth?` | the tree: each node's `tag`, `group`, `name`, `via` (the field path that names it), `where` (`here`, `shared`), `uses` |
| `tag.uses` | `{tag}` | `{tags, placements, objects}`; `highlight?: true` outlines them in the viewport |
| `tag.own.read`, `tag.own.list`, `tag.own.make`, `tag.own.share` | [agent-api-methods-tags.md](agent-api/agent-api-methods-tags.md) | who uses the tag and what a copy takes; the copies made; `REFUSED` with the reason |
| `nav.status`, `nav.back`, `nav.forward`, `nav.go` | `nav.go {tag, path?}` | the shown tag, the breadcrumbs, whether back and forward can step |
| `tag.origin` | `{tag, path?}` | a converted tag's Halo 1 sources and each field's origin; `REFUSED` on a map with no provenance |
| `h1.list`, `h1.read`, `h1.refs`, `h1.set` | as `tag.list`, `tag.read`, `tag.refs`, `tag.set`, on the open Halo 1 map | the same shapes; `h1.set` is one undo step on `doc: "h1"` |
| `override.list`, `override.drop`, `override.retarget` | `{map?}`, `{id}`, `{id, tag, path}` | the override file's entries, each with `kind`, `tag`, `path`, `value`, `was`, `state` (`applied`, `changed`, `unresolved`) |

`tag.set` on a converted map also writes the override entry and returns
its id. `doc.save` of a map with tags of its own takes the builder path.

## Slices

Each ships something the user sees. Lanes write code and tests on
invented maps (the scenario crate's fixture, `h1_map::testing::build`);
the coordinator runs them.

| Slice | Ships | Acceptance |
|---|---|---|
| **C1** Click a placement, edit its tags | `app::Selection`; `tag_api::chain`; the inspector's Tags section over `fields::panel`; `tag.chain` | fixture: a placement's chain lists its object, `hlmt` and `mode`; an edit made in the inspector and the same `tag.set` make identical documents and byte-identical saves |
| **C2** Navigate | jump, breadcrumbs, `NavHistory`, `nav.*` | jump, back, forward return to the same tag and field; a viewport pick pushes one entry |
| **C3** Where is this used | the reverse index, `tag.uses`, the outline, the shared count on each node | fixture with two placements on one tag: both listed and outlined; the index rebuilds after a block edit |
| **C4** One tool (built) | the timeline (`app/map_undo.rs`); the Map workspace ([editor.md](editor.md)) | undo crosses a placement move and a tag edit in order; a saved layout from before loads; every `tag.*`, `scenario.*`, `doc.*` example still passes (`every_method_in_methods_has_a_test`) |
| **C5** Click a live object (built) | the pick (`play/select.rs`), the In the game section, tag edits sent live ([realtime-edits.md](realtime-edits.md)) | picking a live object selects its placement; a loose one selects its tag; the section reads the shown sample (`play::live_object::tests`, `viewport::live_click_tests`) |
| **C6** Only here (built) | `app/own_tags.rs`, `ui/screens/tag/reach.rs`, `api/own_tags.rs`; the build that finishes a save (`scenario_edit::save_job`); structure references (`workspace/src/structure_edit.rs`) | fixture: the placement's chain is new tags, the other placement's is untouched; the saved map reads back with both; undo restores one chain; refused at the tag-memory bound (`app/own_tags_tests.rs`, `api/tests/own_tags_tests.rs`, `structure_edit_tests.rs`) |
| **H1** Converted tags show their source | `provenance.json` with tag sources; `provenance::note_source` on the first builders (weapons, projectiles); `tag.origin`; the source tag beside the built one | invented Halo 1 map converted: each built tag lists its sources; an unnoted field answers "origin not recorded" |
| **H2** Halo 1 tags in the inspector | `h1_map::registry`; the Halo 1 reference walk; the chain on a Halo 1 map; `h1.list`, `h1.read`, `h1.refs` | the registry tiles every byte of every tag of an invented map; opt-in, of the user's Halo 1 disc |
| **H3** Edit Halo 1 tags | `H1Map::with_patches`; the override file; `h1.set`; the converter reading overrides; rebuild, diff, poke | an `h1.set` changes the converted map's field and nothing else; undo removes the entry; the disc file's hash is unchanged |
| **H4** Edits to converted tags survive a rebuild | converted-tag overrides, `h1_convert::overrides::apply`, the `changed` and `unresolved` states, `override.*` | rebuild keeps the edit; a changed converter value is listed with both values; an unresolved path fails the build by name |
| **H5** Save as a Halo 1 map | `h1_map::write` | an unpatched map written and read back equals its source image; a patched one differs in the patched bytes only |

C1 to C4 need no game. H1 to H4 need no game and no Halo 2 disc in
their tests.

## Rules and limits

- An edit to a shared tag says how many objects it changes before the
  first write.
- **Only here** never changes another placement's tags.
- A map on a disc is never written; saves go to a new file, a package or
  an override, none inside a Git checkout.
- An edit to a converted map is in an override the converter applies
  again. A rebuild never drops one quietly: it applies it, lists it as
  changed, or fails naming it.
- A Halo 1 field's Halo 2 counterpart is what the converter recorded. No
  recorded counterpart is shown as none.
- Override files hold values from the user's disc (`was`), so they are
  user output.
- The field inspector edits structure BSP and lightmap tags (`sbsp`,
  `ltmp`) in their own region. Their blocks use the original allocation.

## Evidence

- **Code**: the built parts are as "What exists" cites them.
- **Code**: `MapEditor` does not add tags, and the builder does, so a save with tags to add is built
  (editor.md, "Tag bundles"; map-builder.md, "Adding tags to a pinned
  map"). The converter's maps, which add tags this way, load and play
  ([multiplayer.md](../../games/h1/multiplayer/multiplayer.md)).
- **Code**: `h1-map` has no writer (`crates/games/h1-map/src/lib.rs`).
- **Test**: one timeline: `placements_and_tag_edits_undo_and_redo_in_the_order_made`,
  `a_step_made_after_an_undo_leaves_older_undone_steps_behind`,
  `a_browsed_maps_draft_keeps_its_own_stack`, `a_tag_edit_ends_a_drag`
  (studio, `app/map_undo_tests.rs`),
  `steps_are_numbered_on_a_shared_counter_and_keep_their_number`
  (scenario-edit).
- **Design**: the override file and its two kinds, the provenance sidecar,
  the layout.
- **S**: that a retail map (not a converted one) with added tags loads in
  the game; that a deflated Halo 1 image with its header is all a Halo 1
  map needs; that rebuilding a converted map is quick enough to sit
  behind an edit.

## Not verified

- A retail map saved with a tag of its own, loaded by the game.
- A mix saved in the Sound screen over a copied `snd!`. A sound's own form
  edits the copy.
- The time of a rebuild after a Halo 1 source edit.
- How many built fields the builders can note an origin for.

## Related

- [live-mirror.md](../live-mirror/live-mirror.md): the stream, live edit and its rules.
- [editor.md](editor.md), "Tags" and "The window";
  [scenario-editor.md](../../tools/scenario-edit/scenario-editor.md).
- [map-builder.md](../../formats/map/map-builder.md): adding tags.
- [rebuild.md](../../games/h1/objects/rebuild.md), [objects.md](../../games/h1/objects/objects.md),
  [map-format.md](../../games/h1/assets/map-format.md): the Halo 1 side.
