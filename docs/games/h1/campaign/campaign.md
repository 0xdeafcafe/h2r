# Campaigns: Halo 1 in the Halo 2 engine (design)

Status: **Partly built.** All ten Halo 1 levels convert into the tag store
as Halo 2 levels, built on open: every BSP and BSP switch volume, sky,
player starts, the cyborg as the player, scenery and placed bipeds, AI,
scripts and script sounds. This is proven offline ([campaign-levels.md](campaign-levels.md)).
a30 has run headless (no input), so AI and play are unproven. No level is
verified by play.

The Halo 1 levels run **in the Halo 2 engine**. We don't port Halo 1
engine code and don't recompile Halo 1's XBE. The import reads the user's
own disc (`disc/halo1.iso`); no game data goes in the repo. Tests use
synthetic bytes, or read the disc at run time in `#[ignore]` tests.

## Decisions

| # | Decision | Chosen |
|---|---|---|
| 1 | Where Halo 1 and Halo 2 differ | Halo 2 runs AI, rendering, scripting and saves. Gameplay selects the movement and health rules. Halo 1 data is converted to what Halo 2's code expects |
| 2 | Health | Halo 1 Gameplay uses its health bar and health packs (§6) |
| 3 | Characters, weapons, vehicles | **Halo 1's own, converted.** Choose Halo 2 on the All row for Halo 2's cast and equipment (§5) |
| 4 | First walkable level | **a30**: open outdoor ground |
| 5 | When conversion happens | **Offline, at import**: `h2 import halo1` writes assets and a level entry per level into the tag store; the game builds the map when the level opens ([asset-store.md](../asset-store.md)) (§10) |

## 1. Pipeline

```
disc/halo1.iso ──xiso──▶ maps/*.map (cache v5, zlib)
                           │  h1-map: read tags (Halo 1 layouts)
                           ▼
                   Halo 1 tag set (in memory)
                           │  h1-convert / h1-campaign: per group, Halo 1 → Halo 2
                           ▼
                   Halo 2 tag set (+ refs into shared.map /
                           │        single_player_shared.map)
                           ▼
              store level entry  tags/halo1/levels/<stem>.toml
                           │  vfs level backend: build on open
                           ▼
                    v8 map for (level, sandbox)  ──▶ Halo 2 engine
```

| Piece | Does |
|---|---|
| `crates/games/h1-map` | Reads Halo 1 Xbox cache files: v5, 0x800-byte header, then a zlib stream. Tag index and the Halo 1 layouts the converter needs |
| map builder (`crates/formats/map`) | Writes a whole v8 cache from a tag set ([map-builder.md](../../../formats/map/map-builder.md), [maps.md](../../../formats/content/maps.md)) |
| `crates/games/h1-assets` | `mode`/`antr` to `mode`/`jmad` ([models.md](../objects/models.md)); `bitm` to Halo 2 `bitm`, pixels copied ([bitmaps.md](../assets/bitmaps.md)) |
| `crates/games/h1-convert` | One tag group at a time ([multiplayer.md](../multiplayer/multiplayer.md)) |
| `crates/games/h1-campaign` | Puts them together for a campaign level ([campaign-levels.md](campaign-levels.md)) |
| `h2 import halo1 [disc/halo1.iso]` | Converts every campaign level and multiplayer map into the store, with the campaign's level list (§10) |

## 2. What each Halo 1 tag becomes

| Halo 1 | Halo 2 | Notes |
|---|---|---|
| `scnr` | `scnr` | placements, spawn points, trigger volumes, cutscene flags and cameras |
| `sbsp` | `sbsp` + `ltmp` | collision BSP is close to Halo 2's shape; render geometry becomes cluster sections; lightmap pages become lightmap bitmaps |
| pathfinding | `sbsp` pathfinding | Halo 1 maps carry none of the sectors, links and refs Halo 2's AI needs; generated from the collision BSP |
| `shdr` family | `shad` written on a retail `stem` | see below |
| `bitm` | `bitm` | same Xbox formats; pixels copy unchanged |
| `mod2` + `coll` + `phys` | `mode` + `coll` + `phmo` under an `hlmt` | Halo 2's physics (decision 1) |
| `antr` | `jmad` | codecs differ: decode, re-encode |
| `bipd`, `vehi`, `weap`, `eqip`, `scen`, `mach`, `ctrl` | same groups | field by field; Halo 1 tuning carries over where Halo 2 has the field |
| `actr` + `actv` | `char` | |
| encounters, squads, firing positions, command lists | squads, zones, firing positions, orders | |
| scripts | Halo 2 scripts | decompile Halo 1 syntax nodes, rename differing functions, compile with `crates/formats/hs`; builtins Halo 2 lacks go in the Rust HS VM ([hs_vm.md](../../../formats/hs/hs_vm.md), [scripts.md](scripts.md)) |
| `snd!` | `snd!` + `ugh!` | both Xbox ADPCM |
| `ustr`, `hmt ` | string IDs, `unic` | [text.md](text.md) |
| recorded animations | recorded animations | versions differ |

**Shaders.** Each Halo 1 material selects a Halo 2 template. The converter
fills its parameters from the source textures and tiling. See the
[per-type rules](notes/2026-12-05-campaign-reference.md#shaders).

For an opaque environment shader (`senv`) with a base and an illumination
map, the BSP converter extends the selected lighting template with an
additive RGB pass on layer 7 at every LOD. The original base, detail,
lightmap, cube reflection and fog passes keep their bindings. The reflection
uses the same half-alpha base as the asset converter. The illumination
sampler has its own UV scale.

| Illumination channel | Contribution |
|---|---|
| Red and green | Weight the primary and secondary animated colours independently |
| Blue | Weighs the plasma pulse and its colour offset |
| Alpha | Shifts the pulse in time at that texel |

`h1_convert::shad::program::environment` encodes the Xbox lighting
combiner (`0x78261` to `0x78523`) and uses Halo 2 pixel-constant animations
for the three waves. The pass writes only where the surface wrote depth.
An alpha-tested surface or one with a custom detail program retains its
existing shader. A monitor with just an illumination map uses the
self-illuminated template.


## 3. Order of work

Eight steps, all built: import and read (`h1-map`), a whole-map v8 builder (30 retail maps rebuild byte-identical), a30 walkable, objects, AI, stubbed scripts, cutscenes and text per level policy, and the menus (confirmed in game). Step table with the evidence: [reference](notes/2026-12-05-campaign-reference.md#order-of-work).


### a10 character animation checks

Library tests: `cargo xtask test -p h1-assets`. Ignored disc tests need
`H1_ISO=disc/halo1.iso` (and `H2_DISC=disc/halo2.iso` for the second):

- `campaign_biped_slots_and_talk_frames` (`crates/games/h1-assets/src/models/tests/campaign_bipeds.rs`)
- `a10_dialogue_mouth_curves_reach_the_retail_resource_layout` (`crates/games/h1-assets/tests/sounds/real_disc.rs`)

### Script sound capacity

A scripted conversion installs every distinct source sound a script names; there is no authoring budget, and a missing or ambiguous sound is a conversion error. Evidence and counts: [reference](notes/2026-12-05-campaign-reference.md#script-sound-capacity).

## 4. More than one campaign

Built and confirmed in the game ([campaign-picker.md](../../h1-runtime/campaign-picker.md)).
The level lists in `mainmenu.map`'s globals (`+0x170` start levels, `+0x178`
level select) are keyed by campaign id with free slots, so lookup, start and
the next level work for any campaign id as data. Three things assume campaign 1
and are hooked: the level select's list, every writer of the selected
campaign, and the level record lookup by map id (map ids are unique across
campaigns). 

Profiles keep bare map ids, so other campaigns' progress lives in
`<data>/campaigns/progress.toml`. A campaign is
`<data>/campaigns/<key>/campaign.toml`; Halo 1's lists a10, a30, a50, b30,
b40, c10, c20, c40, d20, d40. The VFS serves a converted level's map from the
store as `maps\<map>.map`.

## 5. The sandbox setting

Open **Skulls → Sandbox**. **Review Mission** comes first, followed by
the same seven settings as multiplayer. Campaign saves its own choices.

| Row | What changes |
|---|---|
| All | Sets all six choices, clearing individual overrides. Shows Custom when they differ. |
| Gameplay | Movement, physics, damage and health rules |
| HUD | Display and alerts |
| Weapons | Weapons, equipment, grenades and first-person arms |
| Vehicles | Vehicle models and types |
| Player | The player model |
| AI Characters | The bodies used by the mission's squads |

Choose **Native** on **All**, then **Halo 2** on **AI Characters** to
play as the original player alongside Halo 2 Marines. Each row shows
its effective choice. Each mix opens a separate
[image](../asset-store.md#mixed-sandboxes).

For the full Halo 2 sandbox on a Halo 1 mission, choose **Halo 2** on **All**.
`content/core/sandboxes/halo2.sandbox.yaml` supplies the player, character,
vehicle and equipment roles. The mission retains its scripts and recordings.

An object with no row (a Pelican, a cutscene prop, the hunter's fuel rod
cannon) fills no role and stays the level's own. A role with no row, alias or
`none` is a build error naming the role and sandbox file; the Halo 1 object
is never placed instead. A named placement stays the level's own when `keep`
has `scripted`, so script references resolve.

On b30 the insertion Pelicans keep their original seats and flight physics.
A recording supplies throttle and facing each tick, so the same inputs
under a different movement model would take a different route. The vehicle
uses its definition's physics through playback and scripted hover, independently
of its passengers' sandbox ([physics.md](../physics.md#which-objects)).

The [passenger modes](../objects/models.md#animation-names) follow the
seat markers. The insertion script's `P-riderLF` selects the original
front left seat and the campaign player's `pelican_p_l05` pose.
The Marines' graphs have modes for all five rows on each side.
The rider's graph supplies the animations and the Pelican supplies
the seat transform.

The cryotube uses the `CT-driver` seat, converted to `c_turret_ap_d`.
The Halo 3 Chief supplies the `turret_g` animations for that seat.
The script and seat marker stay on the original vehicle.

For driving, the Halo 3 Chief's Sierra 117 graph lacks the Warthog
driver mode. A mixed campaign can take it from an installed version
of that same animation graph, such as the one exported with Valhalla.
The [seat lookup](../asset-store.md) keeps the Chief's own skeleton,
combat animations and Pelican poses.

**Kept Halo 1's in every sandbox:** cutscene casts (animated on Halo 1
skeletons, so they need retargeting first; they play on eight of ten levels,
see "Cutscenes"), and scenery, devices, sounds and text.

**Only a game run shows:** Halo 2 weapons and vehicles in Halo 1's encounters;
the Chief in cutscenes that move the player; Halo 1's health model on the
Chief; Halo 1's scripted drops carrying Halo 2 vehicles and AI. Health and
HUD follow the sandbox of the served image (`game_core::sandbox::record`,
[health.md](../../h1-runtime/health.md)).

Tests: `workspace::sandbox`, `level_sandbox`; parity cases
([parity.md](../../h1-runtime/parity.md)).

## 6. Health (the exception)

Halo 1 has a recharging shield over a health bar that doesn't regenerate;
health packs refill it. Halo 2 has shields only, with hidden regenerating
body health. For Halo 1's campaign the body health doesn't regenerate,
health packs (`eqip` with a health powerup) refill it, and the HUD draws a
meter under the shield meter.

The `h1-health` feature and `game::health::set_mode` select the model; game
start picks it from the loaded map's name (`health::model_for_map`). Debug
switch `H2_HEALTH_MODEL=halo1`. Details: [health.md](../../h1-runtime/health.md).

## 7. Multiplayer

Halo 1's multiplayer maps follow the same rules with a sandbox setting:
[multiplayer.md](../multiplayer/multiplayer.md).

## 9. Campaign scenarios from exported tags

See [campaign-levels.md](campaign-levels.md#9-campaign-scenarios-from-exported-tags).

## 10. Importing (**Built**: `cmd-h1`)

### Playing Halo 1

1. Put the Halo: Combat Evolved image beside the Halo 2 one as
   `disc/halo1.iso` (another name works if it is the only other Halo 1 image;
   `mappack.iso` is never taken).
2. `cargo h2 play disc/halo2.iso` (or `play --follow`, `run`, `serve`). The
   first start imports before the window opens ([asset-store.md](../asset-store.md),
   "Import CLI"); later starts skip sources already recorded under the
   current converters.
3. Sign in, **Campaign**, **Halo: Combat Evolved** (the picker's first row):
   a10 to d40, as far as the profile has got. Multiplayer maps are in the
   Custom Game and Xbox Live map lists ([multiplayer.md](../multiplayer/multiplayer.md),
   "Importing"). `--level a30` (or `H2_LEVEL`) starts a store level directly
   (`level_boot::store_request`).

`h2 package prepare` runs the `halo1` package's `convert` item, the same
import (`crates/apps/cmd-h1/src/h1_import_package.rs`;
[studio-redesign.md](../../../apps/studio/studio-redesign.md), "Conversions").
`--no-halo1` or `H2_HALO1=0` (`false`, `no`, `off`) skips it. A failure never
stops the game. With no Halo 1 disc (or a bare `default.xbe` as the game disc)
and nothing imported, the `halo1` package is off, and `packages.list` and
`h2 package prepare` say why.

By hand: `cargo h2 import halo1 [disc/halo1.iso] [--ce DIR] [--data DIR]
[--disc disc/halo2.iso] [--force] [--only LEVEL] [--dry-run]`; `h2 h1 store
status|errors` reads the result. `--data` defaults to `h2 play`'s data root
(`~/Library/Application Support/h2recomp/data`); `--disc` to `$H2_DISC`, else
`halo2.iso` beside the Halo 1 disc, else `disc/halo2.iso`. Exits non-zero when
a level is not listed.

### What it writes

| Output | Read by |
|---|---|
| assets, level scenarios, BSPs, lightmaps as tags under `<data>/tags/halo1/` | the build on open |
| `<data>/tags/halo1/levels/<stem>.toml` per level | the picker (`game_core::campaigns::installed`), the multiplayer list (`game_core::new_maps`), `--level` |
| `campaign.toml` (`content::campaign_list::HALO1`) | the picker |

The game opens a level by its scenario basename (`a30`, `bloodgulch`) as
`maps\<name>.map`; the vfs level backend builds the image for (level, sandbox).

### When it converts again

A level the store holds as the import would make it is left alone
([asset-store.md](../asset-store.md), "What makes a level unchanged");
`--force` converts all. **Bump the converters'
version in the commit that changes what they write** (`h1-convert`,
`h1-campaign`, `h1-objects`, `h1-assets`, or the map builder). `--follow`
builds each new commit, so the next F5 after such a merge imports again. A
failed level is named in `errors.txt` and each import tries it again; it is
listed only when an earlier import entered it.

Tests: `cmd-h1` `h1_import_tests` (switch; finding `halo1.iso` in any case or
by its XBE, never the game disc or `mappack.iso`) and `h1_import::import_tests`;
`game_core` `level_boot` (`--level a30` resolves to the campaign and map ids).

## 8. Open questions

| Question | Detail |
|---|---|
| Memory | How much room the selected tag closure leaves for AI zones and firing positions in a campaign image |
| Shader stems | which `stem` templates in the shared maps cover Halo 1's shader types |
| Pathfinding | generating pathfinding Halo 2's AI accepts |

## Playing a level through

`CAMPAIGN_SET=halo1 scripts/campaign-sweep` plays each converted level
with a Clanker brain on the player's seat that fights the level's AI and
walks the trigger volumes its scripts wait on (`campaign.route` into
`player.bot`), and reports waypoints reached, skips, deaths, map ticks
and gaps per level ([parity.md](../../h1-runtime/parity.md#campaign-sweep)).

## What's left

| Item | State | Where |
|---|---|---|
| a30 AI behaviour and script flow in play | converted and read back offline, not played | [campaign-levels.md](campaign-levels.md) "Needs a game run" |
| Model `soso` reflections (`+0x164`) | not converted | `h1_convert::shad` |
| Cutscene casts on Halo 2 characters | need animation retargeting | §5 |
| Race flags | multiplayer only: race checkpoints for Race | [race.md](../multiplayer/race.md) |
