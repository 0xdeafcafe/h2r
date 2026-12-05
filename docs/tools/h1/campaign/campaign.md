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
| 1 | Where Halo 1 and Halo 2 differ | **Halo 2** wins: physics, AI, damage, rendering, scripting, saves. Halo 1 data is converted to what Halo 2's code expects |
| 2 | Health | **Exception: Halo 1's** health bar and health packs (§6) |
| 3 | Characters, weapons, vehicles | **Halo 1's own, converted.** `game.sandbox` switches to Halo 2's (§5) |
| 4 | First walkable level | **a30**: open outdoor ground |
| 5 | When conversion happens | **Offline, at import**: `h2 import halo1` writes assets and a level entry per level into the tag store; the game builds the map when the level opens ([asset-store.md](../asset-store.md)) (§10) |

## 1. Pipeline

```
disc/halo1.iso ──xiso──▶ maps/*.map (cache v5, zlib)
                           │  h1map: read tags (Halo 1 layouts)
                           ▼
                   Halo 1 tag set (in memory)
                           │  h1convert / h1campaign: per group, Halo 1 → Halo 2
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
| `crates/tools/h1map` | Reads Halo 1 Xbox cache files: v5, 0x800-byte header, then a zlib stream. Tag index and the Halo 1 layouts the converter needs |
| map builder (`crates/formats/map`) | Writes a whole v8 cache from a tag set ([map-builder.md](../../../formats/map/map-builder.md), [maps.md](../../../formats/content/maps.md)) |
| `crates/tools/h1-assets` | `mode`/`antr` to `mode`/`jmad` ([models.md](../objects/models.md)); `bitm` to Halo 2 `bitm`, pixels copied ([bitmaps.md](../assets/bitmaps.md)) |
| `crates/tools/h1convert` | One tag group at a time ([multiplayer.md](../multiplayer/multiplayer.md)) |
| `crates/tools/h1campaign` | Puts them together for a campaign level ([campaign-levels.md](campaign-levels.md)) |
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

**Shaders.** No Halo 2 `shad` bytes are copied. Each Halo 1 type (and flags:
alpha-tested `senv`, additive `schi`/`sotr`) picks a stem in `shared.map`;
`h1convert::shad` fills its parameters from Halo 1's maps and tiling. The look is close, not exact.

| Halo 1 | Draws on | Rule |
|---|---|---|
| `smet` meter (plasma gauges, warthog speedometer) | a pass and stem of its own (`shad::program::meter`, [h1-shaders.md](../../../rewrites/native-render/h1-shaders.md#smet-meter)) | no retail stem |
| `senv` with detail maps | `tex_bump_detail_blend_detail` where the base has it (Coagulation, Beaver Creek, five campaign maps); else `tex_bump` with the primary detail | base alpha blends primary (0) and secondary (1) details, then micro detail, each a biased multiply |
| normal `senv` with reflection cube (`+0x324`) | `tex_bump_env` | cube map; perpendicular/parallel colours (`+0x2a8`, `+0x2b4`) times specular brightness (`+0x290`) as facing/grazing tints; brightnesses (`+0x2f4`, `+0x2f8`) as facing/grazing brightness. A blended `senv` keeps its blend, no reflection. Other specular colours are black |
| `swat` with ripple map | `water_pool` where the base has it (Delta Approach, Beaver Creek, Coagulation); else `one_alpha_env` | ripple map (`+0xc8`) as bump, tiled by `+0xc4`, scrolling at `+0xc0` along `+0xbc`; reflection map (`+0x9c`); retail's fresnel ramp. The four extra ripple layers (`+0x124`), base map and tints have no place on `water_pool` |
| `schi`/`scex`/`sotr` with no stage or only null maps | nothing | the structure drops its parts (`textures::drop_no_draw_meshes`); the report's texture notes name it (`sky_shaders::draws_nothing`) |
| `soso` with no map, reflection or change colour (spray and waterfall `invisible`) | white lit surface on `tex_bump` (`shad::textureless_layout`) | any other shader with no usable map is the error `unsupported shader definition (group ..)` (`shad::unsupported_definition` names what a `soso` holds) |

Proof: `h1convert/tests/shad_rebuild.rs`. Not converted: model `soso` reflections (`+0x164`).

## 3. Order of work

| Step | State | Where |
|---|---|---|
| 1 Import and read: recognise the disc (title ID `4D530004`), extract and decompress maps, list tags | Built | `crates/tools/h1map`, `h2 h1 info\|tags\|bitmap`, `h2 import halo1`; [map-format.md](../assets/map-format.md); multiplayer maps convert in tests ([multiplayer.md](../multiplayer/multiplayer.md)) |
| 2 Map builder: write a whole v8 map, proof by rebuilding a retail map tag by tag | Built; all 30 retail maps rebuild byte-identical, 18 also with every bitmap moved | `map::build`, `tags::rebuild` ([map-builder.md](../../../formats/map/map-builder.md)) |
| 3 a30 walkable: geometry, collision, lightmaps, sky, shaders, one spawn | Built; a30 ran headless | `h2 import halo1 --only a30` (all ten levels, every BSP each) |
| 4 Objects: weapons, equipment, vehicles, scenery, placed bipeds, the cyborg, machines, controls, light fixtures | Built | [tag-definitions.md](../../../formats/tags/tag-definitions.md) |
| 5 AI: characters, encounters to squads, generated pathfinding | Built | `h1campaign::ai`, `crates/formats/pathfind` |
| 6 Scripts | Built, stubbed | `h1campaign::scripts` with `Missing::Stub` |
| 7 Cutscenes, sound and dialogue, text and HUD, checkpoints | Built per level policy | [campaign-levels.md](campaign-levels.md) "Cutscenes" |
| 8 Menus: picker, level list, per-campaign progress | Built, confirmed in game | [campaign-picker.md](../../../extensions/h1-runtime/campaign-picker.md) |

### a10 character animation checks

Library tests: `cargo xtask test -p h1-assets`. Ignored disc tests need
`H1_ISO=disc/halo1.iso` (and `H2_DISC=disc/halo2.iso` for the second):

- `campaign_biped_slots_and_talk_frames` (`crates/tools/h1-assets/src/models/tests/campaign_bipeds.rs`)
- `a10_dialogue_mouth_curves_reach_the_retail_resource_layout` (`crates/tools/h1-assets/tests/sounds/real_disc.rs`)

### Script sound capacity

A scripted conversion installs every distinct source sound named by a sound
atom or script reference, including generated conversation and command-script
references. 
The converter grows the destination sound list for the actual
references; there is no authoring budget. The gestalt and map writers still
check their encoded index, tag memory and file size limits. A missing or
ambiguous sound is a conversion error naming the source map and sound. The
Halo 1 XBE passes the sound datum from the evaluated arguments at
`0xf2e4a..0xf2e53`; playback looks it up at `0x2b9e5..0x2b9f6`.

The ten campaign script reference tables hold 570 distinct map/sound pairs;
a10 is busiest with 175. The thirteen multiplayer scenarios have none.

## 4. More than one campaign

Built and confirmed in the game ([campaign-picker.md](../../../extensions/h1-runtime/campaign-picker.md)).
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

Set on the campaign's pregame page (the "Sandbox" row, `game_core::h1_options`)
or `--set game.sandbox=<id>`: `native` (default: Halo 1's own, converted),
`halo1`, or `halo2` (Halo 2's retail tags). The sandbox is a data table over
the store, not a second conversion: the build on open swaps the level's
placements, palettes, starting profiles, AI characters and the globals'
player unit through the table's rows ([asset-store.md](../asset-store.md),
"The sandbox table", "Build on load", "Settings"). The choice applies at the
level's next open; each (level, sandbox) pair has its own image.

`content/core/sandboxes/halo2.sandbox.yaml` swaps:

| Halo 1 | Halo 2 | Why |
|---|---|---|
| Assault rifle | SMG | both automatic ([multiplayer.md](../multiplayer/multiplayer.md)); a campaign has no variant to make it the battle rifle |
| Pistol | Magnum | same slot |
| Plasma pistol, plasma rifle, needler, sniper, rocket launcher, shotgun | same | |
| Fuel rod (`plasma_cannon`) | Fuel rod gun (`flak_cannon`) | |
| Flamethrower | Shotgun | close range; Halo 2 has none |
| Energy sword | Energy blade | |
| Grenades, overshield, active camo | Halo 2's | |
| Health pack, double speed, vision | `none` | no such item; health model is the sandbox's `health` field (§6) |
| Warthog, rocket warthog | Warthog | gauss warthog is a variant a placement doesn't name |
| Ghost, scorpion, banshee, wraith | same | |
| Shade (`c gun turret`) | `c_turret_ap` | |
| The cyborg | `masterchief` | `player.campaign` row; AI characters take the `characters` rows |

An object with no row (a Pelican, a cutscene prop, the hunter's fuel rod
cannon) fills no role and stays the level's own. A role with no row, alias or
`none` is a build error naming the role and sandbox file; the Halo 1 object
is never placed instead. A named placement stays the level's own when `keep`
has `scripted`, so script references resolve.

**Kept Halo 1's in every sandbox:** cutscene casts (animated on Halo 1
skeletons, so they need retargeting first; they play on eight of ten levels,
see "Cutscenes"), and scenery, devices, sounds and text.

**Only a game run shows:** Halo 2 weapons and vehicles in Halo 1's encounters;
the Chief in cutscenes that move the player; Halo 1's health model on the
Chief; Halo 1's scripted drops carrying Halo 2 vehicles and AI. Health and
HUD follow the sandbox of the served image (`game_core::sandbox::record`,
[health.md](../../../extensions/h1-runtime/health.md)).

Tests: `workspace::sandbox`, `level_sandbox`; parity cases
([parity.md](../../../extensions/h1-runtime/parity.md)).

## 6. Health (the exception)

Halo 1 has a recharging shield over a health bar that doesn't regenerate;
health packs refill it. Halo 2 has shields only, with hidden regenerating
body health. For Halo 1's campaign the body health doesn't regenerate,
health packs (`eqip` with a health powerup) refill it, and the HUD draws a
meter under the shield meter.

The `h1-health` feature and `game::health::set_mode` select the model; game
start picks it from the loaded map's name (`health::model_for_map`). Debug
switch `H2_HEALTH_MODEL=halo1`. Details: [health.md](../../../extensions/h1-runtime/health.md).

## 7. Multiplayer

Halo 1's multiplayer maps follow the same rules with a sandbox setting:
[multiplayer.md](../multiplayer/multiplayer.md).

## 9. The ten levels on a pinned base (**Built**, tests only)

See [campaign-levels.md](campaign-levels.md#9-the-ten-levels-on-a-pinned-base-built-tests-only).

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

A source whose SHA-256 is in the store's `sources.txt` under the current
converters' version is skipped; `--force` converts all. **Bump the converters'
version in the commit that changes what they write** (`h1convert`,
`h1campaign`, `h1objects`, `h1-assets`, or the map builder). `--follow`
builds each new commit, so the next F5 after such a merge imports again. A
failed level is not listed and is named in `errors.txt`; a converter-bug
failure stays until the converter changes.

Tests: `cmd-h1` `h1_import_tests` (switch; finding `halo1.iso` in any case or
by its XBE, never the game disc or `mappack.iso`) and `h1_store_import_tests`;
`game_core` `level_boot` (`--level a30` resolves to the campaign and map ids).

## 8. Open questions

| Question | Detail |
|---|---|
| Memory | all ten levels fit `0xc24000` on 05a with every BSP and Halo 1 textures; b40 fits exactly, so more b40 content needs a bigger hole (free the base's unreached tags) or less. Its zones (`scnr+0x168`, `0xce898` bytes, mostly firing positions) are the scenario's largest field |
| Shader stems | which `stem` templates in the shared maps cover Halo 1's shader types |
| Pathfinding | generating pathfinding Halo 2's AI accepts |

## What's left

| Item | State | Where |
|---|---|---|
| a30 AI behaviour and script flow in play | converted and read back offline, not played | [campaign-levels.md](campaign-levels.md) "Needs a game run" |
| Model `soso` reflections (`+0x164`) | not converted | `h1convert::shad` |
| Cutscene casts on Halo 2 characters | need animation retargeting | §5 |
| Scorpion/Ghost draw partly depends on view angle | being fixed (2026-12-05 Blood Gulch play test) | [objects/](../objects/) |
| Ghost seat has no entry marker: entry is the vehicle origin with H2's 60 degree / 1.25 m limits (Halo 1 boards from the side) | open | [multiplayer-vehicles.md](../multiplayer/multiplayer-vehicles.md) |
| Island solve "LIFO block does not fit" | open gap in sim-havok | `crates/rewrites/sim-havok` |
| Weapons lie detached in the world while their unit is seated | open | [multiplayer-vehicles.md](../multiplayer/multiplayer-vehicles.md) |
| Race flags | not planned (no Halo 2 race type) | |
