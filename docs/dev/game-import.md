# Importing another game: census, uniques, convert once, export

Status: Design. Nothing here is built; "Today" rows cite the code this replaces.
Code: `crates/tools/game-import` (new: phases, store, seam), `crates/games/h1-convert`, `crates/games/h3-convert` (new: each game's sources, census and converters). Replaces the drivers in `crates/apps/cmd-h1/src/{h1_store_import,h3_store_import,h3_store_level}.rs` and `crates/tools/h1store`.
Switch: none.

One pipeline imports Halo 1 and Halo 3. It reads every map of a game, finds
each distinct tag by content, converts each once into the tag store, then
writes every level from stored tags alone. The one rule: after the convert
phase nothing reads a source map, and after the export nothing is added to
a level that is not a stored tag or a row of a sandbox item.

```mermaid
flowchart LR
  S[0 sources: disc, PC, CE, extra maps] --> C[1 census: every tag of every map, hashed]
  C --> U[2 uniques: converter + version + content]
  U --> X[3 convert once: unique to stored tags]
  X --> E[4 export: level manifest, then images]
  E --> G[game: image by level and sandbox]
  X -. memo: unique to outputs .-> U
```

## The decisions

| # | Question | Decision |
|---|---|---|
| 1 | What is a unique? | (converter id, converter version, content hash of what that converter reads). One conversion per unique, whatever map it was met in |
| 2 | How do two maps' different tags of one path live together? | They are two uniques of one key. Each level's manifest names the unique of every key it reaches; no file is "the main one" |
| 3 | What does a level export write? | The level's manifest, and nothing else outside the tag store. Its scenario, BSPs, lightmaps and attachments are stored tags like any other |
| 4 | Where does the sandbox apply? | At image build, as today, as a function of stored tags and the sandbox item only. The export builds the native image and each preset; a mix builds on first load |
| 5 | What is an image's identity? | The level's export id, the hash of the sandbox rows the level uses, the builder version. The store-wide revision leaves it |
| 6 | Where does the code live? | The phases and the store in the engine crate `game-import`, which names no game. Each game registers an `ImportGame` from `<game>-convert` |
| 7 | What re-runs on a change? | The census of changed sources, the uniques that are new, the levels whose manifest moved, the images whose id moved |

## How it works

### Phase 0 and 1: sources and census

| Step | Does | Today |
|---|---|---|
| sources | lists every map file of the game: disc, Halo PC, Custom Edition, extra folders, each with its SHA-256. For Halo 3, pixels and samples live in the `shared.map` and `campaign.map` resource pages (`h3map::disc::open_set`): those maps' SHA-256s are inputs to every unique whose resources they hold | `h1store::sources::plan`; Halo 3 reads a `--map` list (`h3_store_import::DEFAULT_MAPS`) |
| resolve | for a tag whose bytes are outside its map, finds them: a resource map, a borrowed one, a text donor | `h1store::sources::resource_dir`, `h1_store_import::text_donors` |
| census | per map, per tag: group, path, shallow hash, deep hash, the converter that claims the group | `h1objects::fingerprint::SourceIndex`, run only inside a conversion |

The census is one table per source file, `<store>/<game>/census/<sha256>`,
written once and never edited. It converts nothing and writes no tag. A
source whose SHA-256 has a census is not opened again.

| Hash | Over |
|---|---|
| shallow | the tag's bytes with addresses taken out (today's fingerprint rules, [asset-store.md](../games/h1/asset-store.md) "Conversion memo"), and the bytes of every resource it owns: pixels, samples, model vertices |
| deep | the shallow hash, then the deep hash of each tag it references, in reference order. A reference cycle hashes as one unit: its members' shallow hashes, sorted |

The deep hash is a Merkle hash, so a map's census costs one pass over its
tags. Today's fingerprint scans an object's whole closure again for each
object ([measurements](../games/h1/notes/2026-12-06-import-reconversion.md)).

### Phase 2: uniques

```text
unique = SHA-256( converter id, converter version, deep hash,
                  each declared outside input: key + content hash )
```

| Part | Rule |
|---|---|
| converter id | one per entry point: `bitmap`, `sound`, `shader`, `model`, `object`, `scenario`, `structure`, `lightmap`, each game's own list |
| converter version | the converter's own number, hashed with the versions of the converters it calls, and with the def layout (size, `retail=`, `h1=` offsets, fields) of every group it writes. Bumping `bitmap` moves bitmaps and what inlines a bitmap, and no sound. A def change (`jpt!` h1 fields moving from `+0x34` to the `·h1` area) moves exactly the uniques that write that group, with no hand bump. Per-format extensions (`mach`, `ctrl`, `bipd`, `hlmt`, `jpt!`) need no converter id: the `object`, vehicle, biped and device converters write them |
| outside inputs | a Halo 2 template read by key from the store, an authored file (`content/halo3/levels/<stem>.toml`). Each is declared and hashed; an undeclared read is a bug `--verify` finds |
| not an input | the map the tag was found in, the order maps are read, a sandbox file, another level |

Variants fall out: one path with two contents is two uniques, and each
level names its own. A level's own tags (`scnr`, `sbsp`, `ltmp`) are
uniques with one user and need no special rule (`h1store::LEVEL_OWN`
goes). The source-order policy becomes one census rule, stated once: for a
Halo PC or Custom Edition map, a key the disc holds in a level of the same
kind takes the disc's unique. It is a function of the census, so import
order cannot change the result.

### Phase 3: convert once

The driver walks the unique set, not the maps. Each unique converts from
the first source that holds it, puts its tags, and records
`unique -> [(key, output hash)]` in the memo. Uniques do not read each
other's output, so they convert in parallel; the store commits once at the
end of the phase.

| Today | Design |
|---|---|
| inputs hash per key (`h1store::Inputs`), fingerprint per conversion (`h1store::memo`), two schemes | one hash, the unique. The memo is keyed by it and covers every group |
| a memo only for shaders and objects; `bitm`, `snd!`, `mode`, `antr`, `sky ` convert every time | the census has already hashed their bytes, so they memoise too |
| a stored file per (key, inputs hash); the first map's is the main file (`Store::put`, `classify`) | a stored file per (key, output hash). Two uniques with equal output share a file |
| one version triple for everything (`h1_store_import::converter_version`), one number for Halo 3 (`h3_store_import::CONVERTER`) | a version per converter |

Equal output is the early cut-off. A converter bump that leaves a tag's
bytes unchanged moves no manifest, so no level exports again.

### Phase 4: export

A level's export reads the census and the memo, never a map.

```text
<store>/<game>/levels/<stem>.toml
  stem, kind, source, native sandbox
  scenario = key
  [tags]         every key of the closure = output hash   (not only the odd ones)
  [attachments]  role = key        clouds, lightmap.0, textures.0, water.0
  export = SHA-256 of the lines above
```

| Output | Holds |
|---|---|
| the manifest above | the whole closure, resolved. It is the level |
| stored tags it names | already put by phase 3: the scenario, BSPs, lightmaps and the level's attachments among them |
| images | built from the manifest: the native sandbox and each preset the set offers, by the export id |
| nothing else | no file under `<data>/lightmaps`, `<data>/materials`, `<data>/h1` or `levels/<stem>/` |

A level whose closure reaches an errored unique is not exported and is
named, as today (`Store::add_level`).

### The sandbox

The (level, sandbox) build stays a build step and stays on load for mixes.

| Option | Cost | Verdict |
|---|---|---|
| every (level, sandbox) exported ahead | six axes with three games each give 729 mixes per multiplayer level (`vfs::level_map::Mix`); most are never played | no |
| sandbox baked into stored tags per game | a scenario per sandbox per level, and a sandbox edit means a re-import | no |
| build on load only | a first load pays the build behind the loading screen (not timed, [asset-store.md](../games/h1/asset-store.md) "What's left") | today |
| **native and presets at export, mixes on load** | 2.4 MB an image ([census note](notes/2026-12-06-game-import-store-census.md)): 30 levels by 3 presets is about 220 MB; raw resources are shared by hash | chosen |

It still counts as "from tags alone" because the swap is a pure function of
two inputs: the manifest and the sandbox item (`workspace::sandbox`, a
content file of roles and keys). It is deterministic either way; the id
names every input. The build keeps the row swaps and loses every edit that
is one game's knowledge (the table below).

Image id: `LevelId` of (export id, the rows of the sandbox the level's
roles use and their output hashes, `SANDBOX_BUILD_VERSION`, packages).
Today it holds the store-wide revision (`level_sandbox::revision_of`), so
importing any map makes every image stale.

## Every injection, patch and side file

Fate: **tag** = becomes stored tag data, **seam** = an engine seam the game
crate fills, **row** = a sandbox row the generic swap applies, **kept** =
stays, with the reason, **gone** = deleted.

| # | What | Where today | When | Fate |
|---|---|---|---|---|
| 1 | Placed objects, palettes, netgame items, collections, weapon and vehicle lists, player units swapped by role | `sandbox_source::{swap_scenario,swap_collection,swap_lists,swap_globals}` | image build | kept: the generic swap, data only |
| 2 | Global sounds, grenades, falling damage, announcer lines, HUD alarms copied from a sheet | `sandbox_globals::{copy_globals_from,copy_events,copy_cues}`; sheet put per source by `h1objects::globals_sheet::to_store` | image build | row: the copy is a declared field list. The sheet is one unique, not one per source. `halo1_lines` goes behind `SandboxPart` |
| 3 | Halo 3's global materials appended; aliases when the sandbox has no sheet | `sandbox_globals::append_materials`, `SandboxSource::materials` | image build | row. "Is a Halo 3 level" becomes "the manifest names a materials sheet". `halo3\globals\materials` is one unique across maps whose `matg` materials are equal; a map with different materials gets its own key variant, named by its manifest |
| 4 | Scoreboard HUD at `mulg +0x540` | `sandbox_globals::set_scoreboard` | image build | row |
| 5 | Halo 1 health widget added to or removed from a player HUD | `workspace::sandbox_health`, `SandboxSource::player_hud` | image build | tag: both HUDs stored; the `health` row picks the key |
| 6 | Multiplayer Elite: unit, camera heights, body and shield points | `SandboxSource::{resolve_elite,apply_vitality}` | image build | tag: the converter stores the Elite with those values |
| 7 | Elite first-person arms from a10 | `h1_store_import/elite_hands.rs` (`elite_donor`) | import | kept as census: the manifest names a10's unique. No donor is opened |
| 8 | Sound gestalt, locale rows | `level_sandbox::settle` calling `h1_assets::{sounds,text}::store::place` | image build | seam: `Placer` in `tags::repo::build`. It is packing, not content |
| 9 | Sky model scale from the level's bounds | `level_sandbox::level_reach`, `h1_assets::sky::store::place` | image build | tag: a sky unique of the level, bounds as input |
| 10 | Halo 2 tags read as the `shared` or `single_player_shared` map has them | `level_sandbox::{halo2_base,level_ref}` | image build | kept: resolved at export into `[tags]` |
| 11 | `health`, `hud`, `starting`, `formats` beside the image | `level_sandbox::ImageEntry`; read by `game_core::{health,hud,loaded_map}` | build, then each start | kept: build output from rows and stored markers. The entry also carries `movement` (`ImageEntry.movement`, read at game start by `sim_bridge::tag_store::start_movement`) and a weapons-behaviour setting (h3-weapons.md decision 1); each is a row like `health` and `hud`. Readers go behind `LevelPolicy` |
| 12 | Store-wide revision in the image id | `level_sandbox::revision_of` | image build | gone: the export id |
| 13 | A Halo 2 base map per level for object templates, its SHA-256 in each fingerprint | `h1_store_import::Cx::{base_name,objects}`, `Bases` | import | gone: templates by key from the store, each hashed |
| 14 | First map's file is the main file; disc wins; a Halo PC level's disc copy | `h1store::Store::{classify,put,disc_copy}` | import | gone: the manifest names every unique. The policy is the census rule |
| 15 | Borrowed resource maps, text donors | `h1store::sources::resource_dir`, `h1_store_import::{open_pc_file,text_donors}` | import | kept in phase 0: the resolved bytes are what the shallow hash covers |
| 16 | Halo 3 items placed as Halo 2's through three sandbox files | `h3_store_level::Rows` | import | gone: the scenario names `halo3\` keys; the build swaps by role |
| 17 | Halo 3 level content (fog, sky, clouds), base level's first start and flag | `h3_store_level::{content_of,read_bases}` | import | kept as declared inputs of the scenario unique |
| 18 | Halo 3 lightmap bundle `<data>/lightmaps/<map>-bsp<N>/` | `h3_store_import::lightmaps`; `native_world_glue::halo3_bundle` | import; BSP load | tag: attachment `lightmap.<N>`, payload in `<store>/raw`. The tag carries the BSP structure checksum the reader checks today, so the reader stops comparing against the structure. Its unique is its BSP's unique plus the lightmap source |
| 19 | Halo 3 texture pack `<data>/materials/<map>-bsp<N>/textures.h2tp` | `h3_store_import::texture_packs`; `native_world_glue::halo3_textures` | import; BSP load | tag: attachment `textures.<N>`; unique as row 18 |
| 20 | Halo 3 water pack `water.h2wp` | `h3_store_import::water_pack`; `native_world_glue::halo3_water` | import; BSP load | tag: attachment `water.<N>`; unique as row 18 |
| 21 | Clouds `levels/<stem>/clouds.yaml` | `Store::put_level_clouds`; `game_core::sandbox::level_clouds` | import; first BSP load | tag: attachment `clouds` |
| 22 | Halo 1 weapon glyphs patched into every font file | `h1_store_import::WeaponGlyphs`; `workspace::kits::glyphs` | import; font serve | tag, one per weapon unique, and a glyph seam in `font` |
| 23 | Menu pictures, `campaign.toml` | `h2 h1 cards`, `h1campaign::manifest` | after import | kept: menu content, not the level. A picture is keyed by export id |
| 24 | "Is a converted Halo 1 campaign" by map name | Halo 1's manifest lists its campaign levels (`h1_game::CAMPAIGN_LEVELS`, `game_registry::Game::campaign_levels`); `game_registry::of_campaign_level` in `campaign_cache::is_campaign_level`, `workspace::onto` and the film metadata; `h1_game::is_campaign_level` in `h1-runtime`'s AI control, script builtins, conversation and passengers | each hook | seam: a marker the scenario converter writes; hooks ask it |
| 25 | Countdown digit string ids for `d40` | `h1_script_builtins/countdown.rs` | game start | tag: the converter records the ids |
| 26 | HUD swap and precision item swap written into loaded tags | `game_core::hud_swap::apply`, `precision::apply` | game activation | row: applied at build |
| 27 | Motion-sensor centre written to the executable's table | `hud_swap::Sensor::activate`, the HUD model's `SensorCentre` | game activation | seam: the value in the stored HUD, one engine write |
| 28 | Format table installed by map name | `game_core::loaded_map::install_formats` | game start | kept: read from the image served, not looked up by name |
| 29 | Sky drawn unfogged by key prefix `halo1\`, `halo3\` | `native_objects_glue/sky.rs` | map open | tag: a flag the sky converter writes |

Rows 18 to 22 use one mechanism: an attachment is a stored tag of a group
the game's contract crate owns, with its payload a raw resource. `h1mv` is
the precedent (`crates/formats/h1-contract/src/physics`). The image carries
it, and the reader finds it by group, so the lookup by folder name and
structure checksum goes.

## Interfaces

### Where the code lives

```text
crates/tools/game-import      engine: names no game
   Games (registry), ImportGame, Converter      the seam
   census, uniques, convert, export             the four phases
   store: keys, memo, manifests, errors         today's h1store, its Game enum gone
        ▲ implements, registers
crates/games/h1-convert       sources (disc, PC, CE), resolve, census rules, converters
crates/games/h3-convert       sources (disc, shared maps), converters, attachments
        ▲ register()
crates/apps/cmd               h2 import <game> [--census|--convert|--export]
```

```rust
// engine: crates/tools/game-import
pub trait ImportGame: Send + Sync {
    fn key(&self) -> GameKey;                       // prefix, folder, format marker
    fn sources(&self, roots: &Roots) -> Result<Vec<Source>>;
    fn census(&self, source: &Source) -> Result<Census>;
    fn converters(&self) -> &[&dyn Converter];
}
pub trait Converter: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u32;
    fn calls(&self) -> &[&'static str];             // converters it inlines
    fn claims(&self, tag: &CensusTag) -> bool;      // by group and content
    fn convert(&self, tag: &SourceTag, out: &mut Puts) -> Result<()>;
}
```

`h1-convert` starts as the registering crate over today's `h1convert`,
`h1objects`, `h1-assets` and `h1map`, which a `games` crate may use. Each
folds into it when a slice rewrites it ([multi-game.md](multi-game.md)
"Known gaps").

### Seam rows to add to multi-game.md

| Engine crate | Seam | Today's code that should sit behind it |
|---|---|---|
| `game-import` (new, `tools`) | `ImportGame`, `Converter` | `cmd-h1/src/{h1_store_import,h3_store_import,h3_store_level}.rs`, `h1store::key::Game` |
| `tags` (`repo::build`) | `Placer`: packs a stored payload into per-image tables | `workspace/src/level_sandbox.rs` (`settle`) |
| `workspace` | `SandboxPart`: a game's named sheet fields | `sandbox_globals.rs` (`halo1_lines`), `sandbox_health.rs`, `sandbox_source.rs` (`resolve_elite`) |
| `game-core` | `LevelPolicy`: health model, HUD style, converted-level marker | `health.rs`, `hud.rs`, `campaign_cache.rs` (`game_registry::of_campaign_level`) |
| `game-render` | `Attachment`: a reader per attachment group | `native_world_glue.rs` (`halo3_bundle`, `halo3_textures`, `halo3_water`), `sky_clouds_package.rs` |
| `sim-objects` | `MovementStep`: a game's movement step (`crates/games/h3-sim` registers it; boot calls `register`) | `sim_bridge::tag_store::start_movement` |
| `font` | glyph sets from stored tags | `formats/font/src/h1_weapons`, `workspace/src/kits.rs` (`glyphs`) |

### Commands

```sh
h2 import <game> [roots] [--only <level>]... [--census | --convert | --export] [--verify]
h2 import <game> status          # sources, uniques by converter, levels, errors
```

With no phase switch all four run. `--verify` converts every memo hit and
compares outputs, as `--verify-memo` does today.

## Re-import and speed

| Change | Today | Design |
|---|---|---|
| nothing | Halo 1: each source hashed and compared with its level's recipe (`Store::level_held`), no map opened. Halo 3: each source opened and hashed, then skipped (`Store::source_done`) | the same |
| one map file changed | that map converts every key and discards the reused ones (2.8 to 3.2 s, plus 4 s for its picture); the revision moves and every image of every level is stale | census of one map; its new uniques convert; its level exports; other levels' images stand |
| one converter bumped | every source forgotten (`Store::forget_sources`) and the memo dropped (`memo_keep_only`): all maps convert, all pictures render, all images rebuild | that converter's uniques and its callers'; a level exports only where an output hash moved |
| a sandbox file edited | every image id moves (`rows_hash` covers every sandbox of the set) | the images of levels that use the edited rows |
| a new map added | as one map changed | the same as one map changed |

| Stage of a stored multiplayer map today (2.1 s main thread) | Time | In the design |
|---|---|---|
| assets (shaders nearly all) | 0.3 s | not run: every unique is a memo hit |
| objects, of which inputs hashes 0.35 s | 0.8 s | not run; the Merkle census replaces the hashes |
| level conversion (`prepare_mp`, `level_set`) | 0.5 s | not run unless the scenario's unique is new |
| `add_level` closure through the repository | 0.2 s | the manifest is resolved from the census |
| `Store::commit`, several a map, index formatted twice | 0.25 s | one commit a phase |

S: a full re-import with nothing new should fall from about 2.5 s a map to
the cost of hashing each map file, and a converter bump from every map to
its own uniques. A first import should gain from parallel conversion and
from 34,688 live files for 9,961 keys falling towards one a distinct
output. None of these is measured; slice 1 prints the first real numbers.

## Slices

Each is one lane. The old import stays the default until slice 4 lands.

| # | Slice | Builds | Accept |
|---|---|---|---|
| 1 | Census | `game-import` (seam, census table, `status`), `h1-convert` (sources, resolve, shallow and deep hashes over `h1map`); `h2 import halo1 --census` | Runs on the Halo 1 disc's multiplayer maps and the CE folder with no store write but the census. Prints per map and per group: tags, uniques, share already seen. A rerun writes identical bytes and opens no map. Invented-map tests: equal tags in two maps hash equal; a referenced tag's byte, a pixel and a sample each move the deep hash; a cycle hashes |
| 2 | Uniques and versions | `Converter` ids, versions and `calls` for Halo 1's entry points; object templates read by key from the store; the memo keyed by unique for every group | `--verify` on the multiplayer maps reports 0 mismatches. An object met under two base maps is one unique. Bumping `bitmap` leaves every sound unique unchanged (test) |
| 3 | Convert once | phase 3 driver over uniques, parallel, one commit; files by (key, output hash); main file, `DiscWins` and `disc_copy` deleted; the census rule for official sources | The multiplayer maps import in any source order to byte-identical stores. Live files per key drop and the count is printed against the [census note](notes/2026-12-06-game-import-store-census.md) |
| 4 | Export | the manifest with `[tags]` and `export`; image id from the export id; native and preset images built; `--export` | With the source maps moved away, `--export` writes every multiplayer level and each loads (`h2 agent`, one round per preset). Importing one more map changes no other level's image id. Parity cases pass (`scripts/h1-parity.sh`) |
| 5 | Build-side injections, Halo 1 | rows 2, 5, 6, 8, 9, 26 of the table: `Placer`, `SandboxPart`, stored Elite and HUDs, the level's sky | `workspace` names no `h1_assets` function. An image built twice is byte-identical. Blood Gulch under `halo1` and `halo2` matches its capture before the slice |
| 6 | Run-time gates, Halo 1 | rows 11, 21, 22, 24, 25, 27, 28, 29: the scenario marker, `LevelPolicy`, attachments for clouds and glyphs | No reader asks a manifest's campaign levels (`game_registry::of_campaign_level`). A Halo 1 campaign level renamed on disk plays the same (parity case a30) |
| 7 | Halo 3 on the pipeline | `h3-convert` registers; per-converter versions replace `CONVERTER`; rows 3, 16 to 20; `h2 import halo3` through the same driver | Guardian exports with its maps moved away and plays under each preset. No file is written under `<data>/lightmaps` or `<data>/materials`. A second Halo 3 map reuses the shared uniques and the count is printed |
| 8 | Old path out | `cmd-h1`'s three drivers and `h1store` deleted; [asset-store.md](../games/h1/asset-store.md) and [h3/import.md](../games/h3/import.md) rewritten to this page | `cargo xtask crate-graph layers --check` passes with `game-import` in `tools` and both convert crates in `games` |

Slices 5 and 6 can run beside 3 and 4; 7 needs 4.

## Rules and limits

- A converter reads its tag, the tags it inlines, and declared outside inputs. It never reads the level it was found in, a sandbox, or another unique's output.
- A manifest names an output hash for every key of its closure. A key with no entry fails the export, naming the key and who names it.
- No silent fallback: an unclaimed group, an unresolved resource and an errored unique are named errors, as today.
- The census rule for official sources is the only place source kinds are compared.
- Halo 2's own extraction (`h2 tags extract`) is not part of this page; its tags are the templates and the sandbox targets.
- Campaign scripts read the Halo 1 disc's tables (`h1_cmd::campaign_scripting`). That is a declared outside input of the scenario unique.

## Evidence

| Fact | Label | Source |
|---|---|---|
| 9,961 keys hold 34,688 live files; 4,899 keys hold exactly two | Run | [census note](notes/2026-12-06-game-import-store-census.md) |
| All 178 live `bipd` files and 6,613 of 7,044 `effe` files are variants | Run | the same |
| An object's fingerprint holds the SHA-256 of its level's Halo 2 base map, and the base differs by level | Code | `h1_store_import::Cx::{base_name,objects}`, [asset-store.md](../games/h1/asset-store.md) "Conversion memo" |
| A converter bump forgets every source and drops the memo | Code | `h1_store_import::import` (`stale`), `h1store::Store::start_import` |
| An image is 2.3 MB and its raw resources are shared by hash | Run, Code | the note; `level_sandbox::assemble_sandbox` (`put_raw`) |
| 32 of 69 images were one (level, sandbox) pair under different revisions | Run | the note |
| The HUD and precision swap tables have no writer outside tests | S | grep for writers of `hud`, `hud_sensor`, `precision` in manifests; verify on a store-built level |
| Halo 3 side files are matched by `-bsp<N>` suffix and structure checksum, not by map | Code | `native_world_glue::{halo3_bundle,halo3_textures,halo3_water}` |

## Not verified

- That the base map is why most keys have two files. The fingerprint reads it, but the split was not traced key by key; slice 2's accept line settles it.
- That object templates can be read by key from the store with the same result as from a base map (`h1objects::base::Base::read`).
- That the swap handles a palette key the store does not hold (row 16): `SandboxSource::swap_kind` on a `halo3\` key with no stored tag.
- Census cost on the largest campaign map, and hashing sound samples that live in `sounds.map`.
- First-import time today and build time on a miss: neither is recorded anywhere.

## Related

- [multi-game.md](multi-game.md): the `games` domain and the seam shape.
- [asset-store.md](../games/h1/asset-store.md): the store, sandbox table and build on load this design changes.
- [h3/import.md](../games/h3/import.md): Halo 3's steps and side files.
- [tag-repo.md](../formats/tags/tag-repo.md): the repository under the store.
- Notes: [store census](notes/2026-12-06-game-import-store-census.md), [where a map's import time goes](../games/h1/notes/2026-12-06-import-reconversion.md).
