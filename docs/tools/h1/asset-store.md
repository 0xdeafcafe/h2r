# Halo 1 in the tag store: assets once, levels built on load

Status: Built. The Xbox disc import is written and not run on real data; the Custom Edition import is run.
Code: `crates/tools/h1store` (layout, sources, dedup, inputs hash, level entries, revision), `crates/tools/workspace/src/{sandbox,level_sandbox,sandbox_source}.rs`, `crates/tools/h1-assets/src/**/store.rs`, `crates/tools/h1convert/src/{store,level}.rs`, `crates/tools/h1objects/src/to_store.rs`, `crates/apps/cmd-h1/src/h1_store_import.rs`, `crates/runtime/vfs/src/level_map.rs`, `crates/extensions/game-core/src/sandbox.rs`, `crates/apps/boot/src/store_status.rs` (`level_serve`). Stands on `crates/formats/tags/src/repo/` (`TagRepo`, `closure`, `build::to_tag_set`), `crates/tools/workspace/src/level.rs` (`assemble`, images by `LevelId`) and `crates/tools/h1map` (`H1Map`, Xbox and Custom Edition).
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

## Tag paths

| Halo 1 source | Key in the store |
|---|---|
| tag `<path>`, converted to Halo 2 group `<g>` | `halo1\<path>.<g>` |
| one tag giving several Halo 2 tags of different groups | the same path, one file per group |
| one tag giving two tags of one group | `halo1\<path>\<part>.<g>`, `<part>` named by the converter |
| a scenario, its BSPs, its lightmaps | `halo1\<scenario path>.scnr`, `halo1\<bsp path>.sbsp`, `.ltmp` |
| a Halo 2 tag | its retail path, no prefix |

The path is Halo 1's own, read from the source map; `h1store::key`
lower-cases it. A reference inside a converted tag is a `Ref(key)` to a
`halo1\` key, or to a Halo 2 key where the engine needs a Halo 2 tag (a
shader template, a HUD definition), written on purpose and never as a
stand-in for a Halo 1 tag that failed to convert.

## One store, several games

`h1store::key::Game` names a game's prefix and folder; `Store::open` is
Halo 1's, `Store::open_game(game, root)` another's.

| | Halo 1 | Halo 3 |
|---|---|---|
| key prefix | `halo1\` | `halo3\` |
| files | `<store>/halo1/` (index, levels, `sources.txt`, `errors.txt`, `revision`, `converter`) | `<store>/halo3/`, the same |
| tags | `tags/halo1/...` | `tags/halo3/...` |
| `Store::put`, `put_built` | refuse a key not under the prefix (`Error::NotOwn`) | the same |
| `Built::new` / `new_in(game, ..)` | `new` is Halo 1's: references outside `halo1\` are Halo 2 templates | `halo3\` references are the game's own |
| import | `h2 import halo1` | `h2 import halo3` ([Halo 3 import](../h3/import.md), "Import CLI") |

The games share one tag repository (`<store>/tags`), so a Halo 2 tag both
read is stored once. `LevelEntry::find`, `read` and `list` look in every
game's `levels/` (`Game::ALL`, Halo 1 first), so the map list and the build
on load find a Halo 3 level ([scenario.md](../h3/scenario.md)) as they find
a Halo 1 one. A Halo 3 level's image records the Halo 3 store's revision
(`workspace::level_sandbox::revision_of`); the sandbox `Game` enum
(`workspace/src/sandbox.rs`) has `Halo3` for its health model and HUD.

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

| Source | Read by | Gives |
|---|---|---|
| Xbox disc (`halo1.iso`, cache version 5) | `h1map::disc::Disc`, `H1Map` | the campaign and the disc's multiplayer maps |
| Custom Edition maps (`0x261`), with `bitmaps.map`, `sounds.map`, `loc.map` beside them | `H1Map::open_ce` ([map-format.md](assets/map-format.md#custom-edition)) | the six PC-only multiplayer maps |

The user supplies Custom Edition maps from their own copy; no code or doc
names or downloads an archive. Sources import in a fixed order: the disc's
maps (campaign in level order, then multiplayer by name), then Custom
Edition maps by name.

| Case | Result |
|---|---|
| a level on both the disc and a CE map | the disc's; the CE map is skipped and the report says so |
| a key seen before with the same inputs hash | not converted again |
| a key seen before in the same kind of source with other inputs | a variant file (`tags/<path>.<g>~<h>`), named in that level's entry, read only by that level |
| a key the disc holds, met again in a CE map | the disc's tag; the report counts the keys |
| a key only CE holds | converted and stored as the key's main file |

The **inputs hash** of a key is the SHA-256 of the converter version and the
tag as converted: its tree (block addresses as offsets, references as keys)
and the hash of each raw resource (`Store::put_built`). A tag is converted
in every map that holds it and stored once. Xbox and CE bytes of one tag
differ by build, so their hashes never match; the "disc wins by key" row
dedups across the two. Sandbox lookups read main files only, so a Halo 1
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

**Errors.** A Halo 1 tag no converter handles is an error naming the level,
group and path, recorded for the key. Every level whose closure reaches the
key has no entry in `levels/` and is listed in `errors.txt`; other levels
import. A source imported again drops its recorded errors
(`Store::clear_level_errors`) and records what still fails.

## The sandbox table

A sandbox is a content item (kind `sandbox`), one YAML file per game. It is
data: no Rust names a weapon, vehicle or character. Every row names a full
tag path of the store (`crates/tools/workspace/src/sandbox.rs`).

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
characters:                   # campaign casts: the biped, and the char where the game has one
  elite:   { biped: 'halo1\characters\elite\elite' }
  bugger:  none               # this sandbox has no such cast: the spawn is dropped
aliases:
  weapon.rifle.battle: weapon.rifle.automatic   # a role this game lacks, filled by one of its own
starting: [weapon.rifle.automatic, weapon.pistol]
keep:
  - scripted                  # objects a script names stay the level's own
```

| Field | Meaning |
|---|---|
| `roles` | role name to the one tag that fills it: `group` and the full lower-case `path`, backslashes, no extension. A path outside `prefix` refuses the file |
| `precision` | Halo 2 only: the tag placed when the game variant starts players with a precision weapon (`boot::precision`) |
| `variant` | Halo 2 only: the variant the placed object takes (a vehicle's `gauss` or `multiplayer`) |
| `also` | other tags of this game that are this role when met as a source; never a replacement |
| `characters` | role name to the cast's `biped` and, where the game has one, `char`. A game with no `char` leaves the level's own, so AI behaviour stays Halo 2's in every sandbox |
| `none` | the role is known and has no item or cast here; its spawns are dropped |
| `aliases` | a role this game has no row for, sent to one of its own rows |
| `player`, `starting` | the globals' player units, their first-person `arms` (a `mode`; optional) and the multiplayer item list |
| `health`, `hud` | the health model and HUD of a build for this sandbox; no player setting decides either |
| `keep` | what the swap leaves alone: `scripted`, the objects a script names. Placed casts are not kept: `characters` swaps them |

Rows are in file order; when two rows of one table name one tag the first is
that tag's role. A Halo 1 object kept as the level's own (a Pelican, a
cinematic prop) has no row, fills no role and is itself. The role names are
ours; each Halo 1 path is one `h2 h1 tags` lists on the disc (or the CE maps,
for the PC-only rocket Warthog and `_mp` vehicles), each Halo 2 path is in
the extracted store.

**Resolution (`workspace::sandbox::resolve`).**

- A sandbox whose `prefix` has no tag in the store is not offered.
- A `roles` or `characters` row whose tag the store lacks is dropped and named in `Resolved::unavailable`; a missing `precision` tag drops only the precision.
- A placed object of a dropped role takes its alias, `none`, or the build error below.
- A `player` unit or `player.arms` the store lacks refuses the set naming file and row.
- A placed object's role is the role whose tag it is, in whichever file holds it; the target's row for that role gives the replacement.

| Placed object | In the build |
|---|---|
| has a role, target has a row | the target's tag (its `precision` tag in a precision variant) |
| has a role, target says `none` | dropped |
| has a role, target has no row, alias or `none` | a build error naming the role and the sandbox file |
| has no role in any file (scenery, devices, most of a level) | itself |
| sandbox is the object's own game | itself, the table is not consulted |

A placed biped or palette `char` takes the same path through `characters`.
`Resolved::complete` checks the whole set: each role and cast of one file has
a row, alias or `none` in every other.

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
sandbox. With the native sandbox (or one with an empty prefix) over a retail
level that has a skeleton and no Halo 1 entry, it delegates to
`level::assemble` and the level is the disc's bytes with no image. Every
other case is an image `<images>/<LevelId>.{img,extents}` with a
`<LevelId>.entry` beside it (level, sandbox, `health`, `hud`, store
revision, starting items); a hit needs both.

The build reads a Halo 1 level through `h1store::View` and a Halo 2 level
through `TagRepo::for_map`, wraps the source in `SandboxSource`, and builds
with `build::from_source`, which has no retail manifest and fails with the
missing keys and who names them. The Halo 2 tags a Halo 1 level reaches
(globals, multiplayer globals, what they name) are read from a shared map:

| Level | Read as |
|---|---|
| multiplayer | the `shared` map's copies (`level_sandbox::halo2_base`) |
| campaign | the `single_player_shared` map's copies |
| a key the level has a variant of | the level's variant, over the shared map's |
| no manifest for the shared map | `level_ref` fails naming it |

The main file of such a key is `mainmenu`'s, whose globals have no player
units and no weapon or vehicle lists, so a level built from main files
spawns no player.

**The swaps.**

- Each placement of a kind (`bipd`, `vehi`, `weap`, `eqip`, `scen`, `mach`, `ligh`, `ssce`, `bloc`, netgame equipment) takes its role's row in the target sandbox.
- A named placement stays when the target's `keep` has `scripted`.
- A `none` role drops its placements; empty palette entries are removed and indices renumbered.
- The character palette takes the target's `char`.
- The globals' player units take the target's `player` rows, and `first_person_hands` its `player.arms` when named (Halo 1's weapon graphs bind the arms' nodes by name, which Halo 2's arms lack: [multiplayer-sandbox.md](multiplayer/multiplayer-sandbox.md), "First-person arms").
- The multiplayer globals' weapon and vehicle lists take the role rows.
- Globals with no player unit for the scenario's mode fail the build naming the globals (`Applied::players`).

After the closure the build makes the per-build parts from the stored
payloads: the `ugh!` gestalt over the reached sounds, the locale rows and
each sky's model scale from its nearest payload and the level's size.
A bitmap's blocks are placed inside its own tag, as in a retail map
(`tags::repo::build::OWN_BLOCKS`): Halo 1's single-image bitmaps all hold the
same sequence block, and shared it would sit outside every other bitmap's
bytes, where `tags::DecodedTag` refuses it.

A Halo 1 level has no low-detail region, and each retail Halo 2 bitmap it
reaches indexes the region of the map its copy came from.
`h1store::View` reports each copy's region (`TagRepo::low_detail_of`); the
build cuts the pictures out and lays the level's own region
([low-detail-region.md](../../formats/tags/low-detail-region.md)). A picture
no region holds fails the build naming the bitmap.

| In the key (`content::LevelInputs`) | Changes when |
|---|---|
| scenario key | another level |
| sandbox id and the SHA-256 of every sandbox's resolved rows | another sandbox, an edited table, a changed sandbox tag |
| `<store>/halo1/revision` (Halo 1 levels and sandbox) | any import that changed a tag or a level entry |
| `extract.toml` identity and versions | Halo 2 extracted again |
| the package set | a package over the level |
| builder version and sandbox build version | the layout code |

A changed input is a new id, so a stale image is never served.
`level_sandbox::sweep` (run by `h2 import halo1` and `h2 tags extract`)
deletes images whose recorded store revision is not current.

The build runs on the opening thread, behind the loading screen; the lobby
starts it when the map or sandbox is chosen (`level_sandbox::warm`), so the
open is usually a hit. A non-empty `closure.missing` fails the build with the
keys, and the game returns to the menu. A network game's peers build the
same image: the `LevelId` travels as a retail level's identity does
([asset-store.md](../workspace/asset-store.md), "Identity on the network and in films").

## Settings

| Setting | Values | Applies |
|---|---|---|
| `game.sandbox` | `native` (default: the level's own game), `halo1`, `halo2` | the level's next load |

One row, "Sandbox", on the pregame pages (`game_core::h1_options`,
`content/ui/screens/h1-options.yaml`): the campaign's pregame page, the
Skulls page and a "Sandbox..." row on every custom game's Game Setup list
(`game_core::h1_options_row`). `--set game.sandbox=<id>` sets it for one run
of `h2 play` or `serve`. `game_core::sandbox` holds the id in force
(`sandbox::install` follows the setting); the vfs level backend reads it at
each open, and `Backend::map_changed` reports a level whose key moved so
`boot::map_slots` drops the cached copy. A sandbox the set does not offer
fails the build with its name.

Each image served is recorded with its entry (`SandboxLevels::on_served`
into `game_core::sandbox::record`, by map name and stem). The health model
and the HUD read the loaded level's record:

| Reads | Takes | Level served from its own file |
|---|---|---|
| `health::model_for_map` (`model_of`) | the entry's `health` | Halo 2's |
| `hud::style_for_map` (`style_of`) | the entry's `hud` | Halo 2's |

`H2_HEALTH_MODEL` stays the debug override
([health.md](../../extensions/h1-runtime/health.md), "The switch"). The
engine is Halo 2's in every sandbox; `health` and `hud` are the two things a
sandbox changes beside its tags.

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
| `--ce DIR` | a folder of CE maps, or its `maps/` folder; repeatable. A folder holding `bitmaps.map`, `sounds.map` and `loc.map` supplies them to a folder without, else a map without resource maps is a named error. Default: `h1pc/` then `h1pcce/`, beside the Halo 2 disc. A map's stem is its file name lower-cased with spaces and other marks as `_`; two files with one stem are a named error |
| needs | Halo 2 extracted to the store first (`extract.toml`); otherwise the import says so and stops. `--no-halo2-check` imports anyway and lists no level |
| `--disc` | the Halo 2 disc whose maps are the bases the conversions read: `$H2_DISC`, else `halo2.iso` beside the Halo 1 disc, else `disc/halo2.iso` |
| rerun | a source whose SHA-256 is in `sources.txt` under the current converters' version (`halo1/converter`, recorded by a run without `--only`) is skipped; `--force` converts all |
| output | per source: keys new, reused, variant, skipped for the disc's; the error count; whether the level is listed, then its errors |
| weapon glyphs | every source opened has its weapons drawn into `<data>/h1/weapon-glyphs.h1wg` when the set lacks them (`h1_assets::glyphs`; [button-icons.md](../../platform/input/button-icons.md), "Halo 1 weapon glyphs") |
| cards | each listed level's menu picture is rendered after the import ([level-cards.md](level-cards.md)); no GPU adapter fails naming it. `--no-cards` skips it |
| exit | non-zero when any level is not listed |

Per source the import runs three steps, each recording its named errors:

| Step | Entry | Puts |
|---|---|---|
| assets | `h1convert::store::to_store`, each tag of a handled group | "Assets into the store" |
| objects | `h1objects::to_store::to_store`, each object tag | weapons, projectiles, equipment, vehicles, bipeds, scenery, devices and what they reach |
| level | the closure test, the conversion, `to_loose`, `Store::put_built`, `Store::add_level` | the scenario, BSPs, lightmaps and level-only tags, then the entry ([asset-store-levels.md](asset-store-levels.md)) |

`h2 play`, `run` and `serve` run the same import before boot through the
`halo1` package's `convert` item (`crates/apps/cmd-h1/src/h1_import_package.rs`,
`content/halo1/convert/halo1.convert.toml`). A failed import is printed and
boot goes on; the next prepare tries again. `--no-halo1` (`H2_HALO1=0`, in
[switches.md](../../runtime/switches.md)) skips it.

## Where each store level is a level

| Where | How | Code |
|---|---|---|
| `--level <stem or map>` | `d:\maps\<map>.map`, `<map>` the scenario's basename; ids `u32::MAX` | `game_core::level_boot::store_request` |
| the multiplayer map list | one content offer per multiplayer level, its path registered with the level backend (`sandbox::level_paths`); a map name the disc or the Map Pack has is skipped | `game_core::new_maps` (`Report::levels`) |
| the Halo 1 campaign | a level of `campaigns/halo1/campaign.toml` is listed when the store has a campaign level of that map | `game_core::campaigns::installed` |
| the VFS | `LevelMapBackend` over the disc and the data partition | `boot::store_status::level_serve` (`cfg.levels`) |

`level_serve` reads the sandboxes from the content set's `sandbox` items
(`workspace::sandbox::of_set`) and resolves them against the store
(`SandboxLevels::for_set`); a store that does not open leaves the levels
unserved and logs why. The campaign cache slots take the native limit when
the store has a Halo 1 campaign level (`campaign_cache::configure`), since
an image's size is known only once built.

## Levels into the store

A level is a scenario, its BSPs and lightmaps, and the few tags only it has,
as loose tags naming `halo1\` keys ([asset-store-levels.md](asset-store-levels.md)).
The import converts a source's assets, then its objects, then its level. A
level whose closure reaches an errored or missing key is not listed and the
import names the error.

## Assets into the store

`h1convert::store::to_store(ctx, tag, env)` is the one call per Halo 1 tag
of a map. `Ctx` holds the `Store`, the `Source` and the `H1Map`; `Env` holds
the Halo 2 templates and which models and shaders a sky names. A converter
builds the Halo 2 tag as a block tree whose datums are `h1store::Refs`
stand-ins; `Built::new` lays it out as a `LooseTag` (`Ref(key)` for each
stand-in) and `Store::put_built` puts it, raw bytes first.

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
| shaders of a group in `h1_shaders::NATIVE_GROUPS` (plasma) | `h1convert::h1_shaders::to_store` | `.<h1 group>` | its `.bitm`s, `.lens` and extra layers' shaders; no Halo 2 key |

A shader of a native group is Halo 1's tag as it is, with the "multipurpose
map uses Xbox channel order" flag set on an Xbox `soso` and the type word
zeroed ([h1-shaders.md](../../rewrites/native-render/h1-shaders.md), "Halo 1
shader tags in the store").

A vehicle's model is stored once as an asset, yet its friction and hover
points and suspension name markers the object converter adds: one per
powered mass point (`h1objects::convert::vehicle_model_markers`). The import
fills `Env::model_markers` per model before the asset stage and
`model_to_store` adds each marker the model lacks. A vehicle whose points do
not convert is an import error naming it.

Halo 2 templates are the only Halo 2 keys a stored tag names: a shader's
`stem` (at the retail path of its layout), its default `bitm`s and the glass
`vrtx`. `Built::templates` lists them. A bitmap a shader derives is a part of
the source bitmap (`halo1\<path>\brightness_<gain>.bitm`,
`halo1\<path>\opaque.bitm`), put by the shader that needs it.

**Per-map coupling.** What the per-map path built from the whole map is one
of these per asset:

| Coupled to the map | In the store |
|---|---|
| a `snd!`'s indices into the map's `ugh!` gestalt | the header with no indices, and the sound as a raw resource no field names (`ConvertedSound::to_payload`); the build makes the gestalt from each reached sound |
| a `unic`'s row range in the map's locale table | range `[0, n)` and its rows as such a resource (`text::store::rows_of`); the build mints string IDs and moves the range. A level's own `hmt ` messages convert with the scenario |
| a sky's model scale from the level's size | scale 1 and the model's nearest surface as such a resource (`sky::store::nearest_of`); the build picks `sky::convert::model_scale` |
| an atlas of the level's lightmap pages | not an asset: converted with the level |
| a sky's model and shaders (strips, edge-on triangles, sky stems) | the model and shaders a sky names (`SkyUse`) take the sky route in every map |

The inputs hash covers a tag as converted, so a block kept sorted by string
ID at build (an animation graph's modes, classes, types, actions) is a line
in `Tree::losses` for the build to redo: `to_tag_set` lays every `jmad`'s
lookup tree out by the IDs it mints (`sort_graph_lookups`, in
[tag-repo.md](../../formats/tags/tag-repo.md)). Without it the engine's
binary search misses a converted graph's actions and the first-person slot
never binds an animation (`render.scene` counts
`first_person_gather_pose_zero_no_slot_on` every frame).

**Named errors**, recorded for the key (`Store::record_error`) so every
level reaching it is refused, none replaced by a Halo 2 tag: no converter
handles `<group> <path>` (any group not in the table), and a `snd!` whose
uncompressed samples are not whole blocks (a few CE dialogue sounds).

**Not errors**, where a tag gives no tag of its own:

| Tag | What happens |
|---|---|
| a shader Halo 1 draws as nothing | `shad::to_store` makes no `shad`; the level drops the meshes that use it (`textures::drop_no_draw_meshes`) |
| a layout whose stem the build generates (terrain detail program, glass's clear stem) | the level's own conversion builds the `shad` and its `stem`/`spas` into its set; the import puts them with the level (`level_made`) |
| a graph with no node block of its own (`antr` of a vehicle or scenery) | the asset stage leaves it; `h1objects::to_store` stores it with its object's model |

A graph's role (campaign player, player, sentinel, biped) is read from the
source map, so a path that differs between a campaign and a multiplayer map
is a variant by the dedup rules.

## Rules and limits

- No silent fallback to a Halo 2 tag. An unhandled Halo 1 tag, a sandbox row that matches nothing or two tags, and a role with no row, alias or `none` are named errors. A row whose tag the store lacks is dropped and named; a placed object of its role is then that error, while an entry in the globals' weapon or vehicle lists leaves the list (`Resolved::list_entry`).
- Halo 2's engine everywhere; Halo 1's health model and HUD are the exceptions.
- No game data in git: the sandbox files hold role names and tag paths.
- A per-asset conversion is a function of its inputs hash. A converter that needs the level is converting a per-level tag and belongs in the scenario or BSP step.
- A level entry is written last, after every tag its closure reaches is in the store.

## Tests

| What | Where | Data |
|---|---|---|
| key scheme, source order, dedup rows, inputs hash, entry refusal, revision | `crates/tools/h1store/tests/` | invented maps |
| sandbox parse, resolve, each "Placed object" row, both shipped files | `crates/tools/workspace/src/sandbox_tests.rs` | invented store |
| build for (level, sandbox), each input moves the key, shared-map globals, no player unit is a named error | `level_sandbox.rs`, `level_sandbox_tests.rs` | invented store |
| equal-sequence bitmaps each decode from one built map | `bitmaps_with_equal_sequences_each_decode_from_the_built_map` (`h1-assets/src/bitmaps/store.rs`) | invented bitmaps |
| object keys, templates, unhandled group, dedup | `crates/tools/h1objects/src/to_store_tests.rs`; `#[ignore]` `tests/to_store_disc.rs` | invented; owner's disc, `H1_CE_DIR` |
| a level's closure holds no key outside `halo1\` and listed templates | `crates/tools/h1convert/src/level_tests.rs` | invented set |
| the import: unlisted level with error, rerun skips, `--force`, Halo 2 missing, `status`, `errors` | `crates/apps/cmd-h1/src/h1_store_import_tests.rs`; `#[ignore]` `h1_import_tests.rs` | invented; owner's disc and maps |
| behaviour parity (`bloodgulch-h1`, `a30`) | `h2 parity`, `scripts/h1-parity.sh` ([parity.md](../../extensions/h1-runtime/parity.md)) | owner's disc |

## What's left

| Item | State | Where |
|---|---|---|
| Xbox disc import on real data | written, not run end to end | `h1_import_tests.rs` (`#[ignore]`) |
| Tags of one key differing between Xbox maps (variant count) | S: check `h2 h1 store status` after the first disc import | `h1store` dedup |
| A disc tag serving a CE level that names the same key | S: load the six CE maps, run the parity cases | `h1_store_import.rs` |
| Stored `snd!`, `unic`, `sky ` carrying what the per-build gestalt, locale table and model scale need | payload round trips tested; a built map's sound and text not read back | `level_sandbox.rs`, `h1_assets::*::store` |
| Build time on a miss behind the loading screen | not timed on the largest campaign level | `level_sandbox::warm` |
| Package set laid over a built level | in the key, not applied | `level_sandbox.rs` |
| `none` character-palette row | an error (squads cannot be dropped) | `sandbox.rs` |
| Precision swaps and Halo 1 HUD swaps | read from package manifests under `<data>/maps`, not the sandbox rows | `precision::install`, `hud_swap::install` |
| Store level sharing a map name with a disc map (`beavercreek`) | served by `--level`, left out of the map list | `game_core::new_maps` |
| Live map gate | knows no store level's id | Live |
| h2x levels | not listed | `game_core::new_maps` |
| Halo 1 AI characters | stay retail Halo 2 `char` tags in every sandbox | `characters` rows |
