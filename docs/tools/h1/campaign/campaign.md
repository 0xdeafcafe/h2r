# Campaigns: Halo 1 in the Halo 2 engine (design)

Status: **Partly built.** All ten levels convert into the tag store
as Halo 2 levels, built on open, with their structure (every BSP, and Halo 1's BSP switch volumes),
sky, player starts, the cyborg as the player, objects with scenery and
placed bipeds, AI (characters from the sandbox table), scripts and script sounds, proven offline (§9). a30 has run headless
in the game (no input, so AI and play are unproven); no level is verified
by play.

The goal: more than one campaign in the game, starting with Halo 1's
(Halo: Combat Evolved, Xbox). The Halo 1 levels run **in the Halo 2
engine**. We don't port Halo 1 engine code, and we don't recompile Halo 1's
XBE.

Like every import in this project, this uses the user's own disc
(`disc/halo1.iso`), and no game data goes in the repo. Tests use synthetic
bytes, or read the disc at run time in `#[ignore]` tests.

## Decisions

| # | Decision | Chosen |
|---|---|---|
| 1 | Where Halo 1 and Halo 2 differ, which engine wins | **Halo 2**, for physics, AI, damage, rendering, scripting, saves. Halo 1 data is converted to what Halo 2's code expects |
| 2 | Health | **Exception: keep Halo 1's** health bar and health packs. This needs a health system added to the Halo 2 engine (§6) |
| 3 | Characters, weapons, vehicles | **Halo 1's own, converted**, by default. The `game.sandbox` setting switches to **Halo 2's** instead (§5) |
| 4 | First walkable level | **a30** (Halo): open outdoor ground, the easiest first proof |
| 5 | When conversion happens | **Offline, at import**: `h2 import halo1` writes the assets and a level entry per level into the tag store, and the game builds the map when the level opens ([asset-store.md](../asset-store.md)). `h2 play` runs the import by itself when `halo1.iso` is next to the Halo 2 disc (§10) |

## 1. Pipeline

```
disc/halo1.iso ──xiso──▶ maps/*.map (cache v5, zlib)
                           │  h1map: read tags (Halo 1 layouts)
                           ▼
                   Halo 1 tag set (in memory)
                           │  convert: per tag group, Halo 1 → Halo 2
                           ▼
                   Halo 2 tag set (+ references into shared.map /
                           │        single_player_shared.map)
                           │  map builder: write a whole v8 cache file
                           ▼
              store level entry (tags/halo1/levels/<stem>.toml)
                           │  vfs level backend: build on open
                           ▼
                    v8 map for (level, sandbox)  ──▶ Halo 2 engine
```

Pieces:

- **`crates/tools/h1map`** reads Halo 1 Xbox cache files: version 5, a 0x800-byte
  header, then a zlib stream holding the rest of the file. It knows the tag
  index and the Halo 1 tag layouts the converter needs.
- **The map builder** (in `crates/formats/map`) writes a complete v8 cache file from
  a tag set: header, tag index, string IDs, metadata, raw resources and BSP
  slots. `MapEditor` patches an existing map; the builder writes one from
  nothing ([map-builder.md](../../../formats/map/map-builder.md),
  [maps.md](../../../formats/content/maps.md)).
- **`crates/tools/h1-assets`** (Built) converts Halo 1 `mode` and `antr` tags to
  Halo 2 `mode` and `jmad` block trees for the builder
  ([models.md](../objects/models.md)).
- **`crates/tools/h1-assets`** (Built) decodes Halo 1 `bitm` images to RGBA8
  with Halo 2's texture decoder and converts them to Halo 2 `bitm` block
  trees, pixels copied as they are ([bitmaps.md](../assets/bitmaps.md)).
- **The converter** (`crates/tools/h1convert`) works one tag group at a time, in
  the order of §3: collision, structure BSP, placements, MOPP
  (`h2 import halo1`), see [multiplayer.md](../multiplayer/multiplayer.md).
  **`crates/tools/h1campaign`** puts it and the other Halo 1 crates together for
  a campaign level (§9).
- **The import command**, `h2 import halo1 [disc/halo1.iso]`, converts
  every campaign level and every multiplayer map into the tag store, with
  the campaign's level list (§4, §10). `h2 play`, `run`, `serve` and
  `play --follow` run it before booting when `halo1.iso` is beside the
  Halo 2 disc.

## 2. What each Halo 1 tag becomes

| Halo 1 | Halo 2 | Notes |
|---|---|---|
| `scnr` scenario | `scnr` | placements, spawn points, trigger volumes, cutscene flags and cameras |
| `sbsp` structure BSP | `sbsp` + `ltmp` | collision BSP is close to Halo 2's shape. Render geometry becomes cluster sections. Halo 1 lightmap pages become Halo 2 lightmap bitmaps |
| pathfinding | `sbsp` pathfinding data | Halo 1 maps don't contain the sectors, links and refs that Halo 2's AI needs, so we generate them from the collision BSP |
| `shdr` family (`senv`, `soso`, `schi`, `scex`, `swat`, `sgla`, `smet`, `spla`) | `shad` written from its definition on a retail `stem` | each Halo 1 shader type (and flags: alpha-tested `senv`, additive `schi`/`sotr`) picks a stem in `shared.map` (sky layers: the sky stems where the base has them) and `h1convert::shad` fills its parameters from Halo 1's maps and tiling; no Halo 2 `shad` bytes are copied. A meter (`smet`: the plasma rifle's and pistol's heat gauges, the warthog's speedometer) has no retail stem: it draws on a pass and stem of its own written from Halo 1's draw (`shad::program::meter`, [h1-shaders.md](../../../rewrites/native-render/h1-shaders.md#smet-meter)). An `senv` with detail maps draws on `tex_bump_detail_blend_detail` where the base has it (Coagulation, Beaver Creek, five campaign maps): the base alpha blends the primary (alpha 0) and secondary (alpha 1) details, then the micro detail, each a biased multiply, as Halo 1 does; elsewhere `tex_bump` with the primary detail. A normal (unblended) `senv` with a reflection cube map (`+0x324`) and a reflection brightness draws on `tex_bump_env`: Halo 1's cube map, its perpendicular and parallel colours (`+0x2a8`, `+0x2b4`) times the specular brightness (`+0x290`) as the facing and grazing tints, and the perpendicular and parallel brightnesses (`+0x2f4`, `+0x2f8`) as the facing and grazing brightness (`env_reflection_is_halo1s_rule`); a blended one keeps its blend without the reflection. Other specular colours are black (a Halo 1 base alpha is a blend or cut-out mask). Proof: `h1convert/tests/shad_rebuild.rs` (`detail_blend_is_halo1s_rule` runs the stem's colour pass on the CPU against Halo 1's rule). Water (`swat`) with a ripple map draws on `water_pool` where the base has it (Delta Approach, Beaver Creek, Coagulation): Halo 1's ripple map (`+0xc8`) as the bump, tiled by the ripple scale (`+0xc4`) and scrolling at the ripple velocity (`+0xc0`) along the ripple angle (`+0xbc`), and its reflection map (`+0x9c`), both offset by the ripple over the scene behind the water and weighed by retail's fresnel ramp (`a_swat_draws_on_water_pool_its_ripple_scrolling_along_the_ripple_angle`); elsewhere `one_alpha_env` with its base map. Halo 1's four extra ripple layers (`+0x124`), base map and tints have no place on `water_pool`. A `schi`, `scex` or `sotr` with no stage, or only null maps, draws nothing in Halo 1: the structure drops its parts (`textures::drop_no_draw_meshes`), its collision material keeps no shader, and the report's texture notes name it (`sky_shaders::draws_nothing`); a shader with maps that fail to read stays an error. A `soso` with no map, no reflection and no change colour (the spray and waterfall emitters' `invisible`) draws the white lit surface on `tex_bump` (`shad::textureless_layout`), as a map-less `senv` does; its group is not read off the disc yet (the role audit names the waterfall emitter's as `soso invisible`), and any other shader with no usable map is the named error `unsupported shader definition (group ..)`; for a `soso` with no base map the error names what it holds (`shad::unsupported_definition`: a change colour source with no map to tint, as a10's `obj-light lock` has; only a multipurpose map, as `obj-shield charge` has). Not converted yet: model (`soso`) reflections (`soso +0x164`). The look will be close, not exact |
| `bitm` | `bitm` | the same Xbox formats and layouts: pixels copy unchanged (**Built**, [bitmaps.md](../assets/bitmaps.md)) |
| `mod2` + `coll` + `phys` | `mode` + `coll` + `phmo` under an `hlmt` | physics uses Halo 2's (decision 1) |
| `antr` | `jmad` | animation codecs differ: decode, then re-encode |
| `bipd`, `vehi`, `weap`, `eqip`, `scen`, `mach`, `ctrl` | the same groups | field-by-field. Halo 1 tuning values carry over where Halo 2 has the field |
| `actr` + `actv` | `char` | |
| encounters, squads, firing positions, command lists | squads, zones, firing positions, orders | |
| scripts | Halo 2 scripts | decompile Halo 1's syntax nodes, rename the functions that differ, compile to Halo 2 nodes with `crates/formats/hs`. Builtins Halo 2 lacks go in the Rust HS VM ([hs_vm.md](../../../formats/hs/hs_vm.md)). `crates/tools/h1campaign`, [scripts.md](scripts.md) |
| `snd!` | `snd!` + `ugh!` | both Xbox ADPCM |
| `ustr`, `hmt ` | string IDs, `unic` | |
| recorded animations | recorded animations | versions differ |

## 3. Order of work

Each step is proven with tests; the user plays the result.

1. **Import and read.** Recognise the Halo 1 disc (title ID `4D530004`),
   pull out its maps, decompress them, list their tags.
   **Built:** `crates/tools/h1map`, `h2 h1 info|tags|bitmap`,
   `h2 import halo1`; format in
   [map-format.md](../assets/map-format.md). The disc's multiplayer maps
   are read and converted in tests ([multiplayer.md](../multiplayer/multiplayer.md)).
2. **Map builder.** Write a whole v8 map. Proof: read a retail Halo 2 map
   into a tag set, build it again, and check the result reads the same, tag
   by tag. **Built:** `map::build` and `tags::rebuild`
   ([map-builder.md](../../../formats/map/map-builder.md)). All 30 retail maps
   rebuild byte-identical; 18 also pass with every bitmap moved. A map made from scratch has open questions: the
   index tail, zeroed header fields, salts.
3. **a30 walkable.** Geometry, collision, lightmaps, sky, shaders, one
   player spawn. You walk around a30 in Halo 2's engine with Halo 2's
   physics. Halo 2's assets stand in for anything not converted yet.
   **Built** (§9): `h2 import halo1 --only a30` (and the other nine levels,
   every BSP each); a30 has run headless in the game.
4. **Objects.** Scenery, machines and doors, weapons, vehicles, equipment.
   **Built for weapons, equipment, vehicles, scenery, placed bipeds,
   the cyborg as the player, and machines, controls and light fixtures**
   (§9; devices from the `mach` and `ctrl`
   definitions, [tag-definitions.md](../../../formats/tags/tag-definitions.md)).
5. **AI.** Characters, encounters to squads, generated pathfinding.
   **Built** (§9): `h1campaign::ai` on retail Halo 2 characters, pathfinding from
   `crates/formats/pathfind` in every converted BSP.
6. **Scripts.** **Built, stubbed** (§9): `h1campaign::scripts` with
   `Missing::Stub`, hooks resolved to the placed names, trigger volumes,
   squads and the sounds the scripts name.
7. **Cutscenes, sound and dialogue, text and HUD, checkpoints.**
   The converter rebuilds cutscene graphs and recordings. Per-level
   policy selects the cinematics and a10 tutorial path (§9, Cutscenes).
8. **Menus.** The campaign picker and its level list (§4), and progress
   saved per campaign. **Built** ([campaign-picker.md](../../../extensions/h1-runtime/campaign-picker.md)),
   confirmed in the game.

### a10 character animation integration checks

The disc checks assume the checkout has the two ISOs in `disc/` and read
the original maps and the converted tags offline. The library tests run
with `cargo xtask test -p h1-assets`. The ignored disc tests, with
`H1_ISO=disc/halo1.iso` set (and `H2_DISC=disc/halo2.iso` for the second):

- `campaign_biped_slots_and_talk_frames`
  (`crates/tools/h1-assets/src/models/tests/campaign_bipeds.rs`);
- `a10_dialogue_mouth_curves_reach_the_retail_resource_layout`
  (`crates/tools/h1-assets/tests/sounds/real_disc.rs`).

### Script sound capacity

**Built.** A scripted conversion installs every distinct source sound named
by a sound atom or a script reference, including generated conversation and
command-script references. The Halo 1 XBE passes the sound datum from the evaluated arguments at
`0xf2e4a..0xf2e53`; playback looks up that datum at `0x2b9e5..0x2b9f6`.
There is no authoring budget in that path. The converter grows the destination
sound list for the actual references. Its gestalt and map writers still check
their encoded index, tag memory and file size limits. A missing or ambiguous
sound is a conversion error naming the source map and sound.

The retail disc has 570 distinct map/sound pairs in the ten campaign script
reference tables, including every authored sound atom. The busiest level is a10
with 175. The thirteen multiplayer scenarios have no authored script sounds.
`both_sandboxes_rebuild_every_retail_map` checks the serialized reference tables
and the datums of the compiled sound atoms.

### Open work

Every group in §2 has a converter. What is unproven without a game run is
listed under "Needs a game run" in §9 and below, and a30's AI behaviour and
script flow (cutscenes, titles, checkpoints, start-up encounters) are
converted and read back offline, not played. Not planned: race flags
(Halo 2 has no race game type).

## 4. More than one campaign

**Built, confirmed in the game:** [campaign-picker.md](../../../extensions/h1-runtime/campaign-picker.md).
In short: the level lists in `mainmenu.map`'s globals (`+0x170` start
levels, `+0x178` the level select's campaigns and levels) are keyed by
campaign id and have free slots, and looking a level up, starting it and
finding the next one work for any campaign id as data. Three things
assume campaign 1 and are hooked: the level select's list is built for
campaign 1, every writer of the menu's selected campaign writes 1, and the
level select finds a level's record by map id alone (so map ids are
unique across campaigns). Profiles keep progress as bare map ids, so other
campaigns' progress is kept in `<data>/campaigns/progress.toml`. A
campaign is `<data>/campaigns/<key>/campaign.toml`; Halo 1's lists a10,
a30, a50, b30, b40, c10, c20, c40, d20 and d40. A picker screen comes
before the main menu's level select. The VFS serves a converted level's
map from the tag store as `maps\<map>.map`.

## 5. The sandbox setting

Chosen per game on the campaign's pregame page (the "Sandbox" row,
`game_core::h1_options`) or with `--set game.sandbox=<id>`: `native`
(default: Halo 1's own characters, weapons and vehicles, converted),
`halo1` or `halo2` (Halo 2's retail tags). The sandbox is a data table
over the store, not a second conversion of the level: the build on open
swaps the level's placements, palettes, starting profiles, AI characters
and the globals' player unit through the table's rows
([asset-store.md](../asset-store.md), "The sandbox table", "Build on load",
"Settings"). The choice applies at the level's next open; each (level,
sandbox) pair has its own image.

With `halo2`, the swaps are the rows of `content/core/sandboxes/halo2.sandbox.yaml`:

| Halo 1 | Halo 2 | Why |
|---|---|---|
| Assault rifle | SMG | The user's multiplayer rule ([multiplayer.md](../multiplayer/multiplayer.md)): both automatic; a campaign has no game variant to make it the battle rifle |
| Pistol | Magnum | Same slot, the user's multiplayer choice |
| Plasma pistol, plasma rifle, needler, sniper rifle, rocket launcher, shotgun | The same | |
| Fuel rod (`plasma_cannon`) | Fuel rod gun (`flak_cannon`) | Halo 2's campaign has one |
| Flamethrower | Shotgun | Close range; Halo 2 has none |
| Energy sword | Energy blade | |
| Frag and plasma grenades | Halo 2's | |
| Overshield, active camouflage | Halo 2's | |
| Health pack, double speed, vision | Dropped (`none`) | Halo 2 has no such item; the level's health model is the sandbox's `health` field (§6) |
| Warthog, rocket warthog | Warthog | The gauss warthog is a model variant a campaign placement does not name |
| Ghost, scorpion, banshee, wraith | The same | |
| Shade (`c gun turret`) | Covenant turret (`c_turret_ap`) | |
| The cyborg (the player) | Master Chief (`masterchief`) | The `player.campaign` row; the AI's characters take the `characters` rows |

A Halo 1 object with no row in the table (a Pelican, a cutscene prop, the
hunter's fuel rod cannon) fills no role and stays the level's own. A role
the target sandbox has no row, alias or `none` for is a build error naming
the role and the sandbox file; the Halo 1 object is never placed in its
stead. A placement with a name stays the level's own when the table's
`keep` has `scripted`, so the scripts' object references still resolve.

**Kept Halo 1's in every sandbox:**

- **Cutscene casts.** Halo 1's cutscenes are animated on Halo 1's
  skeletons, so they need retargeting to take Halo 2's characters; until
  that exists, cutscenes keep Halo 1's characters. They play on eight of
  the ten levels (§9, Cutscenes).
- **Scenery, devices, sounds, text**: the level.

**Only a game run shows:** Halo 2 weapons and vehicles in Halo 1's
encounters; the Chief in Halo 1's cutscenes that move the player (a
script may animate `(player0)`); Halo 1's health model and meter on
Halo 2's Chief; Halo 1's scripted drops with Halo 1 pelicans and
dropships carrying Halo 2 vehicles and AI. Health and the HUD follow the
sandbox of the image the level was served from
(`game_core::sandbox::record`, [health.md](../../../extensions/h1-runtime/health.md)).

Tests: `workspace::sandbox` and `level_sandbox` (the table, resolution,
swaps); parity cases ([parity.md](../../../extensions/h1-runtime/parity.md)).

## 6. Health (the exception)

Halo 1: a shield that recharges, over a health bar that doesn't; health
packs refill it. Halo 2: shields only, and the hidden body health
regenerates. For the Halo 1 campaign:

- the player's body health doesn't regenerate;
- health packs (Halo 1 `eqip` with a health powerup) refill it on pickup;
- the HUD draws a health meter under the shield meter.

**Built:** the `h1-health` feature and its switch,
`game::health::set_mode`. The game start picks the model from the loaded
map's name (`health::model_for_map`), so Halo 1's campaign levels get
Halo 1's. Where Halo 2 regenerates the body, how its own health powerup
(`eqip` type 5) refills it, the HUD's body input, what the converter must
write, and the debug switch `H2_HEALTH_MODEL=halo1`: [health.md](../../../extensions/h1-runtime/health.md).

## 7. Multiplayer

Halo 1's multiplayer maps follow the same rules, with a sandbox setting:
[multiplayer.md](../multiplayer/multiplayer.md).

## 9. The ten levels on a pinned base (**Built**, tests only)

Moved to [Halo 1 campaign: the ten levels](campaign-levels.md#9-the-ten-levels-on-a-pinned-base-built-tests-only).

## 10. Importing (**Built**: `cmd-h1`)

### Playing Halo 1 (the user's steps)

1. Put your Halo: Combat Evolved disc image next to the Halo 2 one, named
   `halo1.iso`: `disc/halo1.iso` beside `disc/halo2.iso` (another name
   works if it is the only other Halo 1 image there; `mappack.iso` is never
   taken for it).
2. `cargo h2 play disc/halo2.iso` (or `play --follow`, `run`, `serve`).
   The first start imports the disc into the tag store before the window
   opens ([asset-store.md](../asset-store.md), "Import CLI"). Later starts
   skip every source the store has recorded under the current converters.
3. Sign in, **Campaign**, then **Halo: Combat Evolved**, the picker's first row (Halo 2 is second):
   the ten levels, a10 to d40, as far as the profile has got. Halo 1's
   multiplayer maps are in the multiplayer map list (Custom Game, Xbox
   Live) under their own names ([multiplayer.md](../multiplayer/multiplayer.md),
   "Importing"). `--level a30` starts a store level directly.

`h2 package prepare` runs the `halo1` package's `convert` item, which is
the same store import (`crates/apps/cmd-h1/src/h1_import_package.rs`;
[studio-redesign.md](../../../apps/studio/studio-redesign.md),
"Conversions"). `--no-halo1` or `H2_HALO1=0` (also `false`, `no`, `off`)
skips it. A failure never stops the game: the import prints it and boot
goes on. With no Halo 1 disc, or a bare `default.xbe` as the game disc,
and nothing imported before, the `halo1` package is off, and
`packages.list` and `h2 package prepare` say why.

By hand: `cargo h2 import halo1 [disc/halo1.iso] [--ce DIR] [--data DIR]
[--disc disc/halo2.iso] [--force] [--only LEVEL] [--dry-run]`; `h2 h1 store
status|errors` reads what it wrote. `--data` defaults to the data root
`h2 play` uses (`~/Library/Application Support/h2recomp/data`); `--disc`
(the Halo 2 disc, for the bases) to `$H2_DISC`, else `halo2.iso` beside the
Halo 1 disc, else `disc/halo2.iso`. It exits non-zero when a level is not
listed.

### What it writes

| Output | Read by |
|---|---|
| Halo 1 assets and level scenarios, BSPs and lightmaps as tags under `<data>/tags/halo1/` | the build on open |
| a level entry per level, `<data>/tags/halo1/levels/<stem>.toml` | the campaign picker and lists (`game_core::campaigns::installed`), the multiplayer list (`game_core::new_maps`), `--level` (`level_boot::store_request`) |
| `campaign.toml` (`content::campaign_list::HALO1`) | the picker |

The game opens a level by its scenario's basename (`a30`, `bloodgulch`),
as `maps\<name>.map`; the vfs level backend builds the image for (level,
sandbox) on open.

### When it converts again

A source whose SHA-256 is in the store's `sources.txt` under the current
converters' version is skipped; `--force` converts all. **Bump the
converters' version in the commit that changes what the Halo 1 converters
write** (`h1convert`, `h1campaign`, `h1objects`, `h1-assets`, or the map
builder under them). `--follow` builds each new commit's `h2 play`, so
after such a merge the next F5 imports again with the new code. A level
that fails is not listed and is named in `errors.txt`; a failure from a
converter bug stays until the converter changes.

**Tests.** `cmd-h1` `h1_import_tests` (the automatic import's switch and
finding `halo1.iso`: any case, or a Halo 1 image by its XBE, and never the
game disc or `mappack.iso`; no Halo 1 disc writes nothing) and
`h1_store_import_tests`. `game_core` `level_boot` tests: `--level a30`
resolves a store level to the campaign and map ids the lists give it.

**`--level`.** `h2 play --level` and `H2_LEVEL` take a stem or map name
(`level_boot::store_request`); `h2 play` imports before it resolves the
level.

## 8. Open questions

- Memory: all ten levels fit `0xc24000` on 05a with every BSP and Halo
  1's textures (§9); b40 fits exactly, with nothing to spare, so more b40 content needs a bigger hole (freeing
  the base's unreached tags) or less. Its zones (`scnr+0x168`,
  `0xce898` bytes, mostly firing positions) are the scenario's largest
  field.
- Which `stem` templates in the shared maps cover Halo 1's shader types.
- Generating pathfinding that Halo 2's AI accepts.
