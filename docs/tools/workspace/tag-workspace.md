# The tag workspace: Studio as the whole tools suite

Status: In progress. Built: the tag repository and its extraction versions ([tag-repo.md](../../formats/tags/tag-repo.md)); Studio's first start (W3: the start page, `workspace.*`, the game's `maps.load` rescan); edit files over the tree, the layers with the authored layer, projects (a package's `map` item) and the build of a project into its map package, `onto` adding new tags, with the stage and the Pogo as its kits (`kits = ["stage", "pogo"]`; the Pogo's files built in or read from a folder) (`project.*`, `edits.*`, `h2 tags project`, `h2 tags edits`); `doc.open {project}` with saves written as edit lines, and `project.play` (W5); tags as text with unknown fields refused by their nearest name, and the one importer signature with the WAV and PNG importers on it (W7: `workspace::importer`, `h2 tags import`, Studio's `import.sound` and `import.bitmap`; a mesh and a triangle soup are not on it yet); the incremental cache with laid trees, so a one-tag change lays out one tag (W6: `workspace::cache`, `tag_repo_build::to_tag_set_reusing`); the campaign cards and the fonts' icon sets and gear as package kits run by the one rewrite, with no cache of their own (part of W8: `workspace::kits`). Not built: a rebuild on save (Studio's save writes the lines only), import layers' store (W9), the incremental cache's raw-region and closure reuse (W6), `ContentKit` and `KitRewrite` (the rest of W4), `h2` and Studio passing a checkout's Pogo folder (both pass the built-in files). None of the built parts has run on the disc yet. "Open questions" records the owner's decisions.
Code: `crates/formats/tags/src/repo` (the tree, closure), `crates/formats/tag-repo-build/src` (extraction, `to_tag_set` and `to_tag_set_reusing`, laid trees in `laid.rs`, `onto_retail_adding`), `crates/tools/workspace/src/{edits.rs, layer.rs, authored.rs, project.rs, project_build.rs, cache.rs, maps.rs}` (edit files, layers, the authored layer, projects, the build, its cache, the `map` item), `crates/tools/workspace/src/stage/project_kit.rs` (the stage as a kit), `crates/tools/workspace/src/pogo_kit.rs` (the Pogo as a kit), `crates/tools/content-kit/src/source.rs` (`Files`: the Pogo's files built in or from a folder), `crates/apps/studio/src/api/{workspace.rs, projects.rs, docs.rs}` (`workspace.*`, `project.*`, `edits.*`, `doc.open {project}`), `crates/apps/studio/src/app/edit_target.rs` (a project's edit lines), `crates/apps/h2-tools/src/{tag_repo_cmd.rs, tag_project_cmd.rs}` (`h2 tags`). Tests: `crates/formats/tag-repo-build/src/tests.rs`, `crates/tools/workspace/src/{tests.rs, edits_tests.rs, project_tests.rs}`, `crates/apps/studio/src/api/tests.rs` (`projects_and_edit_files_resolve_over_an_invented_tree`), `crates/formats/tag-repo-build/tests/tag_repo.rs` (`#[ignore]`, the disc).
Switch: none.

Studio is the one tool for content: it edits levels (the scenario tool),
edits tags (the Tags tool), views and imports assets, and builds maps.
Those were four or five separate programs for the retail game. The move
that makes it one is the source of truth: content stops being patches to
`.map` files and becomes a tree of loose tags on the user's machine, plus
our own sources in this repository. The first time Studio starts, the user
gives it their disc and it extracts every tag; it extracts again when our
knowledge of the formats grows. Maps are built from the tree. The rule
that must hold: the tree is game data, lives under the data root, and
nothing of it, its hashes or its lists is ever in Git.

The suite is four more pages on this one: the [content stage](../../apps/studio/content-stage.md),
the first map built this way; [live editors](../../apps/studio/live-editors.md), an editor
and a preview for every kind of tag; the [game view](../../apps/studio/game-view.md), the
game's picture inside Studio; and [playtest](../../apps/studio/playtest.md), bot matches
on the map being edited. "Build slices" orders the slices of all five.

## What exists

| Need | What there is | State |
|---|---|---|
| A loose tag, position independent, one file per tag | `tags::repo::LooseTag`, `format::{encode, decode}` | built; deterministic bytes |
| The tree on disk, raw resources by hash, per-map manifests and variants | `tags::repo::TagRepo`, `store_map`, `h2 tags extract` | built; the whole disc extracts with no tag refused ([tag-repo.md](../../formats/tags/tag-repo.md), "Proof") |
| Extraction versions: re-extract only what a better layout or a changed disc moved, resumable per map | `extract.toml`, `tag_repo_build::extract::{plan, update}`, `TagRepo::settle`, `h2 tags extract --update` | built; tested on invented maps, not yet run on the disc ([tag-repo.md](../../formats/tags/tag-repo.md), "Versions") |
| One trait over a map and a tree | `tags::repo::TagSource` (`MapSource`, `TagRepo`) | built |
| A map from a set of tags, by closure from the globals and a scenario | `closure`, `build::to_tag_set`, `build::from_repo`, `map::build::TagSet::build`, `h2 tags build` | built; two retail maps rebuild with every reached tag identical in canonical form |
| A retail map with only its movable tags rebuilt | `build::onto_retail` (`--onto`) | built; a map with its movable tags moved ran in the game ([tag-schema.md](../../formats/tags/tag-schema.md), "Load test") |
| A map of ours over a retail base's globals | `h1_convert::scratch::{build, LevelSource}`, `h1_campaign::scratch` | built; converted Halo 1 maps are the only from-scratch maps the game has loaded |
| Typed tag fields with defaults | `tags::defs` ([tag-definitions.md](../../formats/tags/tag-definitions.md)) | built for the groups the Halo 1 converter writes |
| Writers for our own assets | `h1_assets::models::mode::convert_model` (a `mode`), `collision_build` (a collision BSP), `mopp::build_structure`, `pathfind::generate`, `tags::rgba_bitmap` and `content_kit::texture::bitmap` (a `bitm`), `h1_convert::shad::Library` (a `shad` on a retail template), `tag_writers::sounds::merge_sound` (the gestalt) | built |
| Content added to a map | each kit patches a map: `content_kit::inject::add_pogo`, `firefight_kit::build_package`, `ui_kit::inject::tag::add_screens`, `campaign_cards::add_cards`, the font and gear rewrites; most run as a `vfs::Rewrite` when the game first reads the map | built; no shared shape |
| Tag editing | Studio's Tags and scenario tools on an open `.map`, saved as a patch package ([scenario-editor.md](../scenario-edit/scenario-editor.md)); `tag.export` and `tag.import` move `.h2tag` bundles between maps and only replace tags a map already has | built |
| Edit files on loose tags | `workspace::edits` (`Edited`, `apply`, `set_line`), over the `edits` builder's format | built; invented tags |
| Layers, projects, the build | `workspace::project` (`Roots`, `open_stack`, `load`), `workspace::project_build` (`Kit`, `build`, `write`) | built; invented trees, not run on the disc |
| Our own tags as a layer | `workspace::authored` (`make`, `keep`): the `tag` items a map takes, generated under `<data>/workspace/generated/` | built; invented trees |

What is missing: a save that also rebuilds, import layers' store, the kits other than the
stage as steps, and a build fast enough to run on every save.

## How it works

### The tree and its versions

The tree is `tags::repo`'s repository, in the layout
[tag-repo.md](../../formats/tags/tag-repo.md) records. Its root is Studio's
`tags_root` setting: `<data>/tags/` unless set, and on the owner's
machine a folder on the builds volume. It is read-only to every
tool but the extractor: a cache that the disc and the extractor
reproduce. Beside it the extractor keeps `extract.toml`
([tag-repo.md](../../formats/tags/tag-repo.md), "Versions"):

- `tag_repo_build::EXTRACT_VERSION` and the tag file format version the
  tree was extracted under;
- the disc's identity (the SHA-256 of each map file, as packages name a
  base) and which maps are extracted, with the set of each: the Halo 2
  disc's, or the Multiplayer Map Pack's ("The Map Pack");
- per map and group, the layout hash (`tags::schema::hash`) its tags
  were extracted under, and its counts of tags, lossy tags and refused
  tags.

`tag_repo_build::extract::plan` compares that file with the running build
and the disc and gives the work: a map never extracted, a map whose file
changed, and for a group whose layout hash moved, that group's tags
only. A format or extractor version change re-extracts everything.
Extraction is per map and resumable; a map is recorded after its
manifest, so an interrupted run redoes one map. This is "the engine has new
things": a better `sbsp` layout, a newly described block or a new
raw-size pairing shows up as a moved layout hash and the tags that gain
from it are taken again.

**First start.** Choose **Tag Repository** on Studio Home. If a
repository exists, Studio opens its browser. Otherwise choose a
Halo 2 source and select **Extract every map**. The setup shows the
input size and repository path, and the status line shows progress
while you work. Studio offers the current source, `H2_DISC`, or
`disc/halo2.iso` as a starting path.

On later starts, Studio keeps the repository available while stale
maps re-extract in the background. `workspace.extract` exposes the
same extraction to headless clients.

**The Map Pack.** Its maps go into the same tree after the disc's, each
marked `mappack` in `extract.toml` ([tag-repo.md](../../formats/tags/tag-repo.md),
"The Map Pack"). An extraction finds the pack from the window's open one,
the recorded one (`MapPack=` beside `Disc=`), `$H2_MAPPACK_ISO` or the image
beside the disc, then the copy installed under the data root. Opening a
pack in a window with a tree plans its maps at once. `workspace.status`
reports `mappack`, `tree.mappack_maps` and each planned map's `set`.

**The h2x maps.** The Xbox-format maps in `h2x/` beside the disc image (or
`$H2_H2X_DIR`; `H2_H2X=0` leaves them out) are extracted with the disc's,
each marked `h2x` ([tag-repo.md](../../formats/tags/tag-repo.md), "h2x
maps"). `workspace.status` reports `tree.h2x_maps`.

**Size and cleanup.** The whole disc is about 2.7 GB of tag files and
raw resources. The generated and imported layers, build caches and
outputs add to it under `<data>/workspace/`. The builds volume has a
quota, so the workspace accounts for itself: `workspace.status` gives
the bytes of the tree, each layer, each project's cache and each
output; `workspace.prune` removes raw resources no tag file, manifest or
extent table (the store's and the level images') names
([tag-repo.md](../../formats/tags/tag-repo.md), "Pruning raw resources"), authored layers no project's stack asks for
(`project::wanted_layers`; when a stack does not open, every layer is
kept and `generated_why` says why) and build caches unused for a week,
and `cargo xtask prune` calls it. Outputs are not pruned: the map items
name what they build. The tree
itself is never pruned in part: it is deleted whole and extracted
again.

### Layers

A build reads tags through the project's stack
(`workspace::project::open_stack`), top first:

| # | Layer | Where | Type | State |
|---|---|---|---|---|
| 1 | Edits (below), applied to the tag the layers under them give | the project's edit files | `edits::Edited` | built |
| 2 | Authored tags: the `tag` items (YAML) of the packages that take the map by name, made over layers 3 and 4 | `<data>/workspace/generated/<fingerprint>/`, a tag repository | `authored::keep` (`TagRepo`), `authored::InMemory` when not written | built |
| 3 | Imported maps, in the project's `imports` order | `<data>/workspace/imports/<name>/`, a tag repository | `TagRepo` in `Layered` | read; stored by `workspace.import` (W9) |
| 4 | The tree, with the base map's variants | `tags_root` | `TagRepo::for_map` in `Layered` | built |

`Layered` gives a tag from the first layer that holds it. A missing tree,
a tree without the base map, an import layer that is not there and an
edit file that is not there are errors naming the path.

The authored layer is our own tags, committed as sources only and
generated on each machine (`workspace::authored`):

| Step | What |
|---|---|
| Sources | each `tag` item (`<path>.<group>.yaml`, the `tag` builder's `like`, `block`, `fields`, `borrow`) whose `maps` names the map |
| Made | `tagitem::loose` over layers 3 and 4: `like` and `borrow` read them, `borrow`'s candidates are the base's tags; `replaces` is refused by name |
| Refused | a path a lower layer holds, a path two items add, an item that does not build; each names the package and item |
| Fingerprint | SHA-256 over `AUTHORED_VERSION` and each made tag's canonical bytes |
| Kept | `<data>/workspace/generated/<fingerprint>/`, written once through a temporary directory, whole when `complete.txt` is there; `project.read` and `edits.check` hold it in memory and write nothing | `LevelSource` in
`h1_convert::scratch` is this with two layers; the converter moves onto
`Layered`.

### Edits are data

A package `edits` item may name one tag as `tag = "<group>:<path>"`.
Its edit lines must address that tag. The builder checks the item's map
selection, then looks up the tag in the current map index. Only maps
with a local copy receive the patch.

A bare tag path is item metadata. An `edits` item without a
group-qualified marker expects every tag in its source
to exist on each selected map. Both forms report invalid fields.

For **Play**, Studio builds the package and its required packages into
a private map override. The `studio-package-map` file beside that map
names its resolved level. The game's package rewrite serves those
bytes directly and passes them to its observers. Other maps use the
enabled package set as usual.

A change to a tag that exists (a retail weapon's field, a placement, a
HUD widget) is a line in an edit file, not a patched map and not a copy
of the tag:

```yaml
# assets/tag-edits/<name>.yaml (ours, in Git) or <data>/workspace/edits/ (the user's)
- tag: <group>:<path>
  was: <content hash of the tag the edit was made on>   # local files only
  set:
    - {path: "barrels[0].rounds_per_second.upper", value: 12.0}
    - {path: rounds_per_second, from: 8.0, value: 10.0}   # a mod's line: the value it replaces
    - {path: "barrels[0].+0x14", from: "00000000", value: "0000803f"}   # raw bytes at an offset
    - {path: "functions[0].default_function#data", from: <SHA-256>, value: "0108..."}   # a payload
  block:
    - {path: magazines, op: add, like: 0}
    - {path: magazines, op: remove, index: 2}
    - {path: magazines, op: move, index: 0, to: 1}
```

| Line | Says | Guard (`from`) |
|---|---|---|
| `set` of a field | its value, as `tag.read` shows it | the value it replaces |
| `set` of `char[n]` | a string of up to `n - 1` printable ASCII characters, padded with NULs | the visible string up to the first NUL |
| `set` of `<element>.+0x<offset>` | raw bytes at that offset of the element, hex: a field the definition has no name for | the bytes it replaces, hex |
| `set` of `<field>#data` | a data reference's payload (a curve, a blob), hex, at any length | the SHA-256 of the payload it replaces |
| `block` `add` / `remove` / `move` | a new element (a copy of `like`, else defaults), a removed one, element `index` moved to slot `to` | none |

| Home | A project names it | `was` |
|---|---|---|
| `assets/tag-edits/<name>.yaml`, in Git | `assets/tag-edits/<name>.yaml` | refused: our numbers and names only |
| `<data>/workspace/edits/<name>.yaml` | `<name>` | `edits::loose_hash`: SHA-256 of `tags::defs::canonical` of the tag |
| `<data>/workspace/edits/<project>.yaml`, the project's own | not named: applies last when it exists | as above |

`workspace::edits::apply` runs an entry on a `LooseTag` through the same
field paths as `tag.set` (`tags::defs::{decode, encode}`), `block` lines
first. Files apply in the project's order, entries in file order. `was`
and `from` are checked against the tag as the layers give it, below every
edit file, so two files that set different fields of one tag both apply,
and the later of two that set one field wins and is listed
(`Edited::overrides`, the receipt's `overrides`). An edit keeps the tag's
losses: it does not make a lossy tag exact.

A flag field's value is a list of its bits by name; a bit the definition
leaves unnamed is `bit<N>`, the form Studio shows, so a `from` of
`[bit2]` guards a field holding 4 (`edit::to_val`).

The cache keeps equal lists of several tags once, in the bytes of one of
them. In a package's build a tag that is edited, or copied with `like`, gets
a copy of each list another tag keeps for it (`Cx::read_owned_block`), so a
line can name any element, and the other tags stay as they are.

#### A structure's references

A level's structure (`sbsp`) stays where it is in the map's file, so a
build cannot lay it out anew. Which tag an entry of one of its own lists
names can change, by a `set` line in the package's entry for it:

```yaml
- tag: sbsp:scenarios\multi\example\example
  set:
    - {path: "materials[12].shader", from: 'shad:a\wall', value: 'shad:a\wall__example'}
```

`workspace/src/structure_edit.rs` checks `from`, then writes the eight
bytes of the reference over. A number, a list's length, an entry of a
list inside a list and `was` are refused by name.

What stops a build, each with the file, the entry's line and the tag
(`edits::Problem`):

| Problem | Seen |
|---|---|
| bad YAML, a group with no definition, a path the definition lacks, a `was` in a Git file | when the file is read |
| a tag no layer holds, a stale `was`, a `from` the field does not hold, an element that is not there, a value the field does not take | when the tag is applied (`Edited::check`, every read) |

No edit is dropped. In the game's package build a `from` the field does
not hold turns the package off for that map with its reason instead
([asset-store.md](asset-store.md), "Mods and packages"). Files in Git hold our own numbers and names
only, as `content/ui/retail-edits/` does for screens
([ui-in-maps.md](../../extensions/game/ui-in-maps.md), "Retail edits as data").

`edits::set_line` (`edits.set`, `h2 tags edits set`) writes one `set`
line into a local file: it replaces the line for the same field of the
file's last entry for the tag, else joins that entry, else starts one,
and with a project records the tag's hash under its layers as `was`. An
entry made on another hash is refused. A local file is written whole, so
comments are for files in Git.

Studio's document is the open map with a draft per tag and undo. Save
writes the draft as patches in the write target's package (below,
`patch_layers::file_layers`): a tag's list changes as one new `block`
patch appended after the patches it builds on, each field as the `set`
patch that holds it for the maps the edit was for, every map or the open
one alone (updated), or a new one (after the tag's
new `block` patch when it has one, since the line's index is after
those lines), and a field taken back to the disc's value out of the
package. The scenario tool's placement edits are edit lines on the
`scnr`.

### Patches

An edit made with a package chosen is a **patch** in that package's
`patches.yaml` (`workspace::patches`, `app/patch_store.rs`; the package
`scratch` takes edits when none is chosen). A patch holds `id` (`p-NNNN`),
`label`, `tag` (`group:path`), `maps`, `on` and one op: `set` (with the
`from` it was made over, a guard; fields, raw bytes at an offset and data
payloads, as in the table above), `block` (`add`, `remove`, `move`), `raw`,
`new` or `take`.

`maps` is a class word (`all`, `multiplayer`, `campaign`, `mainmenu`,
`shared`) or a list of map names, as a package item's `maps`. An edit made
from the repository applies to every map that has the tag (`all`); one made
from a level applies to that map, and its row is drawn in the warning
colour. A patch's scope resolves over the tree before anything is built
(`patches::resolve`):

| Outcome | When |
|---|---|
| applies | the map holds the tag and the guard reads as the patch expects |
| skipped | the map holds the tag but its value is not the `from` (a variant): named with what it holds |
| lacks | the map has no such tag; counted for a class word or a list, not for `all` |

The count reads `21 of 23, 2 variants, skipped 05a, 05b: was 6, not in 3
maps`, and `patches.picker` answers it for each scope before one is chosen. A
skip is decided per patch, because the builder's own refusal would turn a
whole package off for a map. **Rescope** rewrites `maps`; **Revert**
removes the patch; a patch that is off (`on: false`) lowers to nothing.

Studio shows a patch as the change it makes, in words: in the Changes pane
beside a tag, and on a package's page with its
([tag-fields.md](../../apps/studio/tag-fields.md#changes),
[package.md](../../apps/studio/design/package.md#what-it-changes)).

`patches::lower` turns the applying patches into the package's items
(`patches/<id>.yaml`, each with its `maps` and `tag`), and `patches::receipt`
lists for each map the patches that apply, are skipped or lack the tag, and
the patches that are off. A `raw` patch scoped to some maps works on a
resource several maps share because a build is per map: its item names the
maps, and the build of another map never reads it. A `set`, and a `block`
on a `scnr`, takes effect live; the other ops need a reload.

#### New from this and Bring into

**Saves to** defaults to the working package. **Count** checks the chosen
package and **Write** uses that package for this operation. Changing the
text or package clears the count. The working package stays unchanged.

`new` and `take` put a tag into maps that do not hold it
(`app/patch_store/bring.rs`, `workspace::reach`). Each is a patch whose
package item is a `tag` item with a file derived from the list
(`patches/<id>.<group>.yaml`):

| Op | The file | The build |
|---|---|---|
| `new` with `like` (**New from this**) | `like: '<group>:<path>'`: the authored layer makes the copy over the tree | the copy is added; what it names that the map lacks is added with it |
| `new` with a `.glb` source on an `hlmt` (**Bring in a model**) | the package's own mesh file: a `model` item, not a `tag` one | the `model` builder adds the model and all it is made of ([structure-import.md](../../apps/studio/structure-import.md#a-model-of-its-own)) |
| `take` (**Bring into**) | `take: '<map>'`: the authored layer skips it | `project::open_stack` names it (a `taken` layer, in the build key) and checks the tree holds it; a fresh closure takes it as a root and an onto build adds it with what it reaches (`onto_retail_adding`). A converted level's take adds a `donor` layer first ([Taking from a converted level](#taking-from-a-converted-level)) |

A build over one of the disc's maps (the game's package build, a play copy)
reads a take from the tag tree too (`workspace::take`, `Assets::take`): the
tag and what it reaches that the map lacks are added. With no tree on the
machine, or with a blocker, the package is off for that map and the report
says why.

The package holds the key and the donor map, never the disc's bytes: the
tree supplies them. A Halo 2 donor must hold the tag as its main content (a
map that holds only a variant of it is skipped, named), and a map that holds
the tag already is skipped.

A later patch of the same list can change a tag an earlier `new` one makes
(`patches::resolve_after`), and any of the tags a model brought in is made of.
Its lines need no `from`: no map holds the tag, so
there is no value to check them against. Studio's copies for a look with its
own health are kept so ([model-tab.md](../../apps/studio/model-tab.md#a-look-with-its-own-health)).

In the browser **New from this** copies the open map's tag with its edits, and
files it in the package at once (`app/browser/new_tag.rs`). There is no tag
tree to walk: the level it is for has all the tag names. **Bring into** counts
by the lists of every map's tags
([web-editor.md](../../apps/studio-web/web-editor.md#every-maps-tags-at-once))
and writes the same `take`. What blocks one shows when the package is built,
which reads the donor's tags off the disc (`workspace::disc_assets`). Its donors
are the disc's levels, with no converted ones.

Before anything is written, `workspace::reach` walks the closure over each
map the patch applies to, stopping at a tag the map holds: the tags added,
the bytes of local raw resources copied in, the shared-cache pointers kept,
and what blocks the write, named: a tag in no layer, one not held exactly
(an alias, losses, a BSP region), a converted `snd!` with no samples in the
store and, for a copy, a group with no definition. A write with a blocker
is refused and nothing is written. A raw resource that points into
`single_player_shared.map` is listed as a note: the build keeps the
pointer, and whether a multiplayer session reads it is checked on a game.

Every edit of the document is written through the same journal
(`edit_target::sync_edit_lines`): the changed lines update or create `set`
patches, and an undo back to the original removes the lines the journal
wrote. A line already in the package stays, and choosing another write
target writes nothing: the new target gets only the edits made after it. An edit is
always a patch in a package; there is no project the edits go to quietly,
and no File > Save or Export map for it.

The journal writes each `set` line with a `from`: the value the file held
(`edit_lines::Walk::element`, read from the tag document's source bytes), so
a map that holds another value keeps it and the receipt says why. The write
target is one package; with none chosen it is `scratch`, made on the first
write (`App::patch_package`), and no picker asks first. Saving a variant, a
script or a voice line goes there too (`App::save_package`).

#### Sounds of a take

A `snd!` is 20 bytes of indices into its map's sound gestalt (`ugh!`), so a
taken one brings its rows into the gestalt of the map being built
(`workspace::take_sounds`). The samples are copied, and the sounds the map
has keep their rows.

| The sound | Read from | Code |
|---|---|---|
| a converted game's | the payload its stored tag carries | `tag_writers::sounds::payload` |
| Halo 2's, from a Halo 2 map | that map's gestalt | `tag_writers::sounds::repo` |
| Halo 2's, from a converted level | the gestalt of a map that has the copy the level reads | `take_sounds::Homes` |

A Halo 2 sound no map has at that copy blocks the take, named. A build of a
package's own level lays its taken tags with the rest of its stack and gives
their sounds rows after (`take::settle_sounds`). The report lists the
gestalt as changed.

#### Physics of a taken vehicle

A taken vehicle moves by the match's physics, as everything in the match
does ([physics.md](../../games/h1/physics.md#one-physics-for-the-match)). A
take says nothing about it: there is no `drive` key, and a file with one is
refused by the name of the key.

The build puts the refit of `vehicle.drive`
([cross-game-data.md](../../dev/cross-game-data.md#vehicledrive)) between
the donor layer and the map, for every converted Halo 1 vehicle taken and
its two models (`sandbox_source::refit::Refit`). The Halo 2 donor is the
vehicle of the same role in the shipped sandboxes when it is of the same
type, else the `donors` row for the type. It is read from the tag tree and
is not added.

| Refused, named | Why |
|---|---|
| a vehicle Halo 2 has none of the type of (a dropship) | it has no Halo 2 drive, and it does not run its own game's |

A turret has no drive in any game, and a Halo 2 or Halo 3 vehicle has Halo 2's
already, so both are taken as they are.

#### Taking from a converted level

A converted Halo 1 or Halo 3 level is a donor too, named by its map name
(`from: halo3_guardian`; `workspace::donor`). It is no manifest: its tags
are the store's main files under `halo1\` and `halo3\`, and the level reads
some at a variant (`LevelEntry::variants`), the main file often being
another level's or an older converter's copy. Every reader of the take goes
through the level's own view, so the copy taken is the one the level plays:

| Who | Reads | Code |
|---|---|---|
| Studio's count and write | the closure over each map, then the store's named conversion errors and refusals of what it adds | `donor::reach`, `app/patch_store/bring.rs`, `app/cross_game.rs` |
| The patch world | the levels and the tags each holds cleanly: a take from one applies, and no scope names one as a destination | `patches::World::donors`, `Converted::donors` |
| The build | the same closure; what it adds is a `donor` layer above the tree, each tag at the level's copy, nothing else | `donor::take_layer`, `project::open_stack` |

| The closure meets | Then |
|---|---|
| a tag the map lacks | added at the level's copy, variant or main file |
| a tag the map holds at the level's copy | reused |
| a `halo1\` or `halo3\` tag the map holds at another copy | blocks, named: a map holds one copy of a key |
| a Halo 2 tag the map holds where the level reads its own variant | a note: the map keeps its Halo 2 tag |
| a string list (`unic`) the map lacks | a note: its words are not carried, so what names them shows none |
| a level converted for another sandbox than `halo2` | a note: the map runs Halo 2's systems, check it on a game |
| a variant file that is not there | blocks as a tag in no layer; the main file is never read in its place |

The patch is labelled with its level (`from Halo 3 guardian (disc,
converter 61)`). Studio's count keeps the game's store revision
(`<tags>/<game>/revision`), and a write after the store moved is refused
(count again).

A map something of a converted level went into holds the mark of what is
built from the player's disc
([structure-pack.md](../../apps/studio/structure-pack.md#built-from-your-disc)).
The package only names it, and does not.

The build's `taken` layer is named with the revision (`… from
halo3_guardian@<revision>`), so converting the store again moves the build
key, and the build walks the closure again: a blocker there stops it,
named. Two takes that give one key at two copies are refused.
Tests: `donor::tests`, `project_tests::a_take_from_a_converted_level_builds_the_level_copy`,
Studio's `api::tests::bring_tests` and `app::cross_game::tests`.

#### Packages: the stack, toggles, `.h2pkg`

A package is a folder (`package.toml`, `patches.yaml`, `sources/`, and its
history in `journal.yaml`: [package-journal.md](package-journal.md)). The set
(`<data>/packages/set.toml`) holds what is off and the load order; a later
package wins a field, and two packages that set the same field over maps
they share are listed on both patches (`package_stack::overrides`). Turning
a package or a patch on or off rewrites the set (or the patch's `on`),
rebuilds what its patches lower to, and answers which maps it reaches and
how many of its patches are `live` and how many `reload`
(`App::changed_package`). The game keeps what it has until its map is read
again, so each changed patch waits (`PatchState::waiting`) and the bar's
**Reload map** clears them.

A package travels as a folder, a `.h2pkg` or through Live. The archive
(`workspace::h2pkg`) is `H2PKG 1` then, per file, `file <bytes> <sha256>
<path>` and the bytes: the manifest, the lock, `patches.yaml` and the
files the manifest names. Its new tags are in a folder of its own
(`space` in the manifest, [package-paths.md](../../formats/content/package-paths.md)),
so two packages never make one tag. File names inside the package are relative and
use `/` on every host. It holds text and our own sources only: a path
out of the package, a cache map, a `.h2tag`, a `.h2lm` lightmap bundle or
`.h2gi` transport cache, disc files, model weights or
a voice dataset is refused both when it is made and when it is read, and so
is a file the tag store holds (`package_doc::exportable`).

Receiving is a preflight before anything is written
(`archive::read`, `App::patch_preflight`). It refuses an archive that is not
one, fails a hash, has a lock that is not for its files, a patch list that
does not read, or the id of a built-in package; and it says, over this
tree's maps, the patches that apply, are skipped by their guard (`from`) or
lack their tag, what it requires that is missing, and whether it replaces a
package. The write (`archive::install`) goes through a staging folder, reads
the package back and compares the lock, then moves it in and switches it
off in the set: it is on only when ticked. One that takes the place of a
package that is here is written over it as one change of its journal
(`archive::replace_with`), so History brings the old one back. With the
tree's maps present the patches are lowered again over them.

### Projects

A project is a package ([studio-redesign.md](../../apps/studio/studio-redesign.md),
"Packages"); each `map` item is a level, whose `map.toml`
(`workspace::MapSpec`) names one map. A level's `base` is any map the tree
holds, the Map Pack's and the h2x maps as the disc's (`project::base_maps`
lists them, the disc's first, then the Map Pack's, then h2x's), so one package can hold levels over both; a base the tree
lacks is an error that lists the maps it holds. The tree build reads these fields; the game's boot
builds the same item from the disc (`workspace::prepare`).

```toml
# content/stage/map.toml, or <data>/packages/<dir>/map.toml
mode = "fresh"                    # or "onto"
base = "lockout"                  # the disc map: variants, globals, header template
name = "stage"
scenario = 'scenarios\multi\stage\stage'   # fresh only; onto takes the base's
kits = ["stage"]                  # Kit names, in order; fresh only
edits = ["assets/tag-edits/pogo-tuning.yaml", "tuning"]   # Git, then local
imports = ["community"]           # import layers, top first
```

| Where | Origin |
|---|---|
| `content/*/package.toml` in the checkout | Git |
| `<data>/packages/*/package.toml`, not `cache/` | local |

`project::load` finds a level by `<package>/<level>` (package id or
directory, then the map's name), by its map's name, or by a package with
one `map` item; `project::levels` lists a package's. A package of several
levels named alone, a name two items give or none gives, and a package
that does not load are errors naming them; a tree build reads every
package, so one that does not load stops it.
`MapSpec` refuses unknown fields, a fresh map with no scenario or kits,
an onto map with either, the base's name and an entry named twice.

Studio's [`map.fork` API](../../apps/studio/agent-api/agent-api-extensions.md#new-maps)
writes an `onto` project with `studio = true`. The fork can start with
just its base. Its derived package appears in Custom Maps, and the
project takes package items whose map scopes name the fork.

**Shared assets.** A package's `project.toml` (`workspace::SharedSpec`)
holds the same `edits` and `imports`, which every level applies first:
the shared edit files, then `<data>/workspace/edits/<package id>.yaml`
(Engine edits: tags no level owns), then the level's; later wins. A level's
imports sit above the shared ones; a level named as the package id keeps it.

Two modes, because the tree cannot yet give every tag exactly:

- **`onto`**: a retail level with changes. The disc map is taken with
  every tag pinned (`TagSet::from_map`), the tags the layers changed
  are replaced, new tags are added, kits run. The level's `sbsp`,
  `ltmp` and `scnr` stay the disc's bytes unless an edit touches them.
  This is `build::onto_retail_adding` and what every kit does now, and
  it is the path proven in the game.
- **`fresh`**: a map whose level is ours (the stage, a converted Halo 1
  map, later a level made in Studio). Closure from the globals and the
  scenario over the layers, `to_tag_set`, nothing pinned, as
  `h1_convert::scratch::build`. A fresh build refuses a closure that
  holds a lossy tag and names it, so a retail level builds fresh only
  once its level tags extract without loss.

`workspace::project_build::build(roots, file, tools) -> Built`:

| Step | `fresh` | `onto` |
|---|---|---|
| 1 | open the stack, the authored layer kept; apply every edit once; any problem stops it | the same |
| 2 | the stack holds the scenario: closure from the globals, the scenario, the authored tags and the `Keep` roots; a missing tag, a lossy tag or a dangling reference stops it, named; `to_tag_set`. Else the first kit makes the map | the disc map reassembled from the tree's skeleton; `onto_retail_adding` over the changed tags (the edited ones, the authored ones, an import layer's that differ from the tree). The changed tags the base lacks, and every tag they reach that it lacks, are added; one no layer holds, or a lossy one, stops it, named. A changed tag the base keeps pinned stops it, named |
| 3 | each kit in order (`Kit::run` on `KitStep`) | the same |
| 4 | `TagSet::build` unless a kit laid the map out | the same |
| 5 | the other items the map takes (not `tag`: those are the authored layer), applied as the game applies them (`build_map`) | the same |
| 6 | read back; tag memory against `max_metadata_size` | the same |

A map item with a `ground` file does not build from the tree: the AI
ground is built over the disc build's map, and the error says so.

| Output | Both modes |
|---|---|
| `<data>/maps/<name>/` | the derived map package the disc build writes too: one whole map, `<name>.map` (`maps::derived_manifest`) |
| `built-from.toml` | the package, the item and the key `tag-tree` (`maps::TREE_KEY`), written through `maps::write`: a directory another item or the user wrote is refused |
| `receipt.json` | key, package and item, the shared edit files, layers, authored tags, edit files, edited tags, overrides, kits, sizes; `onto`'s rebuilt and added tags; the packages whose other items it took |

`prepare` keeps a tree build of a map item that names `edits` or
`imports` (its `built-from.toml` holds `tag-tree`); without one, such an
item is a failure naming the tree build. A map item with neither is the
disc build's at boot, which replaces a tree build of it.

The game loads the package by its id, or as a play copy of a disc level
([editor.md](../../apps/studio/editor.md#play-and-pair)). The build key is SHA-256 over
`TREE_BUILD_VERSION`, the project, its edit files, the authored layer's
fingerprint, the packages of the other items it takes, its kits'
fingerprints and the base's manifest and header; W6's cache uses it.
A shared edit file is in the key by its entries for tags the level
reaches (a fresh level's closure; an onto level, every edited tag): the
levels that reach the tag rebuild, the rest give their last output. `project_build::build_levels`
builds each level into its own `<data>/maps/<name>/`.

The per-map couplings (the sound gestalt, the low-detail ranges) are a
kit's to merge. Both roots are refused inside a Git checkout.

### Kits are build steps

The project build runs kits through `workspace::project_build::Kit`
(`name`, `fingerprint`, `run(&mut KitStep)`, `takes_laid_out`): a step
gets the project, the roots, the stack as a `TagSource`, and the map so
far; it installs into the tag set, makes it (a fresh project's first kit,
when no layer holds the scenario), or lays out the whole map into
`KitStep::bytes`. After a kit lays the map out, only a kit that
`takes_laid_out` may run; any other is an error naming the kit to put
last. The caller passes the kits it has (`Tools`);
`workspace::stage::project_kit::{KITS, KEEP}` is the list Studio and `h2`
pass. A name the build lacks is an error listing the ones it has.

| Kit | Type | What it does |
|---|---|---|
| `stage` | `StageKit` (`stage/project_kit.rs`) | makes and lays out the whole map (`content_kit::stage::map::build`); a project's first kit |
| `pogo` | `PogoKit` (`pogo_kit.rs`) | applies the `pogo` package (`content/pogo/package.toml`, its `models/*.yaml` and `tags/*.yaml`) to the map through `workspace::build_map`, the build the game's rewrite runs; takes a laid-out map, so it may follow the stage; preserves an existing `pgcm` camera at any path and adds only the camera when all three weapons are present without one |

So a project with `kits = ["stage", "pogo"]` builds the stage with the
Pogo in it. `PogoKit` reads the package's files from
`content_kit::source::Files`: `Baked` (`source::BAKED`, the files built
into the binary; `PogoKit::BAKED` is the one `KITS` lists) or `Dir`, a
folder such as a checkout's `content/pogo` (`Files::in_checkout`). Both
give the same files by path in the package, so both install the same
tags. A folder's `kit.yaml` must be the built-in one, since the model
builder reads its regions and rig from `source::manifest`; a different one
is an error naming the file. The kit's fingerprint is its kit version and
the package's id, which covers every file.

`content::kit::ContentKit` is the shape for content added by code that
the game's boot also runs (W4); each is a `Kit` to the project build.
A package names one as a builder, and `KitRewrite` runs the whole
package set ([studio-redesign.md](../../apps/studio/studio-redesign.md), "How the game
consumes packages"):

```rust
pub trait ContentKit {
    fn name(&self) -> &'static str;
    fn wants(&self, map: &MapInfo) -> bool;
    fn fingerprint(&self, sources: &Sources) -> Sha256;
    fn install(&self, set: &mut TagSet, sources: &Sources) -> Result<Installed>; // tags added, Costs
}
```

`install` is what each kit already has (`TagSet` in, tags added). Two
callers run it: the workspace build, and one `vfs::Rewrite`
(`content::kit::KitRewrite`) that replaces each kit's own rewrite and
cache in `boot`. So a player's game keeps adding our content to the
user's disc maps on first read, with no tree, and Studio's build of the
same map runs the same code. `Sources` is the kit's baked files or a
directory in a working tree, which is how a lane sees a changed atlas
without rebuilding `h2`. A map that already holds a kit's root tag is
skipped by `KitRewrite`.

Migration, one kit at a time, each a move with no change in the tags
made: the Pogo, the Firefight kit, the UI screens and retail edits, the
campaign cards, the font and gear rewrites, Forge's build, test-map
recipes (a recipe becomes a project with edit lines). `scenario_edit`'s
patch packages stop being written by Studio once its save writes edit
lines; nothing is published, so no saved package is carried over.

### Authoring and importing

- **A tag as text.** `<path>.<group>.yaml` in a kit's source folder:
  `like:` (start from an extracted tag) or the group's defaults, then
  fields by `tags::defs` name and references by key
  (`workspace::tagitem`). A path ending `#data` is a data reference's
  payload in hex, as in an edit file. A field the definition does not have is refused
  with the nearest name by edit distance (`workspace::edit::nearest`: `no
  field "weapon_clas" in "weapon_clas": the nearest is "weapon_class"`).
  The Pogo's three `weap` tags (`content/pogo/tags`) are built this way and
  equal `content_kit::kit::weapon`'s byte for byte
  (`a_text_weapon_equals_the_rust_built_one_byte_for_byte`).
- **Importers**, one signature (`workspace::importer::Importer`): a source
  file and `Options` (the tag, a sound class) in, an `Imported` out (the
  package item that writes the tag, the source bytes it reads, a summary of
  what the build will write), or an `ImportRefusal` that names why. A WAV to
  `snd!` (`WavImporter`, the gestalt merged by the build) and a PNG to
  `bitm` (`PngImporter`, the `bitmap` builder's decoder) are on it;
  `importer_for` picks by extension and `into_package` writes the item, the
  copied source and the lock. `h2 tags import FILE --into PACKAGE`, Studio's
  `import.sound` and `import.bitmap` and the file drop all call it. A
  `bitm` and a `snd!` have no loose form yet (pixels and sound rows are raw
  resources and gestalt rows), so an importer's output is the item and the
  build writes the tag; `--into` a tag repository is refused by name until
  they do. Not yet on the signature: a mesh to `mode`, `coll` and `phmo`
  and a triangle soup to `sbsp` collision with MOPP and pathfinding, which
  stay the converter's and the kits' writers (`model` builder, `content-kit`).
  The Tags tool's viewers (model, bitmap, sound, shader) are the suite's
  asset viewers ([rich-editors.md](../../apps/studio/rich-editors.md)).

### Art into a material slot

One owned PNG goes into one existing bitmap slot of a shader as a package
of two items built from the pieces above (`workspace::slot_art`):

| Step | Item | Does |
|---|---|---|
| picker | | `pick` takes a slot's facts (`facts_from_set` reads a `TagSet`, Studio reads the open map) and gives a `SlotTarget` or a `SlotRefusal` that names what is wrong |
| art | `bitmap-images` | appends the PNG to the slot's bitmap as image N (the retail count), shaped like the image the slot draws, every mip |
| slot | `edits` | `postprocess[0].bitmaps[i].image: N`, with `from` the image it drew |
| preview | | `preview` draws the slot before and after at a mip with the build's `fit` |

The package holds the PNG (`art/<id>.png`), the edit (`edits/<id>.yaml`),
`package.toml` and `package.lock`; its export is those files. Built onto the
same retail map it writes the same bytes on any install
(`slot_art::tests::import_package_and_a_clean_rebuild_are_byte_equal`).
The index counts from the retail images, so a package adds images to a
bitmap once. Studio's methods are `import.slot` and `slot.preview`
(`crates/apps/studio/src/api/slot_art.rs`).

### Build speed

A save builds, so the build is incremental (`workspace::cache`, under
`<data>/workspace/build/<project>/`, counted in `workspace.status`'s
`sizes.projects` and removed by `workspace.prune` after a week unused):

| Part | Kept by | State |
|---|---|---|
| One entry per tag the build reads (`cache.json`) | the tag's `edits::loose_hash` with its edits applied, its group's extraction layout hash (the tree's `extract.toml`, else the builtin schema's) and the kits' names and fingerprints | built |
| The last output (`last.map`, with what its receipt took from the work) | the build key (`Receipt::key`), the tree's extraction record of the base map, each import layer's manifest and record | built; a tree with no extraction record never reuses it |
| A tag's laid tree (`trees/<sha>.laid`, `tag_repo_build::Laid`), so a fresh build lays out only the tags that changed (`to_tag_set_reusing`) | the SHA-256 of the tag's file form (`tags::repo::format::encode`) as the build takes it; dropped with its entry | built; `onto` lays out only its changed tags anyway |
| Raw resources by hash; the last raw region when its set did not change | the resources' hashes | not built |
| The closure with the keys it read, re-walked only from changed tags | the entries | not built |

- A group whose layout hash moved drops its entries, and the kept
  output, before the build starts.
- A reused output skips steps 2 to 6 of the build, kits included: a
  kit's output must follow from its fingerprint and the stack.
- Every tag is still read and hashed on a build that is not a reused
  output; only laying a tree out is skipped for an unchanged one.
- Layout, the index and the header are redone on every build that is
  not a reused output (they are address assignment over the trees).
- `onto` rebuilds only the tags that changed and keeps the disc map's
  bytes for the rest.
- `project.build` and `h2 tags project build --json` give the cache's
  report as `cache`: `{reused, rebuilt, dropped, changed, laid_out,
  laid_reused, output_reused}`.

A build that changed only field bytes of tags the game holds is also
sent to a paired game as `edit.batch`, so the game shows it before the
map is written ([live-mirror.md](../../apps/live-mirror/live-mirror.md)). Targets, until
[notes/tag-workspace.md](notes/tag-workspace.md) records them (**S**):
the stage under 1 s, a retail multiplayer map after a one-tag change
under 3 s, a first build of one under 15 s.

## Interfaces

Studio ([agent-api.md](../../apps/studio/agent-api/agent-api.md)):

| Method | Access | Does |
|---|---|---|
| `workspace.status` | read | the tree (path, maps extracted, lossy counts), the plan's stale parts, an extraction in progress |
| `workspace.extract` | act | `{disc?, maps?, verify?}` runs the plan; progress in `workspace.status` |
| `workspace.import` | act | `{map \| path, name}` stores a map as an import layer (planned, W9) |
| `project.list` | read | `projects`: every package's `map` item (level) with its name, `<package>/<name>`, mode, base, package and item, or why it does not read; `packages`: each package with its levels and shared edit files and import layers |
| `project.read` | read | `{project, level?, closure?}` (`project` is a map's name, `<package>/<level>` or a package with one level; `level` names one of several): layers, authored tags, edit files, edited tags, kits with fingerprints, where a fresh scenario comes from, the lossy tags that block `fresh` (`closure`), every problem; writes nothing |
| `project.build` | act | `{project, level?}` builds and writes; `{dir, map_id, file, unchanged, took_ms, receipt, cache}`. A package of several levels and no `level` builds each: `{package, ok, levels: [{level, item, ok, took_ms, dir, map_id, file, unchanged, receipt, cache} or {level, item, ok: false, error}]}` |
| `edits.list` | read | every edit file, Git then local, with entries, tags and problems |
| `edits.check` | read | `{project, level?}`: every edit applied once; problems with file, line and tag; overrides |
| `edits.set` | act | `{file, tag, path, value, project?}` writes one set line into a local file |
| `project.play` | act | `{project, level?}`: refused with no paired game before anything is built; builds and writes, then the game's `maps.load {map_id}`; `{dir, map_id, file, unchanged, took_ms, game}` |
| `doc.open {project, level?}` | act | builds and writes the project (a level), opens the output as the map; every edit, undo and save writes the map's changes as lines in `<data>/workspace/edits/<name>.yaml` (`App::edit_into_project`, `sync_edit_lines`) |
| `import.model`, `import.bitmap`, `import.sound` | act | an importer on a source file, into the authored layer (`import.bitmap` and `import.sound` are built) |

The CLI, over the same crate: `h2 tags extract --update`, `h2 tags
project list|show|build`, `h2 tags edits list|check|set` (`--repo`,
`--data`, `--checkout`, `--json`), and `h2 tags import` (not built).
`h2 tags build --project FILE` is the stage's own build from the disc or
a tree (`content_kit::stage::map`). The game gains nothing but `maps.load` finding
a package written while it runs.

## Rules and limits

- The tree, the generated and imported layers, build caches and
  outputs live under the data root. `workspace` refuses a root inside
  a Git checkout. Git holds sources (`art/`, YAML, kits) and edit
  files of our own numbers and names.
- Nothing is taken from a leaked build: not a tag layout, not a tool's
  behaviour. Field names follow [tag-field-names.md](notes/tag-field-names.md).
- The game never needs the tree. Players get our content through
  `KitRewrite` on their own disc maps, and maps of ours as packages.
- A campaign tag that points into the campaign's shared cache is
  refused in a multiplayer project
  ([tag-repo.md](../../formats/tags/tag-repo.md), "Open").
- Tags the engine finds by name are not in a closure. A `fresh`
  project keeps `h1_convert::fresh::{KEEP_GROUPS, KEEP_PREFIXES}` as
  roots.
- A built map's tag memory is checked against the retail bound for its
  type; the engine's own bound is not known.
- An edit is never dropped: a path or a `was` that does not match
  stops the build with the line.
- Opening a loose `.map` (a community mod) still works; saving one
  offers "import as a layer".

## Running built maps in the game

| Build | Evidence | Verdict |
|---|---|---|
| `onto` a retail map, movable tags rebuilt | ran in the game for 2,000 ticks ([tag-schema.md](../../formats/tags/tag-schema.md), "Load test"); every kit's rewrite is this with tags added | yes |
| `fresh`, a level of ours over retail globals | the converted Halo 1 maps, built from scratch with the builder's own datums, an empty index tail and a retail header template | yes for those; the stage is the second case and its hand-made BSP the new part |
| `fresh`, a retail level from the tree | every reached tag identical in canonical form, but `sbsp`, `ltmp` and `scnr` are lossy and the comparison cannot see what both sides lose ([tag-repo.md](../../formats/tags/tag-repo.md), "Open"); never loaded | no, until those layouts are complete. `onto` covers retail levels meanwhile |

## Risks

- **Lossy level tags.** Until `sbsp`, `ltmp` and `scnr` extract whole,
  retail levels stay `onto` and geometry edits go through
  [modeling-targets.md](../mesh-edit/modeling-targets.md)'s writers.
- **Per-map couplings.** A sound indexes its map's gestalt and a
  bitmap its map's low-detail region. Mixing tags from several maps
  needs both merged; the Halo 1 path does it for sounds and the
  generic pass is new.
- **Shared-cache resources.** A build keeps pointers into the shared
  caches and adds new resources locally. A project that changes a
  shared cache itself (the UI screens) builds that cache, and every
  map's dependency on it must still match.
- **Checksums and identities.** The builder writes the header checksum
  and takes dependency identities from the base's header. A play copy
  is checked against the retail payload checksum on load
  ([agent-api.md](../../extensions/agent/agent-api-checks.md#test-maps)); which built
  outputs that check accepts is to be read before slice W3.
- **Tag memory.** One added tag can move the whole index table into
  metadata, and some retail maps have no room
  ([scenario-editor.md](../scenario-edit/scenario-editor.md), section 6).
- **Disk and time.** The whole disc is about 2.7 GB and a minute and a
  half to extract, more with raw written, on a volume with a quota
  ("Size and cleanup").
- **Pinned assumptions in kits.** A kit that finds its template by
  slot or address works on a pinned set and not on a fresh one; each
  migration checks both modes.

## Build slices

One lane each. A lane writes code and tests; the coordinator runs them.
`S` rows are the stage's, detailed in [content-stage.md](../../apps/studio/content-stage.md#build-slices).

| # | Slice | Owns | Tests | Accepted when |
|---|---|---|---|---|
| W1 | Extraction versions: `extract.toml`, per-group layout hashes, the plan, resumable per map, `h2 tags extract --update` | `crates/formats/tags/src/repo/store.rs`, `crates/formats/tag-repo-build/src/extract.rs`, `crates/formats/tags/src/schema` (the hash), `tag_repo_cmd.rs`, [tag-repo.md](../../formats/tags/tag-repo.md) | on invented maps: a moved layout hash re-extracts that group only; an interrupted run redoes one map; unchanged input is a no-op | the disc test extracts, then `--update` does nothing |
| S1, S2 | The stage's geometry and its map, built `fresh` from a `TagSource` | see the stage page | | the stage loads in the game |
| W2 | `Layered` and projects: the crate, the `map` item as the project, `fresh` and `onto` builds, the package output, `h2 tags build --project` | `crates/tools/workspace/{Cargo.toml, src/lib.rs, layer.rs, project.rs, build.rs, tests.rs}`, `h1-convert/src/scratch.rs` (onto `Layered`) | invented tree and layers: first hit wins; a lossy tag refuses `fresh` by name; `onto` output differs from its base only in changed tags; the stage's project builds the bytes S2 built | `h2 tags build --project content/stage/map.toml` writes the stage package |
| W3 | Studio's first start and `workspace.*` (built): the start page, the background plan, `tags_root`, status with sizes, `workspace.prune`, the game's `maps.load` rescan | `crates/apps/studio/src/{api/workspace.rs, app/workspace.rs}`, `studio-proto`, `crates/extensions/game-core/src/test_maps.rs`, [agent-api.md](../../apps/studio/agent-api/agent-api.md), [the guide](../../apps/studio/README.md#the-guide) | headless: no tree shows the start page; `workspace.extract` on an invented disc; a Git checkout refused; every method's example | a fresh data root extracts from the disc in the window, with progress |
| W4 | `ContentKit`, `KitRewrite`, the Pogo as the first kit, sources from a directory (built: the Pogo as a project kit, `PogoKit`, and its files from a folder, `content_kit::source::Files`; not built: `ContentKit`, `KitRewrite`, the boot's chain) | `crates/tools/workspace/src/rewrite.rs`, `crates/tools/content-kit/src/{kit.rs, source.rs, inject.rs}`, `crates/apps/boot/src/lib.rs` (the chain), [pogo-stick.md](../../live/superbounce/pogo-stick.md) | baked and directory sources install the same tags; a map holding the kit is skipped; the rewrite's cache key is unchanged for unchanged input | the stage project with `kits = ["stage", "pogo"]` holds the Pogo |
| S3 to S8 | The stage's flow: game methods, `stage.*`, checks | see the stage page | | `stage.run` gives a verdict on the Pogo |
| W5 | Edit files and Studio's save: the format, `apply`, the journal to edit lines, `doc.open {project}`, `project.*` | `workspace/src/edits.rs`, `studio/src/{api/project.rs, app/project_doc.rs}`, [tag-editing.md](../../apps/studio/tag-editing.md), [scenario-editor.md](../scenario-edit/scenario-editor.md) | apply then diff gives the edit back; a stale `was` and a dead path stop with the line; the window's save and the API's write the same file; undo across a save | a field changed in the Tags tool is in the edit file, in the built map and in the paired game |
| W6 | The incremental cache and its measurements (built: entries, laid trees and the reused output; not built: raw region, closure) | `workspace/src/{cache.rs, cache_tests.rs}`, `project_build.rs` (`build`), [notes/tag-workspace.md](notes/tag-workspace.md) | a one-tag change rebuilds one entry and lays out one tree; a changed layout hash drops that group's entries and trees; cached and uncached builds are the same bytes (`cache_tests`, `project_tests::the_cache_rebuilds_one_entry_for_one_changed_tag_and_gives_the_same_bytes`, `tags` `repo::tests::reused_laid_trees_lay_out_only_the_changed_tag_and_give_the_same_map`) | the note has the three timings |
| W7 | Tags as text and the importers' one signature | `workspace/src/{tagitem.rs, edit.rs, import.rs, importer.rs}`, `content-kit` (its weapon as YAML), `tag_repo_cmd.rs` (`h2 tags import`), `studio/src/api/import.rs` (through `app/{sound,bitmap}_import.rs`) | a text tag equals the Rust-built one byte for byte; unknown fields refused with the nearest name; each importer on an invented source | the Pogo's `weap` comes from YAML with the same tags as before |
| W8 | The other kits onto `ContentKit`, one lane per kit: Firefight, UI screens and retail edits, campaign cards, fonts and gear, Forge's build, test-map recipes (built: campaign cards, and fonts and gear, as the package kits `campaign-cards` and `glyphs`, steps of the one rewrite `workspace::PackageRewrite` (`workspace::kits`), the cards kept in its cache under `kits::cards_key`; not built: the rest) | each kit's crate or module, `boot/src/lib.rs`, the kit's page | per kit: the map made through `KitRewrite` equals the one its own rewrite made | boot's chain is `KitRewrite` and the kits' own caches are gone |
| W9 | Imports as layers: community maps and the map pack | `workspace/src/import_map.rs`, `tag_repo_build::extract` (map pack caches), `studio/src/api/workspace.rs` | an invented mod map stores only its differing tags; a project over it builds | a community map opens as a project |
| W10 (later) | Level tags without loss: `sbsp`, `ltmp` and `scnr` layouts from `tags::structure`, so retail levels build `fresh` | `crates/formats/tags/src/{schema, structure.rs}`, `crates/formats/tag-repo-build/src/extract.rs`, [tag-repo.md](../../formats/tags/tag-repo.md) | the disc test reports no lossy level tag on its maps; the rebuilt regions compare byte for byte in content | a retail multiplayer map built `fresh` loads in the game |

### Order across the pages

`S` is [content-stage.md](../../apps/studio/content-stage.md), `GV` [game-view.md](../../apps/studio/game-view.md),
`LE` [live-editors.md](../../apps/studio/live-editors.md), `PT` [playtest.md](../../apps/studio/playtest.md).
A wave's slices are independent of each other.

| Wave | Slices | Waits for |
|---|---|---|
| 1 | W1, S1, then S2 | nothing |
| 2 | GV1 (the picture), LE1 (registry and fan-out), PT1 (static checks), PT2 (spatial trace), PT3 (measures), S4 (`render.view`), S5 (`audio.meter`) | nothing; they start beside wave 1 |
| 3 | W2 (layers and projects), S3 (lighting and sky), PT8 (fresh maps) | S2 |
| 4 | W3 (first start), W4 (kits), GV2 (the panel, attached), GV3 (editor mode, the own game), PT4 (the runner), PT5 (overlays) | W2 for W3, W4 and PT4; GV1 for GV2 and GV3; PT3 for PT5 |
| 5 | S6 (`stage.*`), GV4 (input), GV5 (cameras), LE2 (the subject), W5 (edit files), PT6 (compare), PT7 (the pool) | GV3 for S6, GV4, GV5 and LE2; W4 for W5; PT4 for PT6 and PT7 |
| 6 | S7 (checks and `stage.run`), GV6 (edits with no Pending), W6 (incremental build), W7 (tags as text, importers), LE3 to LE8 (the editors) | S5, S6 and W4 for S7; W5 for GV6; LE1 and each editor's cited slice |
| 7 | S8 (panel, skill, budgets), W8 (the other kits), W9 (imports) | S7; W4 |
| Later | W10 (retail levels built fresh) | W1 |

## Decisions

- The suite covers the scenario editor, the tag editor, the asset
  editors and viewers and the map builder, each tag kind with an
  editor and a preview ([live-editors.md](../../apps/studio/live-editors.md)).
- A player's game keeps the boot-time rewrite (`KitRewrite`) and needs
  no tree and no Studio.
- The first start extracts every map.
- Edit files for retail tags are in Git, holding tag paths, field
  names and our numbers.
- Studio's save writes edit lines and builds. It writes no patch
  packages and migrates none.
- Retail levels stay `onto`. Building them `fresh` (W10) is a later
  goal.

## Open questions

All decided by the owner.

| # | Question | Decided | Built as |
|---|---|---|---|
| 1 | Our own tags in Git | A: sources only (YAML, art, kit code); loose tags generated on each machine | the authored layer (`workspace::authored`, "Layers") |
| 2 | One file for a map to build | B: a project is the package's `map` item, one file per map; `MapSpec` has `edits` and `imports` | `workspace::project` over packages; no `project.toml` ("Projects") |
| 3 | What `was` hashes | A: the tag as the layers give it, below every edit file | `edits::loose_hash`; `from` is checked the same way |
| 4 | New tags in an `onto` project | B: `onto` adds the new tags | `tag_repo_build::build::onto_retail_adding` ("Projects", step 2) |

## Evidence

- Extraction of the whole disc refuses no tag, and two maps rebuild
  from the tree with every reached tag identical in canonical form
  (**V**, `crates/formats/tag-repo-build/tests/tag_repo.rs`, [tag-repo.md](../../formats/tags/tag-repo.md), "Proof").
- `sbsp`, `ltmp` and every `scnr` are lossy in the tree (**V**, the
  same page, "Open").
- A retail map with its movable tags at new addresses ran in the game
  (**Run**, [tag-schema.md](../../formats/tags/tag-schema.md), "Load test").
- From-scratch maps the game has loaded are the converted Halo 1 maps
  only (**Code**, [map-builder.md](../../formats/map/map-builder.md), "Not verified").
- Every kit adds tags to a `TagSet` and most run as a `vfs::Rewrite`
  with a cache of their own (**Code**, `crates/tools/workspace/src/rewrite.rs`,
  `crates/extensions/game-core/src/ui_kit/inject/`,
  `crates/formats/campaign-cards/src/lib.rs`).
- `tag.import` replaces tags and does not add them (**Code**,
  `crates/apps/studio/src/api/tag_io.rs`).
- Build times are targets (**S**: W6's note).

## Not verified

- That `KitRewrite` over a fresh map and over a pinned map gives the
  game the same content for every kit.
- The time of a build, cold and incremental.
- That a re-extraction under a better layout leaves every edit file
  applying.
- That the play copy check accepts a built `onto` map of a disc level
  and a `fresh` package alike.
- That a retail level built `fresh` loads (W10).

## Related

- [studio-redesign.md](../../apps/studio/studio-redesign.md): packages, the unit this build runs on, and the window around it
- [content-stage.md](../../apps/studio/content-stage.md): the first project, and how content is checked on it
- [live-editors.md](../../apps/studio/live-editors.md), [game-view.md](../../apps/studio/game-view.md), [playtest.md](../../apps/studio/playtest.md): the rest of the suite
- [tag-repo.md](../../formats/tags/tag-repo.md), [tag-schema.md](../../formats/tags/tag-schema.md), [map-builder.md](../../formats/map/map-builder.md), [tag-definitions.md](../../formats/tags/tag-definitions.md): the tree, layouts, the builder, typed fields
- [editor.md](../../apps/studio/editor.md), [tag-editing.md](../../apps/studio/tag-editing.md), [scenario-editor.md](../scenario-edit/scenario-editor.md), [rich-editors.md](../../apps/studio/rich-editors.md): Studio's tools
- [maps.md](../../formats/content/maps.md): packages
- [multiplayer.md](../../games/h1/multiplayer/multiplayer.md): the fresh build as the converter uses it
