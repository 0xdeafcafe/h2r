# Halo 3 multiplayer and campaign in the tag store

Status: Partly built. The default import selects all 11 multiplayer maps and the 11 campaign levels: nine missions and [two that hold only a film](campaign.md#the-two-film-levels). [Campaign progression](campaign.md) is experimental. Guardian imports, enters and plays under the `halo1` and `halo2` sandboxes (spawns, Slayer, items, HUD, instance floors, portals, sky, halogram, static props). Its materials are mostly placeholders and its ambient sound is not yet heard. "What's left" lists the rest.
Code: `crates/games/h3-map` (reader, typed tags), `crates/games/h3-convert` (BSP, lighting, scenario, objects, materials), `crates/games/h3-assets` (bitmaps, sounds), `crates/formats/xma` (XMA2 decoder), `crates/games/h3-import/src/h3_store_import.rs` and `h3_store_level.rs` (`h2 import halo3`), `crates/apps/cmd-h1/src/h3_import_package.rs` (the `halo3` converter of `h2 package prepare`).
Switch: `H2_HALO3=0` and `--no-halo3` ([switches.md](../../runtime/switches.md)). The level takes the `game.sandbox` setting like a Halo 1 level ([asset-store.md](../h1/asset-store.md)).

A Halo 3 (Xbox 360) map, read from the owner's `halo3.iso`, has its visible assets imported once into the tag store under `halo3\`, beside Halo 2's and Halo 1's. The level then builds on load like a Halo 1 level: Halo 3's materials ported natively, Halo 3's SH lighting through Halo 2's renderer, Halo 2 fog, a Halo 1 or Halo 2 sandbox. The Halo 3 executable is not recompiled or decompiled; it is the spec for the native ports, read in Ghidra ([Halo 3 executable](../../apps/cli/zword.md#halo-3-executable), "Halo 3 executable").

This page is the hub: the pipeline, the slices and what is left. Each fact has one owner page; this page links to it. Evidence and measurements sit in `notes/2026-12-05-<page>-evidence.md` beside each design page ([notes](notes/)).

## Campaign characters

Guardian supplies the multiplayer Elite. A run converting any level looks
up the biped paths in `h3_convert::characters::AI_UNITS` across the disc's
campaign tag indices. A complete source takes priority.

On the retail disc
one pass through `020_base` supplies all seven roles. Split sources contribute
only missing roles. Each set supplies its bitmaps, sounds, material indices
and model shaders. Only explicitly requested levels get a scenario, BSP or
menu entry.

The crewman's damage record names
`soft_tough_armor_hum_kevlar`, absent from its source material list.
`h3_convert::materials::index` uses the Halo 2 human armour entry when
there is no exact match.

`h3_import::h3_store_level::ai_characters` writes each converted unit over
the corresponding Halo 2 biped template. Its model and animation graph
must agree on the skeleton. The [AI Characters setting](../h1/asset-store.md#settings)
selects these bodies without replacing the mission’s squads.

Campaign texture packs include the render methods of the scenario’s
creature tags. A squad can spawn a creature through its character tag
without an object placement or flock. Multiplayer packs include only the
creatures used by placements and flocks.

## Pipeline

```mermaid
flowchart LR
  iso[halo3.iso] --> xdvdfs[XDVDFS at the XGD2 partition]
  xdvdfs --> map[each playable map.map + shared.map + mainmenu.map]
  xdvdfs --> menu[maps/info/*.mapinfo + maps/images/m_*.blf: name, description, picture]
  menu --> level
  map --> h3-map[h3-map: header, sections, tag index, zone/play pages]
  h3-map --> conv[h3-convert: BSP, scenario, objects, lighting, materials]
  h3-map --> assets[h3-assets: bitmaps, sounds]
  assets <--> xma[xma: XMA2 to PCM]
  conv --> store[tag store: halo3\ keys]
  assets --> store
  conv --> side[side files: lightmap bundle, texture pack]
  store --> level[level entry: halo3/levels/map.toml]
  side --> build
  level --> build[build on load, per sandbox]
  build --> game[game: Halo 2 renderer and sim]
  xex[default.xex in Ghidra] -.spec.-> conv
```

## Owner's picks

| Pick | Choice |
|---|---|
| First map | Guardian: indoor, four material families, no water |
| Materials | Hand-ported to Rust + WGSL, one family at a time, like Halo 1's nine families |
| Material passes | Halo 3's albedo and lighting passes fused into one forward WGSL pass per material; same maths, Halo 2's frame ([materials.md](materials.md)) |
| Static lighting | Halo 3's SH goes into Halo 2's lightmap bundle; one WGSL arm reads both Halo 2 and Halo 3 bakes ([lighting.md](lighting.md), [gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md)) |
| Fog | Halo 2's where the level's content authors it, else Halo 3's own atmosphere per material ([scenario.md](scenario.md), [materials.md](materials.md) "The atmosphere") |
| HDR | Halo 3 surfaces apply Halo 3's exposure and final_composite's tone curve, then write into Halo 2's LDR frame ([materials.md](materials.md) "To the screen"; no bloom). An HDR frame with tone mapping for Halo 2 maps is a later debug-menu row ([debug-menu.md](../../extensions/debug-menu/debug-menu.md)), off by default |
| Sound | Our own XMA2 decoder in Rust, no external tool ([xma.md](../../formats/xma/xma.md)) |
| Milestone 1 | Guardian playable under the Halo 1 and Halo 2 sandboxes, with its ambient sound |

## Slices

| # | Slice | Status | Owner page | Proof |
|---|---|---|---|---|
| 0 | `default.xex` in Ghidra (XEXLoaderWV), functions exported | built | [Halo 3 executable](../../apps/cli/zword.md#halo-3-executable) | Function count; render entry points named |
| 1 | `h3-map`: partition, header, sections, tag index, names, zone/play pages, shared maps | built | [map-format.md](map-format.md) | Every Guardian page inflates to its recorded size |
| 2 | Typed tag definitions (30 groups) | built | [tags.md](tags.md) | Byte-identical round trip per tag |
| 3 | Bitmaps: untile, convert to `bitm` | partial: arrays left out (read by the lightmap bundle and the water pack), volumes refused | [bitmaps.md](bitmaps.md) | Studio render of Guardian's bitmaps |
| 4 | Geometry and collision into `sbsp`, MOPP regenerated | built | [geometry.md](geometry.md) | Walk the BSP headless |
| 5 | SH into the lightmap bundle | partial: per-pixel and per-vertex built, probes not read | [lighting.md](lighting.md) | Studio render against a Halo 3 capture |
| 6 | Playable Guardian: level entry, discovery, spawns, flags, items, fog | built; plays under both sandboxes | [scenario.md](scenario.md) | A round in each sandbox: spawn, pick up, score, respawn |
| 7 | Instance physics: BSP-physics rows, collision materials, flagged surfaces | built; a player stands on instance floors in game | [geometry.md](geometry.md) | A biped walks, a rigid body lands on an instance-only floor |
| 8 | Sky, scenery, devices, crates; decals | partial: static or visible-only; decals projected onto the structure ([decals.md](decals.md)) | [objects.md](objects.md) | Skyline under Halo 2 fog, a lift ride, a decal |
| 8 (plants) | Decorators: grass, ferns, vines, rubble | built, not yet imported: near sets in Halo 2's decorator cache, far and wall sets in the structure's geometry | [plants.md](plants.md) | Grass and vines seen on a jungle level and Guardian |
| 9 | Ambient sound: palette loops through `snd!`, `ugh!`, pages; per cluster; sound scenery | partial: converted, placed and named per cluster, not heard | [sound.md](sound.md) | Heard in game: loop seam, indoor change |
| 10 | Correctness: bounded spans, interleaved bitmaps, mip tails, per-vertex SH, blended `rmsh` parts | partial: rigid vertices decode unsigned, spans bounded, per-vertex SH decoded, interleaved 2D pairs read | [bitmaps.md](bitmaps.md), [lighting.md](lighting.md), [geometry.md](geometry.md) | Out-of-span reads fail; faces and mips match retail |
| 11 | Material families: `shader`, `terrain`, `decal`, `halogram` | partial: `rmsh` standard and `rmtr` terrain drawn, textured and lit; glass and the `rmhg` halogram blended in the sorted transparent pass; `rmd ` diffuse decals drawn; rest placeholder | [materials.md](materials.md) | Matched-exposure renders against retail |
| 12 | Performance baseline (laptop, `h2 lab`): triangles, draws, CPU and GPU time | not started | this page | Numbers in `notes/` |
| 13 | Halo 3 sandbox: weapons, equipment, vehicles, bipeds, `jmad` | partial: weapons, grenades and powerups convert with their tuning and Halo 3's effects and sounds; skinned models and `jmad` graphs convert; the Spartan and the multiplayer Elite (`bipd` over Halo 2's player of their kind, `hlmt`, `coll`, ragdoll `phmo`, models, graphs) are stored and the `halo3` sandbox's player rows name them; the vehicles and turrets but the Hornet and Chopper convert over Halo 2's of their kind with Halo 3's guns; the audit of every multiplayer map's sandbox is [sandbox-audit.md](sandbox-audit.md) | [weapons.md](weapons.md) (with the weapons' pickup glyphs), [animation.md](animation.md), [vehicles.md](vehicles.md), [sandbox-audit.md](sandbox-audit.md) | A round under the `halo3` sandbox: pick up, fire, throw, drive |
| 13 (HUD) | Halo 3 HUD: `chdt`, `chgd`, the shield and weapon panels as Halo 2 `nhdt` | read, laid out as Halo 3's 4:3 view, stored by `h2 import halo3`, named by the Spartan and the Halo 3 weapons, sensor moved under `hud: halo3`; a render not done | [hud.md](hud.md) | `disc_guardian_hud_tags_say_what_the_hud_is_made_of`, `hud_tests` |

Slice 11 has the standard and terrain families drawing Guardian textured and lit by its SH lightmaps, the maps from the texture pack outside the map ([materials.md](materials.md), "The texture pack", "The terrain family").

## What's left

One table; each row's owner page holds the detail. Size: S under a day, M a few days, L a lane or more.

| Item | Slice | Owner page | Size | Blocker |
|---|---|---|---|---|
| Surfaces against a retail capture | 11 | [materials.md](materials.md) | M | A matched-exposure capture to compare |
| Other `rmsh` specular masks and environment maps, simple lights' gel and specular | 11 | [materials.md](materials.md), [dynamic-lighting.md](dynamic-lighting.md) | L | Standard family first matched to retail |
| Glass and halogram against retail: glass's specular and cube map, `g_exposure.w`, Halo 3's own transparent sort, blended parts in a multiview pass | 11 | [materials.md](materials.md), "Blend modes" | M | A matched capture; the specular port (row above) |
| Decals: palettized, tinted and animated `rmd ` options, random rotation and mirror, collision-surface projection, a capture to compare | 8, 11 | [decals.md](decals.md) | M | A matched capture |
| Halo 3's atmosphere on decals, water and Halo 2 objects of a level without `[fog]`; a blend between the camera cluster's settings, if retail has one | 8, 11 | [materials.md](materials.md), "The atmosphere" | S | A level drawn without `[fog]` against a capture |
| Probe constants (`static_sh`) for objects | 5 | [materials.md](materials.md), "Object lighting" | M | Layout read; empty on Guardian, so objects take the lightmap under them (stand-in) |
| Retail's other probe rays, object hits, temporal cache and floor; PRT ambient | 5 | [dynamic-lighting.md](dynamic-lighting.md), "Object probes" | M | PRT streams not carried |
| Dynamic lights and the live sun on Halo 3 surfaces seen in game, both Lighting values | 11 | [dynamic-lighting.md](dynamic-lighting.md) | S | A game run |
| Studio render against a Halo 3 capture | 5, 11 | [lighting.md](lighting.md) | S | A capture to compare |
| Per-material cull overrides, texture filter, `curve` of an `unknown` image | 11 | [materials.md](materials.md) | S | Not read |
| Non-interleaved cube mips, 2D mip tail from level four | 10 | [bitmaps.md](bitmaps.md) | S | Not read |
| Volume textures; `water_ripples` for the ripple pass | 3 | [bitmaps.md](bitmaps.md), "Arrays" | M | No Halo 2 format holds them; the native water draws no ripple pass |
| Bitmap channel conventions: `abgrfp16` order, normal maps as A8R8G8B8, luminance as Y8 | 3 | [bitmaps.md](bitmaps.md) | S | Check against Halo 2 shaders |
| Man cannons and lifts: push converted ([objects.md](objects.md), "Man cannons and lifts"); not yet seen in game | 8 | [objects.md](objects.md) | S | A boot on Guardian: step into a man cannon; compare a retail Halo 2 lift's terms and `type6_shapes` words |
| Device power and position groups, a device's graph played, control operation | 8, 13 | [objects.md](objects.md) | M | Devices are static; an object's `jmad` converts and its `hlmt` names it, unplayed |
| Instanced meshes and PRT streams not carried; a structure's vertex colour | 8, 10 | [objects.md](objects.md) | M | None |
| The sky's stored parts and atmosphere in game | 8 | [objects.md](objects.md), "The sky" | S | An in-game look against a Halo 3 capture |
| Giants and bipeds | 8, 13 | [scenario.md](scenario.md) | M | Named losses |
| Creatures (`crea`) and flocks (`flck`) of Construct, Cyberdyne, Deadlock, Guardian, Isolation, Riverworld, Salvation and Zanzibar | 8, 13 | [scenario.md](scenario.md), "Creatures and flocks" | M | Converted (converter 98): each flock becomes a Halo 2 flock element naming a converted `crea`; not seen flying in a Halo 2 build; the flock flags and the roles of its 19 steering numbers are unproven, a `flck`'s target numbers and a flock's enemy flock are named losses, and the `creatures` block's element layout is unread (no disc map has one) |
| Ambient sound heard in game: loop seam, indoor change, Valhalla's sound scenery | 9 | [sound.md](sound.md) | S | A listening run |
| XMA start position, 5.1, other sample rates, shared and campaign sounds, quad mix-down | 9 | [xma.md](../../formats/xma/xma.md), [sound.md](sound.md) | M | Sounds and a game run to settle them |
| Unmapped guest read at pc `0x00318c10` (and `0x001ee43d` under `halo1`) reading `0xd3` | 6 | [scenario.md](scenario.md) | M | Cause unknown |
| A full round: pick up, score an objective, respawn, in each sandbox | 6 | [scenario.md](scenario.md) | S | A play run |
| Portal plane and back-cluster meaning; link-face culling by distance | 4 | [geometry.md](geometry.md) | S | Check on a running game |
| Halo 3 `slip` and `plane negated` flags, material name table, part types and transparent sorting, lightmap coordinate format | 4, 5 | [geometry.md](geometry.md) | M | Retail reads |
| Tag layout checks: zero-in-Guardian fields, two block pairs at different element sizes, gametype placements in `scnr` raw spans | 2 | [tags.md](tags.md) | S | Field-by-field proof |
| Page flags, resource entry words, campaign conversion and zone switching | 1 | [map-format.md](map-format.md) | M | The [campaign reader](#campaign-reader) supplies the Sierra 117 opening export. Runtime zone switching remains open. |
| Disc tier run as Rust tests (several pages ran it only as a script mirror) | 1 to 11 | each page | S | `cargo xtask test --disc` on the owner's disc |
| Performance pass for Halo 3 polygon and object counts | 12 | this page | L | First drawable Guardian; measure on the laptop |
| Halo 2 HDR frame with tone mapping, a debug-menu row | later | this page | M | Later; none named |
| The Spartan's and the Elite's own movement, shapes, shields and damage (Halo 2's players' stand in); Halo 3's `phmo`; the armour permutation a player picks | 13 | [animation.md](animation.md) | L | Halo 3 `bipd`, `unit` and `phmo` layouts proven on retail data |
| The Spartan played: a game under the `halo3` sandbox; its graph's names, transitions and IK against Halo 2's player animation code; the four-node skinned row drawn | 13 | [animation.md](animation.md) | M | A game run; the weapons lane's weapons |
| Animation losses: sound and effect events, object-space parent nodes, foot tracking, inherited graphs | 13 | [animation.md](animation.md) | M | Halo 2 layouts for each checked on retail data |
| Halo 3 effects' particles (`prt3`), lights, decals, contrails and other parts; projectile material effects (impacts on surfaces); skinned first-person weapon models | 13 | [weapons.md](weapons.md) | M | Halo 2 layouts for each, checked on retail data; skinned model conversion |
| Halo 3's own grenades thrown, deployable equipment, spike and firebomb grenades | 13 | [weapons.md](weapons.md) | L | Globals' grenades not swapped; no Halo 2 kind |
| Hornet, Chopper, automated map turrets; Halo 3's vehicle HUD, camera, phantom shapes, damage and sounds | 13 | [vehicles.md](vehicles.md) | L | No Halo 2 vehicle type or template; the template's kept |
| AI characters (`char`, the squads that place them): Isolation's two, with their `styl` styles | 13 | [scenario.md](scenario.md), "Characters" | L | Named loss: a `char` is placed only by an AI squad; Halo 3's AI (tasks, styles, perception) is not converted |
| Halo 3 HUD: colours, animations and flashes, zoom widgets, messages, a render against a capture | 13 | [hud.md](hud.md) | M | Halo 2's widget shaders have one HUD colour and no animation |
| Xenos microcode gaps: multi-entry literal tables, vertex loop operands, opcodes not in Guardian | 11 | [xenos-ucode.md](../../formats/xenos-ucode/xenos-ucode.md) | S | Only if a port needs them |

## The source data

| Part | What it is | Our work |
|---|---|---|
| Disc | Xbox 360 XGD2; the game partition is an XDVDFS volume at a fixed offset | `crates/formats/xiso` knows the offset |
| Map container | Cache version 11, big-endian; header, four sections (debug, resource, tag, locale) | `h3-map` ([map-format.md](map-format.md)) |
| Tags | Uncompressed memory image; every tag of a multiplayer map is in its own file | Typed definitions, our own ([tags.md](tags.md)) |
| Resources | `zone` lists resources, `play` lists pages; a page is stored or raw Deflate, in the map, `shared.map` or `mainmenu.map` | `h3-map` opens the shared maps too |
| Bitmaps | Xenos 2D-tiled DXT and DXN | Untile, then the store's `bitm` ([bitmaps.md](bitmaps.md)) |
| Geometry | `render_geometry` with compressed positions and texcoords | Halo 2 `sbsp` clusters, instances baked in, instanced collision ([geometry.md](geometry.md)) |
| Collision | `collision_bsp`; Halo 3's MOPP | Convert the BSP, regenerate the MOPP with `mopp::build_structure` |
| Static lighting | Per-texel SH lightmaps, per-vertex SH for instances, dominant light | SH layers in the lightmap bundle ([lighting.md](lighting.md)) |
| Materials | `rm*` tags pick options from a `render_method_definition`; `rmt2` names compiled Xenos shaders | Native families; microcode read as spec ([materials.md](materials.md)) |
| Sky | A `scen` in the scenario's `skies` block; `sky_atm_parameters` | A Halo 2 `sky `; authored Halo 2 fog ([objects.md](objects.md)) |
| Sound | XMA2 in `snd!` resources, reached through the `ugh!` gestalt | `xma` decodes; `h3-assets` stores Xbox ADPCM ([sound.md](sound.md)) |
| Strings | Twelve language tables in the locale section, named by the globals; a `unic` picks a run of rows in each language | Each `unic` stored as `halo3\<path>` with its English rows ([Strings](#strings)) |

Guardian's material families: `shader` (most surfaces), `halogram`, `decal`, `terrain`.

## In Studio

Studio's Open level picker lists the disc's levels, and the [loose maps](#loose-maps)' under **Xbox 360 DLC**, in its **Halo 3** tab (`h3_map::finder`). The open worker in `app::store_levels` calls `boot::store_status::level_store_file` for `halo3_<stem>`. It gets the game's seekable Halo 2 image (`vfs::level_map::NATIVE`, built by `workspace::level_sandbox`). Studio shares the skeleton and extent table across readers and opens each raw file when a reader requests its range.

The scenario view, placements, Tags and Environment work as for a Halo 2 map. The image stands on the Halo 2 disc's shared maps, so the Halo 2 disc opens first when no Halo 2 source is open.

| Card | When | Click |
|---|---|---|
| level | `<store>/halo3/levels/<stem>.toml` exists | opens the level |
| **import to open** | the store has no entry for it | runs the source's install job, then opens the level when it ends; a failed import says why and opens nothing |
| **importing** (dimmed, tooltip says so) | that install is running | nothing |

An opened level is a new map for Studio: Save writes a package and never changes the store. A build that cannot run (no Halo 2 shared map in the store, a missing tag) is one line in the status bar naming the cause.

## Sources

| Source | Use |
|---|---|
| Our `halo3.iso` and `default.xex` (in Ghidra) | Proof of layout and behaviour |
| Assembly's retail Halo 3 plugins and Blamite | Plugin names and layouts used as our own (the owner's permission), each proven on retail data by the tag round trip; code re-derived, never copied (GPL-3). Values outside the plugins (string-ID set bases, fixture offsets) come from retail data |
| blam-tags `halo3_mcc` definitions | Hints only: PC layouts, checked against 360 data |
| XEXLoaderWV | Ghidra loader for the XEX; no PDB or MAP input |
| FFmpeg's XMA2 decoder and `wmaprodata.h` | The decoder is our own code; its code tables are FFmpeg's data, so the `xma` crate is LGPL-2.1-or-later (`THIRD_PARTIES.md`) |

Not used: projects derived from leaked builds, a decompilation of retail `default.xex` with Bungie symbol names, and blam-tags' Xbox 360 cache code (written against a development build).

The store's prefix, folder names and `Game` enum are parameters: `level_store::key::Game` (`crates/formats/level-store/src/key.rs`), `Built::new_in` in `h1_store::bridge` (the game's own keys are not templates), `Store::open_game`, and `Game::Halo3` in `crates/tools/workspace/src/sandbox.rs`. See [asset-store.md](../h1/asset-store.md), "One store, several games".

## The maps

The [browser](../../apps/web-runtime/web-content.md#halo-3) offers every multiplayer and campaign header from the visitor's disc through `playable_maps`. The native command uses `disc_maps` for its default selection.

The native importer reads the disc headers with `h3_map::disc::map_kinds`. It selects the 11 multiplayer maps (type 1) first, then the nine type-0 missions with [player insertions](#campaign-reader) in story order, then Arrival and Epilogue, the [film levels](campaign.md#the-two-film-levels). Menus and resource caches are left out. A partial disc contributes the levels it contains.

Each map has a separate receipt, written once its lightmap bundles and texture packs are (`finish_deferred`): a map stopped before them converts again. An existing multiplayer installation picks up the campaign missions on the next automatic import and reuses the completed multiplayer maps.

| Stem | Menu name (`.mapinfo`) | Level content |
|---|---|---|
| `chill` | Narrows | `content/halo3/levels/chill.toml` |
| `construct` | Construct | `construct.toml` |
| `cyberdyne` | The Pit | `cyberdyne.toml` |
| `deadlock` | High Ground | `deadlock.toml` |
| `guardian` | Guardian | `guardian.toml` |
| `isolation` | Isolation | `isolation.toml` |
| `riverworld` | Valhalla | `riverworld.toml` |
| `salvation` | Epitaph | `salvation.toml` |
| `shrine` | Sandtrap | `shrine.toml` |
| `snowbound` | Snowbound | `snowbound.toml` |
| `zanzibar` | Last Resort | `zanzibar.toml` |

What is per map and where it comes from:

| Part | Source |
|---|---|
| structure BSPs, lightmaps, water and texture packs | every BSP the scenario names (`structure::bsp_names`), numbered `<stem>-bsp<N>` |
| sky, atmosphere, objects, items, netgame flags | the map's own scenario and tags |
| names, descriptions, picture | the map's `.mapinfo` and `m_<stem>.blf` ([level-info.md](level-info.md)) |
| fog, sky fallback colour, clouds | the level content, `content/halo3/levels/<stem>.toml`, authored (the values Halo 3 has no field for; [scenario.md](scenario.md)) |

A multiplayer map without an override file uses its own atmosphere, with no added fog, sky fill or cloud layer. A malformed or unreadable override names its path and refuses the level.

Each map imports on its own: a map that cannot start (the disc lacks it, it does not open, a step panics) is a report with `not imported: <why>`, recorded under `halo3\<stem>.scnr` in `<store>/halo3/errors.txt`, and the next map runs (`h3_store_import::each_map`). It is not stamped, so the next run tries it again.

## Loose maps

Halo 3 maps that are not on the disc (DLC and extra maps) go in an `h3x/` folder of loose `.map` files beside the disc, as Halo 2's go in `h2x/`.

```
disc/
├── halo2.iso
├── halo3.iso
└── h3x/
    ├── armory.map
    └── sandbox.map
```

| Part | Behaviour |
|---|---|
| found by | contents: a `.map` that starts `head`, cache version 11 (`h3_map::finder`, slug `halo3-dlc`, edition `Xbox 360 DLC`, kind `Halo3XboxDlc`), in the disc folder or a folder below it (`h3_map::finder::loose_maps`). The folder's name is not read |
| read | `h3_store_maps::Maps`: a map is opened by file name, from the loose file when there is one, else from the disc's `maps/`. A loose map's shared maps (`shared.map`, `campaign.map`) come from the disc. The bitmap index covers the disc's maps and the loose ones |
| selected | with the disc's maps (`source_maps`, `playable`): a loose map is a multiplayer map or a playable mission, else the listing fails naming its file |
| one name | a loose map named like a disc map, or like another loose map, fails the listing naming both files (`Maps::kinds`) |
| no disc | the import refuses: `no Halo 3 disc beside ...; the loose Halo 3 maps (...) read their shared maps from it`. Nothing is imported from the loose maps alone |
| change | each loose map's path, size and time are part of the `halo3` converter's input identity, so a map added, removed or changed runs the import again; the maps already in `halo3/sources.txt` are skipped by hash |
| menu data | read from the disc's `maps/info/`; a loose map with none there is a note and is listed by its stem |
| store | a loose map is stored as a disc source (`SourceKind::Disc`), under `halo3\` like the disc's |

The installer and Studio list the folder as its own row (**Halo 3 Xbox 360 DLC maps**); it imports with the Halo 3 disc as one part (`Part::Halo3`), whichever row is picked. The snapshot hands the converter both (`ark_install::discovery::Snapshot::halo3_maps`).

## Campaign reader

`h3_map::campaign::inventory` reads the ordered source IDs in the `cmpn` chunk of `maps/info/halo3.campaign`.
Each ID must match one type-0 map and its `.mapinfo`. The menu entry names the picture file.

For example, Sierra 117 uses `c_010` and both Halo and Epilogue use `c_120`. The type-4 `campaign.map` supplies shared resources.
The reader itself leaves the store untouched. Campaign imports use this inventory for names, descriptions and the preview.

### Sierra 117 opening export

```sh
h2 import halo3 --map 010_jungle
```

`h3_store_import::select_source` checks the selected header. A missing, ambiguous or incompatible map fails by name. An explicit `--map` limits conversion to the selected levels. A campaign map that is neither a mission nor a film level is refused.

`campaign::mission_opening` binds the first insertion to its script-selected zone, profile and four player poses. A vehicle insertion supplies the pre-boarding poses. It does not place a player in a seat.

A single opening BSP keeps its original tags and uses slot zero for its lightmap, texture and water packs. Floodgate also builds Warehouse in slot one with the original Workertown structure included in the join. The third slot retains structures 1, 2 and 7 when Workertown retires. Lakebed B uses structures 2, 3 and 4 in the fourth slot.

Factory Arm B keeps structures 3 and 4 and brings back structure 7. Lakebed A retains 4 and 7 and loads structure 5. All seven Lakebed A commit volumes switch from Factory Arm B.

Each distinct zone gets its own texture, lighting and water packs.

`h3_map::campaign::transition::opening_switches` binds named, overlapping
zones to the scenario's commit volumes. Each destination consists of its
own joined geometry, collision, lighting and material dependencies.
The importer reads each shared structure once and reuses its conversion
before remapping indices for each destination.

This is the route the encounters linked by hand go. The import adds every other
zone set the mission is played in ([geometry.md](geometry.md#the-zone-sets-of-a-mission)).
Without Halo 2's program, or when a translation fails, the level is the route
alone. The Covenant has no such fallback: two sets of its route share their
structures, so nobody is in it then.

| Mission | Active zone | Next active zone | Commit volume |
|---|---|---|---|
| Sierra 117 | `set_chief_crater` | `set_jungle_walk` | 2 |
| Sierra 117 | `set_jungle_walk` | `set_transition_a` | 4 |
| Sierra 117 | `set_transition_a` | `set_grunt_camp` | 7 |
| Sierra 117 | `set_grunt_camp` | `set_path_a` | 11 |
| Sierra 117 | `set_path_a` | `set_substation` | 13 |
| Sierra 117 | `set_substation` | `set_path_b` | 17 |
| Sierra 117 | `set_path_b` | `set_path_c` | 19 or 162 |
| Sierra 117 | `set_path_c` | `set_dam` | 21 or 22 |
| Crow’s Nest | `020_06_00_cinematic` | `020_00_01_encounter` | 153 |
| Crow’s Nest | `020_00_01_encounter` | `020_01_03_encounter` | 155 or 207 |
| The Storm | `intro` | `intro_faa` | 38 |
| The Storm | `intro_faa` | `faa_lakea` | 121, armed by `faa_entry_door_closer` |
| The Ark | `070_000` | `070_000_005` | 1 |
| Halo | `120_00_01_02` | `120_01_02_03` | 205 |
| Halo | `120_01_02_03` | `120_03_05` | 216 |
| Cortana | `set_intro_halls` | `set_pelican_hill` | 1, 2 or 3 |
| Floodgate | `set_workertown` | `set_warehouse` | 3 or 4 |
| Floodgate | `set_warehouse` | `set_trans_a` | 5 or 6 |
| Floodgate | `set_trans_a` | `set_lakebed_b` | 7 or 8 |
| Floodgate | `set_lakebed_b` | `set_factory_arm_b` | 9 or 10 |
| Floodgate | `set_factory_arm_b` | `set_lakebed_a` | 11 through 17 |

A zone with multiple members requires a successful [geometry join](geometry.md#active-campaign-zones) and matching lighting before the importer can publish the level. Each source keeps its baked lighting. If live suns differ, the player’s starting BSP determines the shared sun and the importer reports the differences.

`h3_store_level` exports the mission's tag library, including the source BSP and lighting pairs in scenario order. The opening combines both crater members into `halo3\levels\solo\010_jungle\010_jungle\zone_1.sbsp` and its `ltmp`. The scenario names this combined structure. The original pairs retain their own keys.

The active lightmap, texture and water packs use `010_jungle-bsp0`. The source packs use `010_jungle-source-bsp<N>` in original BSP order. `--lightmaps-only` regenerates both kinds of lighting. A missing member or a failed lightmap bundle or texture pack for either member prevents a completed import.

The campaign entry keeps `halo3\levels\solo\010_jungle\010_jungle.scnr`, the `halo3` sandbox and no multiplayer team counts. The Chief and his globals must convert. Profiles and placements resolve directly to the mission's exported items.

The campaign player export reads both the Chief’s and the Arbiter’s first-person animation graphs from the mission. Items reference both slots even in solo play. The AI Arbiter’s third-person model is a separate export.

Campaign templates come from Halo 2's exported `single_player_shared` tags. All Halo 3 exports use the same material indices from `shared`, which the builder maps to the target globals once. The opening uses source atmosphere without an authored cloud layer, fog or fallback sky fill.

The experimental level export schedules the [opening display transition](campaign.md#opening-display-transition). When the opening squad dependencies resolve, the mission runs the crater encounter and the initial Jungle Walk objectives. Subsequent zone switches remain outside the opening export. It does not select a campaign on launch.

`read_mission` checks the scenario path, campaign ID and map ID against the inventory entry.
It keeps the typed scenario in source order, including starts, profiles, objects, devices, trigger volumes, squads, objectives and cinematics.

`Program::mission_route` in `crates/games/h3-map/src/campaign/scripts/progression.rs` groups consecutive startup waits with the actions they guard. It checks volume indices against their source names, keeps conditional wake targets with their branches and records the zone preparation, switch and enable operations alongside the scenario’s automatic triggers.

The route includes the script location of each `game_won` call. These are possible paths through the source program. Only the statements linked into the exported scenario run in the game.

Each zone mask selects scenario BSP indices. Each BSP must have exactly one `sLdT.lightmap_bsp_s` row with its `bsp_reference_index`.
Epilogue stores these references in order 1, 3, 0, 2. The reader records surplus rows separately on Floodgate, The Ark and Halo.

Each tag group's count includes every occupied slot. The coverage flag reports whether a typed definition exists. Conversion needs its own checks.

The opt-in `disc_campaign_inventory_and_sierra_117` test in `crates/games/h3-map/src/campaign_tests.rs` checks all eleven missions.
On Sierra 117 it follows salted expression links from `mission_jungle` through the named insertion and encounter scripts.

For any selected zone, `Mission::zone_members` returns each source BSP index, its structure and lighting tags, and the matching lightmap row.
`sierra_117_opening` reads the typed operands of `ins_chief_crater`. It resolves `set_chief_crater` to zone 1 (BSPs 0 and 1) and selects the Chief's solo and co-op profiles separately.

The reader checks all four starts against their teleport flags and the active BSP mask. It retains the authored yaw and pitch in radians and the separate short value of `g_player_start_pitch` used after teleport.

`h3_map::campaign::squads::read_jungle_walk` resolves the four placement calls after `tv_jw_03`. It verifies the difficulty guard and keeps the original starting locations, command script indices, vehicle references and loadouts.

`h3_map::campaign::squads::read` follows the three `ai_place` calls before the first crater gate. It checks the enclosing conditions and returns the source rows in script order.

| Squad | Placement condition | Fireteams | Starting locations |
|---|---|---:|---:|
| `sq_johnson_marines` | Always | 2 | 4 |
| `sq_arbiter` | Solo | 1 | 1 |
| `sq_marines` | `game_coop_player_count <= 2` | 3 | 4 |

All nine locations belong to BSP 0. The reader retains five ancestor groups and separates each fireteam’s defaults from its starts’ overrides. It resolves palette indices to source tag paths and salted datums, preserving the count and difficulty mask separately.

The opt-in `disc_sierra_opening_allies` test checks the source calls, groups, loadouts and poses. The [scenario linker](campaign.md#opening-ally-squads) schedules the calls. The runtime places the actors.

`h3_map::campaign::scripts::Program::read` walks script bodies and global initializers. It checks salted links, function heads, direct call arity, wake targets and variable bindings. It keeps call arguments nested under their parents and ignores unused expression slots.

`sierra_117_scripts` follows the two startups through insertion point zero. It stops the mission thread at the Jungle Walk gate and the crater encounter at its first wait after `game_save`. It includes both sides of conditions inside the selected branch and tracks continuous threads separately.

| Source path | What the reader preserves |
|---|---|
| `mission_jungle → start → ins_chief_crater` | Player-count condition, insertion index, equipment and teleport calls, transition to black |
| `enc_chief_crater` | Conditional squad placements, dialogue and navigation wakes, `tv_cc_01`, the assignment to `g_cc_obj_control`, the save request and the next wait on `tv_cc_02` |
| Concurrent scripts | Source calls and predicates, including saves in `cinematic_title_to_gameplay` and `md_cc_johnson_move_out` |

`mission_jungle` calls the static `print_difficulty` before the fade and insertion. Its first statement requests `game_save_immediate`. The only explicit `game_revert` belongs to `cinematic_skip_stop`, outside the opening dependencies. The opt-in `disc_sierra_opening_dependencies_and_checkpoint_continuation` test distinguishes these sites.

In `sim-script/src/natives/game.rs`, the immediate request has level 3 and the crater encounter's regular `game_save` has level 1. A weaker request leaves a stronger pending request in place. A request alone does not establish a committed checkpoint or the restored script position. The runtime couples extension state to the guest's alternating checkpoint slots in `sim-bridge/src/sim_ext.rs`.

`crates/games/h3-convert/src/campaign_scripts.rs` lowers the selected startup trees to typed H2 expressions. Direct calls, wakes and globals keep their source indices until linking by name. The independent continuous threads remain separate. A missing operation, a cut branch or a trigger name without exactly one destination row prevents emission of the enclosing expression.

`Lowered::static_definition` emits a complete parameterless static definition with its source name and return type. For `print_difficulty` it keeps the immediate request and the four branches on `game_difficulty_get_real`. The insertion's `game_difficulty_get` stays distinct because it treats Easy as Normal.

H3 type 50 stores the enum in the high half of the word. The converter checks its token against the index and resolves an H2 type 44 literal with the index in the low half.

`Lowered::checkpoint_body` selects the contiguous statements from the encounter's first wait through its next wait. Each `volume_test_players` lowers to `volume_test_objects` with a fresh `(players)` list. The destination trigger index comes from `Lowered::resolve`. The debug conditional, assignment, save request and both polling periods come from the source tree.

The importer links this sequence into the direct-start encounter after the three ally placement statements and the fade wake. The static difficulty helper remains unscheduled. Using invented H2 descriptors and empty destination tables, the compiler tests check the enum bindings, reordered trigger indices and distinct polling intervals.

The disc test `disc_sierra_startup_and_save_are_separate_threads` compiles the complete static helper without scheduling it. In a separate test scenario it runs the two waits against the Xbox executable's script catalogue, with simulated volume occupancy. After the save request it restores the serialized VM state and checks that only the second wait resumes.

`OpeningScripts::jungle_route` follows the remaining crater gates and the parallel Jungle Walk entry through the third Jungle Walk objective. The reader checks the source volume names, insertion predicates, polling periods, assignment targets and save sites. The [scenario linker](campaign.md#opening-ally-squads) resolves each volume by name in the destination.

The disc test `disc_sierra_linked_encounter_starts_once_and_restores_past_the_save` runs the converted scenario’s four threads together with delayed player availability and simulated trigger occupancy. It checks three distinct save requests, one set of placements and one camera release across VM restore. Live checkpoint acceptance and slot selection require a game check.

## Checking a change to the importer

A change to the importer or a converter it uses runs `cargo xtask
import-check` before any ick build: first the parts of a map it touches,
then all of them, then the whole imports
([import-check.md](../../tools/import-check/import-check.md)).

```sh
cargo xtask import-check --game halo3 --parts --map guardian
cargo xtask import-check --game halo3
```

## Import CLI

```sh
h2 import halo3 [iso] [--map NAME]... [--data DIR] [--h3x DIR]... [--no-h3x] [--force] [--dry-run] [--lightmaps-only] [--verbose]
```

| Part | Behaviour |
|---|---|
| `[iso]` | default `disc/halo3.iso` |
| `--h3x DIR` | the [loose maps](#loose-maps) in `DIR` and its subfolders, repeatable; a folder with none is an error. The default is the loose maps in the disc's folder and its subfolders; `--no-h3x` leaves them out |
| `--lightmaps-only` | writes only each structure BSP's lightmap bundle (`<data>/lightmaps/<stem>-bsp<N>/<state hash>.h2lm`); no tag, store, pack or level entry is opened or written ([lighting.md](lighting.md), "The bundle") |
| `--verbose` | prints every conversion loss and every detail line of every map, repeats included ("Console and log"); `H2_IMPORT_VERBOSE=1` does the same for the import before boot and Studio's `halo3` conversion |
| `--map NAME` | a multiplayer map, a film level or a gameplay mission for [experimental opening export](#sierra-117-opening-export), repeatable. The default selects all multiplayer maps and all 11 campaign levels. Opens the level and the shared files its `play` tag names. A disc-wide [bitmap index](bitmaps.md#empty-resource-rows) supplies pixels for matching tags with blank resource rows |
| needs | Halo 2 tags exported with `h2 tags extract`, the sandbox rows and optional multiplayer overrides in `content/halo3/levels/<map>.toml`. Multiplayer scenarios name collections by tag key. The build reads the required gameplay variants from the store |
| errors | `<store>/halo3/errors.txt` records each conversion error by level, tag key and converter version. This includes unresolved placements, failed exports and failed writes. Optional omissions and approximations stay in the loss report. An unreadable map leaves the other maps free to import. The explicit command exits with a nonzero status for a failed listing, failed map or unresolved tag error, including shared cast errors and cached diagnostics. It finishes independent maps and keeps usable output. A registered scenario can still have conversion errors. Automatic preparation marks a map with unresolved tag errors as failed, including when the store returns a cached report. The workspace retries that map on a new input or converter key or with `--force`. Shared cast errors appear once in the import summary without failing unrelated map units. |
| error lifetime | A change to a part that converts every map whole ([Converter parts](#converter-parts)) or `--force` drops unversioned and older errors, including those on maps outside the request, and any refusals left without a cause. A level retains its errors until its next conversion. A shared character export replaces its own diagnostics on refresh. Writing or reusing the same tag key from a different source cannot clear either report. |
| left out | `import.log` and `--verbose` name each omitted bitmap and explain [empty resource rows and arrays](bitmaps.md#empty-resource-rows) |
| rerun | A map whose SHA-256 is in `halo3/sources.txt` and whose parts line in `halo3/parts` matches every part of the version text (`halo3/converter`), and whose texture pack is on disk (`<data>/materials/<map>-bsp0/textures.h2tp`, `h3_store_import::packs_present`), is skipped; a multiplayer map whose `materials/` folder was removed rebuilds its packs alone from its recorded job inputs ([Packs alone](#packs-alone)), and the start import counts it stale; one whose HUD or strings part alone changed runs that step alone; any other change converts it whole ([Converter parts](#converter-parts)). `--force` converts again and every unchanged key is reused. A run records the version text as it starts and each map's parts line as its receipt is written, so a run stopped part way keeps the maps it finished |
| superseded versions | after the store's last commit, the variants no level and no current index line names and the temporary files of stopped writes go ([asset-store.md](../h1/asset-store.md), "Sweeping old variants") |
| output | Progress per map, unresolved errors and total time. See [Console and log](#console-and-log). |

### Strings

`h3_store_strings` stores every string list (`unic`) of a map as `halo3\<path>` (`halo3\ui\hud\hud_messages`): Halo 2's `unic` with its English range `[0, n)` and, as its payload, the rows in `tag_writers::locales::rows_payload` form. A row is the string id's name and its English text (`h3_map::locale`, [map-format.md](map-format.md#locale)). A level build carries a Halo 3 vehicle's seat and flip prompts into the HUD's list from these rows ([cross-game-data.md](../../dev/cross-game-data.md#vehicle-prompts)).

Halo 3's text names its buttons by action. `h3_store_strings::halo2_text` gives each Halo 2's code for the same action (Halo 2's codes: `h1_contract::hud::glyph`):

| Halo 3 code | Its action (Halo 3's controls screen) | Halo 2 code |
|---|---|---|
| U+E445 | the interaction prompts (drive, flip, board, open door) | U+E448 action |
| U+E45D | Action/Reload Right Weapon | U+E448 action / reload |
| U+E443, U+E447, U+E446 | Jump, Melee Attack, Swap Weapons | U+E446, U+E44A, U+E449 |
| U+E44A, U+E44E | Use Right Weapon, Zoom Scope | U+E44D fire, U+E451 zoom |
| U+E453, U+E454 | Move, Look | U+E456, U+E457 |
| U+E100 to U+E111 | the pad's buttons (A and B in the menu legends, X for Use Equipment) | the same |
| any other of U+E400 to U+E4FF | Fire Secondary, Reload/Swap Left Weapon, Team Broadcast and others | none: dropped and counted |

Per map, `import.log` has `string lists N (R English rows)`, then each vehicle prompt of the map that no stored list has text for (`<vehicle>: <name>`), then each dropped code with its count. Only English is stored: a rows payload holds one language.

### Console and log

`crates/games/h3-import/src/h3_store_console.rs` separates failures from optional notes using the map report. The short progress line counts errors known when the tags finish. Lightmap and texture pack jobs can add errors later.

| Where | What |
|---|---|
| console, per map | Elapsed time, new and reused tags, and the error count. The importer prints each distinct conversion error and refusal once per run, after the map that first meets it. The start import converts one map per batch and the batches share one console memory (`Console`, cloned into each `import_with`), so a later map's line counts the errors an earlier map listed (`docks: 16.6 s, new 120, reused 40, 5 error(s) (4 already listed); tags converted`) and its details print only the new ones. Menu-data notes that differ only by the map's name (a DLC map's `.mapinfo` is not on the disc) print once. A shared cast source already exported prints nothing. `import.log` and `errors.txt` keep every error of every map. A scenario with a level entry and failed tag conversions is installed: its line says `level registered` with the error count, and it is not converted again until the converter changes. A refused scenario gives the reason it could not register. Failed report writes and the path to outstanding errors remain visible. |
| `<data>/tags/halo3/import.log` | everything of the run, map by map under `== <stem> ==`: how long its tags took (`took 312.4 s`), when the lines came (`at <seconds since 1970>`, once for the lines of each second), both of which Studio shows beside the lines, the summary line, each error, left-out bitmap, sound note, the lightmap and pack lines, the sandbox rows, the HUD and strings lines, the HUD and structure losses, the unmapped entries. A run replaces the file |
| `--verbose` | Also prints per-map details including repeated notes, the [loss summary and full list](#losses), and phase timings |
| last line | How the import ended, as the Halo 1 import says it (`h1_import::console::Ending`): `Halo 3: 3 levels converted, 21 unchanged`, or `Halo 3: nothing new, all 24 levels were already converted`. A map with only some steps run again counts as converted. It ends `import.log` too |
| timing | The console shows total elapsed time. `import.log` also records phase timings: the jobs' wall time from the first job's start, the part of it left after the tags, the cast and the glyphs, and the summed thread time of water packs (packs alone), lightmap bundles and texture packs |

### Speed

| Step | How |
|---|---|
| tag store | maps commit in order. One sound worker per core converts samples, up to 64 sounds read ahead (`SOUNDS_AHEAD`, `h1_import::workers::ordered_ahead`) so a long sound does not idle the others, and the importer writes the results in source order |
| vacant animation groups | The [graph reader](animation.md#the-graph) accepts matching members from the disc index for a wholly stripped graph. Missing or conflicting copies remain errors. |
| missing model geometry | The disc index keeps [buffer records](objects.md#render-models) for vacant model slots and explicitly empty geometry segments. Workers share the requested page slices and read each matching layout once. |
| a structure BSP another mission stores | 010_jungle lists `010_bsp_intro`, the cliff of the opening, but puts it in no zone set and keeps no page for it. 005_intro.map has the pages. `MapSet::read_resource` takes them from the disc index when the resource type, the `sbsp` path, and every byte of the definition and its fixups agree (`resource_index::structures`). A lighting tag has a different path in each map, so its definition alone decides. A resource no map stores remains an error. |
| placed objects, skies and library | Up to four workers share the resource index and cached pages. The same queue as Halo 1 commits results in source order, with placements first. When a shared model needs a different collision layout, the writer rebuilds that chain with its own tag keys. |
| structure BSPs | Single structures use the open map. For larger scenarios the shared Halo 1 and Halo 3 import queue runs up to four workers, each with an independent disc reader and a common resource index. The importer writes tags, water packs, variants and losses in scenario order. |
| consecutive texture packs | `textures::BspPacks` moves decoded mip buffers between successive structures of one map when bitmap path, frame index and layout match. Each structure has its own checksum, material list and diagnostics. Failed reads are retried |
| lightmap bundles and texture packs | one job per map on a pool of up to 8 threads, no more than one per core (`JOB_WORKERS`, `h3_store_import::run_job`, `h1_import::workers::pool`), each started as its map's tags are done, so it runs alongside the next maps' tags, the shared characters and the glyph export: each job opens the map's set again and writes only its own files under `<data>/lightmaps` and `<data>/materials`, and pixels to the store's raw files, which the maps share ("Texture packs share their pixels"); their errors are recorded in the store afterwards, in map order |
| shared campaign characters | The cast index selects a source for each role by tag path. Shared diagnostics appear under `shared-<source>` and count towards the error total without adding a level or changing a requested map’s counts. A source exported in this pass reuses its own bitmap writes and successful sound keys. Its bitmap and sound errors are retained under both scopes and counted once when the source map is requested. A cached selection that omits that map still reports the shared errors. Skipped, incomplete and unselected sources read their own resources. The timing summary counts the cast step separately. A source exported with no error under a version whose `h3`, `level`, `bitmaps`, `sounds` and `cast` parts are this one's (`h3_store_parts::cast_current`), from a map of the same SHA-256 for the same roles, is not exported again (`<store>/halo3/cast`, `CastReceipts`, written after the store commits; `--force` exports it again). |
| bitmaps | the import thread reads each tag and inflates its pages in tag order (`h3_assets::store::read_bitmap`); one worker per core untiles and converts (`ReadBitmap::convert`); the import thread puts each in tag order, so pages kept, variants and outcomes are those of a serial run |
| particle gradients | a `prt3` palette gradient is read once per map set (`MapSet::sprites`, `h3_convert::particles::palette_texels`): its bitmap sits on a page of up to 60 MB, and a level's weapons, vehicles and effects name the same few gradients again and again |
| sounds and bitmaps met before | served by the [sound and bitmap memos](#sound-and-bitmap-memos), not decoded |
| shared default bitmaps | a bitmap under `shaders\default_bitmaps\` met again in the import is the same tag in the same shared map: it is counted as reused, or as left out again, and is not decoded (`Run::memo`) |

A bitmap's reuse in the store is decided from the bytes it converts to. Within one import only a bitmap known to be identical in every map (a shared default bitmap) skips the decode; across imports of the same disc the bitmap memo serves each map's bitmaps.

The jobs' wall time overlaps the tags of the maps after theirs and the shared character step. The importer waits for every job, then records each completed source in map order (`finish_deferred`), so the receipts, the store's error lines and the reports are those of a run that built the jobs after the tags.

### Converter parts

Each part of the import's output has its own version (`crates/games/h3-import/src/h3_store_parts.rs`). A change to a part's bytes raises that part alone, and an import redoes only what reads it.

| Part | Constant | Covers | A bump redoes |
|---|---|---|---|
| `h3` | `h3_store_import::CONVERTER` | the store's own form: the inputs hash and index line every tag carries | every map whole, and the cast |
| `structure` | `h3_store_parts::STRUCTURE` | `sbsp`, `ltmp`, water packs, lightmap bundles, the composed opening | every map whole |
| `level` | `h3_store_parts::LEVEL` | the level step: objects, weapons, vehicles, characters, effects, shaders, the scenario, the entry | every map whole, and the cast |
| `bitmaps` | `h3_assets::bitmaps::OUTPUT_VERSION` | every `bitm` ([memo](#sound-and-bitmap-memos)) | every map whole, and the cast |
| `sounds` | `h3_assets::sounds::OUTPUT_VERSION` | every sound ([memo](#sound-and-bitmap-memos)) | every map whole, and the cast |
| `hud` | `h3_store_parts::HUD` | the HUD step's `nhdt`, ramps, tints, backings and glows | each map's HUD step alone |
| `strings` | `h3_store_parts::STRINGS` | the strings step's `unic` | each map's strings step alone |
| `water` | `h3_store_parts::WATER` | the volumes in the water packs (`h3_convert::water::volumes`) | the volumes of each map's packs on disk (`h3_store_import::water_volumes`), alone |
| `cast` | `h3_store_parts::CAST` | the shared campaign characters' own export | the cast alone |

A change that touches two parts raises both. A HUD change that alters which HUDs are drawn, or their keys, reaches the vehicles and weapons that name them, so it raises `level` too. Texture packs are no part: they carry their own version and upgrade in place ([materials.md](materials.md#the-texture-pack)).

| File | Holds |
|---|---|
| `<store>/halo3/converter` | the version text, every part in table order: `h3.262 structure.265 level.271 bitmaps.1 sounds.1 hud.264 strings.262 water.263 cast.262`. The `halo3` package's stamp keys on the same text |
| `<store>/halo3/parts` | per map, the version text its output was made under: `<stem><TAB><text>`, written as the map's receipt is |
| `<store>/halo3/jobs` | per multiplayer map, what its packs read beyond the map set: `<stem><TAB><BSP count><TAB><render method>…`, written as the map's receipt is ([Packs alone](#packs-alone)) |

A part missing from a text reads as the `h3` number (`bitmaps` and `sounds` as their current versions), so a store recorded as `h3.262` reads as every part at 262 and redoes the parts whose number is above 262 now (`structure` and `level`). A recorded map with no line takes the store's text from before the run, written at once.

| A map's line against this run's text | The map |
|---|---|
| every part the same | skipped |
| only `hud`, `strings` or `water` differ | those steps run alone (`h3_store_import::refresh`): their tags are put, and the level entry is written again with the variants they gave in place of those it named for the same keys (`Store::log_puts`), its closure checked by `Store::add_level`. The structures, the level step, the bundles and the packs are left alone. A refused entry keeps the old one and fails the map; its line stays, so the next import tries again |
| any other part differs, no line, `--force`, or the store lacks the global materials sheet | converted whole |
| skipped or steps alone, but its texture pack gone: a multiplayer map with a `jobs` line | its packs rebuilt, with those steps ([Packs alone](#packs-alone)) |
| skipped or steps alone, but its texture pack gone: a campaign level, or no `jobs` line | converted whole |

A `cast` change alone redoes no map: the cast receipts (`<store>/halo3/cast`) are current while the parts the cast reads match. A refreshed map keeps its losses in `losses.txt` and its earlier errors in `errors.txt`; an error the new step no longer makes stays until the map converts whole. Tested by `h3_store_parts_tests.rs` and `the_put_log_names_stored_and_reused_keys_until_taken`. Where an unchanged map's time went before the parts: [2026-12-15 timing](notes/2026-12-15-unchanged-reconvert-timing.md).

### Packs alone

A map's files under `<data>/materials/<stem>-bsp<N>/` (`textures.h2tp`, `water.h2wp`) and `<data>/lightmaps/<stem>-bsp<N>/` are no tags: removing `materials/` leaves every tag and receipt current. Such a multiplayer map rebuilds them without converting a tag (`h3_store_parts::PACKS`, `h3_store_import::refresh`).

| Input | From |
|---|---|
| the map set and the disc-wide bitmap index | the disc, opened as for any map (`indexed_set`) |
| its BSP count and its placed objects' render methods (`LevelStep::object_methods`), which the texture packs add to each BSP's materials | `<store>/halo3/jobs` (`h3_store_parts::JobInputs`): the level step's result, recorded when the map's whole conversion wrote its receipt. The map set alone does not give the methods without the level step |
| each BSP's water surfaces and checksum | the structure converted again on the job's worker (`structure::convert`, `water_packs`), no tag put |

| Step | What happens |
|---|---|
| decide | `h3_store_parts::without_packs`: with a `jobs` line, `Redo::Nothing` becomes `Steps(["packs"])` and `Steps(s)` gains `packs`; a campaign level (its opening and zone packs are the level step's) or a map with no line converts whole |
| run | `refresh` runs the HUD and strings steps if named, then hands the pool a job with `water` set: water packs, lightmap bundles, texture packs, the same functions and inputs as the whole conversion's, so the files come out with the same bytes |
| receipts | none written: they are current. A job that fails leaves the pack missing, so the next import tries again |
| console | `<stem>: packs converted again, the rest current (<seconds>)`, said before the job runs; the pack lines are in `import.log` |

Tested by `a_map_whose_packs_are_gone_rebuilds_them_alone_when_its_job_inputs_are_recorded`, `job_inputs_write_through_and_read_back_with_and_without_object_methods` and, on the disc, `disc_guardian_imports_into_a_temp_store` (the rebuilt files equal the whole conversion's byte for byte). Timings: [2026-12-15 note](notes/2026-12-15-materials-removed-import-timing.md).

### Sound and bitmap memos

Decoding a sound's XMA2, mixing it and encoding it as Xbox ADPCM, and untiling and re-encoding a bitmap's pixels, are most of a map's import. Two files keep, per fingerprint, what such a conversion put: its key, the SHA-256 of the stored tag's bytes, its inputs hash and the converter version it was taken under (`crates/games/h3-import/src/h3_store_memo.rs`).

| File | Fingerprint | Raised when its bytes change |
|---|---|---|
| `<store>/halo3/sound-memo` | `SoundSource::fingerprint`: the gestalt rows, chunk bounds and compressed samples | `h3_assets::sounds::OUTPUT_VERSION`: the conversion, the `xma` decoder, `audio::adpcm`, the payload, the tag layout |
| `<store>/halo3/bitmap-memo` | `bitmap_fingerprint`: the disc's identity (the image's and each loose map's path, size and modification time, `disc_identity`), the map and the tag path. A disc that is no file (the browser's) keeps none | `h3_assets::bitmaps::OUTPUT_VERSION`: the conversion, `h3_map::bitmap` untiling and texel decoding, `h3_assets::store::to_store`, the tag layout |

Neither fingerprint holds the import's `CONVERTER` or another part, so a change that leaves sounds and bitmaps alone (a HUD, an object) decodes none again. Each `OUTPUT_VERSION` is also a part of the version text, so raising it converts every map again.

| The receipt | The tag is |
|---|---|
| taken under this `CONVERTER`, the store holds its inputs hash | decided by the store as a converted tag's put is: reused, or the disc's copy |
| taken under another converter, or the index lost the line | put again from the stored file whose bytes have that SHA-256 (the main file, else the variant that hash names), its raw resources present, with the outcome a conversion would get; the receipt then carries this converter |
| missing, its file gone, or `--force` and not converted in this run | converted, and its receipt recorded (a bitmap left out or failed records none) |

The files are rewritten whole after the store commits. A line that does not read is left out. Tested by `a_sound_receipt_outlives_a_converter_change_and_the_run` and `a_bitmap_fingerprint_names_its_disc_map_and_path`.

### Texture packs share their pixels

A composed campaign writes one texture pack per collision slot of a zone (`<stem>-bsp<N>`) and one per source BSP (`<stem>-source-bsp<N>`). Neighbouring slots, and a source BSP and its slot, read mostly the same maps: of the 16.8 GB of maps a full disc's packs name, 13.5 GB are repeats ([the measurement](notes/2026-12-14-texture-pack-duplication.md)).

A pack is an index ([materials.md](materials.md#the-texture-pack)); each map's pixels are a raw file of the store named by their SHA-256, `<data>/tags/raw/<hh>/<sha256>`, written once however many packs, BSPs or levels name them.

| Step | What happens |
|---|---|
| write a pack (`h3_store_packs::PackFiles::write`, `texture_pack::Pack::write`) | each map whose raw file the store lacks is written to a temporary beside it (unique in the process, so two jobs storing the same map do not share one) and renamed in; then the index is written to a temporary of its own and renamed into place, so an index never names pixels that are not stored |
| report | a pack's line in `import.log` gives its maps, their MiB and the MiB of it new in the store; after the jobs the import says the totals (`texture packs: <n> MiB of maps, <m> MiB of it new in the store`) |
| upgrade | a pack of version 1 held its maps' pixels itself; each import rewrites every such pack under `<data>/materials` in place as an index (`h3_store_packs::upgrade_all`, `texture_pack::upgrade`), and so does a reader that opens one (`texture_pack::Index::open`, `Pack::read`), so a store whose maps the start skips as stamped current reads its old packs too: the same maps and checksum, the pixels moved to the raw files, no map converted again and `CONVERTER` untouched. It says `texture packs: <n> rewritten as indexes, ...`, and `texture pack not upgraded: <file>: <why>` for one that does not read, which stays as it is (its BSP then draws its materials' default maps) |
| prune | after the commit and the sweep the import runs the raw prune (`Store::prune_raws`, a one-hour grace), which counts every pack's hashes as named: pixels no pack and no tag names any more go ([tag-repo.md](../../formats/tags/tag-repo.md), "Pruning raw resources") |

Tested by `texture_packs_of_the_same_maps_store_their_pixels_once`, `version_1_texture_packs_upgrade_without_converting_their_maps` and, in `level-packs`, `two_packs_sharing_a_texture_store_its_pixels_once`, `an_index_reads_individual_textures_through_their_hashes`, `a_version_1_pack_upgrades_in_place_to_an_index` and `a_reader_upgrades_a_version_1_pack_on_open`.

### Write failures

A write that fails (a full disk, a blocked directory) names the tag, the file and the OS error, and removes only its own temporary file. The store's writes (`h1_store::store::write_atomic`) name the file under the store: `store I/O: <file>: No space left on device (os error 28)`.

| What failed | The map's `not imported:` reason |
|---|---|
| a structure BSP's `sbsp` or `ltmp` | `composing the opening: <stem>: BSP <n> is missing for zone <z>: <key>: store I/O: <file>: <OS error>`, or `<stem>: opening BSP 0 did not convert: <key>: ...` for a single opening |
| a source lightmap bundle or texture pack of an opening BSP | `opening BSP <n> (checksum <c>) not written: <ltmp key>: texture pack: <file>: <OS error>` (or `lightmap bundle: ...`), one clause per BSP |
| a bundle and pack that carry another checksum | `opening BSP <n>: its lightmap bundle and texture pack carry checksum <c>, the structure <s>` |
| an opening BSP with no bundle or pack and no recorded failure | `opening BSP <n> (checksum <c>): no lightmap bundle or texture pack was built` |
| a composed slot's texture pack | `scenario refused: <stem>: <ltmp key>: texture pack of slot <n>: <file>: <OS error>` |
| the refusal's own commit, after any of the above | the cause first, then `; refusing the level failed too: store I/O: <file>: ...` and `; recording its errors failed too: ...` |

The campaign receipt stays strict: a level with any of these is refused and not stamped, so the next run converts it again, and an earlier import of it stays ([below](#a-level-that-fails)). `each_map` prints an error's causes once each (`h3_store_import::error_text`). Tested by `campaign_receipt_tells_a_failed_write_from_a_wrong_checksum`, `a_failed_tag_write_and_a_failed_refusal_both_reach_the_map_report` (an injected failing tag write and a store whose commits fail) and `a_texture_pack_that_does_not_write_names_its_path_and_leaves_no_temporary`.

### Losses

A loss is something a conversion leaves out or changes and names (a shader's detail map drawn with the base map alone, a start placed without its grenades). It is not an error, so it is not printed as one, and a retail import has thousands. The code is `crates/games/h3-import/src/h3_store_losses.rs`.

| Where | What |
|---|---|
| console | Optional omissions and approximations stay out of the default output. |
| file | `<data>/tags/halo3/losses.txt`, every loss as `<tag>: <why>` under a `== <map> ==` section; a run replaces the sections of the maps it imported and keeps the others |
| `--verbose` | Groups losses by kind with counts and up to three examples, then prints every loss by tag. |

The store records each distinct failure for a level and tag in `errors.txt`, including separate water and lightmap failures on one BSP. Reimporting a level replaces its diagnostics. `h3_store_level::convert_and_enter` keeps object, item and shader losses under their original keys in `losses.txt`. An optional library entry can produce no tag, for example an effect with no playable parts or a decal with an unsupported shader family. That omission alone does not fail the import. The store checks required references when it registers the level.

[By-design differences](scenario.md#by-design-differences) appear in `losses.txt` and `--verbose`. These include texture pack images for which no map holds pixels.

### Prepare

`h2 package prepare`, and the same step before `h2 play`, `h2 run` and `h2 serve` boot, run this import as the `halo3` package's `convert` item (`content/halo3/convert/halo3.convert.toml`; the `Halo3` converter in `h3_import_package.rs`, modelled on the Halo 1 one, [asset-store.md](../h1/asset-store.md), "Import CLI"; [conversions](../../apps/studio/studio-redesign.md)).

| Part | Behaviour |
|---|---|
| input | `halo3.iso` (any case) in the folder of the game disc (`$H2_DISC`), and the [loose maps](#loose-maps) the scan found (else the ones in the game disc's folder and its subfolders); the size and modification time of the Halo 3 image and of each loose map (by its file name) identify the input; no path is in it, so a disc folder moved keeps every stamp |
| units | one per playable map of the disc and of the loose maps (`disc_and_loose_maps`), the same maps `h2 import halo3` imports with none named, less those deleted ([Deleting a level](../h1/asset-store.md#deleting-a-level)); no settings. A refused scenario, or unresolved tag errors on a level that was not registered, fail that unit and it is tried on the next start. A level registered with named tag errors is done: it plays if its dependencies are present, its errors stay in `errors.txt`, and it converts again only when the converter changes (`h3_store_import::unit_result`) |
| stamp | Prepare checks both the shared `halo3/sources.txt` and each map's `halo3/levels/<stem>.toml`. A missing registration retries that map, including one registered with tag errors. A refusal that left no registration waits for a new key or `--force`. The stamp's version is the import's version text (`Converter::version`, `h3_store_parts::converter_version`), so a bump to any part runs every unit; the import skips each map whose parts are current and runs the changed step alone where it can ([Converter parts](#converter-parts)). The importer converts every map whole when registered levels lack the global materials sheet (`halo3\globals\materials`). |
| off | no `halo3.iso` and nothing converted before: the package is off, with the reason. A store with Halo 3 sources keeps it on without the disc |
| not started | Halo 2 not extracted into the store, or a map the disc lacks: the import says so, that map and the ones after it are not stamped, the game boots and the next prepare tries again |
| one import | the maps to convert are one import (`convert_batches`), so the store's sweep and commit, the raw prune, the image sweep and the pack upgrade run once a run, not once a map; each map's stamp is written as the import ends. A prepare stopped part way (Ctrl-C, a crash) keeps each map it finished in the store's receipts: the next start finds them imported already and converts only the rest |
| before boot | `h2 play`, `run` and `serve` run the import for a Halo 3 disc the scan finds (`import_cmd::at_start`): a stale map whose entry is in place, multiplayer or campaign, converts [after boot](#after-boot) (`Defer::Stale`, only with `H2_IMPORT_LATER=1`; unset it converts here); a map never imported converts here, since the menu could not list it, a campaign level saying a line as it starts, since it takes minutes; `--no-import` skips it |
| off switch | `--no-halo3` (on `h2 package prepare`, `h2 play`, `h2 run`) or `H2_HALO3=0` (also `false`, `no`, `off`) |

Steps per map, each put under `halo3\` into the Halo 3 store (`Store::open_game(Game::Halo3, <data>/tags)`):

| # | Step | Code, page |
|---|---|---|
| 1 | every `bitm` | `h3_assets::store::read_bitmap` on the import thread, `ReadBitmap::convert` on one worker per core, put in tag order ([bitmaps.md](bitmaps.md)) |
| 2 | background sounds and sound environments the acoustics palettes name, with their sounds | [sound.md](sound.md) |
| 3 | every structure BSP: an `sbsp` and an `ltmp` | `h3_convert::structure::convert`, `to_store` ([geometry.md](geometry.md)) |
| 4 | each BSP's lightmap bundle to `<data>/lightmaps/<map>-bsp<N>/` | `h3_convert::lighting::convert` ([lighting.md](lighting.md), "The bundle") |
| 3b | each BSP's cluster water surfaces and their looks to `<data>/materials/<map>-bsp<N>/water.h2wp`, with the ripple pattern (`water_ripples`) in the texture pack and the liquid materials' `rwrd` definitions in the pack (removed for a BSP with none; one that does not read is a named loss and leaves its ripple size out, never the water) | `h3_convert::water::pack` ([water.md](../../engine/native-render/water.md), "The water pack") |
| 5 | the maps the native materials and the water looks read to `<data>/materials/<map>-bsp<N>/textures.h2tp` | `h3_convert::textures::pack` ([materials.md](materials.md), "The texture pack") |
| 6 | the level: the map's leaf systems and muffins as named losses ([objects.md](objects.md), "Leaf systems and muffins"), placed objects, the Halo 3 weapons and equipment of the `halo3` sandbox rows, stored Halo 3 shaders for materials a native family covers (the BSP's and the object models'; the models of the globals' grenade table and of the material sweeteners, which only those tags reach, count: `arsenal::Converted::materials`, `ConvertedGrenades::materials`; an unsupported shader family is a loss under its material key and a missing source is an error), placeholders for the rest, the scenario, the entry `halo3/levels/<map>.toml` | `h3_convert::scenario::convert`, `h3_convert::arsenal::convert_item` ([materials.md](materials.md), "The stored material"; [scenario.md](scenario.md), "The import's level step"; [weapons.md](weapons.md)) |

The command in `crates/apps/cmd-h1/src/h3_store_import.rs` parses native paths and flags. It calls the same `h3_import::h3_store_import::import` as the browser. Both hosts open independent cursors through `h1_import::disc::DiscRef`.

The map list is tested on an invented disc with the retail listing (`default_import_selects_multiplayer_then_the_missions_then_the_films`), a failing map on `each_map` (`one_map_failing_or_panicking_leaves_the_others_imported`). The disc-tier tests (`h3_store_import_tests.rs`, `$H3_ISO`) list all 22 maps and check the multiplayer menu data and content (`disc_every_multiplayer_map_is_listed_with_its_menu_data`) and import Guardian into a temporary store, empty (the level refused) and over an extracted Halo 2 (`$H2_TAGS`; entered and built on load under both sandboxes). `cargo xtask import-check` checks each converter over every map, and imports every level into a store of its own ([import-check](../../tools/import-check/import-check.md)).

### After boot

A bump to a part that converts every map whole ([Converter parts](#converter-parts)) makes every map stale. A multiplayer map takes 1 to 3 minutes and a campaign level 4 to 5, so the disc would hold the menu for an hour or more. The start converts only maps never imported and leaves every stale map whose entry is in place for after boot, multiplayer maps first. `h2 import halo3` and `h2 package prepare` still convert every map in the foreground.

```text
start (import_cmd::at_start)          game process                     child, one per level
  probe: Defer::Stale           -->   level_imports queue      -->   h2 package prepare --level <stem>
  new maps convert                    worker (import_later.rs)        taskpolicy -b / nice -n 19
  stale stems returned                VFS level builds wait           holds halo3-later.lock
                                      corner notice, store.imports    stamps the unit, rebuilds the levels index
```

| Part | Behaviour | Code |
|---|---|---|
| leave for later | a unit to convert with its `halo3/levels/<stem>.toml` in place is deferred: not converted, its stamp line left stale (`workspace::Converter::defers`, `Converted::deferred`) | `Defer::Stale` in `h3_import_package.rs` |
| queue | the deferred stems, multiplayer maps first (`import_cmd::at_start`), each `waiting`, `converting`, `done`, or `kept` or `failed` with why | `game_core::level_imports` |
| worker | one thread converts them one at a time, each in a child `h2 package prepare --disc <disc> --data <data> --level <stem>` under `taskpolicy -b` (macOS) or `nice -n 19` (other Unix systems); the child's lines are the level's progress and `import:` lines on stderr | `crates/apps/cli/src/import_later.rs` |
| the child | the start's disc folder snapshot, so its input and stamp keys match the start's; converts the levels named and defers every other stale map (`Defer::AllBut`); rebuilds the store's levels index; holds `<data>/packages/stamps/halo3-later.lock` while it writes, so the workers of two games never write the store at once | `import_cmd::levels_later` |
| loading a level not done | the VFS level builds wait for it before they build its image (`store_status::after_imports`); the level goes first in the queue, and the child converting it leaves the background (`taskpolicy -B -p`, macOS; elsewhere it keeps its nice value). A line every 10 seconds says how long and the conversion's last line; the corner notice names the level | `level_imports::Imports::wait_for`, `play_cmd::imports_banner` |
| a failed level with its earlier import still in the store | `kept`: loads as it was imported before; the next start tries it again | `import_later::still_imported`, `Imports::kept` |
| a failed level with none, or one the worker never reached | refused with why; the disc error screen shows, the next start tries it again | `wait_for` |
| a worker that stops | every level it did not reach fails with the reason, so no load waits on nothing | `Imports::abandon` |
| quitting | a child under way finishes its level on its own; the next start converts the rest | |
| agent | `store.imports` lists the queue ([agent API](../../extensions/agent/agent-api-checks.md#the-tag-store)) | `store_status::imports_report` |

A level converting is safe beside the running game. The store writes each file whole (`write_atomic`, the tag repository's renames), and raw resources live under `raw/` by hash, so the image of a level already open keeps reading its own bytes. The multiplayer maps converted before boot under the same converter, so a campaign level's shared tags are reused or stored as variants, never rewritten under a level being played. The level being converted is the one level whose entry and tags move, and it is not served until its conversion ends.

While a load waits, the guest's file call for the level's map blocks in the VFS until the child is done: up to the rest of the level being converted, then its own 4 to 5 minutes.

The campaign menu has no place for per-level state: its level list is the globals tag's lists (`game_core::campaigns::extend`) with each level's name and picture. A "converting" mark would go on the level's name there, read from `level_imports`; it is not drawn.

Halo 1 is one unit for every source (`h1_import_package.rs`, `UNIT`), so its import has no level to leave for later and runs whole before boot. Its store records each source as it finishes under a version written as the run starts, so a start stopped part way keeps the levels it finished and the next one converts only the rest ([asset-store.md](../h1/asset-store.md), "Import CLI").

### A level that fails

A level whose conversion fails keeps the import it had, whatever failed: a structure, the scenario, a pack that did not write, a panic. The import says `<stem>: the new import failed; the level still plays as it was imported before`, and the failure is listed in `errors.txt` with its cause. A level with no earlier import is not entered.

| Part of the earlier import | How it stays | Code |
|---|---|---|
| its tags | a conversion never writes over a tag file: a changed tag is stored as a variant beside it | `h1_store::Store::put` |
| its entry (`levels/<stem>.toml`) | replaced only by a level that converted; put back when the new level's packs fail after its entry is in | `Store::refuse_conversion`, `Store::put_back_level` |
| its texture packs, water packs and import lightmap bundles | linked into `<data>/h3/earlier/<stem>/` before the level converts and put back when it fails; the links go when it succeeds | `h3_store_earlier::Earlier` |

A run that is stopped leaves the links. The next conversion of the level puts them back first when the level's entry is still the one they were held with, and drops them when it is a newer one. A level whose files cannot be held is not converted.

### Stale BSP folders

A converter that composes a level differently, or a level with fewer BSPs, leaves `<data>/materials/<map>-bsp<N>/` and `<map>-source-bsp<N>/` folders the next import does not write. After a map imports with no failure, `h3_store_bsp_dirs::sweep` removes that map's folders under `<data>/materials/` that the run wrote nothing into.

| Case | Removed |
|---|---|
| every BSP of the deferred packs' output (`<map>`, or `<map>-source` for a composed campaign) has a folder written this run | each of the map's `-bsp<N>` and `-source-bsp<N>` folders with no file written this run, each named on the console |
| a BSP's lighting or texture pack did not write, the map failed or was refused, or the map had no deferred job | nothing |

The same import removes the map's Halo 3 import lightmap bundles (`<data>/lightmaps/<map>-bsp<N>/<hash>.h2lm`, a manifest with the import tier) written before the run, such as one of a BSP the level no longer has. Our own bakes share those folders and stay.

After every run, `h3_store_bsp_dirs::sweep_unlisted` removes the `materials/` folders and the import bundles of each map with no level entry (`<data>/tags/halo3/levels/<map>.toml`). A map this run tried and left unlisted goes at once. Any other goes when nothing was written there in the last hour (`SWEEP_GRACE`), so a map another process is converting stays. A store that lists no Halo 3 level removes nothing.

An import reads none of these folders of an earlier run: a skipped map is known by the store's recorded hash, and a resumed or batched run (`convert_batches`) converts the maps it is given from the disc.

## Not verified

- The Deflate wrapper on every page kind ([bitmaps.md](bitmaps.md), "Not verified").
- Whether the engine draws Halo 3 polygon and object counts at frame rate. Halo 3 levels and models carry several times Halo 2's triangles; slice 12 measures it.
