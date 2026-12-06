# Halo 1

Halo 1 (Halo: Combat Evolved, Xbox, plus Halo PC's six levels and community
Custom Edition maps, all in Custom Edition's format) runs in the
Halo 2 engine. No Halo 1 engine code is ported and the Halo 1 XBE is not
recompiled: its data is read from your own disc image, converted once into the
tag store, and each level is built for the chosen sandbox when it loads. Where
the engines differ Halo 2's wins, except for health and the HUD. No game data
goes in the repo.

## The pipeline

```mermaid
flowchart LR
  D["halo1.iso / CE maps"] -->|"h2 import halo1"| S["tag store: halo1\ keys + levels/"]
  H2["halo2.iso"] -->|"h2 tags extract"| S
  S --> B["build on load: closure + sandbox table"]
  X["game.sandbox: native / halo1 / halo2 / halo3 / custom"] --> B
  B --> M["level map image"] --> G["game (h2 play)"]
```

| Stage | What | Page |
|---|---|---|
| read | cache files, bitmaps, sounds, models, objects, AI, scripts, text, skies | the "Data pages" below |
| import | assets once per key, then objects, then each level, into `halo1\` | [asset-store.md](asset-store.md) |
| sandbox | a data table of roles (weapon, vehicle, cast) per game | [asset-store.md](asset-store.md), "The sandbox table" |
| build | a map per (level, sandbox), kept by its `LevelId` | [asset-store.md](asset-store.md), "Build on load" |
| run | Halo 2's engine, Halo 1's health and HUD, native Halo 1 shaders and physics | the "Runtime pages" below |

## Import and play

Put `halo1.iso` next to `halo2.iso`, extract Halo 2 into the store once, then:

```sh
h2 import halo1 --data <data dir> --only bloodgulch        # one level; omit --only for all
h2 play disc/halo2.iso --level bloodgulch --set game.sandbox=native
cargo h2 play disc/halo2.iso                               # first start imports the disc itself
```

`--set game.sandbox=<native|halo1|halo2>` picks whose items and rules a level
runs with ([asset-store.md](asset-store.md), "Settings"). Check an import with
`h2 h1 store status` and `h2 h1 store errors`; every flag is in "Import CLI"
of [asset-store.md](asset-store.md).

## Data pages (`docs/tools/h1/`)

Read [map-format.md](assets/map-format.md) first: the others build on its
reader.

| Page | What | Crate |
|---|---|---|
| [asset-store.md](asset-store.md) | the store, sources and dedup, the sandbox table, build on load, `game.sandbox`, the import CLI | `h1store`, `workspace` |
| [asset-store-levels.md](asset-store-levels.md) | a level as store tags and the closure test | `h1convert`, `h1campaign` |
| [level-cards.md](level-cards.md) | menu pictures rendered from each level by Studio | `workspace`, `cmd-h1` |
| [map-format.md](assets/map-format.md) | cache files, Xbox v5 and Custom Edition | `h1map` |
| [bitmaps.md](assets/bitmaps.md) | `bitm` and lightmap pages | `h1-assets` |
| [sounds.md](assets/sounds.md) | `snd!` to Halo 2 `snd!` and the `ugh!` gestalt | `h1-assets` |
| [sky.md](assets/sky.md) | `sky ` to Halo 2 skies, fog, lights | `h1-assets` |
| [models.md](objects/models.md), [models-animation.md](objects/models-animation.md) | `mode`, `antr` to Halo 2 `mode`, `jmad` | `h1-assets` |
| [objects.md](objects/objects.md), [objects-build.md](objects/objects-build.md), [objects-build-weapons.md](objects/objects-build-weapons.md), [objects-tests.md](objects/objects-tests.md) | `weap`, `proj`, `eqip`, `bipd`, `vehi`, `coll`, `phys` as Halo 2 tags | `h1objects` |
| [rebuild.md](objects/rebuild.md), [rebuild-effects.md](objects/rebuild-effects.md), [rebuild-vehicles.md](objects/rebuild-vehicles.md) | objects written from typed definitions, not patched templates | `h1objects` |
| [role-audit.md](objects/role-audit.md) | Halo 2 values left in converted tags, each allowed or a bug | `h1objects` |
| [ai.md](ai/ai.md), [ai-conversion.md](ai/ai-conversion.md) | actors, encounters, command lists to Halo 2 scenario AI | `h1ai` |
| [campaign.md](campaign/campaign.md), [campaign-levels.md](campaign/campaign-levels.md) | the campaign plan and the ten levels | `h1campaign` |
| [scripts.md](campaign/scripts.md), [scripts-levels.md](campaign/scripts-levels.md) | campaign scripts to Halo 2 builtins and nodes; level data and dialogue | `h1scripts` |
| [text.md](campaign/text.md) | `ustr`, `hmt ` to Halo 2 `unic` | `h1text` |
| [multiplayer.md](multiplayer/multiplayer.md), [-convert](multiplayer/multiplayer-convert.md), [-sandbox](multiplayer/multiplayer-sandbox.md), [-structure](multiplayer/multiplayer-structure.md), [-vehicles](multiplayer/multiplayer-vehicles.md) | multiplayer maps and the Halo 1 sandbox | `h1convert` |

## Runtime pages and rewrites

| Page | What |
|---|---|
| [campaign-picker.md](../../extensions/h1-runtime/campaign-picker.md) | menus list campaign levels; per-campaign progress |
| [parity.md](../../extensions/h1-runtime/parity.md) | headless behaviour checks for Blood Gulch and a30 against the disc |
| [health.md](../../extensions/h1-runtime/health.md) | Halo 1's health model: no regeneration, health packs, the meter |
| [hud.md](../../extensions/h1-runtime/hud.md), [hud-weapons.md](../../extensions/h1-runtime/hud-weapons.md) | Halo 1's HUD and weapon HUDs on a level built for its sandbox |
| [ai-control.md](../../extensions/h1-runtime/ai-control.md) | encounter script controls bound to Halo 2 evaluators |
| [script-builtins.md](../../extensions/h1-runtime/script-builtins.md) | unit, object and misc script builtins and their hooks |
| [shared-map.md](../../extensions/h1-runtime/shared-map.md) | design: one shared Halo 1 cache so the sandbox works on every map |
| [h1-physics.md](../../rewrites/h1-physics.md) | Halo 1 vehicle and biped physics as a native step (`sim-h1`) |
| [h1-shaders.md](../../rewrites/native-render/h1-shaders.md) | Halo 1's nine shader families drawn natively |

Dated evidence is in [notes/](notes/). The Halo 2 formats these convert into
are in [../../formats/](../../formats/), starting with
[map-format.md](../../formats/map/map-format.md). The editor opens and
converts Halo 1 maps too ([editor-guide.md](../../apps/studio/guide/editor-guide.md)).

## What's left

| Area | Gap | State | Page |
|---|---|---|---|
| Import | Xbox disc import on real data | written, not run end to end; CE import is run | [asset-store.md](asset-store.md) |
| Import, PC | Halo PC and Yoyorast Island V2 import on real data | written, not run end to end (`pc`, borrowed resource maps, text donors) | [asset-store.md](asset-store.md) |
| Import, PC | Ogg Vorbis sounds (41 in Halo PC's `sounds.map`; `plasma_cannon_overheat` has no Xbox twin) | decoded and stored as Xbox ADPCM; the fuel rod gun's overheat not heard in a run | [sounds.md](assets/sounds.md) |
| Import, PC | `infinity_sign_bump`, the one PC `P8Bump` image | expands through the Xbox disc's palette; without the disc, a named error; `haloce.exe`'s own table not checked | [bitmaps.md](assets/bitmaps.md#p8-bump-on-halo-pc) |
| Import, PC | three text paths no `ui.map` holds (both `pause_game_options`, `var_kill_penalty`) | said once per map, not converted; a level that reached one is named | [text.md](campaign/text.md) |
| Import, PC | retail Halo PC (cache version 7) maps | refused by name; none at hand | [map-format.md](assets/map-format.md#halo-pc-maps) |
| Import | build time on a miss, stored `snd!`/`unic`/`sky ` read-back, package set over a built level | unmeasured or not applied | [asset-store.md](asset-store.md) |
| Cards | every level card rendered and reviewed | not rendered on the real store | [level-cards.md](level-cards.md) |
| Assets | a10 grey slab (sky over walls when the cryo bay forces sky 0), masked star layers | open | [sky.md](assets/sky.md) |
| Assets | campaign loops in a running game; gestalt 16-bit index limit on a whole level | read back only | [sounds.md](assets/sounds.md) |
| Assets | header flags, type 3 bitmaps | meaning unverified | [bitmaps.md](assets/bitmaps.md), [map-format.md](assets/map-format.md) |
| Objects | Scorpion and Ghost draw partly depending on view angle (Blood Gulch play test) | being fixed | [rebuild-vehicles.md](objects/rebuild-vehicles.md) |
| Objects | weapons lie detached in the world while their unit is seated | open | [objects.md](objects/objects.md) |
| Objects | assault rifle display counting the rounds in a game: the stored model names the digits | needs a re-import and a game run | [objects-build-weapons.md](objects/objects-build-weapons.md) |
| Objects | other object-stage model rules (texture-override permutations) the store's asset-stage `mode` does not apply | unchecked | [objects-build-weapons.md](objects/objects-build-weapons.md) |
| Objects | rebuilt tags built and read back, not run in the game | needs a game run | [rebuild.md](objects/rebuild.md) |
| AI | firing position flag bits, extra area-mask clusters, six unused group masks; vehicle actor variants become plain characters | meanings unknown / not converted | [ai.md](ai/ai.md) |
| Campaign | no level verified by play; a30 ran headless with no input; b40 fits tag memory exactly | unproven | [campaign.md](campaign/campaign.md) |
| Scripts | string literal fix-up, salts, `unit_exit_vehicle` default untested in the engine; 521 unnamed Halo 2 builtins unaligned | unverified | [scripts.md](campaign/scripts.md) |
| Multiplayer | root blocks the engine read does not settle; precision variants; a grown shared map and a Halo 1 view of a retail Halo 2 map in play | unverified | [multiplayer.md](multiplayer/multiplayer.md) |
| Physics | the step is not built past the oracle rig (slice 1 of 19); the game-thread tick, per-vehicle `phys` path and ramming damage unverified | design | [h1-physics.md](../../rewrites/h1-physics.md) |
| Physics | island solve "LIFO block does not fit" | open, in sim-havok | [h1-physics.md](../../rewrites/h1-physics.md) |
| Shaders | slices 1, 2 and 7 (`spla`) built; `schi`, `scex`, `sotr`, `swat`, `soso`, `sgla`, `senv`, `smet` draw the placeholder; first-person parts not built | partly built | [h1-shaders.md](../../rewrites/native-render/h1-shaders.md) |
| Graphics | Rebaked lightmaps: the game's bake reads a store level from its served image; the bundle then carries the sky's sun to Dynamic and Sun Glare | built, not run in a game ([notes/graphics.md](notes/graphics.md)) | [gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md) |
| Graphics | Clouds: each level's sky cloud layer converted at import to `clouds.yaml` | built for two-map cloud shaders, not run on the disc or in a game | [sky.md](assets/sky.md) |
| Graphics | object lighting, and with it object shadows (Retail, High, Ultra) and Vibey's sun shadows: objects take the lightmap texel under them through the leaf runs ([multiplayer-convert.md](multiplayer/multiplayer-convert.md), "Object lighting"); the grey 0.12 the Warthog had was the default lighting of a ray that found no triangle | built, not run in a game | [notes/graphics.md](notes/graphics.md) |
| Graphics | Reflections: Halo 1 water (`swat`) draws the placeholder, so no lake mirror | open | [h1-shaders.md](../../rewrites/native-render/h1-shaders.md) |
| Shared map | one shared Halo 1 cache | design, nothing built | [shared-map.md](../../extensions/h1-runtime/shared-map.md) |
