# Shared recipes

Status: Partly built. The recipe file, the build from one, the store, the join and the commands are written. No game has joined a lobby on such a map: the composition root installs no builder yet ("What boot needs").
Code: `crates/formats/content/src/map_recipe.rs` (the file), `content::Manifest::{recipe, travels}`, `crates/tools/starter-map/src/shared.rs` (sharing and building), `crates/live/live-hle/src/maps.rs` (`MapGate`), `crates/live/live-server/src/content.rs`, `crates/apps/cmd-live/src/live_maps.rs`, `crates/apps/h2-tools/src/recipe_cmd.rs`. Tests: named per section.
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

## The recipe file

One line of canonical JSON, then the parts it lists, end to end. The same
content has one spelling, so its SHA-256 names it.

| Member | Is |
|---|---|
| `format` | 1 |
| `build` | the versions it was built with: `starter_map::VERSION` and the content stage's |
| `name`, `title`, `kind`, `template` | what New map was asked for |
| `discs` | every map of the disc the build read, by name and SHA-256 |
| `texts` | `blockout.yaml`, `terrain.json`, `sky.json`, `water.json`, `placed.toml`, `structure.yaml` |
| `parts` | the player's own mesh (`structure.glb`, `structure.gltf`) and sky pictures (`sky/<name>.png`): name, length, SHA-256 |
| `level` | what the player changed of the placements, as a level document ([level-document.md](../../tools/scenario-edit/level-document.md)) |

- `MapRecipe::decode` takes no other file name, no path that leaves the
  folder, nothing over 64 MiB, no second spelling, and nothing with the disc
  mark in it.
- Materials go by name, structures by the recipe of their cut, and placements
  by tag path. No picture, face or map byte of the disc is in it.
- Events are a game type script ([events.md](events.md)), which Live shares
  on its own. The recipe does not repeat it.

## Building it

`starter_map::shared::build`, in a folder of its own under
`<data>/cache/shared-maps/` that goes when it is done:

1. The versions are compared. Another build of the game is refused: `Field
   was shared from a newer version of the game. Update to play it.`
2. New map's build runs over the template, the documents and the disc. Each
   map read is hashed and compared with `discs`.
3. The structures are cut from the disc into that folder, never into the
   player's pack: a key of theirs may be another cut.
4. The level document is laid on. It counts and hashes the rows it was made
   over, so it cannot land on another map.

A map the player has built many times does not have the bytes a fresh build
gives, since each rebuild starts from the last. So **sharing builds afresh
too** (`shared::share`): it takes the documents, builds, compares the
placements with the map as saved, and writes the result as a second package,
`<data>/maps/live-<first 16 of the MapId>/`. That copy is what the maker
hosts. The working map is left alone, and names its copy in
`sources/<map>/shared.json`.

| Refused at the maker | Says |
|---|---|
| ground shaped since the last build | build it into the map first |
| a placed thing whose tag the fresh map lacks | names the tag |
| a mesh, a picture or a document off the disc | names the file |

What the fresh build does not have is listed and does not stop it
(`Shared::left_out`): light baked in Studio, and scripts, AI and cutscenes
added to the scenario.

## Keeping it

The package folder is the cache. A machine with the `MapId` has the map and
builds nothing; one with the recipe but another build of the map (its version
moved on) has another `MapId` and builds. **Remove** on the Mods screen takes
it off, as any download.

## Who does what

| Side | Does | Where |
|---|---|---|
| Studio | **Share map** on a map New map made: builds the copy and says where it is, what was left out and how to publish | `App::share_map`, `map.share` |
| Command line | `h2 recipe share NAME`, `h2 recipe build FILE`, `h2 recipe show FILE` | `recipe_cmd.rs` |
| | `h2 live maps publish DIR [--unlisted]` sends what `travels` lists | `live_maps::publish_member` |
| Service | keeps the recipe as any blob. `PUT /v1/maps` reads it, checks it is one and is for this map, and does not ask for the built layer | `Live::publish_map` |
| | an unlisted map answers by its `MapId` and is in no list | `MapDocument::unlisted` |
| Lobby | the session has the copy's `map_id`. A player without it fetches the recipe, builds, and compares, before the join | `MapGate::fetch` |

The built map stays refused everywhere it is offered: it keeps the mark, and
no check of the mark is loosened.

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
  bytes. A change to how structures are cut raises `starter_map::VERSION`.
- Sine, power and the like differ in the last bit between platforms' maths
  libraries. The hash catches it: the map is refused, never played apart.

## What boot needs

`crates/apps/boot` is not changed. A game joins such a lobby once it:

1. gives `MapGate::on_recipe` a builder: `starter_map::shared::build` over
   the mounted disc's maps, with `level_read::pack::add` as the cut
   (`h2-tools`' `recipe_cmd::cutter` is the same few lines);
2. shows `MapGate::doing()` on the join's status line, since a build takes
   longer than a download;
3. puts the shared copy in the lobby when the host picks a working map that
   has a current one (`starter_map::shared::copy_of`), and otherwise says
   `Share this map in Studio to host it.`

The browser has no `MapGate`, so it joins no such map.

## Not verified

- Nothing here has built from a disc, on one machine or two.
- How long a build takes on a player's machine.
- That macOS, Linux and the browser give the same bytes ("The same bytes").
- A building made with the Building tool is not sent: its file is not one of
  `texts`.
- Water is in the recipe, and no game reads it from a package yet
  ([water-and-sky.md](water-and-sky.md)).
