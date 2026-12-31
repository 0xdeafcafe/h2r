# Halo 1 in the tag store: assets once, levels built on load

Status: Built. The Xbox disc import is written and not run on real data; the Custom Edition import is run; the Halo PC (`pc`) kind, borrowed resource maps and text donors are written and not run on real data.
Code: `crates/games/h1-store` (source paths, import order, dedup, inputs hash, conversion memo, writes), `crates/formats/level-store` (level entries, tag variants, pictures and revisions), `crates/games/h1-objects/src/fingerprint.rs` (source fingerprints), `crates/tools/workspace/src/{sandbox,level_sandbox,sandbox_source}.rs`, `crates/games/h1-assets/src/**/store.rs`, `crates/games/h1-convert/src/{store,level}.rs`, `crates/games/h1-objects/src/to_store.rs`, `crates/games/h1-import/src/import.rs`, `crates/runtime/vfs/src/level_map.rs`, `crates/extensions/game-core/src/sandbox.rs`, `crates/apps/boot/src/store_status.rs` (`level_serve`). Stands on `crates/formats/tags/src/repo/` (`TagRepo`, `closure`) and `crates/formats/tag-repo-build` (`build::to_tag_set`), `crates/tools/workspace/src/level.rs` (`assemble`, images by `LevelId`) and `crates/games/h1-map` (`H1Map`, Xbox and Custom Edition).
See [Settings](#settings) for the multiplayer and campaign sandbox choices.

```text
 halo1.iso (Xbox, v5) ─┐                       ┌─ halo1\... assets, once per key
 CE maps (0x261) ──────┴─ h2 import halo1 ───► │  halo1\levels\... scenario + BSP per level
                                               └─ <store>/halo1/ index, levels, errors
 halo2.iso ───────────── h2 tags extract ────► Halo 2's tags, same store

 load (level, sandbox) ─► image hit? ─ yes ─► serve
                             │ no
                             ▼
       closure(scenario, globals) through the sandbox table ─► to_tag_set ─► build ─► keep image
```

Every Halo 1 asset is converted once into the tag store
([tag-repo.md](../../formats/tags/tag-repo.md)) under the `halo1\` prefix,
beside Halo 2's tags. A level is its scenario, BSPs and placements, naming
those assets by key. The map the game opens is built on load for one
(level, sandbox) pair and kept. The sandbox is a data table that applies to
any level of the store; no Halo 2 map is a base, so a build holds what its
scenario and globals reach.

A converted tag keeps its Halo 2 group and carries the Halo 1 format
marker (listed as `bipd·h1`; [source-formats.md](../../formats/tags/source-formats.md)). `Store::put`
sets its game's marker on every tag (Halo 3's store, `halo3\`, sets Halo
3's) and refuses one marked as another game's.

## Tag paths

| Halo 1 source | Key in the store |
|---|---|
| tag `<path>`, converted to Halo 2 group `<g>` | `halo1\<path>.<g>` |
| one tag giving several Halo 2 tags of different groups | the same path, one file per group |
| one tag giving two tags of one group | `halo1\<path>\<part>.<g>`, `<part>` named by the converter |
| a scenario, its BSPs, its lightmaps, a BSP's wide geometry | `halo1\<scenario path>.scnr`, `halo1\<bsp path>.sbsp`, `.ltmp`, `.wgeo` |
| a Halo 2 tag | its retail path, no prefix |

The path is Halo 1's own, read from the source map; `level_store::key`
lower-cases it. A reference inside a converted tag is a `Ref(key)` to a
`halo1\` key, or to a Halo 2 key where the engine needs a Halo 2 tag (a
shader template, a HUD definition), written on purpose and never as a
stand-in for a Halo 1 tag that failed to convert.

## One store, several games

`level_store::key::Game` names a game's prefix and folder (`Store::open` is Halo 1's, `Store::open_game(game, root)` another's). The importer re-exports the records from `level-store`. Halo 1, Halo 3 and Campaign Evolved share one tag repository (`<store>/tags`), each with its own `<store>/<game>/` folder; `LevelEntry::find`, `read` and `list` look in every game's `levels/`, so the map list and the build on load find their levels. Campaign Evolved uses the Halo 2 format marker for tags with the retail Halo 2 layout and behavior. Halo 1 and Halo 3 side by side: [reference](notes/2026-12-05-asset-store-reference.md#one-store-several-games).

### Map names

A level's map name, campaign or multiplayer, is its game's folder and its stem: `halo3_zanzibar`, `halo1_beavercreek`, `halo1_a30` (`level_store::key::Game::map_name`, `game_core::sandbox::StoreLevel::map`). Halo 2's maps have no prefix, so no level of another game takes a Halo 2 map's name or another game's, and the map list offers each beside them. The name is the file the game opens (`maps\halo3_zanzibar.map`, the map list's content offer) and the key the lobby, saves, films and the Live lists use for the map.

`SandboxLevels::stem_of` resolves it to the qualified stem (`halo3/zanzibar`); `level_store::key::split_map_name` splits it. A campaign level's start record holds its scenario's folders and that name (`levels\a30\halo1_a30`, `StoreLevel::open_scenario`), so the game opens `maps\halo1_a30.map`; its campaign manifest still lists it by `a30` (`campaigns::build_installed`). The bare stem and the scenario's own basename still resolve to the level (`--level a30`).

`SandboxLevels::stem_of` resolves it to the qualified stem (`halo3/zanzibar`); `level_store::key::split_map_name` splits it. A campaign level's start record holds its scenario's folders and that name (`levels\a30\halo1_a30`, `StoreLevel::open_scenario`), so the game opens `maps\halo1_a30.map`; its campaign manifest still lists it by `a30` (`campaigns::build_installed`). The bare stem and the scenario's own basename still resolve to the level (`--level a30`).

A level entry's `[info]` holds what the game's own data says of the level for the map list: names and descriptions by list language, team counts by game type and any [campaign rally points](../h3/level-info.md#campaign-rally-points) (`level_store::LevelInfo`); a picture is `preview.png` (Halo 1's cards) or `preview.jpg` (Halo 3's) in the level's folder (`level_store::preview_path`); a Halo 3 level also keeps it as a bitmap tag its map carries (`level_store::picture`). Halo 3's: [level-info.md](../h3/level-info.md).

## Per asset, per level, per build

| Stored once per key (`halo1\`) | Stored once per level | Made at build, never stored as tags |
|---|---|---|
| bitmaps | scenario (`scnr`): placements, palettes, scripts, AI, cutscenes, recordings | the globals (`matg`) with the sandbox's player, item list and health fields |
| shaders | structure BSP (`sbsp`): geometry, collision, MOPP, clusters, portals | the scenario with the sandbox's swaps applied |
| models, collision, physics, animation graphs | lightmap (`ltmp`) and its bitmap pages | the sound gestalt (`ugh!`) over the closure's sounds |
| effects, particles, decals, lens flares, lights | level text | the simulation table, string table, datums |
| sounds, looping sounds | the level's entry in `<store>/halo1/levels/` | |
| skies | | |
| weapons, projectiles, damage effects, vehicles, bipeds, equipment, scenery, devices | | |
| text lists, HUD definitions | | |

A per-asset conversion reads the source tag, the tags it inlines (a model's
collision and physics) and Halo 2 templates by key. It never reads the level
it was found in or a sandbox, so one conversion serves every map.

## Sources and dedup

Sources, by kind (`h1_store::SourceKind`), imported in this fixed order:

| Kind | Store name | What | Official |
|---|---|---|---|
| `Disc` | `disc` | the Xbox disc's maps (`h1_map::disc::Disc`), campaign in level order, then multiplayer | yes |
| `Pc` | `pc` | Halo PC's six levels (`sources::PC_LEVELS`), in Custom Edition's format: a file of that stem whose header names the same level | yes |
| `CustomEdition` | `ce` | any other Custom Edition map: the community's | no |

A tag is stored once under its inputs hash (SHA-256 of the converter version and the converted tag; for an object's keys, of the Halo 1 tags it reads); a shader or object another map of the run converted from the same sources is not converted again ("Conversion memo"), every other tag is converted in each map that holds it; the disc wins a key it shares with a PC or CE map (the copy the disc's levels of the same kind read, `Store::disc_copy`; see "What a Halo PC level reads"), a PC-only key (the Banshee, the fuel rod, the new levels' scenery) is added, and a key with other inputs becomes a variant file read only by its level.

Each level keeps its own scenario, BSPs, lightmaps and wide geometry (`h1_store::LEVEL_OWN`, `Store::classify`). A multiplayer level uses the Halo 1 scenario path for all four keys. No field names a `wgeo` tag: a build reaches it as its BSP's companion, the `wgeo` key at the BSP's path (`tags::repo::companion`, followed by `tags::repo::closure` when the source holds it). Sources sharing that path can select different variants.

An official source's tag is a key's main file: a key a community map stored first, met in a disc or PC map with other inputs, takes the official tag as its main file, and the community copy becomes a variant its levels name (`Store::put`), since sandbox lookups read main files only. The disc takes the main file from Halo PC's the same way whatever the import order (a disc map met again after Halo PC's, as a retry), Halo PC's copy staying as a variant. A level that read the old main file is walked once for all the keys that change hands (`Store::reaches`). A level's entry records its kind (`source`); the map select lists a `ce` level under Custom Maps and the official ones under Halo: CE ([map-select.md](../../extensions/game/map-select.md), "Custom Maps").

The Elite first-person arms fit each level's cyborg rig. The first fit from a new converter becomes the main file. The store archives the old main by hash and saves other fits from the same converter as variants, including PC and CE fits (`h1_store::Store::put_generated_built`).

The Brute and Drone use original geometry on Halo 2 rigs. `Store::put_generated_halo2_biped` keeps the native movement format on their `halo1\` biped keys. Their roster rows set `keep_if_missing: true` so levels keep their own units until the bodies are installed.

The Brute's bare arms and legs have no guard geometry. For those empty `honor_off` options, `h1_import::import::cast::hide_bare_guards` writes the same hidden pick as the minor's flag (null string ID and index `-1`). The region and permutation arrays keep their order for damage states.

A PC or CE map reads `bitmaps.map` and `sounds.map` from its own folder when it has those its tags use, else from another `--ce` folder's (Halo PC's), borrowed, its tags found there by path ([map-format.md](assets/map-format.md#custom-edition)). Its text tags come from the folder's `loc.map`, else from the inline copies in each folder's `ui.map`, then the Xbox disc's `ui.map`, by path. Per map the import prints one line counting where its references resolved, and names each that resolved nowhere once; reading one is a named error.

A file that does not open is refused in the store for its reason, under the `scnr` key of its stem, until it opens (`import.rs`, `unopened_key`). A level converted before stays listed.

`h1_store::shared_maps::bring` copies a missing `bitmaps.map` or `sounds.map` in beside the maps that use it. A map reads its own folder's by offset too, so one is copied only when each map's tags are in it by path and each local bitmap's pixels lie in a `__pixels` resource of it.

A tag no converter handles is a named error and every level reaching it is left out of the store. An error belongs to the level that met it and carries the converters' version:

| Case | Result |
|---|---|
| a source reaches a key another level errored on | converts it again; the other level's error refuses nothing in this one (`Store::is_errored_in`) |
| that conversion succeeds, or the disc holds the key | the key's error and refusal lines go from every level (`Store::clear_errors`) |
| it fails | the error is recorded for this level |
| `--force`, or converters other than the store's | errors recorded under another version, or none, are dropped, with the refusals left with no error (`Store::start_import`) |
| a level had an error, or is not listed | the next import converts it again ("What makes a level unchanged") |

The dedup table, the store file layout and the error rules: [reference](notes/2026-12-05-asset-store-reference.md#sources-and-dedup).

### What a Halo PC level reads

A repository can keep its main tag files across a rebuild of the import
index. A disc import can then record only variants for a key. Any disc
line identifies a shared key for both Halo PC imports and mixed sandboxes
(`level_store::index::disc_holds`). For example, a multiplayer map using
Halo 1's HUD reads the multiplayer panel with both hands' widgets even
when the main file contains only one hand.

The main file of a key is the first disc map's copy under the first converter that put it (often a10's, a campaign level), and a later converter's copy is a variant beside it. A disc level with the same inputs as a copy already stored reuses it and puts no index line, so the index alone can name an old converter's line as a level's last. A Halo PC level therefore reads each key the disc holds as the disc's levels read it, from their entries (`Store::disc_copy`):

| Order | The copy |
|---|---|
| 1 | what most disc levels of the PC level's kind read: the variant an entry names, else the main file when that level has an index line for the key; a tie goes to the main file |
| 2 | no disc level of that kind reaches the key (the Banshee's bolt is in campaign maps only): the same over the disc levels of every kind |
| 3 | no disc level entry reaches it: the copy of the key's latest disc line |

A level's own scenario, BSPs and lightmaps are never the disc's. The main file is no stand-in for what the disc's levels read: it can be an older converter's copy, such as a grenade's `jpt!` without the Halo 1 format marker, whose explosion does no damage. Evidence: [note](notes/2026-12-07-halo-pc-disc-copies.md).

### Sweeping old variants

Each converter bump that changes a key's bytes stores the new copy as a
variant (`<key>~<hash>`) beside the old ones. After its last commit, every
Halo 1 and Halo 3 import sweeps its game's store (`Store::sweep`,
`crates/games/h1-store/src/store/sweep.rs`), with each removal named in
one line on the console.

| File | Kept while | Removed |
|---|---|---|
| a key's main file | always: a level reads the main file of every key its entry names no variant for | never |
| a variant | a level entry of any game names it, or it is the copy of its key's newest line of that source kind (the "latest disc line" above), or a map's newest line for the key names it | when every map whose line names it put the key again under a newer converter; its index lines go with it, written before the file |
| a variant no index line names | | a run stopped between the file and its commit left it |
| `<name>.tmp<n>` under `tags/<game>/` or `<game>/` | | a write stopped before its rename left it |

A file written in the last hour (`SWEEP_GRACE`) stays: another import's
files are not yet in the index it reads. When no variant file on disk
matches a variant the index names, nothing is removed. The old main file
beside a newer variant stays.

After the sweep the import prunes the raw files nothing names any more
(`Store::prune_raws`, `tags::repo::prune`): the pixels and payloads the
removed variants were the last to name, and a Halo 3 texture pack's maps
no pack names. Every game's tags, the manifests, the extent tables and
the texture pack indexes count as namers, and a raw file written in the
last hour (`RAW_GRACE`) stays ([tag-repo.md](../../formats/tags/tag-repo.md),
"Pruning raw resources"). Its removals are counted in one
`store: removed <n> raw file(s) nothing names` line. A Halo 1 import
writes no pixels outside the store's tags and raw files besides each
level's own pictures (`preview.jpg`, the menu picture).

### Deleting a level

A Halo 1 or Halo 3 level is deleted in two steps, so that it can come back.

| Step | Does |
|---|---|
| Hide (`h1_store::away::hide`) | moves the level's entry from `<store>/<game>/levels/` to `<store>/<game>/away/`. No list has it, no other file moves, and the revision stays |
| Put back (`away::put_back`) | moves it back |
| Give back (`Store::give_back`, `crates/games/h1-store/src/store/room.rs`) | removes what only it reads, its index and error lines and its `sources.txt` stamp, and adds it to `<store>/<game>/away.txt` |

`Store::weigh` works out what goes: the closure of each level's scenario over
the store's index, less the closure of everything that stays.

| Keeps a file | |
|---|---|
| a level that stays or is only hidden, of any game | it reads it |
| `weap`, `vehi`, `bipd`, `eqip`, `proj`, `char` and the globals | a [sandbox](#the-sandbox-table) gives them to any level |
| a tag path that a baked package or a file of the data root names (`ark_install::away`) | the player's packages and levels stay whole. The folders ick fills by itself are not read, nor is a cache map, which has its tags in it |
| another copy of the key that stays | a level that names no copy reads the main file |

A tag no level reads is not looked at. A Halo 3 level's texture packs and
import lightmaps go with it (`h3_store_bsp_dirs::files_of_level`); bakes made
here do not. Raw files go last, when nothing names them (`Store::prune_raws`).

The files on their way out are listed in `<store>/<game>/away-files.txt`
before the first goes, and `Store::finish_going` ends a removal that was
stopped. A file the index names again was converted since, and stays.

An import with no level named passes over the deleted ones and says so. One
that names a level converts it, and `Store::add_level` strikes it from the
list. `ark_install::away::free` holds the store's lock while it runs; an import
does not take that lock, so nothing may convert meanwhile.

### Keeping the store elsewhere

The store is `<data>/tags` to everything that reads it. Kept in another
folder, `<data>/tags` is a link to `<folder>/ick converted levels` (a junction
on Windows), so no path in the code or in the store's files changes.
`ark_install::keep` moves it. On the disk it is on already, the folder itself
is moved, which takes no time and no room. To another disk the files are
copied:

| Stage | Does | Stopped here |
|---|---|---|
| `carry` | on one disk only: moves the folder, then makes the link. A folder another disk is asked to take goes to `copy` | is done again |
| `copy` | copies each file to `<name>.ick-part`, compares its SHA-256 as read back, sets its time and renames it. A file that is there with the same length and time was copied before | goes on with the rest |
| `switch` | under the store's lock, copies what changed and removes copies of what has gone; then renames the old store to `<data>/tags-leaving` and makes the link | is done again |
| `clear` | copies what was written in the moment before the switch, then removes the old files | removes the rest |

| File in the data root | Holds |
|---|---|
| `tags-move.txt` | the stage, the new folder and the old one, until the move is done |
| `tags-move-copied.txt` | each file that was copied. Nothing else in the new folder is removed |
| `tags-coming` | the copies on their way back to the data root |

An import does not take the store's lock, so none may run while the store
moves. A link to a folder that is not there makes every write to the store
fail, so nothing is converted into the data root by mistake.

## What makes a level unchanged

An import leaves a level alone when the store holds it as the import would
make it. Before converting, it hashes each thing the level is made from into
a recipe (`h1_import::import::recipe`) and compares it with the one recorded
when the level was converted (`Store::level_held`, `<store>/halo1/recipes`).

| Part of a recipe | Levels | Hashed |
|---|---|---|
| the asset converter, the object converter, the level converter | all | each one's own version (`h1_store::Converter`) |
| its map | all | the kind of source and the file's SHA-256 (a disc's as compressed) |
| its name and text in Halo 1's menu | all | the menu card |
| Halo 2's tags | all | `extract.toml`, the mode's tag list, and the length and time of each file it names |
| the Halo 1 disc's program | disc, Halo PC | `default.xbe`: the bump palette and the script tables |
| the Halo 2 disc's program | campaign | `default.xbe`: the script tables |
| the Halo 1 disc's campaign maps | multiplayer | each one's SHA-256: the shared Elite comes from the first that has it |
| the maps beside it | Halo PC, community | each folder's `bitmaps`, `sounds`, `loc` and `ui` maps: length and time |
| the Halo 1 disc's menu map | Halo PC, community | its SHA-256: it stands in for missing text |
| the Halo 1 disc's tags | Halo PC, community | the disc's index lines and the copies a level of this kind reads (`Store::disc_state`) |

The level is unchanged when every part is the same and the store holds it
whole: it is listed, it has no error, and its scenario, each copy its entry
names, each main file it gave the store and its clouds and world files are on
the disk. The tags' raw files are not looked for. Anything else converts the
level, a part that does not read among them, and the log says why under the
level: `converted because: changed since it was last converted: the object
converter`. A level whose conversion ends with an error is recorded with no
recipe. A tag whose file is gone is converted and its file written again.

The store has the converters' versions as one text, `26.68.53`: assets,
objects, level. Raising one changes every level's recipe, and each level is
converted again but for what the other converters made, which the memo gives:

| Raised | Converted again | From the memo |
|---|---|---|
| assets | the assets, the level | the objects |
| objects | the objects, the level | the assets, whole |
| level | the level | the assets, whole; the objects |

A recipe of an older store has one part, `the converters`, for all three; it
is read as that version of each.

An unchanged level's file is hashed and its map is not opened, unless there
are no weapon pictures yet (`WeaponGlyphs::kept`). A run that converts
nothing makes nothing after the levels either, once an earlier run finished
that (`Store::step_finished`), and removes no superseded files. `--force`
and `--verify-memo` convert every level.

## Conversion memo

A shader or an object met in several maps is converted once, and a level's
whole asset step is not run again while nothing it reads has changed. Before
converting, the import hashes what the conversion reads, its source
fingerprint (`h1_objects::fingerprint::SourceIndex`,
`h1_import::import::memo::asset_step`); the memo (`h1_store::memo`,
`<store>/halo1/memo`) maps a fingerprint to each key the conversion put, with
its inputs hash and the SHA-256 of its stored bytes. Each result is kept with
the version of the converter that made it.

```text
tag ─► fingerprint ─► memo knows it, its keys held from those inputs? ─ yes ─► decide each key again (Reused / DiscWins), nothing converted
                                    │ no
                                    ▼
                    convert, trace every key put ─► record fingerprint → keys
```

| Part of a fingerprint | Hashed |
|---|---|
| the converter | the version of the one that runs, the assets' or the objects', and the fingerprint scheme (`fingerprint::SCHEME`) |
| the tag and its closure | every tag its references reach (`refs::scan`): group, path, bytes with addresses taken out (a reference by the target's path) |
| a tag's own addresses | taken out: a word pointing at a 4-aligned place in its own data becomes its offset (an unaligned one is raw data and stays); a tag ID outside a reference field becomes the tag's path (not in an `antr`, whose raw data holds look-alikes); a Custom Edition `mod2` part's offsets into the map's model data are zeroed |
| a `bitm` in the closure | the bytes of every image's pixels, in the map or `bitmaps.map` |
| the map | cache version (Xbox or Custom Edition), the bump palette |
| a shader | its route: stored as it is (`h1_shaders::NATIVE_GROUPS`) or a sky's |
| an object | SHA-256 of the exported Halo 2 gameplay template index, its metadata, material names and dialogue vocabulary (`h1_objects::base::Base::from_repo`), and every tag sharing a path with one in its closure, to a fixed point (its keys' inputs hashes read them) |
| the asset step of a level | the level's recipe but for the object and the level converter and the disc's tags, the markers and rounds the objects add to models, and which keys are left to the disc |

What a conversion reads of the globals (`matg`) is noted as it reads
(`H1Map::reads_begin`, `reads_end`) and kept beside its result as its needs.
A map is given a result only when it holds the same of each need, so maps with
other globals share what does not read the difference:

| Read | Need |
|---|---|
| only tags its references reach | none |
| one reference of the globals, through `H1Map::globals_refs` (grenade HUDs, HUD digits, the rasterizer's default bitmap and glow) | how many rows there are, and the closure of what each names |
| the globals' bytes, a tag no reference led to, or the map's list of tags | the closure of the globals whole |

A character's or a vehicle's movement reads the globals' bytes, and a weapon
with an animation graph goes through the map's graphs, so those need the
globals whole.

A hit goes through `Store::decide` for each key, so its outcomes (reused,
the variant a level names, skipped for the disc's) are the ones a
conversion's `put` would give. An entry whose keys the store does not hold
from those inputs is no hit, and the tag converts. A failed conversion
records nothing. A tag a reached tag of which does not read (no data in the
map, pixels out of range) has no fingerprint and converts, counted `off`.

Within an asset step that runs, these have no fingerprint of their own:

| Converted every time | Why |
|---|---|
| `bitm` | about 0.01 s a map: a fingerprint hashes its pixels, which costs what converting does |
| `snd!`, `lsnd`, `snde` | samples are outside the tag (the map, `sounds.map`) and not hashed |
| `mode`, `mod2` | a Custom Edition model's vertices are in the map's model region; the object stage's markers and rounds ride in `Env` |
| `antr`, `sky `, `ustr`, `hmt `, `lens` | not measured worth it (under 0.1 s a map with bitmaps, sounds and models; [measurements](notes/2026-12-06-import-reconversion.md)) |
| the globals sheets, the level | per level |

`--force` empties the memo, so a forced run converts each fingerprint's
first tag; the results of a converter whose version is another are dropped
when an import starts, and the others' stay. A line of an older store names
every converter's version (`26.68.53`): it is read as that version of each,
looked up under the fingerprint such a store has, and kept under the new one,
needing the globals whole. `--verify-memo` converts every hit anyway and compares the keys,
inputs hashes and stored bytes with the memo's; each difference is named
and the import exits non-zero. Each map's second output line gives each
step's time, keys and memo use (`hit`, `miss`, `off`, and `checked`,
`mismatched` under `--verify-memo`). Where a map's import time goes:
[measurements](notes/2026-12-06-import-reconversion.md).

## The sandbox table

Each game defines a YAML content item of kind `sandbox` (`crates/tools/workspace/src/sandbox.rs`). A native row gives its full tag path in the store.

| File | Sandbox |
|---|---|
| `content/core/sandboxes/halo2.sandbox.yaml` | Halo 2's |
| `content/halo1/sandboxes/halo1.sandbox.yaml` | Halo 1's (offered when the store has `halo1\` tags) |
| `content/halo3/sandboxes/halo3.sandbox.yaml` | Halo 3's Spartan, optional Elite and [weapons](../h3/weapons.md) |

A sandbox row names a role (`weapon.rifle.automatic`, `vehicle.warthog`) and the tag that fills it; `characters`, `aliases`, [`weapon_list`](multiplayer/multiplayer-sandbox.md#starting-weapons-built), `starting` and `keep` complete the table, and `workspace::sandbox::resolve` drops rows whose tag the store lacks. The `globals` and `player.alarms` rows name the sheets that give a build Halo 1's global sounds, grenade rows, falling damage, announcer and HUD alarms ([global-sounds.md](assets/global-sounds.md)). A placed object takes the target's row for its role, is dropped on `none`, and is a build error with no row, alias or `none`. File fields, the example YAML and the resolution rules: [reference](notes/2026-12-05-asset-store-reference.md#the-sandbox-table).

A `weapon_ports` row prefers an installed weapon over a required local alias. A `path` names a generated weapon under the package prefix. A `from` field selects the same role in another sandbox after the resolver indexes its native keys. The four ports share [CE equipment models](objects/models.md#ce-equipment-models).

The Weapons axis brings the source's store variants into the build. Missing ports use the alias, which also supplies the local HUD for a borrowed item. The game checks for an idle pose before a unit can take a weapon. With Halo 1 Weapons, `sandbox_source/weapon_modes.rs` fills missing combat and crouch bindings from the same skeleton, preserving existing class actions and the stored graphs. With a set whose game answers `weapon.dual_wield` other than off (Halo 2's, Halo 3's), `sandbox_source/dual_wield.rs` gives each player biped without `dual` classes the Weapons axis player's, retargeted by node role; a Halo 1 biped dual wields under Halo 2 weapons, and Halo 2 bipeds stay single under Halo 1's ([game-capabilities.md](../../dev/game-capabilities.md#dual-modes-at-build)).

| Halo 1 role | Preferred item | Local alias | Missing third-person poses |
|---|---|---|---|
| `weapon.brute.plasma` | Brute Plasma Pistol (crimson CE finish) | Plasma Pistol | CE and Halo 2 Brutes use their rifle stance for `pistol:pp`. |
| `weapon.spiker` | Halo 3 Spiker | Needler | The same Brute graph supplies the rifle stance for `pistol:spr` when installed. |
| `weapon.brute.shot` | Halo 2 Brute Shot | Rocket Launcher | For `support:bs`, the CE Spartan and Halo 2 players use their missile stance, the CE Elite uses its pistol stance and the Brute uses its rifle stance. |
| `weapon.gravity.hammer` | Halo 3 Gravity Hammer | Energy Sword | For `hammer:gh`, Brutes and players use their melee or sword stance when present, then the rifle or pistol stance. |

Multiplayer needs `player.multiplayer` and the configured `player.arms`. Campaign needs `player.campaign` and uses `player.campaign_arms` when the sandbox defines separate hands, or `player.arms` otherwise. The full preset and the bipeds axis require the selected mode’s player. Both modes require the configured `player_globals` sheet.

A game installed for just one mode can supply HUD, weapons, vehicles, gameplay and AI characters in the other mode. The HUD reads its interfaces from the installed player, and weapons bring that player’s first-person hands. For example, an installation of Halo 3 multiplayer maps can supply the HUD on a Halo 1 campaign level with a Halo 2 player. If neither player is installed, the resolver refuses that game’s axes.

The `scoreboard` row names the multiplayer scoreboard HUD a build puts in the multiplayer globals ([h3/hud.md](../h3/hud.md#the-scoreboard)).

The `player_globals` row names the globals sheet (`matg`, `h3_convert::player_globals`) whose engine extension a build copies into the globals it builds (`workspace::sandbox_globals::copy_extension`): Halo 3's player information, falling damage effects, the grenade slots past Halo 2's and the biped movement table. The globals then carry that game's format (`matg·h3`), which is what the registered movement step looks for in the match's globals ([h3/bipeds.md](../h3/bipeds.md#the-engine-host)). A store without the sheet does not offer the sandbox. The `starting` row lists the roles a player spawns holding when the level has no starting profile of its own; a sandbox without one spawns the player unarmed on a Halo 1 level.

Campaign weapon replacements update the palette in place (`SandboxSource::swap_kind`). Squad loadouts and their starting locations use the same slot numbers as ground pickups. A named pickup such as `cafeteria_ar` keeps its script name and spawn flags while taking the selected weapon. With `keep: [scripted]`, a named pickup without a replacement and a named vehicle such as a recorded dropship stay the level’s own.

Campaign profiles keep their names and indices so scripts can still select them. `SandboxSource::swap_campaign_profiles` resolves each primary and secondary weapon (`scnr +0xf8`) by the same roles and aliases as placed weapons. An explicit `none` clears just that slot, and a missing target role fails the build. The profile keeps its authored round counts, damage and grenades.

A converted projectile's material responses and a `foot`'s material effects hold each material's name and an index made against the table their conversion read (the campaign or the multiplayer gameplay template, a Halo 3 map's own tail). Whatever the `gameplay` axis, a build gives every such row of a Halo 1 or Halo 3 tag the index of its name in the globals it writes (`sandbox_globals::resolve_material_names`, called from `SandboxSource::read` with the names `prepare_materials` read); a name the globals lack is a build error, and a Halo 3 tag takes the last element of a name, its own ported material. The level's collision materials are made against the same exported table by name (`h1_convert::textures::plan_materials`). The `materials` row names the global materials sheet whose elements a build appends to the globals' materials with their own values; a Halo 3 level under a sandbox without one gets each element's Halo 2 alias, and so does any build that reads Halo 3 tags, such as Halo 3 weapons on a Halo 2 level under Halo 2 or Halo 1 gameplay (the row follows the `gameplay` axis; `Resolved::takes_halo3_tags`, `SandboxSource::halo3_materials`) ([h3/geometry.md](../h3/geometry.md#global-materials)).

## Mixed sandboxes

A mixed sandbox ID starts with `mix:hud=A,weapons=B,vehicles=C,bipeds=D,gameplay=E,campaign=F`. Each value names an installed sandbox or `native` for the level's game. `vfs::level_map::Mix` appends optional choices when they differ from the defaults below.

| Axis | Rows taken |
|---|---|
| `hud` | `hud`, `player.alarms`, `scoreboard`, the announcer part of `globals`; the HUD of each player unit, Elite and weapon, by the role ladder (see below) |
| `weapons` | roles `weapon.*` and `equipment.*`, `weapon_list`, `starting`, `player.arms`, `player.campaign_arms`, the grenade part of `globals` |
| `vehicles` | roles `vehicle.*` |
| `bipeds` | `player` units, the water-sound part of `globals` |
| `physics` | `movement`, the game whose physics moves players, AI, vehicles, grenades and loose objects ([physics.md](physics.md#one-physics-for-the-match)), the `player_globals` its step reads, and the falling-damage part of `globals`. One value for campaign and multiplayer, defaulting to `gameplay` in IDs that omit it |
| `gameplay` | `health`, the model of the player's health: Halo 1's, or shields with recharging health; `player_globals`, the grenade slots and player numbers in the globals, when the physics axis names no sheet; `rules`, whose damage, shields, melee and weapon rules the match runs (the sandbox's `movement` word); `materials`, Halo 3's ported global materials |
| `campaign` | the campaign preset |
| `characters` | campaign AI bodies and character aliases, defaulting to `campaign` |
| `campaign_hud`, `campaign_weapons`, `campaign_vehicles`, `campaign_bipeds` | the corresponding rows above, each defaulting to `campaign` |
| `campaign_gameplay` | campaign rules, defaulting to `gameplay` in IDs that omit it |
| `multiplayer_characters` | multiplayer AI bodies and character aliases, defaulting to `bipeds` in IDs that omit it |

`workspace::level_sandbox::target_of` selects the level’s mode, resolves
each `native` and calls `Resolved::compose` to build the sandbox.

A player unit, the multiplayer Elite and each weapon draw the `hud` axis's HUD. The build resolves their `unit.hud` and `weapon.hud` facets by the role ladder (`workspace::facets`, [cross-game-data.md](../../dev/cross-game-data.md)):

| Rung | When | The object's HUD |
|---|---|---|
| 1 own | its sandbox is the `hud` sandbox, or carries the `hud` sandbox's model (`homes`) | its own |
| 2 role | the `hud` sandbox has a row for its role (`player.multiplayer`, `player.campaign`, `player.elite`, `weapon.*`). For weapons, prefer a direct row for the main tag’s `hud_role` (an alias for its gameplay role) or the precision tag’s own role when available | that object's |
| 3 alias | the `hud` sandbox aliases the role | the alias's object's |
| none-row | the `hud` sandbox says `none` for the role (Halo 3's turrets under Halo 2's HUD) | its own |
| 4 donor | none of these, the row's object is borrowed, or the Elite row says `hud: donor` (Halo 1's Elite is its campaign biped, which has no HUD) | the `hud` sandbox's kind donor's (`donors: { unit: player.multiplayer }`) |
| gap | no donor | the build fails, naming the object, the facet and the axis |
| zoom | a weapon that zooms (`weap +0x1fe` above 0) whose rung 2 to 4 donor HUD has no zoomed-state widget (Halo 2's magnum) | a copy of that HUD, `<weapon path>_zoom_hud`, with the zoom pieces of the `hud` sandbox's nearest-zoom weapon added; no such weapon fails the build unless the row says `no_zoom_hud: true`. A weapon whose magnifications are not the donor HUD's baked label numbers (`zoom_labels`) also gets a copy, with the labels as text of the held weapon's magnification ([cross-game-data.md](../../dev/cross-game-data.md#zoom-pieces)). Under a `hud` sandbox with `weapon_icon` the copy, or one made for the purpose (`<weapon path>_icon_hud`), carries the silhouette of the weapon's own model. A failed picture fit keeps the weapon's own panel and gives a named warning. `hud_icon: donor` keeps the donor's picture ([cross-game-data.md](../../dev/cross-game-data.md#weapon-icons)). |

A donor must itself be at home under the `hud` sandbox's model. The build gives a unit the donor's HUD interfaces, `unit +0x1a0`, and a weapon the donor's HUD reference, `weap +0x2b0` (`SandboxSource::fill`); the Elite is filled in a multiplayer build only. Each fill is in `Applied::fills` and each resolved object's home in the image entry's `homes`. `h2 sandbox explain <mix>` prints every step.

Store maps bind the player HUD at build time. Standalone maps apply package swap records on activation. The active slot identifies the built image even when maps share a basename.

Both multiplayer species use the cyborg interfaces under Halo 1's HUD. Under Halo 2's and Halo 3's HUDs the Elite takes that game's Elite interfaces. Bipeds controls the body and vitality. Weapons supplies the arms.

Halo 1's assault rifle under Halo 2's HUD draws the SMG's panel with a picture of its own model in place of the SMG's (see [cross-game-data.md](../../dev/cross-game-data.md) "Weapon icons") at the top right, not Halo 1's panel at the top left over Halo 2's grenades. The weapon fill also copies the donor's pickup and swap prompt strings (`item +0xcc..+0xf0`): Halo 2's HUD code finds a prompt by string id in the HUD globals' own `unic` (`0x13925f`), where Halo 1's routes into its level's `hmt ` and Halo 3's absent strings have no row, so "Hold X to pick up" shows the donor weapon's text (its name and glyph). A weapon under its own HUD model keeps its strings.

A vehicle draws its own seat entry prompts (`enter_seat_string`, the "Hold X to enter" row) and flip prompt through the `vehicle.prompts` facet. The shipped HUD globals' `unic` (`hudg +0x3f8`) is Halo 2's whatever HUD model the mix draws, so a prompt name no Halo 2 vehicle names has no row there. The build carries it in: its text comes from a stored string list under the vehicle's prefix (a `unic` whose payload carries rows: Halo 1's `ustr` and `hmt ` are stored so), the vehicle's field becomes `<prefix><name>`, and the HUD's list is served with that row after its own (`sandbox_source::prompt_text`, `tag_writers::locales::place_appended`; [cross-game-data.md](../../dev/cross-game-data.md#vehicle-prompts)). Halo 1's vehicles name Halo 2's prompts (`h1-objects` `rebuild`) and keep them. A prompt whose text no stored list holds is a gap (`Applied::prompt_gaps`, logged, printed by `h2 tags build`): it takes the prompt of a Halo 2-model sandbox's vehicle of the role, seat by seat of a kind (`facets::facet_sandbox`), or, with no such role, keeps its own and draws none. The Halo 3 import stores each of its maps' string lists with their English rows ([h3/import.md](../h3/import.md#strings)), so a Halo 3 vehicle's prompts carry their own text. An alias comes from the sandbox of the role it names, and `keep` is the union. The composed sandbox's id is the mix id with `native` resolved, so each mix is its own image id. A mix whose axes name one sandbox is that sandbox.


The HUD looks up a prompt by its full string ID within its own list.
`level_sandbox::settle` [remaps the locale keys](../../formats/tags/tag-repo.md#extraction-h2-tags-extract)
to the same string table as the placed objects. It appends converted English
lists after the globals' existing rows so the HUD's range stays valid; the HUD's own list, served with carried vehicle prompts, moves its English range to a copy of its rows followed by the carried ones.

An imported campaign takes `player.campaign_seats` from its biped sandbox. Each row maps a missing seat label to a player animation mode.
`SandboxSource::campaign_seats` reads string IDs from the scenario's script syntax nodes and adds requested aliases to the built graph.
Aliases share the pose's classes, transitions and clips.

An existing mode wins. Only requested aliases require a source mode,
and the build fails if one is missing. The script, seat and marker keep
their names and positions, preserving the seat admission check at `0xc8200`.

In multiplayer, `SandboxSource::multiplayer_seats` reads both player units from the resolved globals, retail Halo 2's as well as imported ones.
For each player it gathers each vehicle's seats (label and flags) after sandbox swaps from scenario vehicles, netgame collections and the multiplayer globals' vehicle list.
It follows model attachments to seats on separate turrets. In campaign the scenario supplies the vehicles and scripts can request aliases.

The seat search at `0xc7160` requires an entry action in the mode named by the seat. Retail maps can omit rider animations for vehicles they never spawn.
`sandbox_source::rider` looks up missing modes in other installed disc copies of the same graph with the same tag format and an identical skeleton.
The copy with the most matching modes supplies them first, with ties in variant order.

The builder appends only selected modes and reachable clips, including linked clips, blend screens, sound and effect references and raw resources.
Original animations keep their indices.

A seat absent from every compatible copy (another game's label: Halo 3's `mongoose_d` on a Halo 1 or Halo 2 rider) shares one of the graph's own modes of the same seat kind (driver bit 2, gunner bit 3, else passenger), added under the seat's label by `seat_modes::add` (`SandboxSource::share_seats`, `rider::share`).
The mode is the first the graph has among, in order: the seats of that kind on the vehicle the rider's own sandbox gives the seat's vehicle's role (its row or its alias's: Halo 2's Mongoose is its Ghost); on every vehicle whose role has the same type word (`vehicle.warthog.troop`: `warthog`); on every vehicle.
Each rung looks at the rider's sandbox's rows first, then the other sandboxes', then the level's vehicles.
A label with no mode of its kind anywhere is a gap: listed in `Applied::seat_gaps` (printed by `h2 tags build --sandbox`), logged, and that player cannot take the seat.

Each image key uses only the active mode's choices. `Mix::for_multiplayer` puts the multiplayer AI choice in `characters`. `Mix::for_campaign` records the campaign rules in `gameplay`. Resume uses the saved mix even after the player changes the settings for a new run.

A part the set does not offer is an error naming its axis. `globals` is kept per part (`GlobalSheets`), so a build copies each part from its own sheet ([global-sounds.md](assets/global-sounds.md)). The store revisions in the image id cover every game whose tags a part uses (`Resolved::games_of`). A Halo 1 shader in a retail Halo 2 level draws with `halo1\` copies of the store's main `stem` and `spas` where the level's own copies differ ([reference](notes/2026-12-05-asset-store-reference.md#shader-templates-under-a-halo-2-level)).

## Build on load

Studio checks `SandboxLevels::serves` before [Play](../../apps/studio/editor-play.md#sandbox).
It distinguishes maps the game builds from the store from maps served
as files. Only the latter take the editor's map override.

```mermaid
flowchart TD
  A[guest opens a level's map] --> B[vfs level backend: level + sandbox in force]
  B --> C{image for the key?}
  C -- yes --> S[serve through StoreFile]
  C -- no --> D[SandboxSource over TagRepo: edited matg and scnr, all else passes through]
  D --> E[closure from globals and scenario]
  E --> F[to_tag_set, gestalt, simulation table]
  F --> G[TagSet::build_resources, package overlay and extents]
  G --> S
```

The level backend (`vfs::level_map::LevelMapBackend`) holds an image's skeleton in memory while a handle is open on it, shared by every reader the level gives out (`StoreFile::reader`, the native renderer's stream among them). Past the two images it used last, an image no handle holds is dropped and read again at its next use (`IDLE_IMAGES`; a table level's comes back from the ready ones, [Resolved ahead](#resolved-ahead)), so a scan over every level, the lighting rebuild's, holds no more than that (a Halo 2 campaign level rebuilt for a mix is about 200 MB of skeleton). Test: `level_map_drops_closed_images_past_the_newest_two`.

A level loads only when every raw file its extents name is in the store at the extent's length (`StoreFile::check_raws`): otherwise the open is refused with one line naming the hash and the range (`Loaded::Failed`), and the game's map copy never meets the gap mid-file. `workspace::level::open_image` applies the same check, so a cached image whose raw file is gone or short is built again (`vfs::raw_store::keep` writes a raw file anew when its length or its bytes differ). Tests: `level_map_an_image_with_a_raw_file_gone_refuses_the_open`, `an_image_whose_raw_file_is_gone_or_short_is_not_a_hit`.

`workspace::level_sandbox::assemble_sandbox` builds campaign and multiplayer images from loose tags in every sandbox, including Halo 2 in its native sandbox. Each image gets a fresh header, its scenario dependencies and the package items for its scope. Resource caches and archived files without a scenario manifest use the file backend.

```text
scenario and globals, implicit sound and picture keys
  -> SandboxSource resolves roles and follows tag references
  -> build::from_source lays out a fresh TagSet
  -> settle places sound, locale and sky data
  -> TagSet::build_resources keeps raw buffers separate from the structural image
  -> apply_map_items settles campaign and multiplayer packages over that view
  -> resources::image stores the skeleton and raw extents
```

A level's explicit variants take priority. Imported scenarios use the exported `shared` or `single_player_shared` gameplay variants. For each game the sandbox uses, `level_sandbox::sandbox_variants` resolves shared tags by key and mode, including items absent from a level of the same game. Scenarios, BSPs and lightmaps stay local.

For each key, the builder first considers copies selected by disc levels of that mode. If no level in that mode uses the key, other disc levels can supply it.

Among eligible copies, the newest converter takes precedence. Within that version the most common copy wins, with ties resolved in favour of the primary file, then the lowest variant name. A level of the same game keeps a primary file that is at least as recent as the selected variant.

A missing tag fails the build with its key and the key that references it. A lossy Halo 2 export in a retail rebuild fails with the affected tag names. Converted tags have their own conversion reports.

An image uses `<images>/<LevelId>.{img,extents,entry}`. A cache hit needs the image and its entry. The entry identifies the level, sandbox, health model, HUD, movement model, store revision and starting items. It also records each imported format and each resolved object's facet models by datum.

Multiplayer images carry the package decisions in `ImageEntry::map_items`.
Both DVD paths and installed content offers report those decisions to
`packages.list` on builds and cache hits. A package can name an imported
map by its game-prefixed file stem, such as `halo3_guardian`.

The sandbox's swaps apply to each placement kind, the globals' player units and the multiplayer lists; the per-build parts (sound gestalt, locale rows, sky scale, bitmap blocks, low-detail region) are made after the closure. An image's id covers the scenario key, sandbox rows, store revision, extraction identity, package set and builder version. Details and the key table: [reference](notes/2026-12-05-asset-store-reference.md#build-on-load).

The VFS checks build ids only for maps it has served. For each sandbox tag and `extract.toml`, `SandboxLevels` hashes the current file bytes before reusing a canonical hash. A changed file is decoded again even if its length and modification time match. Failed reads and decodes are retried at the next check.
`level_sandbox::sweep_data` runs after every Halo 1 import (`h2 import halo1` and the start import, `h1_store_import::import`), every Halo 3 import (`h3_store_import::import`) and `h2 tags extract` (`store_prepare::prepare`). It deletes an image when

- its entry records another `BUILDERS_VERSION` or `SANDBOX_BUILD_VERSION`;
- a game revision it recorded (`ImageEntry::revisions`, by game folder) is not that game's current `<store>/<game>/revision`; each game is compared by itself, so an image built from both `halo1` and `halo3` stays while both are current; or
- another image of the same level, sandbox and revisions has a newer entry: the newest stays, so a level built twice at one revision keeps one image.

An image that read no imported tag records no revision and is subject to the first and last rules only. A level removed from or failing in the store changes its game's revision, so its images go with the next sweep. An image built or opened in the last ten minutes stays until the sweep after: Studio may be reading it.

Campaign images built from scenarios use [slots 4 and 5](../../runtime/cache-slots.md#converted-campaign-slots), including Halo 2 under any sandbox.
Both the initial build and package pass (`onto::build_sandbox_items`) use `level_sandbox::file_size_limit`, bounded by `map::writer::store_campaign_file_limit`: `VIEW_STORE_CAMPAIGN_FILE_LIMIT` (`0x2bc0_0000`) with `map-copy.alias`, else `NATIVE_STORE_CAMPAIGN_FILE_LIMIT` (`0x2800_0000`) ([rows past the host files](../../runtime/cache-slots.md#rows-past-the-host-files)).

Store multiplayer images use [slot 3](../../runtime/cache-slots.md#native-multiplayer-slot) and `NATIVE_STORE_MULTIPLAYER_FILE_LIMIT` (`0x2080_0000`).
A level over its limit fails with `map exceeds the engine's cache size limit`. The independent tag memory check applies to every build.

The build runs off the opening thread ([Resolved ahead](#resolved-ahead)): a
multiplayer level is built for the sandbox in force before the list or the
lobby opens it, so the open is usually a hit. A non-empty `closure.missing` fails the build with the
keys, and the game returns to the menu. A network game's peers build the
same image: the `LevelId` travels as a retail level's identity does
([asset-store.md](../../tools/workspace/asset-store.md), "Identity on the network and in films").

### Resolved ahead

No level is built, opened or checked on the thread that asks the backend for it (`crates/runtime/vfs/src/level_map/ahead.rs`). The game thread waits on a resolve only for the level it loads. A `native_map::open` of a level not ready resolves it while it holds the VFS lock (`Vfs::file_source`), so the game's next file call waits for it too. The running map is resolved by its load; the openers that read a donor level this way, cold on a first use, are the skulls model (`skulls_model::gpu::MAPS`, on `skulls model load`), the Forge monitor model (the entry's source map, on `monitor model load`) and Incursion's pictures from donor maps (`instance_draw::preload_incursion` and `read_picture`, on `native-world load`). The Forge hologram material reads its donor only once ready (below). The builds' lock (`SharedBuilds`, which the game thread's `LevelBuilds::id` takes in `opened` and `map_changed`) is held only to take a job: `LevelBuilds::image_job` gives the image (store look-up, build of a miss, report) as work run without it (`SandboxLevels::image_job`); a builder with none has `image` called under the lock, and a call over 50 ms logs how long.

| Thread | Does |
|---|---|
| `vfs-level-ahead`, one per backend, at background QoS (`background::lower_current`) | resolves, one at a time and each kept ready, the levels of the backend's `LevelPaths` table (the data partition's offers: store multiplayer levels, Map Pack scenarios, kits) and the levels a background reader asked for (`Backend::prepare`, the Siege census's list maps), under the sandbox in force. It starts again when the sandbox or the table changes. Over the DVD it starts at the first ask, and resolves a campaign level only when one is asked for (see the campaign levels below) |
| `vfs-level-open`, one per miss or urgent ask | resolves the one level the game opens that is not ready, and the game waits for that level only; or, at a load's QoS (`background::load_current`), the level an urgent ask wants (`vfs::level_map::as_urgent` around `Vfs::prepare`: the loading screen's copy), kept ready until read. When the worker already has that level in hand, the worker is raised to a load's QoS until it is done (`background::raise_to_load`) |
| a background reader (`vfs::level_map::background_reader` on its thread, or `as_background_reader` around a call: the Siege census, a rules census, the bots' nav) | takes a ready level or nothing: `resolves_on_use` is true for a level not ready, and a look at it reads as not there yet (`Loaded::Pending`, `SharingViolation`), never a wait. The census asks for the level (`Vfs::prepare`) and reads it once ready; the bots' nav leaves it to the game's own open |
| the game | takes a ready level as a `StoreFile::reader` over its skeleton, or waits for that one level |

The bytes served are the image's either way: a caller never gets another file while a level resolves.
What a level was built for (its rules, physics, HUD and tag formats) follows the image the game opened (`ActiveSandbox::opened`), not the newest resolve of that level (`game_core::sandbox::loaded`).

| Held | Bound |
|---|---|
| ready levels (`READY_BYTES`) | 256 MiB of skeleton (a multiplayer level is 7 to 25 MB); 32 MiB on a TV or a phone |
| asked levels past it, until read (`SPARE`) | 2 levels |
| images the backend holds (`IDLE_IMAGES`) | the open ones and the 2 used last |

A table level past the budget opens again at its next use, with no build. A ready image whose identity moved under the same sandbox (the store changed) is dropped when `opened` or `map_changed` sees the new id, and queued again. Where no thread starts (the browser's wasm32 module) the caller resolves the level itself. Tests: `level_map_a_load_on_the_game_thread_never_builds`, `level_map_table_levels_are_ready_ahead_once_per_sandbox`, `level_map_a_slow_resolve_holds_up_no_game_read_nor_identity_check`.

**Campaign levels opened outside a load.** Two openers ask for a campaign level the game is not loading. Neither waits for it: each asks for it as a background reader (`native_map::level_waits_for`: `resolves_on_use`, then `Vfs::prepare`), and that one level resolves off the game thread. A resolve of a Halo 2 level takes 4 to 5 s, and `native_map::open` of it holds the VFS lock that long.

| Opener | How it reads the level |
|---|---|
| The main loop's predictive copy. `0x12b571` calls `0x163820`, which picks the session's campaign level (`0x163680`, `0x163610`) and requests a copy (`0x213d20`). Copy state 1 (`0x214292`) opens the path at `0x55bd21` | `map-copy.ready` skips the step while the level resolves, and the main loop and the loading screen call again next frame. The main loop's ask (a prediction) resolves on the worker at background QoS; the loading screen's (`0x1639c2`, the player waiting) is urgent, on `vfs-level-open` at a load's QoS. The flush loop (`0x213fa0`) opens it at once. See [cache-slots.md](../../runtime/cache-slots.md#the-source-not-resolved-yet) |
| The Forge hologram material, read from `00a_introduction` for a multiplayer level whose shaders lack layer 21 (`hologram_material::Source::read`) | `native_map::open_ready` reads it only when ready. The main menu's objects load asks for it (`native_map::ask`). A load that comes first draws without it, and the log names why |

Tests (`crates/extensions/game-core/src/map_copy/ready_tests.rs`): `a_held_copy_opens_its_level_without_the_game_waiting`, `a_loading_screen_hold_resolves_at_load_priority_and_the_menus_at_background`, `a_donor_map_read_when_ready_holds_up_no_game_read` and `the_machine_holds_only_its_open_in_the_drawing_loops`.


## Settings

| Setting | Values | Applies |
|---|---|---|
| `game.sandbox` | the multiplayer preset: `native` (default: the level's own game), `halo1`, `halo2`, `halo3`, `custom` | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.hud` | `native` (default), `halo1`, `halo2`, `halo3`: the HUD style, HUD alarms and announcer | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.weapons` | the same: weapons, equipment, grenades and first-person arms | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.vehicles` | the same: vehicles | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.bipeds` | the same: player units and water sounds | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.multiplayer.characters` | the same: AI allies and enemies, including the Elite in [built-in Firefight kits](../../formats/firefight/firefight.md) | next multiplayer load |
| `game.sandbox.gameplay` | the same: whose damage and health rules run. Halo 1 uses health packs and a health meter. Halo 2 and 3 recharge health and shields | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.physics` | the same: whose physics moves everything in the match, campaign and multiplayer alike ([physics.md](physics.md#one-physics-for-the-match)) | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.campaign` | campaign preset, one of `native` (default), `halo1`, `halo2`, `halo3` | next campaign load or [sandbox.apply](#applying-to-the-game-in-play) |
| `game.sandbox.campaign.hud`, `game.sandbox.campaign.gameplay`, `game.sandbox.campaign.bipeds`, `game.sandbox.characters`, `game.sandbox.campaign.weapons`, `game.sandbox.campaign.vehicles` | `sandbox` (inherit the campaign preset, default), `native`, `halo1`, `halo2`, `halo3` | next campaign load or [sandbox.apply](#applying-to-the-game-in-play) |

**All** replaces all seven choices for the current mode, even when the player picks the same game again. Changing one row leaves the others alone. **All** shows **Custom** when the rows differ. Campaign and multiplayer save separate choices, except **Physics**, which is one value both pages show and set.

Campaign stores inherited choices as `sandbox`. Each row shows its effective game. **Native** uses the level's game.

A run preset (`--set game.sandbox=<id>`) also supplies the campaign
preset unless the command names it separately. For command lines that
set `--set game.sandbox.gameplay=<id>`, that choice applies to campaign
too if the campaign Gameplay setting is absent from both file and flags.
Changing multiplayer Gameplay in the menu leaves campaign Gameplay alone.
Neither changes `game.sandbox.physics`; a full mix or preset ID does.

`SandboxSource::character_unit` reads the character’s unit at `+0xc`.
Rank-specific bipeds can share a model at `+0x34` with the base biped.
The build resolves the role by unit or by the model’s matching biped
path, including additional source paths in `character_units`.

The replacement changes that reference inside the built image. The
variant’s character identity, perception, promotion links and squad
orders stay intact. A role marked `keep` retains its original body and
graph. A role marked `none` cannot supply a required squad member.

Both pages use **All**, **Gameplay**, **Physics**, **HUD**, **Weapons**, **Vehicles**,
**Player** and **AI Characters** in that order (`game_core::h1_options`).

| Page | Entry point |
|---|---|
| Multiplayer and Firefight | Game Setup → **Sandbox Options** (`game_core::h1_options_row`, `content/ui/screens/h1-options.yaml`) |
| Campaign | Skulls → **Sandbox** (`skulls.sandbox`, `h1_options::CampaignPage`). **Review Mission** precedes the eight settings. |

A opens a picker with **Native** and the installed games. **All** and **Player** list games that supply a player for the current mode.
The other six rows also list games installed for the other mode. A saved choice remains visible until the player changes it.

The lobby shows "Sandbox: Other Game" when any multiplayer option differs from `native`.

| Step | Where |
|---|---|
| the native and browser boots pass each game's player availability to the picker | `SandboxLevels::offered`, `vfs::level_map::SandboxOffer`, `game_core::sandbox::set_offered` |
| the picker and sideways steps filter both modes by row | `h1_options::player_mode`, `game_core::sandbox::offers_for` |
| the build checks the selected sources against the mode's player requirements | `Resolved::compose` |
| a held choice outside them stays listed until changed away from | `h1_options::listed`, `Bindings::offer` |

`game_core::sandbox` holds the id in force; the vfs level backend reads it
at each open, and `Backend::map_changed` reports a level whose key moved.
The game's cache slots are keyed by path alone, so the `map-slots` feature
(`game_core::map_slots`) retires the stale copy in two places:

| When | Slots | What goes |
|---|---|---|
| every 500 ms, copier idle | 3-5 but the current map's | the resident header (`drop_slot`) |
| a game is queued (`OPTIONS_QUEUE`: the menus, `game.load`, a rules restart) | 3-5, the current map's included | the path key (`retire_keys`) |

The second covers loading the running level again after
`settings.set game.sandbox`: the copier misses and copies the new build
rather than reusing the old one under the new build's entry
([cache-slots.md](../../runtime/cache-slots.md#changed-maps)). A sandbox
the set does not offer fails the build with its name.

### Applying to the game in play

The rows are also on the debug menu's Settings > Sandbox page, under one
action, **Apply to this game (reloads the level)**
([debug-menu.md](../../extensions/debug-menu/debug-menu.md#sandbox)). A row
change only sets the sandbox in force; the action calls `sandbox.apply`,
which reloads the running level in it:

```
settings.set game.sandbox.* ──► sandbox in force (next open builds for it)
sandbox.apply ──► build (level, sandbox) on a worker ──fails──► REFUSED, game unchanged
                        │ built
                        ▼
              tick boundary: retire the level's cache slot key,
              replay the active options (retail's options queue)
                        │
                        ▼
              copier misses ──► VFS opens the level ──► image hit
```

The build is `LevelBuilds::build_job` (`SandboxLevels`' runs
`assemble_sandbox` over owned copies of the set, off the backend's lock,
and tells `on_served` nothing); the open that follows hits its image. The
level is the one the VFS serves the active slot's path as
(`game_core::sandbox::level_of_slot`: a disc map's name, or the stem the
data partition's level paths name for a content package's map). The
reload keeps the map, mode, game variant, difficulty and players, and is
refused while other people are in a multiplayer game. Its steps and
refusals: [Sandbox reload](../../extensions/agent/agent-api-sandbox.md#sandbox-reload).

Each image served is recorded with its entry (`SandboxLevels::on_served`
into `game_core::sandbox::record`, by map name and stem). The health model
and the HUD read the loaded level's record:

| Reads | Takes | Level served from its own file |
|---|---|---|
| `health::model_for_map` (`model_of`) | the entry's `health` | Halo 2's |
| `hud::style_for_map` (`style_of`) | the entry's `hud` | Halo 2's |
| `loaded_map::republish` into `sim_tags::formats` | the entry's `formats` | by path (`loaded_map::carry`): `halo1\` and `halo3\` tags their game's, every other Halo 2's |
| `loaded_map::republish` into `sim_objects::movement` | the entry's `rules` and `movement` (the physics) | Halo 2's |

`H2_HEALTH_MODEL` stays the debug override
([health.md](../h1-runtime/health.md), "The switch"). The
engine is Halo 2's in every sandbox; `health` and `hud` are the two things a
sandbox changes beside its tags.

## Checking a change to the importer

A change to the importer or a converter it uses runs `cargo xtask
import-check` before any ick build: first the parts of a map it touches,
then all of them, then the whole imports
([import-check.md](../../tools/import-check/import-check.md)).

```sh
cargo xtask import-check --game halo1 --parts --map a10
cargo xtask import-check --game halo1
```

## Import CLI

```sh
h2 import halo1 [iso] [--ce DIR]... [--data DIR] [--disc H2ISO] [--force] [--only <level>]... [--dry-run] [--no-halo2-check] [--no-cards] [--verify-memo]
h2 h1 cards [--only <level>]... [--data DIR]    # each level's menu picture (level-cards.md)
h2 h1 store status [--data DIR]      # sources, levels, keys per group, variant files, errors
h2 h1 store errors [--data DIR]      # errors.txt, by level
h2 tags build <store> <scenario> --sandbox <id> [--sandboxes DIR] --out <map>   # the load path's build, to a file
```

| Part | Behaviour |
|---|---|
| `[iso]` | default `disc/halo1.iso`; absent is allowed when `--ce` is given |
| `--ce DIR` | a folder of maps in Custom Edition's format, or its `maps/` folder; repeatable. Halo PC's six levels import as `pc`, the rest as `ce` ("Sources and dedup"). A map whose folder lacks the `bitmaps.map` or `sounds.map` its tags use borrows another folder's; none has them: a named error listing each file it needs and the folders looked in. No `loc.map` is needed up front. A cache version 7 (retail Halo PC) file is a named error. Default: `h1pc/` then `h1pcce/`, beside the Halo 2 disc. A map's stem is its file name lower-cased with spaces and other marks as `_`; two files with one stem are a named error |
| output, PC and CE maps | a `resource references:` line per map (the count resolved from each resource map and text donor, and how many did not resolve) in the log; each unresolved reference is named in the notes at the end |
| needs | Halo 2 extracted to the store first (`extract.toml`); otherwise the import says so and stops. `--no-halo2-check` imports anyway and lists no level |
| `--disc` | the Halo 2 disc used for campaign conversion and menu pictures. The default is `$H2_DISC`, then `halo2.iso` beside the Halo 1 disc, then `disc/halo2.iso`. Multiplayer conversion reads its Halo 2 dependencies from the extracted store |
| rerun | an unchanged level is left alone ("What makes a level unchanged"). Each level is recorded as it finishes, so a run stopped part way keeps the ones it finished. A run under new converters empties `sources.txt` and records their version as it starts (`Store::forget_sources`). `--force` converts all, drops errors of older converters ("Sources and dedup") and empties the memo ("Conversion memo") |
| output | `crates/games/h1-import/src/console.rs`, in the shape of the Halo 3 import's console ([h3/import.md](../h3/import.md), "Console and log"). One short line per source while it runs: `<stem>: <n> s, new <n>, reused <n>, <n> error(s); level imported` (or `level NOT listed (<n> error(s))`, or `<stem>: unchanged`). After the sources: the notes (each line a source said, a line said by several printed once as `... (<n> maps)`, such as an unresolved `loc.map` text tag; the level's errors; at most 40 lines), then the timing block (seconds per step, store commit, total), then how it ended in one plain line (`console::Ending`): `Halo 1: 3 levels converted, 26 unchanged`, or `Halo 1: nothing new, all 29 levels were already converted`. The Brute, the Drone and the Brute Plasma Pistol are named only when they were added or updated. `<data>/tags/halo1/import.log` has every line of the run under `== <stem> ==`, and for each source how long it took (`took 12.3 s`), the time its lines came (`at <seconds since 1970>`), the long line (keys new, reused, variant, skipped for the disc's) and a stages line: each step's (assets, objects, level) wall time, keys, and memo hits, misses and tags with no fingerprint. What comes after the last level is under `== after the levels ==`: the counts for the Brute, the Drone and the pistol, and the line the import ended with, which Studio's log shows last. A run replaces the log |
| `--verify-memo` | each memo hit is converted too and compared; a difference is printed as `memo mismatch:` with the map, tag and first differing key, and the exit is non-zero ("Conversion memo") |
| weapon glyphs | every source opened has its weapons drawn into `<data>/h1/weapon-glyphs.h1wg` when the set lacks them (`h1_assets::glyphs`; [button-icons.md](../../platform/input/button-icons.md), "Halo 1 weapon glyphs") |
| cards | each listed level's menu picture is rendered after the import ([level-cards.md](level-cards.md)); no GPU adapter fails naming it. `--no-cards` skips it |
| old converted maps | after a run that writes (not `--dry-run`), each campaign level the store holds loses the old converter's `<data>/campaigns/halo1/<level>.map` and `h2/<level>.map` (`h1_store_import::drop_converted_maps`), each named on the console: the game takes the level from the store, and Live art its card. `campaign.toml`, `cards/`, `*.hud.toml`, `import.stamp` and `import-timing.txt` stay |
| superseded versions | after the store's last commit, the variants no level and no current index line names and the temporary files of stopped writes go (`Store::sweep`, "Sweeping old variants"), counted in one `store: removed ...` line; then the raw files nothing names (`Store::prune_raws`) |
| exit | non-zero when any level is not listed |

`h1_import::import::prefetch` uses `h1_import::workers::ordered` to read, hash
and open up to two sources at a time while the caller converts a map.
Each Xbox reader opens the image independently and inflates its own entry.
The caller handles opening errors, checks the memo and writes the store in
plan order so disc, Halo PC and community keys keep their precedence.

The import runs three steps per source. Each records its own errors.

| Step | Entry | Puts |
|---|---|---|
| assets | `h1_convert::store::to_store`, each tag of a handled group | "Assets into the store" |
| objects | `h1_objects::to_store::to_store`, each object tag | weapons, projectiles, equipment, vehicles, bipeds, scenery, devices and what they reach |
| level | the closure test, the conversion, `to_loose`, `Store::put_built`, `Store::add_level` | the scenario, BSPs, lightmaps and level-only tags, then the entry ([asset-store-levels.md](asset-store-levels.md)) |

`h2 play`, `run` and `serve` run the same import before boot through the
`halo1` package's `convert` item (`crates/apps/cmd-h1/src/h1_import_package.rs`,
`content/halo1/convert/halo1.convert.toml`). A failed import is printed and
boot goes on; the next prepare tries again. `--no-halo1` (`H2_HALO1=0`, in
[switches.md](../../runtime/switches.md)) skips it.

`h2 import` and Studio give it what their look found (`Halo1::iso`, `more`):
the disc wherever it is, and folders of Custom Edition maps that are not beside
the Halo 2 disc. Each of those is a unit of its own, so a boot that does not
know of the folder leaves its stamp. With no Halo 1 disc the folders convert by
themselves. `Halo1::only` converts the levels it names and leaves the stamps of
the rest.

## Where each store level is a level

| Where | How | Code |
|---|---|---|
| `--level <stem, map or scenario basename>`, `--level <game>/<stem>` | `d:\maps\<map>.map`, `<map>` the level's map name ([Map names](#map-names)); ids `u32::MAX`. A name a disc map also has needs its source: `halo1/beavercreek` or `halo2/beavercreek` ([level-boot.md](../../apps/app/level-boot.md#a-name-the-disc-and-the-store-both-have)) | `game_core::level_boot::resolve_in` |
| the multiplayer map list | one content offer per multiplayer level, named `<game>_<stem>`, its path registered with the level backend as the qualified stem (`sandbox::level_paths`); the map select's category is the level's game | `game_core::new_maps` (`Report::levels`) |
| the Halo 1 campaign | a level of `campaigns/halo1/campaign.toml` is listed when the store has a campaign level of that map | `game_core::campaigns::installed` |
| the VFS | `LevelMapBackend` over the disc and the data partition | `boot::store_status::level_serve` (`cfg.levels`) |

`level_serve` reads the sandboxes from the content set's `sandbox` items
(`workspace::sandbox::of_set`) and resolves them against the store's tag
key index (`SandboxLevels::for_set_keys`). `h2 import` writes that index
(`<data>/finish/store-keys.txt`, "Finishing" in
[import.md](../../apps/cli/import.md#finishing)); the launch never scans the store.
Without an index the resolver checks only the files named by sandbox rows.
If the store cannot open, the log explains why its levels are unavailable. The campaign cache slots take the native limit when
the store has a campaign scenario from any game (`campaign_cache::configure`), since
an image's size is known only once built.

## Levels into the store

A level is a scenario, its BSPs and lightmaps, and the few tags only it has,
as loose tags naming `halo1\` keys ([asset-store-levels.md](asset-store-levels.md)).
The import converts a source's assets, then its objects, then its level. A
level whose closure reaches an errored or missing key, or a Halo 1 sound,
string list or sky without its payload, is not entered and the import names
the error. A level an earlier import entered plays as it did
([asset-store-levels.md](asset-store-levels.md), "The closure test").

## Assets into the store

`h1_convert::store::to_store(ctx, tag, env)` is the one call per Halo 1 tag
of a map. `Ctx` holds the `Store`, the `Source` and the `H1Map`; `Env` holds
the Halo 2 templates and which models and shaders a sky names. A converter
builds the Halo 2 tag as a block tree whose datums are `h1_store::Refs`
stand-ins; `Built::new` lays it out as a `LooseTag` (`Ref(key)` for each
stand-in) and `Store::put_built` puts it, raw bytes first.

Each Halo 1 group has one entry point (`bitm`, `snd!`, `lsnd`/`snde`, `mode`, `antr`, `sky `, `ustr`/`hmt `, `lens`, shaders and the native shader groups), and a tag no entry handles is a named error. Per-map coupling (gestalt indices, locale rows, sky scale) is stored as raw payloads that the build turns back into the map's own tables. Group table, per-map coupling, named errors and the not-errors: [reference](notes/2026-12-05-asset-store-reference.md#assets-into-the-store).

## Rules and limits

- No silent fallback to a Halo 2 tag. An unhandled Halo 1 tag, a sandbox row that matches nothing or two tags, and a role with no row, alias or `none` are named errors. A row whose tag the store lacks is dropped and named; a placed object of its role is then that error, while an entry in the globals' weapon or vehicle lists leaves the list (`Resolved::list_entry`).
- Halo 2's engine everywhere; Halo 1's health model and HUD are the exceptions.
- No game data in git: the sandbox files hold role names and tag paths.
- A per-asset conversion is a function of its inputs hash. A converter that needs the level is converting a per-level tag and belongs in the scenario or BSP step.
- A level entry is written last, after every tag its closure reaches is in the store.

## Tests

| What | Where | Data |
|---|---|---|
| key scheme, source order, dedup rows, inputs hash, entry refusal, revision, error rules (cleared in every level, older converter dropped, official main file) | `crates/games/h1-store/tests/` | invented maps |
| sandbox parse, resolve, each "Placed object" row, both shipped files | `crates/tools/workspace/src/sandbox_tests.rs` | invented store |
| build for (level, sandbox), each input moves the key, shared-map globals, no player unit is a named error | `level_sandbox.rs`, `level_sandbox_tests.rs` | invented store |
| equal-sequence bitmaps each decode from one built map | `bitmaps_with_equal_sequences_each_decode_from_the_built_map` (`h1-assets/src/bitmaps/store.rs`) | invented bitmaps |
| the globals and unit HUD sheets, and their copy into a build's `matg`, `mulg` and `hudg` | `globals_sheet_tests.rs` (`h1-objects`), `sandbox_globals_tests.rs` (`workspace`) | invented tags |
| object keys, templates, unhandled group, dedup | `crates/games/h1-objects/src/to_store_tests.rs`; `#[ignore]` `tests/to_store_disc.rs` | invented; owner's disc, `H1_CE_DIR` |
| fingerprints: the same tags elsewhere match; a referenced tag's bytes, a bitmap's pixels, the globals, the route, the converters, the base and a same-path tag (objects only) move one; an unreadable reached tag gives none | `crates/games/h1-objects/src/fingerprint_tests.rs` | invented maps |
| memo: trace order and stored-bytes hash, a hit's outcomes equal a conversion's, a stale entry is no hit, disc wins through it, file kept, other converters' lines and cut-off lines dropped, clear | `crates/games/h1-store/tests/memo.rs` | invented tags |
| `memoised`: a hit converts nothing, verify names a difference, no fingerprint and a failure are not recorded; every disc hit verified | `crates/games/h1-import/src/import_tests.rs`; `#[ignore]` `h1_import_tests.rs` (`verify_memo: true`) | invented; owner's disc |
| a level's closure holds no key outside `halo1\` and listed templates | `crates/games/h1-convert/src/level_tests.rs` | invented set |
| each level converted, then imported alone into a store of its own, read back, built under each sandbox and imported again; a broken map leaves the level as it was | `crates/games/h1-import/tests/` | `cargo xtask import-check`: owner's discs and maps |
| the import: unlisted level with error, rerun skips, `--force`, Halo 2 missing, `status`, `errors`, own-errors closure check, older errors dropped, retried refused level, Halo PC before community | `crates/games/h1-import/src/import_tests.rs`; `#[ignore]` `h1_import_tests.rs` | invented; owner's disc and maps |
| behaviour parity (`bloodgulch-h1`, `a30`) | `h2 parity`, `scripts/h1-parity.sh` ([parity.md](../h1-runtime/parity.md)) | owner's disc |

## What's left

| Item | State | Where |
|---|---|---|
| Xbox disc import on real data | written, not run end to end | `h1_import_tests.rs` (`#[ignore]`) |
| Tags of one key differing between Xbox maps (variant count) | S: check `h2 h1 store status` after the first disc import | `h1-store` dedup |
| A disc tag serving a CE level that names the same key | S: load the six CE maps, run the parity cases | `crates/games/h1-import/src/import.rs` |
| Stored `snd!`, `unic`, `sky ` carrying what the per-build gestalt, locale table and model scale need | payload round trips tested; Blood Gulch's built sounds read back offline ([census](assets/notes/2026-12-06-bloodgulch-store-sounds.md)); text not read back | `level_sandbox.rs`, `tag_writers::{sounds::payload, locales, sky}` |
| Build time on a miss behind the loading screen | not timed on the largest campaign level | `level_sandbox::warm` |
| Package set laid over a built campaign level | in the key, handled separately from multiplayer | `level_sandbox.rs` |
| `none` character-palette row | clears the reference on a multiplayer map with no squads. Otherwise the build refuses to drop a character | `sandbox_source.rs` |
| Precision swaps and Halo 1 HUD swaps | read from package manifests under `<data>/maps`, not the sandbox rows | `precision::install`, `hud_swap::install` |
| Halo 1 levels' names and descriptions | the list shows the stem; Halo 1's data has none read into the entry's `info` | `game_core::new_maps` |
| Live map gate | knows no store level's id | Live |
| h2x levels | not listed | `game_core::new_maps` |
| Halo 1 AI characters | use converted `char` variants with a selectable unit | `characters` rows |
| Halo 1's flashlight, melee material and co-op teleport sounds | stay Halo 2's | [global-sounds.md](assets/global-sounds.md) |
