# Forge map variants: the file, the pick and the match

Status: part of [forge-map-variants.md](forge-map-variants.md); see there for status, labels and the index. This page: the file, packages, picks, the lobby, materialising and Live.

### The map variant file

A map variant is a Forge document, in the form a game is played from.

- **Wire.** The bytes are `ForgeDoc::canonical_json`: canonical JSON,
  floats as their bit patterns, at most 8 MiB
  ([forge-design.md](forge-design.md), "The document"). There is no
  second format and no envelope: the name is the document's `title`,
  the author its `author`, the base its `base {map, sha256}`.
- **What it may hold** (`ForgeDoc::tier() -> Tier`,
  `Tier::Variant` or `Tier::Map`, in
  `crates/formats/forge-doc/src/variant.rs`). A variant holds
  `Placement::Add`, `EntryOp`, link, unlink and label ops, and nothing
  else: no recipe but the kit's and the AI ground's, no import slot, no source map, no
  placement set or removal by running index, no tag-field, mesh or
  bitmap op. So a variant
  changes the scenario's placement blocks and no tag, its build is a
  scenario patch, and it fits every map the kit fits. A document with
  more is a **Forge map**: it is picked as a map
  ([forge-design.md](forge-design.md), slice F14), keeps `.h2forge`,
  and is never offered as a variant.
  A variant may also hold one Firefight wave set (`waves`, which builds
  nothing, [forge-firefight.md](forge-firefight.md), "The wave set"), and
  in the design, as the AI ground recipe's class donors only, source
  maps (the same page, "Enemy classes").
- **Play form and session form.** A session's document has the
  `forge_kit` recipe (`forge_doc::KIT_RECIPE`) and a saved variant does
  not ([forge-design.md](forge-design.md), "The kit").
  `forge_doc::play_form(&doc)` drops it and `session_form(&doc)`
  appends it after any other recipe, so the play form of the session
  form is the document. A form that changes the recipes changes the
  identity, so it drops `expect`. Save writes the play form and Load
  opens the session form at a fresh log head. The tier is judged on
  the play form.
- **The name** is 1 to 16 characters (`forge_doc::MAX_VARIANT_NAME`),
  the length of the game's own variant names, so it fits every retail
  text that shows one; it is not blank and has no control character
  (`forge_doc::variant_name`). `ForgeDoc::check_variant` holds a
  document to the variant tier (`Refusal::Tier`) and its title to
  that rule. Two variants of one base map may not share a name,
  compared without case: the store's check.
- **Identity.** A variant's id is the document's
  (`ForgeDoc::id`). The map it makes has the `MapId` of format 2, the
  hash of the base's hash and the document's
  ([maps.md](../../formats/content/maps.md), "Identity: `MapId`"). That one value names "this
  variant of this map" everywhere a map is named.
- **On disk.** `<data>/map-variants/<base map>/<file>.h2mapvariant`,
  one directory a base map. `<file>` is the name made safe for a file
  system; the name of record is the `title` inside. `live/<id>` under
  the same directory holds the ones fetched from Live, as the
  game-variant store keeps its Live copies
  (`crates/extensions/game-core/src/game_variants/store.rs`).
  `forge::files::variants` owns the store (`crates/extensions/forge/src/files.rs`):
  `list(data, map, installed)`, `save(data, doc, replace)`,
  `load(data, map, file, installed)`, `rename`, `duplicate`, `delete`,
  where `installed` is the hash of this machine's map of that name, or
  `None`. A file is named by its stem. `save` writes the play form and
  refuses a name another variant of the map has, compared without case
  (`variant_name_taken`), unless `replace` is set; a rename or a
  duplicate never replaces. Two names that make one stem get `-2`. A
  rename or a duplicate drops `expect`, since the title is in the id.
  `list` gives every file, the Live copies after the saved ones, then
  the packaged ones ("A map variant in a package"), each
  with the `Problem` that bars it and its sentence; `load` refuses with
  the same one. Rename, duplicate and delete act on saved files, and on
  one that has a problem. Files are user output and stay out of Git
  checkouts. `suggestable(data)` lists the files of every map that a
  game variant may suggest: the variant tier, this build's builder, in
  their own map's directory, with their base hash and document id. The
  `.h2forge` store of Forge maps is the same module's
  other half. On the Map variants dialogs a fact row (the page's "No map
  variants", the open variant's "Open now") takes no A, and the footer
  follows the focused row: A Select and B Back on an action, B Back
  alone on a fact
  ([forge-map-variants-ui.md](forge-map-variants-ui.md)).
- **No game bytes.** The document rule holds unchanged: typed values an
  author set, tag keys, digests. A print and a `was` are digests. An
  own entry's position is never written unless the author moved it,
  and then the value is the author's.

### A map variant in a package

A package holds a map variant as a `map-variant` item
([studio-redesign.md](../../apps/studio/studio-redesign.md), "Contents"). The
source is the same file, so a variant saved in the game and a packaged
one are one format. Code: `crates/tools/workspace/src/map_variants.rs`,
`forge::files::variants` (`Packaged`, `install_packaged`),
`boot::packages::at_boot`.

```toml
[[item]]
kind = "map-variant"
source = "map-variants/lockout/castle.h2mapvariant"
```

| Step | Where | Does |
|---|---|---|
| Check | `workspace::map_variants::check` (`h2 package check`) | the source's name is `<stem>.h2mapvariant`, the stem letters, digits, `_` and `-`; the bytes read as a Forge document that passes `ForgeDoc::check_variant`; the item names no `tag` |
| Build | `workspace::map_variants::apply` | changes no map: the variant's map is built when a lobby picks it ("Materialising for a match") |
| Boot | `boot::packages::at_boot`, and the browser's `web_runtime::content::mount` | pass `workspace::map_variants` for the enabled packages to `game::map_variant::install_packaged`. Forge reads the documents with `Packaged::read` and replaces the store’s packaged entries |
| List, load | `variants::list`, `load`, `suggestable`, `duplicate` | a packaged variant is a row of source `Package` after the saved and fetched ones, with the same checks and `Problem`s; its handle is `<package>.<stem>`, which no file stem is |

A packaged variant is used wherever a saved one is, since every reader
goes through the store: the lobby's Map Variant picker and Change Map
(`lobby_mode::{map_variant_list, usable_variants}`), Forge's Map
variants dialog, the pick's build (`map_variant`), the rules gate's
census and a game variant's suggestions. `Source::loads` is true of a
saved and a packaged variant and false of a fetched one.

| Call on a packaged variant | Result |
|---|---|
| `load`, `duplicate` | as a saved one; the copy is a saved file |
| `rename`, `delete` | refused, `variant_packaged`: "That map variant belongs to the package <id>. Duplicate it to change it." |

A map package under `<data>/maps` holds map variants too, as `[[pack]]`
layers ([maps.md](../../formats/content/maps.md#map-variants-in-a-package)).
They are packaged variants with the handle `map:<directory>.<stem>`, given
to the store by `variants::install_map_packages`.

`list_with`, `load_with` and `suggestable_with` take the packaged
variants as an argument in place of the installed ones; Studio and the
tests call them. A package that is off takes its variants out of every
list. Studio saves a variant as an item of the edit target and never
writes the store's files ([studio-flow.md](../../apps/studio/studio-flow.md),
"Forge variants and items").

### How a pick names a map variant

A pick is a map and, optionally, a variant of it: the map as the game
names it, and the format 2 `MapId`.

| Who picks | Holds the variant as | Where |
|---|---|---|
| The custom-game lobby | `lobby_start::map_variant() -> Option<MapId>`, beside the lobby's map; the pick's name and build in `map_variant::picked()` | `crates/extensions/game/src/{lobby_start.rs, map_variant.rs}` |
| A Live session | `NewSession.map_id`; `map` stays the base map's name. The lobby's session names the pick once it is built (`map_override::lobby_map_id`, `map_variant::playing`) | `crates/live/live-proto/src/session.rs`, `crates/extensions/game-core/src/map_override.rs` |
| A playlist entry | `map_variant: <MapId>` on a record of the hopper JSON. The retail record has no room for a hash, so the server keeps it in a table by hopper and record position, moved by the patch's `from` as the other bytes are ([live-admin-api.md, "Map variants on entries"](../../live/live-server/admin/live-admin-api.md#map-variants-on-entries)), published as `HopperVariantsSet` and served with the pins. The playlist editor keeps the same table in a file beside its `.dat` | `crates/live/live-server/src/hopper_variants.rs`, `crates/live/live-proto/src/hopper/map_variants.rs`, `crates/tools/hopper-edit/src/map_variants.rs` |
| A game variant | `maps: [{base, variant, name}]` in the `.h2variant` bundle: map variants its author made it for. The `0x130` record is untouched | `variants::portable::Bundle` |

- **A playlist entry is a pair.** The record's level id must be the
  variant's base map, and the server checks it at publish, with the
  document published, listed and of the variant tier. An entry's
  variant is allowed in its hopper's ranked sessions as a pinned map is,
  for as long as the entry has it
  ([maps.md](../../formats/content/maps.md) section 5). Two records of one hopper with the
  same level id and the same variant record must name the same map
  variant, so the host can tell a record in the block it draws from by
  its map and the hash of its game variant.
- **A matchmade game plays its entry's variant.** Every map variant of a
  playlist is built before a search queues or a join goes on
  (`live_hle::playlist_variants`), and the host's draw gives the entry its
  package's list id (`map_variant::playlist`). An entry whose variant is
  not ready is left out of the draw; it never plays the original map
  ([live-matchmaking-hoppers.md](../../live/live-hle/live-matchmaking-hoppers.md#610-building-playlists-and-custom-maps-in-them)).
  A pick left from a custom game's lobby is not used there.
- **A game variant only suggests.** Picking a game variant never
  changes the lobby's map or map variant. When the lobby's map has a
  suggested variant on this machine (`map_variant::suggest`: the
  suggestion's base is the installed map's hash and its `variant` the
  saved document's id), the Map Variant picker opens on it, with Original
  still first and the rest by name, and its line ends "Made for
  <game variant>."; a held pick wins, and a suggested variant that fails
  the store's checks is not opened on. The suggestions are written by
  Studio's variant tool (**Suggest map variants**, `variant.maps` and
  `variant.export`) and by `game_variants::store::Store::set_maps` for a
  game variant kept in the game's store, from the map variants on this
  machine (`forge::files::variants::suggestable`); the retail editor
  saves through the save storage, whose variants port with none. What
  a game variant *requires* of a map is its script's labels, which the
  start gate enforces.

### The lobby

Game Setup has **Map Variant...** under **Change Map...** in the
CUSTOM GAMES and FORGE modes (`lobby_mode::arrange`); in FORGE it picks
the map variant the session opens.

1. **Change Map...** picks the map
   ([map-select.md](../game/map-select.md)). A map with saved variants opens
   its page, the map itself and then each variant
   ([map-select.md](../game/map-select.md#a-map-with-variants)). A new map
   picked without a variant clears the variant.
2. **Map Variant...** opens a picker dialog on top of Game Setup
   (`kit.picker.map-variant`):
   **Original**, then this map's variants by name. The description
   gives the author, the counts by kind and the game types it has
   goals for (`forge_screens::variants::detail` writes the author and the
   counts by kind; `map_variant::goals::describe` writes the game types
   from the base map's netgame flags with the variant's edits,
   `forge_doc::games::goal_games`). A variant with goals for all five game
   types that use them says "Goals for every game type.", and one with none
   says "No goals.". Until they are read the line says
   "Reading its goals...", and a variant whose base map is not hashed yet
   says "Checking this map..." and cannot be chosen; the open picker fills
   both in (`picker::Pick::refresh`). A variant that cannot
   be used is listed with its reason as its description and cannot be chosen.
3. The lobby's panel shows the variant's name on the line under the
   map's (`lobby_mode::panel_lines`).
4. In FORGE the pick is what the session opens: Original is a new
   variant of the map.
5. **Start Game** materialises first when the package is not cached
   and is refused, with the reason as the lobby's status line
   (`lobby_status.rs`), when any check of "Rules and limits" fails for
   the host or a member. `map_variant::pick` loads the variant with the
   installed map's hash (`variants::load`), starts the build once on its
   own thread, and holds the start state
   (`lobby_mode::start_refused`) while it builds (the line says
   `Building <name>...`) or is refused (the table's sentence). A pick is
   cleared by a change of the lobby's map (`map_variant::sync`, read
   where the lobby's state is read), by Original and by leaving the lobby.
   In FORGE mode with no pick, `map_variant::follow_mode` (called by
   `lobby_mode::variant_hold`) picks the map's empty draft with the
   kit (`pick_kit`): the package carries the `forge_kit` spare rows, and
   `kit_start` names it for the load, where `forge_map::open` lets a
   session open on it and reads its spare rows into the session's kit
   ([forge-editing.md](forge-editing.md), "The object menu").
   Without a builder in the game (`game::map_variant::install`) a pick
   is `variant_build`. A member whose machine refuses the variant prints
   the sentence there (`live_hle::client`, `map_ready`) and does not join.
   It tells the host why with one signal through the session's
   [signalling mailbox](../../live/live-server/api/live-api-social.md#webrtc-signalling)
   (`live_hle::rtc::refusals`): the map and the refusal's name, never a
   sentence. The host's status line then says `<gamertag>: ` and the
   table's sentence for its own pick (`variant_member`,
   `map_variant::members`) for 20 seconds, while that is still its map.
   A countdown stays in view, and Start Game is not held: that player
   never joined. A failed download is not told, and neither is a refusal
   in a matchmade session. System Link has no mailbox.

The row is absent when the `forge` feature is off. Only the party
leader picks, as for the map.

### What the lobby knows without waiting

A build holds the `Maps` until it is done, and a hash reads a whole map,
so the game thread does neither. `map_variant::known` keeps the answers:

| Asked for | Read by | Until then |
|---|---|---|
| a map's SHA-256 (`map_variant::installed`) | the `map-hashes` thread; `map_variant::prime` asks for each listed map with variants when the lobby first shows a catalogue | `Installed::Unread`: the Map Variant picker says "Checking this map...", Change Map's pane that it is checking the map's variants, the start gate has no verdict, and the lobby does not move to another map |
| a variant's goals (`goals::describe`), by map path and document id | the `map-variant-goals` thread, which reads each base map's placements once | "Reading its goals..." |
| a pick's document on a map not hashed yet (`map_variant::pick`) | the build's thread | `Building <name>...` |
| a built package (`known::package`) | the game thread, only while nothing holds the maps | a pick asks again on the build's thread; a starting game looks in `<data>/maps` (`known::on_disk`) |

A map's hash asked for during a build arrives after the build. Threads
that may wait use `map_variant::read_installed`.

### Materialising for a match

Every machine builds the map from its own disc; no built byte travels
([forge-design.md](forge-design.md), "Materialising").

- **The host** builds when the leader picks, off the game thread, into
  `<data>/maps/forge-<first 16 hex of the id>/`, and reuses a package
  whose receipt matches: its manifest's id is the pick's and its files
  are there (`boot/src/forge_maps.rs`, `DiscMaps`, over the `Maps` trait
  of `map_variant.rs`).
- **A member** learns the pick from the session's `map_id`.
  `live_hle::maps::MapGate` asks Live which map package has the id, then
  which variant builds it (`GET /v1/map-variants/by-map/{map_id}`). It
  checks this machine's copy of the base map against the variant's
  (`variant_base_missing`, `variant_base_hash`) before it fetches
  anything, gets the document, builds it
  (`map_variant::build_document`) and holds the result to the id the
  session named (`variant_expect`). The join goes on when its package
  resolves, and is refused with the rule's sentence before any map load
  otherwise.
- **Getting the document.** From this machine's store by id
  (`MapGate::on_document`, `variants::by_id`: saved, fetched or packaged);
  else from Live. A host in a Live lobby whose pick is not on Live
  uploads the document its package was built from, unlisted, when the
  lobby's session names it
  (`map_variants_live::share_pick`, tried again after 30 seconds when it
  fails), so it answers by id and is in no list but the host's own on the
  site. When the server's answer says it listed the upload for everyone,
  the game deletes it there, does not try again, and the lobby's status
  line says so (`live_hle::map_variants::share`). One that was on Live
  before is left as it is. In a System Link
  game without Live a member must have the file; a member who does not
  is named in the host's refusal. The Forge session channel of slice
  F5 carries a document to a joiner and replaces that refusal.
- **Editing a disc map.** The Forge lobby keeps the base selected.
  The kit worker publishes the built package before reporting ready.
  `map_variant::queue_pick` matches the multiplayer map id and scenario
  at `OPTIONS_QUEUE` and writes the installed kit slot and alias together.
  Direct editor starts prepare it before map installation and resolve it
  afterward (`boot/src/forge_maps.rs`). The document keeps the disc
  name and hash so saves and rebuilds use the same base.
- **At load for play.** The lobby's map stays the base's level id. In a
  custom game `map_variant::queue_pick` gives the start the variant's own
  slot and alias, as it gives a Forge start the kit's, so the game loads
  the built file where it would load the disc's. The options of one start
  are changed and nothing else, so the next start on Original loads the disc's map.
- **A dedicated host** does the same from its host data, and refuses a
  session whose variant it cannot build before it accepts players
  ([dedicated-host.md](../../live/live-server/dedicated-host/dedicated-host.md)).

### Live

- **Store.** The document is kept whole in a signed `ForgePublished`
  event, under its own SHA-256 id, after `forge-doc`'s validator and its
  variant tier have passed it ([forge-design.md](forge-design.md),
  "Saving and sharing on Live"). The event's projection keeps the tier,
  the base's map name and hash, the name, the author and the counts by
  kind, so `GET /v1/map-variants?base=<sha256>` lists a map's variants,
  `GET /v1/map-variants/{id}` gives one and
  `GET /v1/map-variants/by-map/{map_id}` the one that builds a map
  ([live-api-rules.md, "Map variants"](../../live/live-server/api/live-api-rules.md#map-variants)).
  A preview picture is a content blob under the map packages' rule
  (512 KB, PNG or JPEG) that the event names by hash.
- **Upload.** Studio signs in to Live, in the bar's Live menu, with a gamertag and a sign-in code
  and keeps the key in the macOS Keychain. **Upload to Live** on a variant
  document (`forge.upload`) sends the document and a preview
  picture (**Preview** renders the World camera's view) to the signed-in account's list
  ([agent-api.md](../../apps/studio/agent-api/agent-api.md#live-account)).
- **Sharing.** The Live site has a page a map with its variants and a
  page a variant ([web-app-pages.md](../../live/web/web-app-pages.md#forge-map-variants));
  **Download** puts it in the signed-in player's list (`ForgeSaved`),
  which the game fetches into `live/` at sign-in as it does game
  variants: the list from `GET /v1/accounts/{who}/map-variants`, then each
  listed document the store lacks from `GET /v1/map-variants/{id}/document`, kept
  only when its id and variant tier check
  (`game-core/src/map_variants_live.rs`, `forge::files::variants::put_live`).
  Offline or signed out the fetch logs why and keeps the files it had; the
  browser keeps none. In the game, **Upload to Xbox Live** is a row of a
  variant's actions (`map_variants_live::upload`, [forge-map-variants-ui.md](forge-map-variants-ui.md)).
- **Limits.** A variant is refused over 1 MiB and over the document's
  op cap; the account quota and moderation are the map packages'
  ([live-admin.md](../../live/live-server/admin/live-admin.md), section 7). The name and
  description are moderated as gamertags are.
- **Both homes.** Routes, the event and the checks are in the local
  server and the Worker, and the parity suite covers them
  ([live-worker.md](../../live/live-worker/live-worker.md)).
