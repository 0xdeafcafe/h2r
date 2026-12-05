# Halo 1 in the tag store: assets once, levels built on load

Status: Built through slice 7. The store layout, source order, dedup rules, inputs hash, level entries and revision are `crates/tools/h1store`; the sandbox table is `crates/tools/workspace/src/sandbox.rs`; the per-asset converters of "Assets into the store" are the `store` modules of `h1-assets` and `h1convert`; objects reach the store through `crates/tools/h1objects/src/to_store.rs`; levels through `crates/tools/h1convert/src/level.rs` and the import `crates/apps/cmd-h1/src/h1_store_import.rs` ([asset-store-levels.md](asset-store-levels.md)). The build on load is `crates/tools/workspace/src/level_sandbox.rs` and `sandbox_source.rs`, with the vfs backend `crates/runtime/vfs/src/level_map.rs`; the game's side (the setting, the levels in the lists, health and HUD) is `crates/extensions/game-core/src/sandbox.rs` and `crates/apps/boot/src/store_status.rs` (`level_serve`). "What it replaces" names where each job of the per-map conversion went, and "Slices" is the build order.
Code: `crates/tools/h1store`, `crates/tools/workspace/src/{sandbox,level_sandbox,sandbox_source}.rs`, `crates/tools/h1-assets/src/**/store.rs`, `crates/tools/h1convert/src/{store,level}.rs`, `crates/tools/h1objects/src/to_store.rs`, `crates/apps/cmd-h1/src/h1_store_import.rs`, `crates/runtime/vfs/src/level_map.rs`, `crates/extensions/game-core/src/sandbox.rs`. It stands on `crates/formats/tags/src/repo/` (`TagRepo`, `closure`, `build::to_tag_set`), `crates/tools/workspace/src/level.rs` (`assemble`, images by `LevelId`) and `crates/tools/h1map` (`H1Map`, Xbox and Custom Edition).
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
([tag-repo.md](../../formats/tags/tag-repo.md)) under the `halo1\` path
prefix, beside Halo 2's tags. A level is its scenario, its BSPs and its
placements, all naming those shared assets by key. The map the game opens
is built when it loads, for one (level, sandbox) pair, and kept. The
sandbox is a data table that applies to any level of the store, Halo 1's
or Halo 2's. No Halo 2 map is a base: a build holds what its scenario and
globals reach and nothing else.

## Tag paths

| Halo 1 source | Key in the store |
|---|---|
| tag `<path>`, converted to Halo 2 group `<g>` | `halo1\<path>.<g>` |
| one tag giving several Halo 2 tags of different groups (a model and its render model) | the same path, one file per group |
| one tag giving two tags of one group | `halo1\<path>\<part>.<g>`, `<part>` named by the converter |
| a scenario, its BSPs, its lightmaps | `halo1\<scenario path>.scnr`, `halo1\<bsp path>.sbsp`, `.ltmp`: the same rule, no special folder |
| a Halo 2 tag | its retail path, no prefix |

The path is Halo 1's own, read from the source map at import. `h1store::key` lower-cases
it (Halo 1 paths are case-insensitive); the map's spelling stays with the importer.
No tag is in this repository; the sandbox files name tags by path. A reference inside a converted tag is a
`Ref(key)` to another `halo1\` key, or to a Halo 2 key where the engine
needs a Halo 2 tag (a shader template, a HUD definition): written by the
converter on purpose, never as a substitute for a Halo 1 tag it could not
convert.

## One store, several games

A game takes its own key prefix and its own folder of the store's files by the
same rules. `h1store::key::Game` names them; `Store::open` is Halo 1's,
`Store::open_game(game, root)` another game's.

| | Halo 1 | Halo 3 |
|---|---|---|
| key prefix | `halo1\` | `halo3\` |
| files | `<store>/halo1/` (index, levels, `sources.txt`, `errors.txt`, `revision`, `converter`) | `<store>/halo3/`, the same files |
| tags | `tags/halo1/...` | `tags/halo3/...` |
| `Store::put` and `put_built` | refuse a key not under the prefix (`Error::NotOwn`) | the same |
| `Built::new` / `Built::new_in(game, ..)` | `new` is Halo 1's: every reference outside `halo1\` is a Halo 2 template | the references under `halo3\` are the game's own, the rest are templates |
| import | `h2 import halo1` | `h2 import halo3` ([Halo 3 import](../h3/import.md), "Import CLI") |

The two games share one tag repository (`<store>/tags`), so a Halo 2 tag both
read is stored once; their index, errors and revision are apart.
`LevelEntry::read_in` and `list_in` take the game; `LevelEntry::find`,
`read` and `list` look in every game's `levels/` (`Game::ALL`, Halo 1
first), so level discovery, the map list and the build on load find a
Halo 3 level ([scenario.md](../h3/scenario.md)) as they find a Halo 1 one.
The image of a Halo 3 level records the Halo 3 store's revision
(`workspace::level_sandbox::revision_of`). The level sandbox's `Game` enum
(`crates/tools/workspace/src/sandbox.rs`) has `Halo3` for the health model
and HUD of a later Halo 3 level.

## Per asset, per level, per build

| Stored once per key (`halo1\`) | Stored once per level | Made at build, never stored as tags |
|---|---|---|
| bitmaps | scenario (`scnr`): placements, palettes, scripts, AI squads and zones, cutscene data, recordings | the globals (`matg`) with the sandbox's player, item list and health fields |
| shaders | structure BSP (`sbsp`): geometry, collision, MOPP, clusters, portals | the scenario with the sandbox's swaps applied |
| models, collision models, physics, animation graphs | lightmap (`ltmp`) and its bitmap pages | the sound gestalt (`ugh!`) over the closure's sounds |
| effects, particles, decals, lens flares, lights | level text | the simulation table, string table, datums |
| sounds (shield, weapon, ambience, dialogue), looping sounds | the level's entry in `<store>/halo1/levels/` | |
| skies | | |
| weapons, projectiles, damage effects, vehicles, bipeds, equipment, scenery, devices | | |
| text lists, HUD definitions | | |

A per-asset conversion reads the source tag, the source tags it inlines
(a model's collision and physics), and Halo 2 template tags from the store
by key. It never reads the level it was found in or a sandbox. That is the
rule that lets one conversion serve every map.

## Sources and dedup

| Source | Read by | Gives |
|---|---|---|
| Xbox disc (`halo1.iso`, cache version 5) | `h1map::disc::Disc`, `H1Map` | the campaign and the disc's multiplayer maps |
| Custom Edition maps (`0x261`), with `bitmaps.map`, `sounds.map`, `loc.map` beside them | `H1Map::open_ce` ([map-format.md](assets/map-format.md), "Custom Edition") | the six PC-only multiplayer maps |

The user supplies Custom Edition maps from their own legal copy. No code,
doc or message names or downloads an archive.

**Order.** Sources are imported in a fixed order: the Xbox disc's maps
(campaign in level order, then multiplayer by name), then Custom Edition
maps by name.

| Case | Result |
|---|---|
| a level on both the disc and a CE map | the disc's; the CE map is skipped and the report says so |
| a key seen before with the same inputs hash | not converted again; the level names the stored tag |
| a key seen before in the same kind of source with other inputs | a variant file (`tags/<path>.<g>~<h>`), named in that level's entry, read only by that level |
| a key the disc holds, met again in a CE map | the disc's tag. The CE content is not converted; the report counts the keys |
| a key only CE holds | converted and stored as the key's main file |

The **inputs hash** of a key is the SHA-256 of the converter version and
the tag as converted: its tree (block addresses as offsets, references as
keys) and the hash of each raw resource. Halo 1 tags have no layout the
converters could take addresses out of the source bytes with, so what the
source gave is read off what it became (`Store::put_built`): a tag is
converted in every map that holds it and stored once. Xbox and CE bytes of
one tag differ by build (vertex and resource layout), so their hashes never
match: the "disc wins by key" row is what dedups across the two, not the
hash.

Sandbox lookups ("The sandbox table") read main files only, so a Halo 1
weapon on a Halo 2 map is the disc's.

```text
<store>/tags/halo1/<path>.<g>      a converted tag (main file), variants beside it
<store>/halo1/sources.txt          each source file: kind, SHA-256, the levels it gave
<store>/halo1/index                per key: inputs hash, source, converter version
<store>/halo1/levels/<stem>.toml   scenario key, kind (campaign | multiplayer), native sandbox, variants by key
<store>/halo1/errors.txt           per level: its named conversion errors
<store>/halo1/revision             SHA-256 over the index and the level entries
<store>/halo1/converter            the converters' version the sources were imported under
```

**Errors.** A Halo 1 tag no converter handles is an error naming the
level, the group and the path. It is recorded for the key, and every level
whose closure reaches the key has no entry in `levels/` and is listed in
`errors.txt`. Other levels import. No Halo 2 tag is put in its place.
A source imported again drops the errors recorded for it
(`Store::clear_level_errors`) and records what still fails, so a fixed
error, or one under a key no converter gives any more, refuses nothing.

## The sandbox table

A sandbox is a content item (kind `sandbox`), one YAML file per game. It
is data: no Rust names a weapon, a vehicle or a character. Every row names
a full tag path of the store (`crates/tools/workspace/src/sandbox.rs`).

| File | Sandbox |
|---|---|
| `content/core/sandboxes/halo2.sandbox.yaml` | Halo 2's |
| `content/halo1/sandboxes/halo1.sandbox.yaml` | Halo 1's (offered when the store has `halo1\` tags) |

```yaml
sandbox: halo1                # the file's name without .sandbox.yaml
name: Halo 1
prefix: 'halo1\'              # every path below starts with it; '' for Halo 2
health: halo1                 # halo1 | halo2 (docs/extensions/h1-runtime/health.md)
hud: halo1                    # halo1 | halo2: the HUD of a build for this sandbox
player:
  multiplayer: { group: bipd, path: 'halo1\characters\cyborg_mp\cyborg_mp' }
  campaign:    { group: bipd, path: 'halo1\characters\cyborg\cyborg' }
  arms:        { group: mode, path: 'halo1\characters\cyborg\fp\fp' }   # optional
roles:
  weapon.rifle.automatic: { group: weap, path: 'halo1\weapons\assault rifle\assault rifle' }
  vehicle.warthog:        { group: vehi, path: 'halo1\vehicles\warthog\warthog', also: ['halo1\vehicles\warthog\mp_warthog'] }
  equipment.health:       { group: eqip, path: 'halo1\powerups\health pack\health pack' }
characters:                   # campaign casts: the biped, and the char where the game has one
  elite:   { biped: 'halo1\characters\elite\elite' }
  bugger:  none               # this sandbox has no such cast: the spawn is dropped
aliases:
  weapon.rifle.battle: weapon.rifle.automatic   # a role this game lacks, filled by one of its own
  brute: elite
starting: [weapon.rifle.automatic, weapon.pistol]
keep:
  - scripted                  # objects a script names stay the level's own
```

Halo 2's file differs in its paths and in two optional row fields:

```yaml
roles:
  weapon.rifle.automatic: { group: weap, path: 'objects\weapons\rifle\smg\smg', precision: 'objects\weapons\rifle\battle_rifle\battle_rifle' }
  vehicle.warthog.rocket: { group: vehi, path: 'objects\vehicles\warthog\warthog', variant: gauss }
characters:
  elite: { biped: 'objects\characters\elite\elite', char: 'objects\characters\elite\ai\elite' }
```

| Field | Meaning |
|---|---|
| `roles` | role name to the one tag that fills it in this sandbox: `group` and the full `path`, lower case, with backslashes and no extension. A path outside `prefix` refuses the file |
| `precision` | the tag placed instead when the game variant starts players with a precision weapon (`boot::precision` applies it at game start) |
| `variant` | the variant the placed object takes (a vehicle's `gauss` or `multiplayer`) |
| `also` | other tags of this game that are this role when met as a source; never a replacement |
| `characters` | role name to the cast's `biped` path and, where the game has one, its `char` path. A game with no `char` leaves the level's own, so the AI's behaviour stays Halo 2's in every sandbox and only the model, and the biped the scripts animate, change |
| `none` | the role is known and has no item or cast here; its spawns are dropped |
| `aliases` | a role this game has no row for, sent to one of its own rows, in `roles` or `characters` |
| `player`, `starting` | the globals' player units, their first-person arms (`arms`, a `mode`; optional: without it the globals keep their own) and the multiplayer item list (roles of `roles`) |
| `health`, `hud` | the health model and the HUD of a build for this sandbox; no setting of the player's decides either |
| `keep` | what the swap leaves alone: `scripted`, the objects a script names. A level's placed casts are not kept: `characters` swaps them |

Rows are in file order. When two rows of one table name one tag (Halo 2's
`weapon.plasma.cannon` and `weapon.fuel.rod` are both the flak cannon), the
first is that tag's role. A Halo 1 object kept as the level's own (a
Pelican, a cinematic prop, the hunter's fuel rod cannon) has no row in any
file, so it fills no role and is itself.

**Resolution (`workspace::sandbox::resolve`).** The sandboxes of the set
are checked against the store. One whose `prefix` has no tag in the store
is not offered. A `roles` or `characters` row whose tag the store lacks (a
Custom Edition item on a disc-only store, a campaign character no level
gave yet) is dropped and named in `Resolved::unavailable`; a `precision`
tag the store lacks drops only the precision. A placed object of a dropped
role takes its alias, `none`, or the build error below. A `player` unit
or `player.arms` the store lacks refuses the set with the file and the row, as in
`halo1.sandbox.yaml: player.multiplayer: <key> is not in the store`.

A placed object's role is the role whose tag it is, in whichever file
holds it. The target sandbox's row for that role (or its alias) gives the
replacement.

| Placed object | In the build |
|---|---|
| has a role, target has a row | the target's tag (its `precision` tag in a precision variant) |
| has a role, target says `none` | dropped |
| has a role, target has neither row, alias nor `none` | a build error naming the role and the sandbox file |
| has no role in any file (scenery, devices, most of a level) | itself |
| sandbox is the object's own game | itself, the table is not consulted |

A placed biped or a palette `char` takes the same path through
`characters`: either path names the cast, and the target gives its biped
and `char`. `Resolved::complete` is the build's check of the whole set:
each role and cast of one file has a row, an alias or `none` in every
other, or the same error names it.

The role names are ours. The two files hold the rows of
the per-map conversion's tables (the Halo 2 swap table, its precision rows
and weapon list, its first choice as an alias; the campaign's Halo 2 swaps) and
`h1campaign::ai::convert::character_for`, as paths. Each Halo 1 path is one
`h2 h1 tags` lists on the Xbox disc, or on the Custom Edition maps for the
PC-only rocket Warthog and `_mp` vehicles; each Halo 2 path is in the
extracted store. Halo 1 has one fuel rod gun, so `weapon.plasma.cannon` is
an alias of `weapon.fuel.rod` there. A role has one Halo 2 tag, so the plasma
cannon is the flak cannon in multiplayer too, where the old table used the
rocket launcher.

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

`workspace::level_sandbox::assemble_sandbox` is `assemble` with the
sandbox. With the native sandbox (or one with an empty prefix) over a
retail level that has a skeleton and no Halo 1 entry, it delegates to
`level::assemble`: the level is still the disc's bytes with no image. Every
other case is an image `<images>/<LevelId>.{img,extents}` with a
`<LevelId>.entry` beside it (level, sandbox, `health`, `hud`, the store
revision, the starting items), kept by its `LevelId`; a hit needs both the
image and the entry.

The build reads a Halo 1 level through `h1store::View` and a Halo 2 level
through `TagRepo::for_map`, wraps the source in `SandboxSource`, and
builds with `build::from_source`, which has no retail manifest and fails
with the missing keys and who names them.

| Halo 2 tags a Halo 1 level reaches (globals, multiplayer globals, what they name) | Read as |
|---|---|
| multiplayer level | the `shared` map's copies (`level_sandbox::halo2_base`) |
| campaign level | the `single_player_shared` map's copies |
| a key the level has a variant of | the level's variant, over the shared map's |
| no manifest for the shared map | `level_ref` fails naming it |

The main file of such a key is `mainmenu`'s, the first map extracted: its
globals have no player units and its multiplayer globals no weapon or
vehicle lists, so a level built from the main files spawns no player.

The swaps:
each placement of a kind (`bipd`, `vehi`, `weap`, `eqip`, `scen`, `mach`,
`ligh`, `ssce`, `bloc`, netgame equipment) takes its role's row in the
target sandbox; a placement with a name stays when the target's `keep`
has `scripted`; a role the target maps to `none` drops its placements, the
palette entries left empty are removed and the indices renumbered; the
character palette takes the target's `char`; the globals' player units
(campaign, multiplayer) take the target's `player` rows, and their
`first_person_hands` its `player.arms` when it names them (Halo 1's
weapon graphs bind the arms' nodes by name, which Halo 2's arms lack:
[multiplayer-sandbox.md](multiplayer/multiplayer-sandbox.md), "First-person
arms"); the multiplayer globals' weapon and vehicle lists take the role
rows. A role with no row fails with the role and the
sandbox file. Globals with no player unit for the scenario's mode fail
the build naming the globals; `Applied::players` counts the mode's units,
each the target's (set by the swap or already its own).

After the closure the build makes the per-build parts from
the stored payloads: the `ugh!` gestalt over the reached sounds, the locale
rows (a second build patches the `matg` descriptor) and each sky's model
scale from its nearest payload and the level's size.

A bitmap's blocks are
placed inside the bitmap's own tag, as in a retail map
(`tags::repo::build::OWN_BLOCKS`): Halo 1's single-image bitmaps all hold
the same sequence block, and shared between tags it would sit in the
first bitmap's bytes, outside every other's, where `tags::DecodedTag`
refuses it.

A Halo 1 level has no low-detail region of its own, and each retail Halo 2
bitmap it reaches indexes the region of the map its copy came from (a
bitmap common to many maps has a copy per map). `h1store::View` reports
each copy's region (`TagRepo::low_detail_of`), and the build cuts the
pictures out and lays the level's own region
([low-detail-region.md](../../formats/tags/low-detail-region.md)); a
picture no region holds fails the build, naming the bitmap.

| In the key (`content::LevelInputs`) | Changes when |
|---|---|
| scenario key | another level |
| sandbox id and the SHA-256 of the resolved rows of every sandbox (each row's key and content hash) | another sandbox, an edited table, a changed sandbox tag |
| `<store>/halo1/revision` (Halo 1 levels and Halo 1 sandbox) | any import that changed a tag or a level entry |
| `extract.toml` identity and versions | Halo 2 extracted again |
| the package set, as today | a package over the level |
| builder version and the sandbox build version | the layout code |

A changed input is a new id, so a stale image is never served; nothing is
compared at load beyond the key. `level_sandbox::sweep` (run by
`h2 import halo1` and `h2 tags extract`) deletes images whose recorded
store revision is not the current one.

The build runs on the opening thread, behind the loading screen. The lobby
starts it when the map or the sandbox is chosen
(`level_sandbox::warm`), so the open is usually a hit. `closure.missing`
that is not empty fails the build with the keys; the open fails with that
text and the game returns to the menu. A network game's peers build the
same image: the `LevelId` travels as a retail level's identity does
([asset-store.md](../workspace/asset-store.md), "Identity on the network and in films").

## Settings

| Setting | Values | Applies |
|---|---|---|
| `game.sandbox` | `native` (default: the level's own game), `halo1`, `halo2` | the level's next load |

One row, "Sandbox", on the pregame pages (`game_core::h1_options`,
`content/ui/screens/h1-options.yaml`): the campaign's pregame page, the
Skulls page and a "Sandbox..." row on every custom game's Game Setup list
(`game_core::h1_options_row`). `--set game.sandbox=<id>` sets it for one
run of `h2 play` or `serve`. `game_core::sandbox` holds the id in force
(`sandbox::install` follows the setting); the vfs level backend reads it
at each open, and `Backend::map_changed` reports a level whose key moved
so `boot::map_slots` drops the cached copy. A sandbox the set does not
offer fails the build with its name.

Each image served is recorded with its entry (`SandboxLevels::on_served`
into `game_core::sandbox::record`, by map name and stem). The health model
and the HUD read the loaded level's record:

| Reads | Takes | Level served from its own file |
|---|---|---|
| `health::model_for_map` (`model_of`) | the entry's `health` | Halo 2's |
| `hud::style_for_map` (`style_of`) | the entry's `hud` | Halo 2's |

`H2_HEALTH_MODEL` stays the debug override
([health.md](../../extensions/h1-runtime/health.md), "The switch"). The
engine is Halo 2's in every sandbox. `health` and `hud` are the two
things a sandbox changes beside its tags.

## Import CLI

```sh
h2 import halo1 [iso] [--ce DIR]... [--data DIR] [--disc H2ISO] [--force] [--only <level>]... [--dry-run] [--no-halo2-check] [--no-cards]
h2 h1 cards [--only <level>]... [--data DIR]    # each level's menu picture (level-cards.md)
h2 h1 store status [--data DIR]      # sources, levels, keys per group, variant files, errors
h2 h1 store errors [--data DIR]      # errors.txt, by level
h2 tags build <store> <scenario> --sandbox <id> [--sandboxes DIR] --out <map>   # the load path's build, to a file
```

| Part | Behaviour |
|---|---|
| `[iso]` | default `disc/halo1.iso`; absent is allowed when `--ce` is given |
| `--ce DIR` | a folder of the user's CE maps, or its `maps/` folder; repeatable. A folder holding `bitmaps.map`, `sounds.map` and `loc.map` supplies them to a folder without (community maps), else a map without resource maps is a named error. Default: `h1pc/` (PC-exclusive maps with their resource maps) then `h1pcce/` (community maps), those beside the Halo 2 disc. `ui.map` and the resource maps are not levels. A CE map's stem is its file name in lower case with spaces and other marks as `_` (`Yoyorast Island V2.map` is `yoyorast_island_v2`); two files with one stem are a named error |
| needs | Halo 2 extracted to the store first (`extract.toml`; templates are read by key); the import says so and stops otherwise. `--no-halo2-check` imports without it, and no level is listed |
| `--disc` | the Halo 2 disc, whose maps are the bases the conversions read: `$H2_DISC`, else `halo2.iso` beside the Halo 1 disc, else `disc/halo2.iso` |
| rerun | a source whose SHA-256 is in `sources.txt` under the current converters' version (`halo1/converter`, recorded by a run without `--only`) is skipped; `--force` converts all |
| output | per source: keys new, reused, variant, skipped for the disc's; the conversion error count; whether the level is listed, then its errors |
| weapon glyphs | every source opened (skipped or not) has its weapons drawn into `<data>/h1/weapon-glyphs.h1wg` when the set lacks them (`h1_assets::glyphs`; [button-icons.md](../../platform/input/button-icons.md), "Halo 1 weapon glyphs"); `--force` draws them all again; a weapon that cannot be drawn is named in the output |
| cards | after the import, each listed level's menu picture is rendered from its card camera (`h2 h1 cards`, [level-cards.md](level-cards.md)); a run with no GPU adapter fails naming it. `--no-cards` skips it |
| exit | non-zero when any level is not listed |

`h2 import halo1` runs the three steps of [asset-store-levels.md](asset-store-levels.md)
per source, in the order of "Sources and dedup". `h2 play`, `run` and
`serve` run the same import before boot through the `halo1` package's
`convert` item (`crates/apps/cmd-h1/src/h1_import_package.rs`, one unit,
no settings; `content/halo1/convert/halo1.convert.toml`). A failed import
is printed and boot goes on; the next prepare tries again. `--no-halo1`
(`H2_HALO1=0`) skips it.

## Where each store level is a level

| Where | How | Code |
|---|---|---|
| `--level <stem or map>` | `d:\maps\<map>.map`, `<map>` the scenario's basename; ids `u32::MAX` | `game_core::level_boot::store_request` |
| the multiplayer map list | one content offer per multiplayer level, its path registered with the level backend (`sandbox::level_paths`); a map name the disc or the Map Pack has is skipped | `game_core::new_maps` (`Report::levels`) |
| the Halo 1 campaign | a level of `campaigns/halo1/campaign.toml` is listed when the store has a campaign level of that map, starting at the store's scenario | `game_core::campaigns::installed` |
| the VFS | `LevelMapBackend` over the disc and the data partition | `boot::store_status::level_serve` (`cfg.levels`) |

`level_serve` reads the sandboxes from the content set's `sandbox` items
(`workspace::sandbox::of_set`) and resolves them against the store
(`SandboxLevels::for_set`); a store that does not open leaves the levels
unserved and logs why. The campaign cache slots take the native limit
when the store has a Halo 1 campaign level (`campaign_cache::configure`):
an image's size is known only once it is built.

## Levels into the store

Each level is a scenario, its BSPs and lightmaps, and the few tags only it
has, as loose tags that name `halo1\` keys
([asset-store-levels.md](asset-store-levels.md)). The import converts a
source's assets, then its objects, then its level, in the order of "Sources
and dedup". A level whose closure reaches an errored or missing key is not
listed and the import names the error.

## What it replaces

Each job of a per-map conversion has one home in the store path:

| Job | Done by |
|---|---|
| a level's map, cut from a Halo 2 base | the store build: the closure from the level's own scenario |
| Halo 2 objects and characters on a Halo 1 level | `halo2.sandbox.yaml` rows; a Halo 2 `char` read from the store by key |
| the weapon and vehicle table, precision swaps | the two sandbox files, `when: precision` rows |
| a map file per (level, sandbox) | the vfs level backend keyed by (level, sandbox) |
| the per-game sandbox and assets choices | `game.sandbox` (`game_core::sandbox`) |
| the list of imported levels | `<store>/halo1/levels/`, `<store>/halo3/levels/` |
| what an import skips | the per-source import and `sources.txt` |
| a list entry per map and sandbox | one list entry per multiplayer level (`game_core::new_maps`) |

`workspace::converted::store_converted` and the `.converted` markers stay
for the Map Pack install. The per-tag converters stay (`h1-assets`,
`h1objects`, `h1convert::structure`, `shad`, `sky`, `h1campaign::scenario`,
`ai`, `scripts`): each writes loose tags into the store in place of
editing a base map's set.

## Assets into the store

`h1convert::store::to_store(ctx, tag, env)` is the one call per Halo 1 tag
of a map. `Ctx` holds the `h1store::Store`, the `Source` and the `H1Map`
(Xbox or CE: pixels and samples come through its resource reads); `Env`
holds the Halo 2 templates and which of the map's models and shaders a sky
names. A converter builds the Halo 2 tag as a block tree whose datums are
stand-ins from `h1store::Refs`; `h1store::Built::new` lays it out as a
`LooseTag` (`Ref(key)` for each stand-in, the own datum the tag's key) and
`Store::put_built` puts it, its raw bytes first.

| Halo 1 group | Entry | Key | Names |
|---|---|---|---|
| `bitm` | `h1_assets::bitmaps::store::to_store` | `.bitm` | itself |
| `snd!` | `h1_assets::sounds::store::to_store` | `.snd!` | a promotion's target `snd!` |
| `lsnd`, `snde` | `h1_assets::sounds::store` | `.lsnd`, `.snde` | its `snd!`s |
| `mode` | `h1_assets::models::store::model_to_store`, with the markers the map's vehicles add (`Env::model_markers`) | `.mode` | one `.shad` per material |
| `antr` | `h1_assets::models::store::graph_to_store` | `.jmad` | nothing |
| `sky ` | `h1_assets::sky::store::to_store` | `.sky ` | its `.mode`, each light's `.lens` |
| `ustr`, `hmt ` | `h1_assets::text::store` | `.unic` | nothing |
| `lens` | `h1convert::lens::to_store` | `.lens` | its `.bitm` |
| shaders | `h1convert::shad::to_store`, `sky_shaders::to_store` | `.shad` | its `.bitm`s; Halo 2 `stem` and default `bitm` templates |
| shaders of a group in `h1convert::h1_shaders::NATIVE_GROUPS` (none yet) | `h1convert::h1_shaders::to_store` | `.<h1 group>` (`.senv`, `.soso`, ...) | its `.bitm`s, `.lens` and its extra layers' shaders; no Halo 2 key |

A vehicle's model is stored once as an asset, apart from the vehicle, yet
its friction and hover points and its graph's suspension name markers the
object converter adds to it: one per powered mass point
(`h1objects::convert::vehicle_model_markers`, the same `point_markers` the
object converter puts on the model it builds). The import fills
`Env::model_markers` with them per model before the asset stage
(`cmd-h1` `h1_store_import`), and `model_to_store` adds each the model has
no marker of. A vehicle whose points do not convert is an import error
naming it. Without them the stored ghost held no `hull_back_seat`,
`wing_left` or `wing_right` and the scorpion none of its eight tread
points.

A shader of a native group is Halo 1's tag as it is, with the "multipurpose
map uses Xbox channel order" flag set on an Xbox `soso` and the type word
zeroed. A model's materials, a structure's and a script's references name it
by that key ([h1-shaders.md](../../rewrites/native-render/h1-shaders.md),
"Halo 1 shader tags in the store").

Halo 2 templates are the only Halo 2 keys a stored tag names: a shader's
stem (`stem` group, at the retail path of its layout), its default bitmaps
(`bitm`) and the glass vertex shader (`vrtx`). `Built::templates` lists
them. A bitmap a shader derives (a plasma's brightness mask, a sky picture
drawn opaque) is a part of the source bitmap
(`halo1\<path>\brightness_<gain>.bitm`, `halo1\<path>\opaque.bitm`), put by
the shader that needs it.

**Per-map coupling.** What the old per-map path built from the whole map
is one of these per asset:

| Coupled to the map | In the store |
|---|---|
| a `snd!`'s indices into the map's `ugh!` gestalt | the stored `snd!` is its header with no indices, and the sound as a raw resource no field names (`ConvertedSound::to_payload`: tables and samples); the map build makes the gestalt from each reached sound (slice 6) |
| a `unic`'s row range in the map's locale table | the stored `unic` has range `[0, n)` and its rows (name, text) as such a resource (`text::store::rows_of`); the build mints the string IDs and moves the range (slice 6). A level's own `hmt ` messages, with their controller glyphs, convert with the scenario (slice 5) |
| a sky's model scale from the level's size | the stored sky has scale 1 and the model's nearest surface as such a resource (`sky::store::nearest_of`); the build picks `sky::convert::model_scale` (slice 6) |
| an atlas of the level's lightmap pages | not an asset: converted with the level (slice 5) |
| a sky's model and shaders (strips, edge-on triangles, sky stems) | the model and shaders a sky names (`SkyUse`) take the sky route, in every map |

The inputs hash covers a tag as converted, so a block kept sorted by
string ID at build (an animation graph's modes, classes, types and
actions) and a block's address phase are a line in `Tree::losses`, for the
build to redo. The build redoes the graph's order: `to_tag_set` lays every
`jmad`'s lookup tree out by the string IDs it mints
([tag-repo.md](../../formats/tags/tag-repo.md), `sort_graph_lookups`).
Without it the engine's binary search misses a converted graph's actions
(`firing` sorts after `idle` by name, before it by ID), the first-person
slot never binds an animation, and `render.scene` counts
`first_person_gather_pose_zero_no_slot_on` every frame.

**Named errors**, each recorded for the key (`Store::record_error`) so
every level reaching it is refused, and none replaced by a Halo 2 tag:

| Error | Where it comes from |
|---|---|
| no converter handles `<group> <path>` | any group not in the table |
| a `snd!` whose uncompressed samples are not whole blocks | a few CE dialogue sounds |

**Not errors**, where a tag gives no tag of its own:

| Tag | What happens |
|---|---|
| a shader Halo 1 draws as nothing | `shad::to_store` makes no `shad`; the level drops the meshes that use it (`textures::drop_no_draw_meshes`) |
| a layout whose stem the build generates | the terrain detail program and glass's clear stem: `shad::to_store` makes nothing; the level's own conversion builds the `shad` and its `stem`/`spas` into its set, and the import puts them with the level (`level_made`) while the store holds none of them |
| a graph with no node block of its own | `antr` of a vehicle or scenery: the asset stage leaves it; `h1objects::to_store` stores it as converted with its object's model (the skeleton, the vehicle's mass point markers) |

A graph's role (campaign player, player, sentinel, biped) is read from the
source map, so a graph of one path that differs between a campaign map and
a multiplayer map is a variant by the dedup rules.

## Rules and limits

- No silent fallback to a Halo 2 tag: an unhandled Halo 1 tag is a named
  error, a sandbox row that matches nothing or two tags is a named error,
  a role with no row, alias or `none` is a named error naming role and file.
  A row whose tag the store lacks is dropped and named in the build's
  lines; a placed object of its role is then that error, while an entry of
  the globals' universal weapon or vehicle lists for it leaves the list
  (`Resolved::list_entry`, `crates/tools/workspace/src/sandbox.rs`).
- Halo 2's engine everywhere; Halo 1's health model is the one exception.
- No game data in git: the sandbox files hold role names and tag paths,
  the store is under the data root.
- A per-asset conversion is a function of its inputs hash. A converter that
  needs the level is converting a per-level tag and belongs in the scenario
  or BSP step.
- A level entry is written last, after every tag its closure reaches is in
  the store.

## Tests

| What | Where | Data |
|---|---|---|
| key scheme, source order, dedup rows, inputs hash | `crates/tools/h1store/tests/` | invented maps |
| sandbox parse, resolve, each "Placed object" row, both shipped files parse | `crates/tools/workspace/src/sandbox_tests.rs` | invented store |
| build for (level, sandbox): closure holds no key outside what the scenario and globals reach; the key moves with each input in "Build on load" | `crates/tools/workspace/src/level_sandbox.rs` | invented store |
| a Halo 1 level takes the shared map's globals: the mode's player units are the sandbox's and the multiplayer lists are swapped; no shared map, or globals with no unit, is a named error | `level_sandbox_a_halo1_level_takes_the_shared_maps_globals`, `level_sandbox_no_player_unit_is_a_named_error` (`crates/tools/workspace/src/level_sandbox_tests.rs`) | invented store |
| converted bitmaps with equal sequence blocks, built into one map, each decode through `tags::DecodedTag` | `bitmaps_with_equal_sequences_each_decode_from_the_built_map` (`crates/tools/h1-assets/src/bitmaps/store.rs`) | invented bitmaps |
| a retail level with the native sandbox is still the disc's bytes | the existing `level` tests | invented store |
| a level's closure from its scenario holds no key outside `halo1\` and the listed Halo 2 templates; a BSP is a region tag; a script word is a `Ref`; an unknown datum is a named error | `crates/tools/h1convert/src/level_tests.rs` | invented set |
| the import: a level that cannot convert is listed with its error, a rerun skips the source, `--force` converts again, Halo 2 missing stops the import, `status` and `errors` text | `crates/apps/cmd-h1/src/h1_store_import_tests.rs` | invented maps |
| import of the disc and of CE maps: every level has an entry or named errors; a second import converts nothing | `#[ignore]` tests in `crates/apps/cmd-h1/src/h1_import_tests.rs` (`store_import`) | owner's disc and maps |
| behaviour parity | `h2 parity`, `scripts/h1-parity.sh` ([parity.md](../../extensions/h1-runtime/parity.md)) | owner's disc |

The parity runner builds its case's store level as the game does
(`build_file` under the checkout's sandbox files) and the serve boots it
with `--set game.sandbox=native`; the cases are `bloodgulch-h1` and
`a30`, their measurements and tolerances unchanged.

## Not verified

- **S** Tags of one key differ between two Xbox maps often enough to
  matter. Verify: the variant count in `h2 h1 store status` after the
  first disc import.
- **S** A disc tag serves a CE level that names the same key (the CE
  build of a shared tag has no behaviour the PC-only maps rely on).
  Verify: the six maps load and the parity cases that apply pass.
- **S** A stored `snd!` carries what the per-build gestalt needs. The
  payload round trip is tested (`ConvertedSound::to_payload`); the gestalt
  is built per level by `level_sandbox`. Verify: a built map's sound reads back through
  `tags::DecodedTag` with its samples.
- **S** A stored `unic` and `sky ` carry what the build needs for the
  locale table and the model scale; `level_sandbox` builds both. Verify: a built
  map's text reads back through `tags::localization`.
- **S** Build time on a miss is short enough to sit behind the loading
  screen. Verify: time the first load of the largest campaign level, as a
  note under `notes/`.
- Halo 1 AI characters stay retail Halo 2 `char` tags in every sandbox;
  roles for characters are not designed here.

## Slices

Each slice is one lane. Slices on one row of "Runs with" may run together,
two at a time.

| # | Slice | Needs | Runs with |
|---|---|---|---|
| 1 | Store layout and sources | - | 2 |
| 2 | Sandbox table | - | 1 |
| 3 | Assets into the store | 1 | 4 |
| 4 | Objects into the store | 1 | 3 |
| 5 | Levels into the store, the import command | 3, 4 | 6 |
| 6 | Build on load | 1, 2 | 5 |
| 7 | Settings, health, deletions, parity | 5, 6 | - |

### 1. Store layout and sources

- **Files:** crate `crates/tools/h1store` (`key.rs` path scheme,
  `sources.rs` discovery and order over `h1map`, `inputs.rs` the inputs
  hash, `store.rs` the `<store>/halo1/` files, `put`, `decide` and
  `add_level`, `level.rs` the level entry file). The inputs hash frames
  and hashes the bytes the caller hands it (`put_built` hands the tag as
  converted, "Sources and dedup"). `put` stores through `TagRepo::put`
  (main, same or variant) and `decide` answers the dedup row before a
  converter runs.
- **Accept:** `cargo xtask test -p h1store`: one test per row of "Sources
  and dedup" on invented maps; a level entry is refused while a key of
  its closure is missing or errored; `revision` moves when a tag or an
  entry changes and not otherwise.

### 2. Sandbox table

- **Files:** `crates/tools/workspace/src/sandbox.rs` (parse, `resolve`,
  `Resolved::object`, `character`, `complete`; the `sandbox` item's
  builder), `Kind::Sandbox` in `crates/formats/content/src/package/manifest.rs`,
  `content/core/sandboxes/halo2.sandbox.yaml` and
  `content/halo1/sandboxes/halo1.sandbox.yaml` with the full paths of
  the per-map conversion's swap tables and the characters of
  `h1campaign::ai::convert::character_for`. `SandboxSource: TagSource`
  (the edited `matg` and `scnr`) is slice 6's.
- **Accept:** `cargo xtask test -p workspace -E 'test(sandbox)'`
  (`sandbox_tests.rs`): each "Placed object" row, path rows (a path
  missing from the store refuses the set naming file and row) and
  character rows (biped and `char`, alias, `none`, no row); a role with no
  row, alias or `none` is the named error; both shipped files parse and
  hold the same role set or an alias or `none` for each missing role;
  `h2 package check content/` is clean.

### 3. Assets into the store

- **Files:** `crates/tools/h1store/src/bridge.rs` (`Refs`, `Built`,
  `Store::put_built`), `crates/tools/h1-assets` (`store.rs` and the
  `store.rs` of `bitmaps`, `sounds`, `models`, `sky`, `text`),
  `crates/tools/h1convert` (`store.rs` the dispatch, and the `to_store` of
  `shad.rs`, `sky_shaders.rs`, `lens.rs`, with `textures::bind_to_store`),
  "Assets into the store".
- **Accept:** `cargo xtask test -p h1store -E 'test(bridge)'`, `-p h1-assets`
  and `-p h1convert -E 'test(store::)'`: each field kind of a block tree,
  a stored bitmap built into the bitmap it was converted to, the payload
  round trips, keys following "Tag paths", every `Ref` a `halo1\` key or a
  listed Halo 2 template, an unhandled group the named error. `#[ignore]`
  (`H1_ISO`; `H1_CE_DIR` for the Custom Edition one): two maps' assets
  convert, and the second adds only its new keys.

### 4. Objects into the store

- **Files:** `crates/tools/h1objects/src/to_store.rs`. `to_store(h1, base,
  templates, store, source, objects)` runs the object `Converter` over
  weapons, projectiles, equipment, vehicles, bipeds, scenery and devices
  and puts everything they reach into the store: the `hlmt`, `coll` and
  `phmo`, effects, damage effects, particles, flares, HUD definitions and
  the objects themselves, each as `halo1\<path>.<group>`. The tree's
  placeholders become `Ref` keys: a tree tag is its `halo1\` key, a sound
  or looping sound `halo1\<path>.snd!` / `.lsnd`, a tag of the base its
  retail key. Tags of the asset groups (`is_asset_group`: `bitm`, `mode`,
  `jmad`, `snd!`, `lsnd`, the shader groups) are not stored here; the
  report's `assets` lists the keys stored tags name, for slice 3.
  The old per-map entry points (`sandbox::Objects`, `Tree::install`) are
  unchanged until slice 7.
- **Inputs:** each key has its own hash: the converter version, the Halo 1
  tags its source name finds with every tag they reference (by name,
  addresses taken out), each Halo 2 template it names or was built on
  (`Templates`: `RepoTemplates` reads the store's Halo 2 tags,
  `BaseTemplates` the base map the converter copies bytes from) and the
  base's global tables. A template that is not there is a named error.
- **Errors:** an object group no converter handles, a converter failure, a
  name that is no key, a raw resource, a bare pointer or a BSP descriptor
  in a stored tag are `Error::Convert` or `h1store::Error::Unhandled`, with
  map and tag, recorded in `errors.txt`. References to Halo 2 tags are the
  base's retail keys and are listed in the report's `templates`.
- **Accept:** `cargo xtask test -p h1objects -E 'test(to_store)'`
  (`to_store_tests.rs`): keys follow "Tag paths", every `Ref` is a `halo1\`
  key or a listed Halo 2 template, an unhandled group and a missing tag
  are the named error with nothing stored, a second map with the same
  inputs adds nothing and a Custom Edition map adds nothing the disc
  holds. `#[ignore]` (`tests/to_store_disc.rs`): the disc's weapons,
  vehicles, bipeds and equipment of two maps are in the store once each;
  a Custom Edition map (`H1_CE_DIR`) converts `vehicles\rwarthog\rwarthog`.
  A Custom Edition model is a `mod2`, read by `h1_assets::models` as a
  `mode` of the same key (PC parts, vertices and strips from the map's model
  data: [models.md](objects/models.md#custom-edition-mod2)).

### 5. Levels into the store, the import command

- **Files:** `h1convert/src/level.rs` (`LevelSet`, `to_loose`),
  `Prepared::level_set` in `fresh.rs` and `h1campaign::convert_set` (the
  structure, collision, cluster, placement and ambience writers and the
  campaign scenario, AI, scripts, cutscenes and recordings still make the
  trees `to_loose` reads), the `Bsp` field of `h1store::bridge`, the
  `Store` source, refusal and error readers, `cmd-h1/src/h1_store_import.rs`
  and the arguments in `h1_cmd.rs`, `halo1.convert.toml`
  ([asset-store-levels.md](asset-store-levels.md)).
- **Accept:** `cargo xtask test -p h1convert -E 'test(level::)'`: a level's
  closure from its scenario holds no key outside `halo1\` and the listed
  Halo 2 templates. `-p cli -E 'test(h1_store_import)'`: the import on
  invented maps. `#[ignore]` in `h1_import_tests.rs`: the disc imports with
  an entry or named errors per level; CE maps add the PC-only levels and
  skip the rest; a second import converts nothing.

### 6. Build on load (built)

Not in it: a package set is in the key but is not laid over a built level;
a `none` character-palette row is an error (squads cannot be dropped);
levels served by the level backend are not listed in the maps directory
unless the inner backend lists them; the setting, health and HUD wiring are
slice 7.

- **Files:** `crates/tools/workspace/src/level.rs` (`assemble` with a
  sandbox, `SandboxSource` over the `TagRepo`, `warm`, the key's new inputs in `content::LevelInputs`, image
  sweep), `crates/formats/tags/src/repo/build.rs` (build from a
  `TagSource` and explicit `BuildOptions`, no retail manifest), a vfs level
  backend in `crates/runtime/vfs` serving by (level, sandbox), `h2 tags
  build --sandbox`.
- **Accept:** `cargo xtask test -p workspace level_sandbox` and
  `-p vfs`: hit and miss, each key input moves the id, a missing key fails
  with its name, a native retail level is the disc's bytes, an open file
  keeps its image when the sandbox changes and `map_changed` reports it.
  All on an invented store, so the slice does not wait for slice 5.

### 7. Settings, health, deletions, parity (built)

Not in it: precision swaps and Halo 1 HUD swaps are read from package
manifests under `<data>/maps` only (`precision::install`,
`hud_swap::install`), not from the sandbox rows; a store level's map name
that a disc map has (Halo 1's `beavercreek`) is served as the store level
by `--level` and left out of the map list; the Live map gate knows no store
level's id; h2x levels are not listed.

- **Files:** `crates/extensions/game-core/src/sandbox.rs`, `h1_options.rs`,
  `setting_defs`, `health.rs`, `hud.rs`, `new_maps.rs`, `level_boot.rs`,
  `campaigns.rs`, `campaign_cache.rs`, `map_override.rs`,
  `crates/apps/boot/src/store_status.rs` (`level_serve`),
  `workspace::sandbox::{of_set, resolve_in}`, `SandboxLevels::for_set`,
  `scripts/h1-parity.sh`, `scripts/h1-boot-sweep.sh`, the parity runner's
  level open (`crates/apps/cmd-dev/src/parity/mod.rs`).
- **Accept:** `cargo xtask test -p game-core -p boot` (`sandbox::`,
  `new_maps::tests::a_store_`, `level_boot::tests::a_store_level_boots`,
  `campaigns::tests`, `setting_defs::tests::a_level_plays`,
  `health::tests::the_model_follows`, `hud::tests`, `h1_options::tests`),
  `-p workspace level_sandbox sandbox_the_boot`, `-p cmd-dev parity`;
  `git grep` finds no `ContentVariants`, `SandboxChoice`, `halo1_mp_stem`
  or `h2assets`; a windowed boot loads one Halo 1 multiplayer map in both
  sandboxes and one Halo 2 map in Halo 1's; the parity suite passes on
  `bloodgulch-h1` and `a30`.
