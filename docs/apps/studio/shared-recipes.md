# Shared recipes

Status: Partly built. The recipe file, sharing and building, the service, the join and the commands are written. A game joins no lobby on such a map: the composition root installs no builder ("What boot needs").
Code: `crates/formats/content/src/map_recipe.rs` (the file), `content::Manifest::{recipe, travels}`, `crates/tools/starter-map/src/shared.rs` (sharing and building), `crates/tools/level-read/src/cutter.rs` (`OffDisc`), `crates/live/live-hle/src/maps.rs` (`MapGate`), `crates/live/live-server/src/content.rs`, `crates/apps/cmd-live/src/live_maps.rs`, `crates/apps/h2-tools/src/recipe_cmd.rs`, `crates/apps/studio/src/app/share_map.rs`. Tests: named per section.
Switch: none.

A map with ground or structures holds pictures and faces from its maker's
disc, so its bytes never leave the machine
([structure-pack.md](structure-pack.md#built-from-your-disc)). It is shared
as its **recipe**: the player's own documents. Whoever receives it builds the
map from their own disc. The rule that must hold: **both ends have the same
bytes, or the map is refused**.

```text
maker                                Live                      player
the map's documents
  │ build from the disc, afresh
  ├─► field.map ── its SHA-256 ─┐
  └─► field.h2recipe ───────────┼──► recipe + manifest ──► build from their disc
                                │    (never field.map)        │
                                └──────────────── the same? ◄─┘
                                                  yes: play. no: say so
```

## What names a shared map

Nothing new. The package is a format 1 derived package
([maps.md](../../formats/content/maps.md)) whose first layer is the built
map, and one table more says how to have that layer:

```toml
[[patch]]
file = "field.map"
sha256 = "<the built map>"

[recipe]
file = "field.h2recipe"
sha256 = "<the recipe>"
```

- The `MapId` is over the layers' hashes, as for any map. So a lobby, a film
  and a map list name a shared map as they name any other, and two machines
  with one `MapId` have the same bytes.
- `Manifest::travels` lists what is sent: the recipe in place of the first
  layer, then the other layers. Everything that sends, stores or fetches a
  package asks it.
- `[recipe]` is not in the `MapId`. A recipe that builds to other bytes is
  refused by the first layer's hash.

Test: `content::manifest`'s `a_recipe_travels_in_place_of_the_map_it_builds`.

## The recipe file

One line of canonical JSON, then the parts it lists, end to end. The same
content has one spelling, so its SHA-256 names it.

| Member | Is |
|---|---|
| `format` | 1 |
| `build` | the versions it was built with: `starter_map::VERSION` and the content stage's |
| `name`, `title`, `kind`, `template` | what New map was asked for |
| `discs` | every map of the disc the build read, by name and SHA-256 |
| `texts` | `blockout.yaml`, `terrain.json`, `sky.json`, `fog.toml`, `water.json`, `placed.toml`, `structure.yaml`, and `<name>.building.yaml` for each building of the Building tool that stands in it |
| `parts` | the player's own mesh (`structure.glb`, `structure.gltf`) and sky pictures (`sky/<name>.png`): name, length, SHA-256 |
| `level` | what the player changed of the placements, as a level document ([level-document.md](../../tools/scenario-edit/level-document.md)) |

- `MapRecipe::decode` takes no other file name, no path that leaves the
  folder, nothing over 32 MiB, no second spelling, and nothing with the disc
  mark in it.
- Materials go by name, structures by the recipe of their cut, and placements
  by tag path. No picture, face or map byte of the disc is in it.
- `structure.yaml`'s `origin`, the path the mesh was imported from, is cut to
  the file's name.
- Events are a game type script ([events.md](events.md)), which Live shares
  on its own. The recipe does not repeat it.

Tests: `content::map_recipe::tests`.

## Building it

`starter_map::shared::build`, in a folder of its own under
`<data>/cache/shared-maps/` that goes when it is done:

1. The versions are compared. Another build of the game is refused: `Field
   was shared from a newer version of the game. Update to play it.`
2. New map's build runs over the template, the documents and the disc. Each
   map read is hashed and compared with `discs`.
3. The structures and the buildings are cut from the disc into that folder,
   never into the player's pack: a key of theirs may be another cut. A
   building whose file does not give the key the map names is refused
   (`building_key`). `structure_pack::Cutter` is what a build asks, and
   `level_read::cutter::OffDisc` answers from a disc.
4. The level document is laid on. It counts and hashes the rows it was made
   over, so it cannot land on another map.

A map the player has built many times does not have the bytes a fresh build
gives, since each rebuild starts from the last. So **sharing builds afresh
too** (`shared::share`): it takes the documents, builds, compares the
placements with the map as saved, and writes the result as a second package,
`<data>/maps/live-<first 16 of the MapId>/`. That copy is what the maker
hosts, and it is listed under Mods, as it is for whoever gets it. The working
map is left alone, and names its copy in `sources/<map>/shared.json`
(`shared::copy_of`).

| Refused at the maker | Says |
|---|---|
| a map New map did not make | that it has no recipe |
| ground shaped since the last build, structures waiting to be built in | build it first |
| a package with content packs of its own | that a recipe holds none |
| a placed thing whose tag the fresh map lacks | names the tag |
| a mesh, a sky picture or a document with the disc mark | names the file |

| Not in the copy | Is it said? |
|---|---|
| scripts, AI and cutscenes changed in the scenario | a line each (`Shared::left_out`). A recipe whose level has scripts or recordings is refused with why (`MapRecipe`) |
| a package picture with the disc mark | a line |
| faces made by hand in the Geometry tool ([whole-levels.md](whole-levels.md#joining-by-hand)) | a line |
| light baked in Studio, when the map as saved is lit with it (`has_baked_light`) | a line: the shared map has New map's own |

Tests: `starter_map::shared::tests`, `level_read::cutter::tests`, and on a disc
`a_shared_map_is_the_same_for_whoever_builds_it`
(`crates/tools/starter-map/tests/disc.rs`).

## Keeping it

The package folder is the cache. A machine with the `MapId` has the map and
builds nothing; one with the recipe but another build of the map (its version
moved on) has another `MapId` and builds. **Remove** on the Mods screen takes
it off, as any download.

## Who does what

| Side | Does | Where |
|---|---|---|
| Studio | File > **Share map**: builds the copy on a thread of its own and says where it is, what was left out and how to publish. No other map is built meanwhile | `App::share_map`, `map.share` |
| Command line | `h2 recipe share MAP` makes the copy. `h2 recipe build DIR` builds the map of a package that came with its recipe, or with `--again` one that is there, to compare. `h2 recipe show DIR\|FILE` lists what a recipe holds | `recipe_cmd.rs` |
| | `h2 live maps publish DIR [--unlisted]` sends what `travels` lists | `live_maps::publish_member` |
| Service | keeps the recipe as any blob. `PUT /v1/maps` reads it, checks it is one and is for this map, and does not ask for the built layer | `Live::publish_map` |
| | an unlisted map answers by its `MapId` and is in no list, no pack and no public event. Its author can publish it again to list it | `MapDocument::unlisted` |
| Website | a map's page shows its file as `Recipe` | `web/src/stats/Mods.tsx` |
| Lobby | the session has the copy's `map_id`. A player without it fetches the recipe, builds, and compares, before the join. A game with no builder refuses before it downloads | `MapGate::check`, `MapGate::fetch` |

The built map stays refused everywhere it is offered: it keeps the mark, and
no check of the mark is loosened. Publishing is the player's own act: Studio
and `h2 recipe` send nothing.

Tests: `a_map_is_published_by_its_recipe_without_the_map`,
`a_recipe_is_read_before_it_is_published` and
`an_unlisted_map_is_found_by_its_id_only`
(`crates/live/live-server/tests/content.rs`),
`publish_uploads_layers_and_image_then_lists` (`live_maps.rs`),
`a_shared_map_is_built_from_its_recipe_and_never_fetched` and
`a_map_that_comes_out_different_is_not_played` (`live-hle/src/maps.rs`),
`app::share_map::tests` and `map_share_names_why_it_cannot_start` (Studio).

## What a player is told

| When | Text |
|---|---|
| building | `Building Field from your disc: the ground...` |
| their disc differs | `Field needs coagulation as it is on the maker's disc, and yours is another version.` |
| another game version | `Field was shared from a newer version of the game. Update to play it.` |
| another result | `Field came out different on this machine, so it can't be played with others.` |
| no builder in this game | `Field cannot be built in this game.` |

## The same bytes

- Threads hand back in order and no `HashMap` is walked for output
  (`crates/tools/content-kit/tests/stage_disc.rs` builds twice and compares).
- The versions in `build` change whenever the same documents give other
  bytes. A change to how structures or buildings are cut raises
  `starter_map::VERSION`, the Building tool's `building_chunks::stock::CUTTER`
  as well.
- Sine, power and the like differ in the last bit between platforms' maths
  libraries. The hash catches it: the map is refused, never played apart.

## What boot needs

`crates/apps/boot` is not changed. A game joins such a lobby once it:

1. gives `MapGate::on_recipe` a builder: `starter_map::shared::build_for` with
   the manifest, the recipe and the data directory, over a
   `level_read::cutter::OffDisc` of the mounted disc (`recipe_cmd::with` in
   `h2-tools` is the same few lines);
2. shows `MapGate::doing()` on the join's status line, since a build takes
   longer than a download, and keeps the join waiting that long;
3. puts the shared copy in the lobby when the host picks a working map that
   has a current one (`starter_map::shared::copy_of`), and otherwise says
   `Share this map in Studio to host it.` Until then the host picks the copy
   itself, under Mods;
4. sees that the copy is on Live before anyone joins. A Forge map variant is
   sent unlisted by the host's game when a lobby picks it; a shared map is
   sent by hand, with `h2 live maps publish DIR --unlisted`, and a joiner is
   told it is not published until then.

The browser has no `MapGate`, so it joins no such map.

## Not verified

- Nothing here has built from a disc, on one machine or two.
- How long a build takes on a player's machine.
- That macOS, Linux and the browser give the same bytes ("The same bytes").
- That a mesh exported from a level of the disc and imported again marks its
  map on a disc (`a_mesh_taken_from_the_disc_marks_its_map`). Once another
  program has written the file again it has no mark, and the recipe takes it
  as the player's own, on their word.
- File > Share map in the window.
- Water is in the recipe, and no game reads it from a package yet
  ([water-and-sky.md](water-and-sky.md)).
