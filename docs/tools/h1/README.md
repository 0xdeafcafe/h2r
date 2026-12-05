# Halo 1

Halo 1 (Halo: Combat Evolved, Xbox) running in the Halo 2 engine. We don't
port Halo 1 engine code or recompile Halo 1's XBE: Halo 1's data is read
from your own disc image (`disc/halo1.iso`), converted once into the tag
store, and each level is built for the chosen sandbox when it loads
([asset-store.md](asset-store.md)). Where the two engines differ, Halo 2's
wins, except for health and the HUD. No game data goes in the
repo.

To play: put `halo1.iso` next to `halo2.iso` and run `cargo h2 play
disc/halo2.iso`. The first start imports the disc into the tag store
([asset-store.md](asset-store.md), "Import CLI").

Each doc's status line is the current word on how far its part got.

## The game side

| Doc | What | Crates |
|---|---|---|
| [campaign.md](campaign/campaign.md) | The plan for Halo 1's campaign: decisions, pipeline, order of work, the ten levels, importing | `h1campaign`, `cli::h1_import` |
| [asset-store.md](asset-store.md) | Halo 1 in the tag store: the import, the sandbox table, levels built on load, the `game.sandbox` setting | `h1store`, `workspace`, `vfs` |
| [multiplayer.md](multiplayer/multiplayer.md) | The multiplayer maps and the Halo 1 sandbox | `h1convert` |
| [campaign-picker.md](../../extensions/h1-runtime/campaign-picker.md) | How 1.0's menus list campaign levels, the campaign picker and per-campaign progress | `boot` |
| [parity.md](../../extensions/h1-runtime/parity.md) | Headless behavioural checks for Blood Gulch and a30 against the Halo 1 disc | `agent`, `h1objects`, `cli` |
| [health.md](../../extensions/h1-runtime/health.md) | Halo 1's health model: no body regeneration, health packs, the meter | `boot` |
| [hud.md](../../extensions/h1-runtime/hud.md) | Halo 1's HUD on a level built for Halo 1's sandbox | `boot` |

## Reading and converting Halo 1 data

Read [map-format.md](assets/map-format.md) first: the others build on its
reader.

| Doc | Tags | Crate |
|---|---|---|
| [map-format.md](assets/map-format.md) | Cache files (v5, zlib) | `h1map` |
| [models.md](objects/models.md) | `mode`, `antr` to Halo 2 `mode`, `jmad` | `h1models` |
| [bitmaps.md](assets/bitmaps.md) | `bitm` and lightmap pages | `h1bitmaps` |
| [sounds.md](assets/sounds.md) | `snd!` to Halo 2 `snd!` and the `ugh!` gestalt | `h1sounds` |
| [objects.md](objects/objects.md) | `weap`, `proj`, `eqip`, `bipd`, `vehi`, `coll`, `phys` | `h1objects` |
| [role-audit.md](objects/role-audit.md) | Halo 2 values left in converted tags (role words, counterpart references), each allowed or a bug | `h1objects` |
| [ai.md](ai/ai.md) | Actors, encounters, command lists to Halo 2's scenario AI | `h1ai` |
| [ai-control.md](../../extensions/h1-runtime/ai-control.md) | Encounter script controls bound to Halo 2 evaluators; orders and migration | `h1scripts`, `h1ai` |
| [scripts.md](campaign/scripts.md) | Campaign scripts to Halo 2 builtins and nodes | `h1scripts` |
| [script-builtins.md](../../extensions/h1-runtime/script-builtins.md) | Unit, object and miscellaneous script builtins: retail equivalents and the hooks on converted campaign maps | `h1scripts`, `boot` |
| [sky.md](assets/sky.md) | `sky ` | `h1sky` |
| [text.md](campaign/text.md) | `ustr`, `hmt ` to Halo 2 `unic` | `h1text` |

The Halo 2 formats they convert into are in [../formats/](../../formats/),
starting with [map-format.md](../../formats/map/map-format.md). The editor opens
and converts Halo 1 maps too ([editor-guide.md](../../apps/studio/guide/editor-guide.md)).
