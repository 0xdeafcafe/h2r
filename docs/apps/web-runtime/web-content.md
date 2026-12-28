| Halo 1 map folders | `/sources/h1pc`, `/sources/h1pcce`: the distinct folders of the given files, as `Request::ce`; each map read whole through `hostfs` |
# Files, content and saves in the browser

Status: Partly built. The disc reader, the baked content set, the in-memory partitions and the kept saves and settings are built; the content set boots to the menu in a browser, and the saves' keeping has run only against a stubbed origin private file system ("Not verified").
Code: `crates/apps/web-runtime/src/storage.rs` (`open_disc`, `SharedDisc`), `src/disc.rs` (`BlockCache`, `totals`), `src/content.rs` (`content::mount`), `build.rs` (the baked packages), `src/page_settings.rs`, `crates/tools/workspace/src/serve.rs` (`rewrite`), `crates/extensions/forge/src/files.rs` (`variants::install_packaged`), `crates/runtime/vfs/src/memory.rs` (`MemoryBackend`), `crates/runtime/vfs/src/stream.rs` (`StreamFile`), `web/src/halo2/gameKeep.ts`, `src/extra.rs`, `src/map_pack.rs`, `src/halo1.rs`, `src/levels.rs`, `src/halo2_tags.rs`, `src/data_root.rs`, `crates/formats/hostfs/src/pack.rs`, `crates/formats/tag-repo-build/src/drive.rs`, `crates/games/h1-import/src/{import,disc,workers}.rs`, `crates/formats/mappack-layout/src/lib.rs`, `web/src/halo2/extraDiscs.ts`. Tests: `src/extra.rs`, `src/sources.rs`, `src/imports.rs`, `crates/formats/hostfs/src/tests.rs`, `src/halo1.rs`, `crates/games/h1-import/src/disc.rs`, `crates/runtime/vfs/src/memory.rs` (`a_stream_file_reads_in_place_and_is_not_kept`), `web/test/halo2/extraDiscs.test.ts`, the unit tests in `src/content.rs` (feature `services`), `src/disc.rs` and `src/storage.rs`, `web/test/halo2/stepStats.test.ts`, `crates/tools/workspace/src/serve.rs`, `crates/runtime/vfs/src/memory.rs`, `web/test/halo2/gameKeep.test.ts`, `crates/formats/settings/src/store.rs` (`a_text_store_saves_into_its_text_and_loads_back`), `crates/extensions/game/src/plan.rs` (`text_settings_round_trip_a_save`).
Switch: none.

The browser game keeps its data root in origin private storage. It reads the
visitor's disc through the page, serves our content packages baked into
the module through one rewrite of that disc, keeps the hard disk's
partitions in memory, and hands the saves and settings to the page to
keep between visits. This page is the Files service of
[web-runtime.md](web-runtime.md#services).

## The disc and the host readers

The host-side readers (`game::native_map`, `game::map_override`,
`game::hot_glue`, the rules' sound lookup) read the disc through the page's
reader. `storage::open_disc` mounts the disc with `vfs::DiscBackend::shared`
over `storage::SharedDisc`, the page's `File` behind a lock, so
`Vfs::file_source` gives each disc file as a `vfs::FileSource::Stream`: its
extent in the image, read through the same `SharedDisc` the guest's reads
use ([storage.md](../../runtime/vfs/storage.md), "Filesystem implementations"). A
disc file the content set rewrites as an overlay (mainmenu.map, for the
UI's screens, and the multiplayer maps) is a `vfs::FileSource::Spliced`
whose base is that `Stream` region, so the native map loaders (world,
lights, post, objects, all through `game::native_map::open`) open it by its
slot path as natively, with no host disc path. Partition1 can also
serve Map Pack streams and the store's assembled maps.

Every read that reaches the page is a synchronous call into the worker:
a `Blob` slice of the visitor's `File` read by `FileReaderSync`
(`web/src/halo2/gameWorker.ts`, `h2rt.read_at`), which costs by the call
more than by the byte. A movie alone asks for 82 reads a second (one per picture packet, two per sound packet; 634 KiB a
second of `intro_60`, 1039 of `attract_60`), and opening it reads its
frame index in 570 and 3602 small reads
(`crates/platform/bink-hle/tests/bik.rs`,
`retail_playback_reads_a_packet_a_frame_and_the_sound_twice`). So
`SharedDisc` reads through `disc::BlockCache`:

- The disc is cached in 64 KiB blocks, block-aligned; a read asks the
  page once for the blocks it needs that the cache does not have.
- A miss on the block after one the cache has is a stream reading on
  (a movie's picture or sound, the guest copying a map): it fetches up
  to 8 blocks (512 KiB) in one call, stopping at a block the cache has.
  A movie's two readers then cost about two calls a second.
- A read of 512 KiB or more goes to the page whole, into the caller's
  buffer, uncached.
- At most 128 blocks (8 MiB) are kept, the least recently used dropped
  first, plus one fetch's scratch. The disc never changes, so a block is
  never stale.

`h2rt_disc_stats` gives the counts (reads asked of the cache and their
bytes, the page's reads and their bytes), and a dev page's `pace:` line
ends with them a second (`disc:`, `web/src/halo2/stepStats.ts`), with the
milliseconds the page's reads took.

## Other discs

The page also takes the visitor's own Multiplayer Map Pack, Halo 1 and
Halo 3 discs (`web/src/halo2/extraDiscs.ts`; the home list's "Add the ...
disc" items). Each is one `.iso`/`.xiso`, remembered like Halo 2's in its
own IndexedDB store (`remember.ts`, `pickExtra`, `lastExtras`;
silently reopened where the browser still allows it, else on the next
Continue click). Nothing from them is ever served by Live.

The worker holds each `File` under its own read handle (Halo 2's is 1;
map pack 2, Halo 1 3, Halo 3 4: `extraHandle`), answered by the same
`h2rt.read_at` and `file_size`. Before `h2rt_init` it calls
`h2rt_extra_disc(kind)` per disc; the runtime then holds one
`storage::SharedDisc` (its own `BlockCache`) per disc in
`extra::ExtraDiscs`, reachable as `WebMachine::extras`, and
`ExtraDiscs::backend` opens one as an XDVDFS `vfs::DiscBackend`.

The page also takes loose map folders: Halo 1 PC's and Custom Edition's
(the visitor's `h1pc/`, `h1pcce/`). The worker holds each file under its
own read handle (16 on) and, before `h2rt_data_open`, calls `h2rt_source_file(handle, kind, path_ptr, path_len)` per file, with
its path from the picked folder (`h1pc/dangercanyon.map`). The runtime
holds a `storage::SharedDisc` per file (`src/sources.rs`) and, at the
Halo 1 import step, lays them read-only at `/sources/<path>` over the installed data root
(`hostfs::Overlay`, [hostfs.md](../../formats/hostfs/hostfs.md), "The
overlay"); writes there are refused.

| `kind` | Folder | Read by |
|---|---|---|
| 0 | Halo 1 PC or Custom Edition maps | the Halo 1 import: each folder is a Custom Edition folder (`Request::ce`, as `h2 import halo1 --ce DIR`) |

Another `kind`, or a path that is not a file inside a folder, returns 1
with the reason in the result buffer.

## The Map Pack

`map_pack::install` (`src/map_pack.rs`, called by `WebMachine::init` after
the saves are restored) installs the nine maps of the visitor's Map Pack
disc as `h2 import-mappack` does, with the same plan: `mappack_layout::Plan`
and `layout` (the crate `h2 import-mappack` shares), signed with
`kernel::content::sign`. Per map, under Partition1's
`TDATA\4D530064\$c\<offer>\`:

| File | Held as |
|---|---|
| `ContentMeta.xbx`, `patch.lvl`, `ContentImage.xbx` | bytes in the partition's memory (a few kB; rewritten each boot) |
| `<map>.map` (40 to 58 MB) | a read-only stream node, `MemoryBackend::mount_stream`: the map's extent on the disc, read through the disc's `SharedDisc` |

A stream node holds no bytes, takes no space, and is left out of
`MemoryBackend::entries`, so the kept saves stay small. `SharedVolume`
forwards `file_source`, so the host-side readers (`game::native_map`) get the
extent as a `vfs::FileSource::Stream`, as for the Halo 2 disc. The game lists
the maps because each `patch.lvl` is under `$c`, as on a console; the title
update is not installed. A disc that fails the plan leaves Halo 2 running
without the maps, with the reason on the console.

## The import steps

The imports run before the boot, as steps the visitor chose, so each is
seen and any can be skipped (`src/imports.rs`):

```text
h2rt_extra_disc / h2rt_source_file -> h2rt_data_open -> h2rt_import(step)... -> h2rt_init
```

`h2rt_import(step, only_ptr, only_len) -> u32` runs one step, once per
step chosen, in code order:

| `step` | Step | Reads |
|---|---|---|
| 0 | Halo 2's tags (`halo2_tags::extract_shared`; 2 and 3 need them) | the Halo 2 disc |
| 1 | Map Pack: refused (1); the boot installs it onto the partitions it makes (`map_pack::install`) | |
| 2 | Halo 1 (`halo1::convert`) | the Halo 1 disc and `/sources` folders |
| 3 | Halo 3 (`halo3::convert`) | the Halo 3 disc |

`only` (UTF-8, may be empty) is a direct launch's map stem, `a10` of
`level=halo1/a10`: only it converts. It returns 0 with the outcome line in
the result buffer, 1 with the named error, 2 when the page gave no input
for the step. The data root is synced after each step.

As each map starts, the runtime calls the page's
`h2rt.import_progress(step, done, total, name_ptr, name_len)`: `done` maps
of `total` finished, `name` the map's stem in UTF-8 (`a10`, `mainmenu`,
`guardian`). The converters' hooks are `h1_import::import::import_discs_progress`,
`h3_store_import::import_with_progress` and the `open` callback of
`tag_repo_build::drive::extract`; natively they are no-ops.

`h2rt_init` converts nothing: `halo1::at_boot` lists and serves the store's
levels (`levels::prepare`), and `h2rt_halo1_import` gives what that said.

## Halo 1

`halo1::convert` (`src/halo1.rs`) converts the visitor's Halo 1 disc
and loose Halo 1 map folders ("Other discs")
into the tag store of the data root (`content::store::default_data_root`,
`/data` here; its `tags` folder) with the converter `h2 import halo1`
runs: `h1_import::import::import_discs`, the one implementation, which
`cmd-h1`'s `h1_store_import::import` also calls
(`import_discs_progress`, which tells each level as it starts). It is import
step 2 ("The import steps"), run before `h2rt_init`; the boot only lists
what the store holds (`halo1::at_boot`). Nothing from the disc is served or
baked.

| Input | Read as |
|---|---|
| Halo 1's disc | `h1_import::disc::DiscRef::Reader` over the disc's `SharedDisc`: an XDVDFS reader with its own cursor per use; each map is read whole from it (30 to 100 MB) as its source is converted, one at a time |
| Halo 2's disc | the page's handle 1 through its own `SharedDisc` (`imports::run_page`): the campaign's script tables come from its `default.xbe` |
| Halo 2's tags | the store under the data root: extracted by step 0 ("Halo 2's tags"); the step extracts none itself |

Files go through `hostfs` (the converter crates' and `level-store`'s
reads and writes), the clock through `timeline::host_clock`, and
`h1_import::workers` runs its fan-out in order on `wasm32`. A missing
input is a named error: `h2rt_import` returns 1 with it in the result
buffer for the worker to show. A Halo 2 disc that does not extract is a
named error (`halo2_tags::extract_shared`, step 0), and Halo 2's tags
missing from the store at step 2 is `halo1::missing_halo2`. The success line, which says what
the visit kept and converted, is also posted as a notice.

### Halo 2's tags

`halo2_tags::extract_shared` (`src/halo2_tags.rs`) is import step 0, before
the Halo 1 and Halo 3 steps. It is `h2 tags extract`'s extraction: `tag_repo_build::drive::extract`
(the driver the CLI runs too, over `extract::plan_sets` and `extract::update`),
reading the maps of the page's Halo 2 disc in place
(`drive::disc_entries`, `Map::from_region` over a `DiscRef` stream). The three shared caches (`mainmenu`, `shared`,
`single_player_shared`) supply the mode-specific globals. The importer also
reads loose character, AI and shader templates from `01a_tutorial`,
`03a_oldmombasa`, `04b_floodlab` and `07a_highcharity`.

`<tags>/web-extract.stamp` records the disc size, selected map names and
extents, extractor version and tag format. An identical stamp skips extraction.
Each map goes to `import_progress` as the extraction first opens it, and to
the console as it finishes.

### Listing and loading the levels

When the store has converted levels, `levels::ReaderDisc` reads the map
directory and opens Halo 2's `mainmenu.map` once. Its multiplayer slots
and campaign ids feed both pickers before the VFS mounts.

| Input | Browser path |
|---|---|
| Campaign | `game::campaigns::mainmenu_ids` reads the disc ids. `build_installed` assigns unique starts to available missions. `state_for` supplies the plan's campaign hooks and progress. |
| Multiplayer | `game::new_maps::install_on` writes offers. `levels::mirror_content` copies their files to Partition1. `map_select::prepare_sources` groups the disc slots, store offers and mounted Map Pack entries by game. |
| Sandbox | `services::content_set` shares the selected baked packages with `levels::serve` and the DVD rewrite. `SandboxLevels::for_set` resolves each sandbox against extracted tags. The active settings choose the build on open. |
| Cache | `game::campaign_cache::configure` sets the guest slot table and header limits. The worker grants the extra logical space to each sparse utility partition. |

`Storage::vfs_with` mounts the same level builder twice. The DVD serves only
registered store paths such as `D:\maps\halo1_a10.map`. A bare filename
such as `beavercreek.map` still opens Halo 2's DVD file.

On Partition1,
the registered `T:\$c\<offer>\<map>.map` paths serve the imported maps the
multiplayer menu lists. Profile saves exclude generated offers. Each visit
recreates them from the current store and mounted discs.

The page option `level=halo1/a10` selects an installed mission on Normal
using the picker's exact campaign id, map id and scenario. A multiplayer
name such as `level=halo1/bloodgulch` starts a local match through the
qualified DVD path. An absent level reports the requested name at boot.
Without a direct start, import errors appear as notices and Halo 2 can boot.

### The data root

The data root (`/data`) is `hostfs`'s file system. When the worker can open
two origin private files, `h2-data.pack` and `h2-data.index`, as sync access
handles (`dataRoot` in `web/src/halo2/dataRoot.ts`), it calls `h2rt_data_open` and
the runtime installs a `hostfs::PackFs` over them (`src/data_root.rs`,
[hostfs.md](../../formats/hostfs/hostfs.md), "The pack").

The worker opens the files and calls `h2rt_data_open` before `h2rt_init`, with
or without extra discs, so a visit without the disc still lists the levels
an earlier one kept. Each import step syncs the pack and index when it
ends, including on an error, and `halo1::at_boot` syncs again. Serving a level image and writing
campaign progress also flush the index (`levels::sync_data`).

Everything else the game writes there, such as the game types a player has on
Live and the server browser's filters, is counted as it is written
(`data_root::counted`), and the index is written once the last change is a
second old (`data_root::settle`, after each step), when the machine ends, and
when the page hides (`h2rt_data_sync`).

A visit says on the hint line
what it found (`describe_opened`: files and MB kept, MB unused, or a damaged
index it started again from) and what it skipped: Halo 2's tags kept (the
stamp), each Halo 1 level kept (`already converted by an earlier visit`).
Without the files (no origin private file system, or another tab of the page
holds them) the data root is in memory for the visit, and the notice says
nothing is kept.

What lands in it is the output of the code: per extracted map the Halo 2
extraction reports its tags and `raw_new` bytes (the `Halo 2 tags: <map>:`
lines on the console), and `h2rt_data_sync` reports files, bytes and the
pack's length (`describe_synced`). The pack grows by every file written and
is not compacted.

### Studio on the page

Studio's page converts and opens levels of Halo and Halo 3 with this same
module, in a worker that starts no machine (`web/src/halo2/otherGamesWorker.ts`).
There is one conversion and one store: the worker opens the data root as the
game's does (`web/src/halo2/dataRoot.ts`), and ends after each job so that a game
can have it.

| Export | Answers |
|---|---|
| `h2rt_disc_levels(kind)` | The levels on the visitor's disc of that game, and in Halo's folders of loose maps, as JSON (`shelf::OnDisc`) |
| `h2rt_store_levels()` | The levels in the store and those that did not convert (`shelf::Row`) |
| `h2rt_import(step, only_ptr, only_len)` | The game's import step. `only` has the stems of the levels to convert, one a line |
| `h2rt_level_open(name_ptr, len)` | The size and hash of a converted level as the map file the game loads |
| `h2rt_level_read(offset, len)` | A part of that file |

The page side is [web-editor.md](../studio-web/web-editor.md#halo-and-halo-3).

## Halo 3

The worker gives the runtime a reader for the visitor's Halo 3 file
(handle 4, `Kind::Halo3`, wire code 2). `halo3::convert` is import step 3
(`import_with_progress`, each map told as it starts), independent of the
Halo 1 step. Both read the store step 0 extracted (a store without Halo 2's
tags is a named error) and share the data root and the installed level
list. A refusal in one step leaves the other one's successful levels
available.

`h3_import::h3_store_import::playable_maps` reads the map headers and
selects multiplayer maps and campaign missions with player insertions.
A direct start such as `halo3/guardian` selects that map from the list.

The shared [native converter](../../games/h3/import.md) reads the disc
in place. It opens an independent cursor for each reader and runs its
workers sequentially on wasm32.

The three sandbox definitions and level
TOMLs come from the baked packages under `/data/import-inputs/halo3`.
Converted tags, lightmaps and water and texture packs go through
`hostfs` into the visitor's data root. The page serves no disc data.

## Content

The game's content packages reach the browser as they reach the native
game: baked into the module and served through one rewrite of the disc
([studio-redesign.md](../studio/studio-redesign.md), "How the game
consumes packages"). `build.rs` writes the table of every package under
`content/` (the one `crates/apps/boot/build.rs` writes), so the module
carries our packages with no file read and no site file; nothing from the
visitor's disc is baked. `content::mount`, called by `WebMachine::init`
through `services::content_disc` before the kernel's VFS mounts, does
what `boot::packages::at_boot` does, with the same functions:

1. The set: the baked packages over no data root
   (`workspace::GameSet::baked_only`, what `GameSet::read` gives over an
   empty one), a package whose feature the plan's switches turn off left
   out whole (`services::page_switches`, the plan's own).
2. The browser passes `workspace::script_registry` to
   `game::community_variants::install_registry` for the built-in list and
   `workspace::map_variants` to `game::map_variant::install_packaged` for
   the map variant store. Both lists and the rewrite use the same loaded files.
3. The disc through the set's rewrite (`workspace::serve::rewrite`, a
   `vfs::RewriteBackend` over the disc): the per-map items (our screens,
   settings pages and skins on mainmenu, the pogo stick on every
   multiplayer map, and the rest), the pogo stick's weapons and the
   superbounce HUD font read from what the game is served, and the kits.

The kits (`workspace::kits`), on the page's inputs:

| Kit | Package | Input here | Served |
|---|---|---|---|
| `glyphs` | `core` | the page's button icons (`game::icons::Icons`, auto) | every font file with the icon sets, then the bot mark's gear, the Mods list's marks, the HUD's arrows and rings and the superbounce medals (`game::bot_mark`) |
| `campaign-cards` | `halo1` | `Menu::cards` reads installed level images and `new_maps::list_slots` supplies the offer count | mission artwork in mainmenu and space for the multiplayer offers |

The HUD kit's HUDs (`hud` items) are compiled into `hud-kit-core` and
reach the browser with the plan.

The rewrite keeps no cache, where the native one keeps its built maps
under `<data>/packages/cache/`: each map a package is for is built in
memory on its first read in a visit, and the `vfs::RewriteBackend` holds
it as natively.

The browser runs the disc imports separately from these native build steps.

| Native | Why not here |
|---|---|
| `map` and `map-patch` items built to `<data>/maps/` before the VFS mounts (`boot::packages::prepare_maps`; the content stage, `content/stage`) | the build writes map packages under the data root, which `new_maps::install_at_boot` then installs to `T:\$c` |
| `convert` items (the Halo 1 maps, the Map Pack) | their input is a second disc and their output is under the data root: the Map Pack installs as above, and Halo 1 converts into the data root's store ("Halo 1") |
| Firefight's kits (`firefight_kit::builtin::ensure`, on a thread at the start of a run) | the page's worker makes them when a lobby turns to Firefight ([web-forge.md](web-forge.md#firefight)) |
| A Firefight kit built again for another game's cast (boot's `ground_builder`, `test_maps`, feature `test-maps`) | the builder is boot's; the page's kits keep the cast they were made with |

Forge's and Firefight's maps are built by the page's worker, and Forge's saved files are kept by the page:
[web-forge.md](web-forge.md).

## Kept between visits

The worker keeps three files in the origin private file system, beside the
lifted module (`web/src/halo2/gameKeep.ts` and `forgeKeep.ts`, over
`liftCache.ts`'s `opfsStore`), and hands them back at the next boot:

| File | Holds | Out of the runtime | Into it |
|---|---|---|---|
| `h2-saves-<SHA-256 of default.xbe>.bin` | the hard disk's E: and C: as a store blob ([web-runtime.md](web-runtime.md#interfaces), Storage): the saves and profiles, for that disc | `h2rt_saves()` after a step | `h2rt_init`'s `saves` |
| `h2-forge-files.json` | the map variants and prefabs saved in Forge ([web-forge.md](web-forge.md#kept-between-visits)) | `h2rt_forge_files()` after a step | `h2rt_forge_put` before `h2rt_init` |
| `h2-settings.toml` | the game's `settings.toml`: every settings page, the skulls, the HUD position, the Graphics rows, per-profile values; one for every disc | `h2rt_settings()` after a step | `h2rt_settings_load` before `h2rt_init` |

The plan's settings store holds the file as text
(`settings::Store::load_text`, [settings-menu.md](../../formats/settings/settings-menu.md#where-settings-persist)):
each save edits the text and moves its revision, and `page_settings::changed`
hands the text out once per move.

The worker offers each copy to a keeper
(`keeper` in `gameKeep.ts`), which writes the newest copy two seconds
(`KEEP_EVERY`) after the first change it has not written, so a stream of
changes is written every two seconds and not each step. It writes what
waits at once when the page hides (`{ op: "visible", visible: false }`)
and when the machine ends or quits.

A write is a temporary file moved over
the entry, as the lifted module's is; one that fails (quota, a private
window) loses only that copy, and the next change writes again. No store
(a browser with no origin private file system) keeps nothing and boots
with an empty hard disk and every setting at its default.

## Not verified

- Halo 1 in a browser, none of it run there: that Halo 2's shared tags extract
  into the data root's file system and that this file system holds the store;
  that the map list shows the converted levels and that choosing one loads it
  (`game-core`'s `new_maps` and `vfs::level_map` read the data root through
  `hostfs`); that the feature plan runs with a data root (`/data`) in a
  browser. That the pictures of the disc's own map list slots decode there
  (`ReaderDisc::preview`), for the maps built on them and the frame of the others.

- The content set in a browser: that `workspace` and the rewrite run for
  `wasm32-unknown-unknown`, that our screens and the `glyphs` kit's marks
  are drawn, and a map's build time and memory there (each visit builds a
  map in memory on its first read, with no cache).
- Saves and settings kept across visits in a browser: `gameKeep.test.ts`
  runs the keeping against a stubbed origin private file system.

## Related

- [web-runtime.md](web-runtime.md): the runtime and its services.
- [storage.md](../../runtime/vfs/storage.md): the VFS's backends and file sources.
- [studio-redesign.md](../studio/studio-redesign.md): how the game consumes packages.
- [settings-menu.md](../../formats/settings/settings-menu.md#where-settings-persist): the settings store.
