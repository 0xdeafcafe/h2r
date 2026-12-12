# Halo 1 in the tag store: assets once, levels built on load

Status: Built. The Xbox disc import is written and not run on real data; the Custom Edition import is run; the Halo PC (`pc`) kind, borrowed resource maps and text donors are written and not run on real data.
Code: `crates/games/h1-store` (source paths, import order, dedup, inputs hash, conversion memo, writes), `crates/formats/level-store` (level entries, tag variants, pictures and revisions), `crates/games/h1-objects/src/fingerprint.rs` (source fingerprints), `crates/tools/workspace/src/{sandbox,level_sandbox,sandbox_source}.rs`, `crates/games/h1-assets/src/**/store.rs`, `crates/games/h1-convert/src/{store,level}.rs`, `crates/games/h1-objects/src/to_store.rs`, `crates/apps/cmd-h1/src/h1_store_import.rs`, `crates/runtime/vfs/src/level_map.rs`, `crates/extensions/game-core/src/sandbox.rs`, `crates/apps/boot/src/store_status.rs` (`level_serve`). Stands on `crates/formats/tags/src/repo/` (`TagRepo`, `closure`) and `crates/formats/tag-repo-build` (`build::to_tag_set`), `crates/tools/workspace/src/level.rs` (`assemble`, images by `LevelId`) and `crates/games/h1-map` (`H1Map`, Xbox and Custom Edition).
Switch: none. One setting, `game.sandbox` ("Settings").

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
| a scenario, its BSPs, its lightmaps | `halo1\<scenario path>.scnr`, `halo1\<bsp path>.sbsp`, `.ltmp` |
| a Halo 2 tag | its retail path, no prefix |

The path is Halo 1's own, read from the source map; `h1_store::key`
lower-cases it. A reference inside a converted tag is a `Ref(key)` to a
`halo1\` key, or to a Halo 2 key where the engine needs a Halo 2 tag (a
shader template, a HUD definition), written on purpose and never as a
stand-in for a Halo 1 tag that failed to convert.

## One store, several games

`level_store::key::Game` names a game's prefix and folder (`Store::open` is Halo 1's, `Store::open_game(game, root)` another's). The importer re-exports the records from `level-store`. Halo 1 and Halo 3 share one tag repository (`<store>/tags`), each with its own `<store>/<game>/` folder; `LevelEntry::find`, `read` and `list` look in every game's `levels/`, so the map list and the build on load find either game's levels. Halo 1 and Halo 3 side by side: [reference](notes/2026-12-05-asset-store-reference.md#one-store-several-games).

### Map names

A level's map name, campaign or multiplayer, is its game's folder and its stem: `halo3_zanzibar`, `halo1_beavercreek`, `halo1_a30` (`level_store::key::Game::map_name`, `game_core::sandbox::StoreLevel::map`). Halo 2's maps have no prefix, so no level of another game takes a Halo 2 map's name or another game's, and the map list offers each beside them. The name is the file the game opens (`maps\halo3_zanzibar.map`, the map list's content offer) and the key the lobby, saves, films and the Live lists use for the map.

`SandboxLevels::stem_of` resolves it to the qualified stem (`halo3/zanzibar`); `level_store::key::split_map_name` splits it. A campaign level's start record holds its scenario's folders and that name (`levels\a30\halo1_a30`, `StoreLevel::open_scenario`), so the game opens `maps\halo1_a30.map`; its campaign manifest still lists it by `a30` (`campaigns::build_installed`). The bare stem and the scenario's own basename still resolve to the level (`--level a30`).

A level entry's `[info]` holds what the game's own data says of the level for the map list: names and descriptions by list language, and its teams per game type (`level_store::LevelInfo`); a picture is `preview.png` (Halo 1's cards) or `preview.jpg` (Halo 3's) in the level's folder (`level_store::preview_path`); a Halo 3 level also keeps it as a bitmap tag its map carries (`h1_store::picture`). Halo 3's: [level-info.md](../h3/level-info.md).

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

A tag is stored once under its inputs hash (SHA-256 of the converter version and the converted tag; for an object's keys, of the Halo 1 tags it reads); a shader or object another map of the run converted from the same sources is not converted again ("Conversion memo"), every other tag is converted in each map that holds it; the disc wins a key it shares with a PC or CE map (the copy the disc's levels of the same kind read, `Store::disc_copy`; see "What a Halo PC level reads"), a PC-only key (the Banshee, the fuel rod, the new levels' scenery) is added, and a key with other inputs becomes a variant file read only by its level. A level's own scenario, BSPs and lightmaps (`h1_store::LEVEL_OWN`) never give way to the disc's: a BSP's key is its base map's path, shared by every level on that base (Blood Gulch, Sidewinder and the Halo PC levels all build on coagulation), so each level's is its own variant whatever the sources' kinds and order (`Store::classify`). An official source's tag is a key's main file: a key a community map stored first, met in a disc or PC map with other inputs, takes the official tag as its main file, and the community copy becomes a variant its levels name (`Store::put`), since sandbox lookups read main files only. The disc takes the main file from Halo PC's the same way whatever the import order (a disc map met again after Halo PC's, as a retry), Halo PC's copy staying as a variant. A level's entry records its kind (`source`); the map select lists a `ce` level under Custom Maps and the official ones under Halo: CE ([map-select.md](../../extensions/game/map-select.md), "Custom Maps").

The Elite first-person arms use the cyborg rig of the level being imported.
The first fit from a new level converter version becomes the main file. The
store archives the old main by hash. A different fit from the same
converter gets a variant, including fits from PC and CE levels
(`h1_store::Store::put_generated_built`).

A PC or CE map reads `bitmaps.map` and `sounds.map` from its own folder when it has those its tags use, else from another `--ce` folder's (Halo PC's), borrowed, its tags found there by path ([map-format.md](assets/map-format.md#custom-edition)). Its text tags come from the folder's `loc.map`, else from the inline copies in each folder's `ui.map`, then the Xbox disc's `ui.map`, by path. Per map the import prints one line counting where its references resolved, and names each that resolved nowhere once; reading one is a named error.

A tag no converter handles is a named error and every level reaching it is left out of the store. An error belongs to the level that met it and carries the converters' version:

| Case | Result |
|---|---|
| a source reaches a key another level errored on | converts it again; the other level's error refuses nothing in this one (`Store::is_errored_in`) |
| that conversion succeeds, or the disc holds the key | the key's error and refusal lines go from every level (`Store::clear_errors`) |
| it fails | the error is recorded for this level |
| `--force`, or converters other than the store's | errors recorded under another version, or none, are dropped, with the refusals left with no error (`Store::start_import`) |
| a done source whose level is refused for no error of its own | imported again (`Store::retry_level`) |

The dedup table, the store file layout and the error rules: [reference](notes/2026-12-05-asset-store-reference.md#sources-and-dedup).

### What a Halo PC level reads

The main file of a key is the first disc map's copy under the first converter that put it (often a10's, a campaign level), and a later converter's copy is a variant beside it. A disc level with the same inputs as a copy already stored reuses it and puts no index line, so the index alone can name an old converter's line as a level's last. A Halo PC level therefore reads each key the disc holds as the disc's levels read it, from their entries (`Store::disc_copy`):

| Order | The copy |
|---|---|
| 1 | what most disc levels of the PC level's kind read: the variant an entry names, else the main file when that level has an index line for the key; a tie goes to the main file |
| 2 | no disc level of that kind reaches the key (the Banshee's bolt is in campaign maps only): the same over the disc levels of every kind |
| 3 | no disc level entry reaches it: the copy of the key's latest disc line |

A level's own scenario, BSPs and lightmaps are never the disc's. The main file is no stand-in for what the disc's levels read: it can be an older converter's copy, such as a grenade's `jpt!` without the Halo 1 format marker, whose explosion does no damage. Evidence: [note](notes/2026-12-07-halo-pc-disc-copies.md).

## Conversion memo

A shader or an object met in several maps is converted once. Before
converting it the import hashes what the conversion reads, its source
fingerprint (`h1_objects::fingerprint::SourceIndex`); the memo
(`h1_store::memo`, `<store>/halo1/memo`) maps a fingerprint to each key the
conversion put, with its inputs hash and the SHA-256 of its stored bytes.

```text
tag ─► fingerprint ─► memo knows it, its keys held from those inputs? ─ yes ─► decide each key again (Reused / DiscWins), nothing converted
                                    │ no
                                    ▼
                    convert, trace every key put ─► record fingerprint → keys
```

| Part of a fingerprint | Hashed |
|---|---|
| the converters | `h2 import halo1`'s version (assets, objects, level) and the fingerprint scheme (`fingerprint::SCHEME`) |
| the tag and its closure | every tag its references reach (`refs::scan`): group, path, bytes with addresses taken out (a reference by the target's path) |
| a tag's own addresses | taken out: a word pointing at a 4-aligned place in its own data becomes its offset (an unaligned one is raw data and stays); a tag ID outside a reference field becomes the tag's path (not in an `antr`, whose raw data holds look-alikes); a Custom Edition `mod2` part's offsets into the map's model data are zeroed |
| a `bitm` in the closure | the bytes of every image's pixels, in the map or `bitmaps.map` |
| the map | cache version (Xbox or Custom Edition), the bump palette, the closure of the globals (`matg`: grenade HUDs, HUD digits, the rasterizer's default bitmap) |
| a shader | its route: stored as it is (`h1_shaders::NATIVE_GROUPS`) or a sky's |
| an object | SHA-256 of the Halo 2 base map (its templates and tables), and every tag sharing a path with one in its closure, to a fixed point (its keys' inputs hashes read them) |

A hit goes through `Store::decide` for each key, so its outcomes (reused,
the variant a level names, skipped for the disc's) are the ones a
conversion's `put` would give. An entry whose keys the store does not hold
from those inputs is no hit, and the tag converts. A failed conversion
records nothing. A tag a reached tag of which does not read (no data in the
map, pixels out of range) has no fingerprint and converts, counted `off`.

| Converted every time | Why |
|---|---|
| `bitm` | about 0.01 s a map: a fingerprint hashes its pixels, which costs what converting does |
| `snd!`, `lsnd`, `snde` | samples are outside the tag (the map, `sounds.map`) and not hashed |
| `mode`, `mod2` | a Custom Edition model's vertices are in the map's model region; the object stage's markers and rounds ride in `Env` |
| `antr`, `sky `, `ustr`, `hmt `, `lens` | not measured worth it (under 0.1 s a map with bitmaps, sounds and models; [measurements](notes/2026-12-06-import-reconversion.md)) |
| the globals sheets, the level | per level |

`--force` empties the memo, so a forced run converts each fingerprint's
first tag; memo lines of other converters are dropped when an import
starts. `--verify-memo` converts every hit anyway and compares the keys,
inputs hashes and stored bytes with the memo's; each difference is named
and the import exits non-zero. Each map's second output line gives each
step's time, keys and memo use (`hit`, `miss`, `off`, and `checked`,
`mismatched` under `--verify-memo`). Where a map's import time goes:
[measurements](notes/2026-12-06-import-reconversion.md).

## The sandbox table

A sandbox is a content item (kind `sandbox`), one YAML file per game. It is
data: no Rust names a weapon, vehicle or character. Every row names a full
tag path of the store (`crates/tools/workspace/src/sandbox.rs`).

| File | Sandbox |
|---|---|
| `content/core/sandboxes/halo2.sandbox.yaml` | Halo 2's |
| `content/halo1/sandboxes/halo1.sandbox.yaml` | Halo 1's (offered when the store has `halo1\` tags) |
| `content/halo3/sandboxes/halo3.sandbox.yaml` | Halo 3's (offered when the store has `halo3\` tags and its player bipeds, the Spartan and the Elite; [weapons.md](../h3/weapons.md)) |

A sandbox row names a role (`weapon.rifle.automatic`, `vehicle.warthog`) and the tag that fills it; `characters`, `aliases`, `starting` and `keep` complete the table, and `workspace::sandbox::resolve` drops rows whose tag the store lacks. The `globals` and `player.alarms` rows name the sheets that give a build Halo 1's global sounds, grenade rows, falling damage, announcer and HUD alarms ([global-sounds.md](assets/global-sounds.md)). A placed object takes the target's row for its role, is dropped on `none`, and is a build error with no row, alias or `none`. File fields, the example YAML and the resolution rules: [reference](notes/2026-12-05-asset-store-reference.md#the-sandbox-table).

The `scoreboard` row names the multiplayer scoreboard HUD a build puts in the multiplayer globals ([h3/hud.md](../h3/hud.md#the-scoreboard)).

The `player_globals` row names the globals sheet (`matg`, `h3_convert::player_globals`) whose engine extension a build copies into the globals it builds (`workspace::sandbox_globals::copy_extension`): Halo 3's player information, falling damage effects, the grenade slots past Halo 2's and the biped movement table. The globals then carry that game's format (`matg·h3`), which is what the registered movement step looks for in the match's globals ([h3/bipeds.md](../h3/bipeds.md#the-engine-host)). A store without the sheet does not offer the sandbox. The `starting` row lists the roles a player spawns holding when the level has no starting profile of its own; a sandbox without one spawns the player unarmed on a Halo 1 level.

For a level with starting profiles, `SandboxSource::swap_starting_weapons`
maps each profile's primary and secondary weapon by role. These references
live directly in the scenario's `+0xf8` block, outside the weapon palette.
A `none` role clears that slot. Profile indices stay stable for scripts,
and the level keeps its ammo counts, grenades and starting damage.

The `materials` row names the global materials sheet whose elements a build appends to the globals' materials with their own values; a Halo 3 level under a sandbox without one gets each element's Halo 2 alias ([h3/geometry.md](../h3/geometry.md#global-materials)).

## Mixed sandboxes

A level builds under a mixed sandbox when the sandbox id is `mix:hud=A,weapons=B,vehicles=C,bipeds=D,gameplay=E,campaign=F` (`vfs::level_map::Mix`). Each of A..F is `native` (the level's own game's sandbox) or an id of the set; each axis takes its rows from that sandbox.

| Axis | Rows taken |
|---|---|
| `hud` | `hud`, `player.alarms`, `scoreboard`, the announcer part of `globals`; the HUD of each player unit, Elite and weapon, by the role ladder (see below) |
| `weapons` | roles `weapon.*` and `equipment.*`, `starting`, `player.arms`, the grenade part of `globals` |
| `vehicles` | roles `vehicle.*` |
| `bipeds` | `player` units, `characters`, the falling-damage and water-sound parts of `globals` |
| `gameplay` | `health`, the model of the player's health: Halo 1's, or shields with recharging health; `player_globals`, the numbers the movement step reads from the globals; `movement`, whose game's biped and vehicle step and vehicle behaviours the match runs (`halo1`, `halo2`, `halo3`; Halo 2's when the file names none; `native` runs each vehicle by its own format, [physics.md](physics.md#which-objects)); `materials`, Halo 3's ported global materials |
| `campaign` | for a campaign level, the one sandbox of the first four axes |

`workspace::level_sandbox::target_of` resolves each `native`; `Resolved::compose` builds the sandbox from the parts.

A player unit, the multiplayer Elite and each weapon draw the `hud` axis's HUD. The build resolves their `unit.hud` and `weapon.hud` facets by the role ladder (`workspace::facets`, [cross-game-data.md](../../dev/cross-game-data.md)):

| Rung | When | The object's HUD |
|---|---|---|
| 1 own | its sandbox is the `hud` sandbox, or carries the `hud` sandbox's model (`homes`) | its own |
| 2 role | the `hud` sandbox has a row for its role (`player.multiplayer`, `player.campaign`, `player.elite`, `weapon.*`; a precision tag is its role's) | that object's |
| 3 alias | the `hud` sandbox aliases the role | the alias's object's |
| none-row | the `hud` sandbox says `none` for the role (Halo 3's turrets under Halo 2's HUD) | its own |
| 4 donor | none of these, the row's object is borrowed, or the Elite row says `hud: donor` (Halo 1's Elite is its campaign biped, which has no HUD) | the `hud` sandbox's kind donor's (`donors: { unit: player.multiplayer }`) |
| gap | no donor | the build fails, naming the object, the facet and the axis |

A donor must itself be at home under the `hud` sandbox's model. The build gives a unit the donor's HUD interfaces, `unit +0x1a0`, and a weapon the donor's HUD reference, `weap +0x2b0` (`SandboxSource::fill`); the Elite is filled in a multiplayer build only. Each fill is in `Applied::fills` and each resolved object's home in the image entry's `homes`. `h2 sandbox explain <mix>` prints every step.

Halo 1's sandbox says its units carry Halo 1's and Halo 2's HUD (`homes: { unit.hud: [halo1, halo2] }`, the pair the package manifest swaps at game start, [hud.md](../h1-runtime/hud.md)), so a Halo 1 unit under Halo 2's HUD keeps its own. Halo 2's units carry only Halo 2's: under Halo 1's HUD they draw the cyborg's. Halo 3's Spartan under Halo 2's HUD draws Halo 2's player HUD, whose shield meter Halo 2's HUD code draws from the unit's shield; Halo 2's Spartan under Halo 3's HUD draws Halo 3's. Halo 1's Elite draws the multiplayer cyborg's HUD in Halo 1's sandbox (rung 4), its own under Halo 2's HUD (rung 1) and Halo 3's Elite's under Halo 3's (rung 2).

Halo 1's assault rifle under Halo 2's HUD draws the SMG's panel at the top right, not Halo 1's panel at the top left over Halo 2's grenades. The weapon fill also copies the donor's pickup and swap prompt strings (`item +0xcc..+0xf0`): Halo 2's HUD code finds a prompt by string id in the HUD globals' own `unic` (`0x13925f`), where Halo 1's routes into its level's `hmt ` and Halo 3's absent strings have no row, so "Hold X to pick up" shows the donor weapon's text (its name and glyph). A weapon under its own HUD model keeps its strings. A vehicle does the same through the `vehicle.prompts` facet: each seat's entry prompt (`enter_seat_string`, the "Hold X to enter" row) and the flip prompt come from the `hud` sandbox's vehicle of the role (seat by seat of a kind, `SandboxSource::vehicle_prompts`), because Halo 3's seat strings name rows Halo 2's `unic` lacks; a vehicle that sandbox has no role or alias for keeps its own and draws no prompt. An alias comes from the sandbox of the role it names, and `keep` is the union. The composed sandbox's id is the mix id with `native` resolved, so each mix is its own image id. A mix whose axes name one sandbox is that sandbox.

An imported campaign takes `player.campaign_seats` from its biped
sandbox. Each row gives a missing seat label and a mode on the campaign
player's own animation graph. `SandboxSource::campaign_seats` follows
the biped's model to its graph and adds the label to the mode lookup
in the built image. The mode shares its classes, transitions and clips
with the named pose.

A mode already present wins. A missing donor for a required alias
fails the build. The script, seat and marker keep their original names
and positions. This preserves the seat admission check at `0xc8200`.

A multiplayer level uses the first five axes and ignores `campaign`; its id carries the `hud` sandbox there. A campaign level takes `Mix::for_campaign`: `campaign`'s sandbox on every axis but `gameplay`, which comes from the mix. A part the set does not offer is an error naming its axis. `globals` is kept per part (`GlobalSheets`), so a build copies each part from its own sheet ([global-sounds.md](assets/global-sounds.md)). The store revisions in the image id cover every game whose tags a part uses (`Resolved::games_of`).

## Build on load

```mermaid
flowchart TD
  A[guest opens a level's map] --> B[vfs level backend: level + sandbox in force]
  B --> C{image for the key?}
  C -- yes --> S[serve through StoreFile]
  C -- no --> D[SandboxSource over TagRepo: edited matg and scnr, all else passes through]
  D --> E[closure from globals and scenario]
  E --> F[to_tag_set, gestalt, simulation table]
  F --> G[TagSet::build, split into image + extents]
  G --> S
```

The level backend (`vfs::level_map::LevelMapBackend`) holds an image's skeleton in memory while a handle is open on it, shared by every reader the level gives out (`StoreFile::reader`, the native renderer's stream among them). Past the two images it used last, an image no handle holds is dropped and read again at its next use (`IDLE_IMAGES`), so a scan over every level, the lighting rebuild's, holds no more than that (a Halo 2 campaign level rebuilt for a mix is about 200 MB of skeleton). Test: `level_map_drops_closed_images_past_the_newest_two`.

A level loads only when every raw file its extents name is in the store at the extent's length (`StoreFile::check_raws`): otherwise the open is refused with one line naming the hash and the range (`Loaded::Failed`), and the game's map copy never meets the gap mid-file. `workspace::level::open_image` applies the same check, so a cached image whose raw file is gone or short is built again (`put_raw` writes a raw file of another length anew). Tests: `level_map_an_image_with_a_raw_file_gone_refuses_the_open`, `an_image_whose_raw_file_is_gone_or_short_is_not_a_hit`.

`workspace::level_sandbox::assemble_sandbox` is `assemble` with the
sandbox. With the native sandbox (or one with an empty prefix) over a retail
level that has a skeleton and no Halo 1 entry, it delegates to
`level::assemble` and the level is the disc's bytes with no image. Every
other case is an image `<images>/<LevelId>.{img,extents}` with a
`<LevelId>.entry` beside it (level, sandbox, `health`, `hud`, `movement`, store
revision, starting items, `formats`: each tag in Halo 1's or Halo 3's
format by datum, and `homes`: each object the role ladder resolved, by
datum, with the model each of its ladder facets is at home in); a hit needs both.

A retail Halo 2 level under a sandbox other than its own is laid onto its own map (`tag_repo_build::build::onto_edited`), the way an `onto` project build keeps a retail level's bytes. The store holds every `scnr`, most `sbsp` and `ltmp` and a few more with losses ([tag-repo.md](../../formats/tags/tag-repo.md), "Open"), so those are never rebuilt from the store:

```mermaid
flowchart TD
  A[disc map from the skeleton] --> P[TagSet::from_map: every tag pinned]
  S[SandboxSource closure] --> C{tag vs the plain store}
  C -- the map lacks it --> N[added: new tag, laid out]
  C -- differs, can move, held exactly --> R[replaced by its tree]
  C -- differs, stays pinned: matg, scnr, lossy --> Q[patch_pinned: the changed fields only]
  C -- same --> K[the disc's bytes]
  P --> N & R & Q & K
```

Each tag the swaps changed is found by reading it from the plain store and from `SandboxSource`. An added tag (a swapped-in weapon, vehicle, HUD, and what it reaches) is laid out new from its tree as a fresh build lays it out (a converted tag's losses, such as a `jmad`'s sort by string ID at build, are not bytes of the retail map); only a BSP-region one stops the build, naming it. `refuse_lossy` applies to a level with no map to lay onto. A changed tag the map keeps in place (the globals in slot 0, the scenario, anything lossy or pointed into) is patched by `patch_pinned`: its root fields are compared before and after; changed plain bytes, tag references and string IDs are written in the tag's own bytes, and a changed block or data field (a palette, the placements, a list, the damage table) gets its new array written past the pinned metadata (`TagSet::append_pinned_blocks`), the root's count and address pointing at it, and the old array left unreferenced (`PinnedImage::grown`). Blocks the edit left alone, lossy ones included, are the disc's bytes. A raw resource or BSP descriptor change, a `bitm` or `jmad` change and a root that changed size are errors naming the tag. The new arrays take tag memory the retail map may lack (the bound check names it).

The per-build parts run on the laid map as on a fresh one; the locale descriptor is written into the pinned globals. A level the store holds no skeleton of, and every imported level, are built from the store's tags alone, and `level_sandbox::refuse_lossy` stops one that reaches a lossy tag.

The build reads the level through `level_store::View` (imported levels) or `TagRepo::for_map` (Halo 2), wraps it in `SandboxSource`, and builds with `build::from_source`, which fails naming missing keys and who names them. Halo 2 tags a Halo 1 level reaches come from the `shared` map (multiplayer) or `single_player_shared` (campaign).

A level reads a key at the variant its entry names, else at the main file. A level of another game than the sandbox's (a Halo 1 level or a retail Halo 2 level under the `halo3` sandbox) names none of the sandbox's own tags, and the main file of each is the first import's copy, which every level of that game has since replaced with its own variant. So the build adds the sandbox game's variants (`level_sandbox::foreign_variants`): those of one level of that game, whole, the level naming the most keys under the prefix (the most complete conversion), then the first stem. A variant's tags (a model's shaders) resolve in the level that converted it, so variants of two levels are never mixed; a key that level does not name reads at its main file, as it does there. The level's own variants win, and a level of the sandbox's own game reads only its own.

The sandbox's swaps apply to each placement kind, the globals' player units and the multiplayer lists; the per-build parts (sound gestalt, locale rows, sky scale, bitmap blocks, low-detail region) are made after the closure. An image's id covers the scenario key, sandbox rows, store revision, extraction identity, package set and builder version. Details and the key table: [reference](notes/2026-12-05-asset-store-reference.md#build-on-load).
A changed input is a new id, so a stale image is never served.
`level_sandbox::sweep` (run by `h2 import halo1` and `h2 tags extract`)
deletes images whose recorded store revision is not current.

The build checks the image against its file size limit. A Halo 1 campaign level is served from a native campaign slot (slots 4 and 5, which `game_core::campaign_cache` grows to `map::writer::NATIVE_CAMPAIGN_FILE_LIMIT`, `0x2080_0000`), so that is its limit (`level_sandbox::file_size_limit`, set on `TagSet::file_size_limit`). Every other level keeps its cache type's (`map::writer::cache_size_limit`; campaign `0x1180_0000`). Nothing is dropped to fit: a level over its limit fails with `map exceeds the engine's cache size limit`. The packages rewrite of that image (`onto::served_file_limit`) holds a campaign image named for a Halo 1 level to the same limit, from its header. A multiplayer level built here, of any game (a retail Halo 2 level under another game's sandbox included), is served from slot 3, which a boot with a store multiplayer level grows to `NATIVE_STORE_MULTIPLAYER_FILE_LIMIT` (`0x2080_0000`, [cache-slots.md](../../runtime/cache-slots.md#native-multiplayer-slot)), so that is its limit; one over it fails as above.

The build runs on the opening thread, behind the loading screen; the lobby
starts it when the map or sandbox is chosen (`level_sandbox::warm`), so the
open is usually a hit. A non-empty `closure.missing` fails the build with the
keys, and the game returns to the menu. A network game's peers build the
same image: the `LevelId` travels as a retail level's identity does
([asset-store.md](../../tools/workspace/asset-store.md), "Identity on the network and in films").

## Settings

| Setting | Values | Applies |
|---|---|---|
| `game.sandbox` | the preset: `native` (default: the level's own game), `halo1`, `halo2`, `halo3`, `custom` | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.hud` | `native` (default), `halo1`, `halo2`, `halo3`: the HUD style, HUD alarms and announcer | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.weapons` | the same: weapons, equipment, grenades and first-person arms | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.vehicles` | the same: vehicles | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.bipeds` | the same: player units, characters, falling damage, water sounds | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.gameplay` | the same: whose movement, physics, damage and health rules run. Halo 1 uses health packs and a health meter. Halo 2 and 3 recharge health and shields. During recorded motion and scripted hover, [vehicles use their own physics](physics.md#which-objects) | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |
| `game.sandbox.campaign` | the same: the one sandbox a campaign level takes for every axis but gameplay | the level's next load, or the running level at once with [`sandbox.apply`](#applying-to-the-game-in-play) |

The sandbox is the six axes (`vfs::level_map::Mix`); `game.sandbox` is the
multiplayer preset over the first five (hud, weapons, vehicles, bipeds,
gameplay). Choosing a preset other than `custom` sets those five to it;
changing one of them sets the preset to their common value, or `custom` when
they differ (`sandbox::install`; its writes don't start each other again).
`game.sandbox.campaign` is outside the preset, so a multiplayer mix never
breaks the campaign. `--set game.sandbox=<id>` sets all six for one run of
`h2 play` or `serve`. The id in force is `Mix::id` of the six: the plain id
when all agree, else
`mix:hud=<id>,weapons=<id>,vehicles=<id>,bipeds=<id>,gameplay=<id>,campaign=<id>`.

The rows are on the pregame pages (`game_core::h1_options`,
`content/ui/screens/h1-options.yaml`):

| Page | Rows |
|---|---|
| a custom game's "Sandbox..." page, opened from its Game Setup list (`game_core::h1_options_row`) | Sandbox (preset, with Custom), Gameplay, HUD, Weapons, Vehicles, Bipeds, in that order |
| the campaign's Skulls page | Sandbox (`game.sandbox.campaign`, no Custom: a mix is multiplayer only), then Gameplay |

A on a row opens its select dialog. The lobby's "Sandbox: Other Game" line
shows when any axis is not `native`.

A Sandbox row (on both pages) lists Native, Custom
and the sandboxes the set offers (`game_core::sandbox::offers`), and the
choice held:

| Step | Where |
|---|---|
| the boot resolves the set against the store and puts its ids, none when no store level is served | `SandboxLevels::offered`, `boot::store_status::level_serve`, `game_core::sandbox::set_offered` |
| each level's build checks every axis against the same ids | `Resolved::compose` |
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
| `loaded_map::republish` into `sim_tags::formats` | the entry's `formats` | every tag Halo 2's |
| `loaded_map::republish` into `sim_objects::movement` | the entry's `movement` | Halo 2's |

`H2_HEALTH_MODEL` stays the debug override
([health.md](../h1-runtime/health.md), "The switch"). The
engine is Halo 2's in every sandbox; `health` and `hud` are the two things a
sandbox changes beside its tags.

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
| `--disc` | the Halo 2 disc whose maps are the bases the conversions read: `$H2_DISC`, else `halo2.iso` beside the Halo 1 disc, else `disc/halo2.iso` |
| rerun | a source whose SHA-256 is in `sources.txt` under the current converters' version (`halo1/converter`, recorded by a run without `--only`) is skipped, unless its level is unlisted and refused for no error of its own; `--force` converts all, drops errors of older converters ("Sources and dedup") and empties the memo ("Conversion memo") |
| output | `crates/apps/cmd-h1/src/h1_store_console.rs`, in the shape of the Halo 3 import's console ([h3/import.md](../h3/import.md), "Console and log"). One short line per source while it runs: `<stem>: <n> s, new <n>, reused <n>, <n> error(s); level imported` (or `level NOT listed (<n> error(s))`, or `imported already`). After the sources: the notes (each line a source said, a line said by several printed once as `... (<n> maps)`, such as an unresolved `loc.map` text tag; the level's errors; at most 40 lines), then the timing block (seconds per step, store commit, total). `<data>/tags/halo1/import.log` has every line of the run under `== <stem> ==`, and for each source the long line (keys new, reused, variant, skipped for the disc's) and a stages line: each step's (assets, objects, level) wall time, keys, and memo hits, misses and tags with no fingerprint. A run replaces the log |
| `--verify-memo` | each memo hit is converted too and compared; a difference is printed as `memo mismatch:` with the map, tag and first differing key, and the exit is non-zero ("Conversion memo") |
| weapon glyphs | every source opened has its weapons drawn into `<data>/h1/weapon-glyphs.h1wg` when the set lacks them (`h1_assets::glyphs`; [button-icons.md](../../platform/input/button-icons.md), "Halo 1 weapon glyphs") |
| cards | each listed level's menu picture is rendered after the import ([level-cards.md](level-cards.md)); no GPU adapter fails naming it. `--no-cards` skips it |
| exit | non-zero when any level is not listed |

Per source the import runs three steps, each recording its named errors:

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
With no index, or a store that does not open, the levels are unserved and it
says why. The campaign cache slots take the native limit when
the store has a Halo 1 campaign level (`campaign_cache::configure`), since
an image's size is known only once built.

## Levels into the store

A level is a scenario, its BSPs and lightmaps, and the few tags only it has,
as loose tags naming `halo1\` keys ([asset-store-levels.md](asset-store-levels.md)).
The import converts a source's assets, then its objects, then its level. A
level whose closure reaches an errored or missing key, or a Halo 1 sound,
string list or sky without its payload, is not listed and the import names
the error.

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
| `memoised`: a hit converts nothing, verify names a difference, no fingerprint and a failure are not recorded; every disc hit verified | `crates/apps/cmd-h1/src/h1_store_import_tests.rs`; `#[ignore]` `h1_import_tests.rs` (`verify_memo: true`) | invented; owner's disc |
| a level's closure holds no key outside `halo1\` and listed templates | `crates/games/h1-convert/src/level_tests.rs` | invented set |
| the import: unlisted level with error, rerun skips, `--force`, Halo 2 missing, `status`, `errors`, own-errors closure check, older errors dropped, retried refused level, Halo PC before community | `crates/apps/cmd-h1/src/h1_store_import_tests.rs`; `#[ignore]` `h1_import_tests.rs` | invented; owner's disc and maps |
| behaviour parity (`bloodgulch-h1`, `a30`) | `h2 parity`, `scripts/h1-parity.sh` ([parity.md](../h1-runtime/parity.md)) | owner's disc |

## What's left

| Item | State | Where |
|---|---|---|
| Xbox disc import on real data | written, not run end to end | `h1_import_tests.rs` (`#[ignore]`) |
| Tags of one key differing between Xbox maps (variant count) | S: check `h2 h1 store status` after the first disc import | `h1-store` dedup |
| A disc tag serving a CE level that names the same key | S: load the six CE maps, run the parity cases | `h1_store_import.rs` |
| Stored `snd!`, `unic`, `sky ` carrying what the per-build gestalt, locale table and model scale need | payload round trips tested; Blood Gulch's built sounds read back offline ([census](assets/notes/2026-12-06-bloodgulch-store-sounds.md)); text not read back | `level_sandbox.rs`, `tag_writers::{sounds::payload, locales, sky}` |
| Build time on a miss behind the loading screen | not timed on the largest campaign level | `level_sandbox::warm` |
| Package set laid over a built level | in the key, not applied | `level_sandbox.rs` |
| `none` character-palette row | an error (squads cannot be dropped) | `sandbox.rs` |
| Precision swaps and Halo 1 HUD swaps | read from package manifests under `<data>/maps`, not the sandbox rows | `precision::install`, `hud_swap::install` |
| Halo 1 levels' names and descriptions | the list shows the stem; Halo 1's data has none read into the entry's `info` | `game_core::new_maps` |
| Live map gate | knows no store level's id | Live |
| h2x levels | not listed | `game_core::new_maps` |
| Halo 1 AI characters | stay retail Halo 2 `char` tags in every sandbox | `characters` rows |
| Halo 1's flashlight, melee material and co-op teleport sounds | stay Halo 2's | [global-sounds.md](assets/global-sounds.md) |
