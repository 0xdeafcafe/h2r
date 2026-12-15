# Campaign Evolved in the tag store

Status: Partial. E10 imports as a collision-derived grey box with the source scenario, wide render geometry and instanced collision. The authored stand-in exercises the same store entry.
Code: `crates/games/campaign-evolved-import` (geometry input and store writer), `crates/apps/cli/src/campaign_evolved_import_cmd.rs` (`h2 import campaign-evolved`), `crates/tools/workspace/src/level_sandbox.rs` (build on load).
Switch: `--data DIR` selects the data root. `H2_LEVEL` selects the level in `h2 serve` or `h2 run` ([switches](../../runtime/switches.md)).

## Pipeline

```text
E10 container -> source scenario + ordered structure BSPs -> LevelGeometry
    -> scenario, retail BSP collision and wide render tags -> level entry
    -> store build on load -> Halo 2 campaign
```

`campaign_evolved_import::LevelGeometry` carries authored triangle soups or decoded
`campaign_evolved_convert::Bsp` values. Both use named BSPs and material groups in
Halo 2 world coordinates. The decoded BSPs also carry source instance
placements and definition-local collision.

The importer builds a [render-only wide twin](geometry.md) and extracts
its structure and `wgeo` tags into the store. The build-on-load path includes
the wide companion named alongside each BSP. The twin keeps retail collision
and MOPPs in the structure tags.

The level record at `<data>/tags/campaign-evolved/levels/e10.toml` selects
the Halo 2 sandbox. The entry uses the store's official-source classification.
The [store game registry](../../dev/multi-game.md#level-sources)
associates the folder and map name with the host's Halo 2 tag format.

## Import and open E10

Extract the Halo 2 store into the selected data root first. The importer
uses its campaign globals, player and placeholder materials.

```sh
h2 import campaign-evolved e10 --data "$H2_DATA"
h2 play --level campaign-evolved/e10 --data "$H2_DATA"
```

Studio's source picker recognizes the Campaign Evolved Paks folder.
E10's source container is `pakchunk510-Windows.utoc`. The stand-in
import needs only the Halo 2 store. [Campaign Evolved containers](containers.md)

## Source scenario

Pass the container and the runtime definitions directory to import the
source scenario and collision-derived geometry in source coordinates. Extract
Halo 1 into the same store with `h2 import halo1` to supply object
counterparts. To populate the object tags for a10, a50 and b30 from the
original Xbox disc, run the targeted campaign import against the same
extracted Halo 2 store.

The E10 crate,
corridor-door and terminal paths are absent from their Xbox tag indexes.
[Halo 1 campaign conversion](../h1/campaign/campaign-levels.md)

```sh
h2 import halo1 "$HALO1_ISO" --disc "$HALO2_ISO" --data "$H2_DATA" --only a10 --only a50 --only b30 --no-cards
```

```sh
h2 import campaign-evolved e10 --container "$CAMPAIGN_EVOLVED_UTOC" --definitions "$CAMPAIGN_EVOLVED_DEFINITIONS" --data "$H2_DATA"
```

`campaign_evolved_import::source` uses the [typed decoder](tags.md) to file
`<data>/tags/campaign-evolved/levels/e10/source-scenario.json`. It carries source BSP
order and bounds, zone masks, starts, placements and trigger volumes. The
writer opens the BSP containing insertion zero's first player at Halo 2
BSP slot zero and keeps the remaining BSPs in source order. It writes the
source start positions, yaw and BSP indices.

The writer binds placement palette paths to the installed `halo1\` tag
namespace. It tries the source path, its CE spelling, and specific path
aliases for renamed CE objects.

When a match is missing, a curated stand-in
can supply a stored Halo 1 object for known E10 palette paths. The command
reports placed, substituted and omitted counts by source class and names
each substitution and missing path.
[Scenario preview evidence](notes/2026-12-15-e10-scenario-preview.md)
Boxes with valid attachments become Halo 2 trigger volumes. The writer
links immediate kill triggers to their converted boxes and uses generated
labels for numeric source object and trigger names.

The report names sector volumes, missing attachments, delayed kill
triggers, safe zones and unsupported start metadata. It also names each
zone set. Zone sets describe resident BSP masks, while Halo 2 transitions
need a volume with explicit source and destination BSP indices.

The source scenario's `structure bsps` block orders the structure
references. `player starting locations` provides position, facing and
insertion point. `trigger volumes` carries a transform, extents and
optional sector points. Object placement blocks such as `scenery` and
`vehicles` use their corresponding palettes. [Public scenario definition](https://github.com/camden-smallwood/definitions/blob/main/haloce_evolved/scenario.json)

## Slices

| Slice | State |
|---|---|
| Container and tag framing | [IoStore reader](containers.md) and [level survey](notes/2026-12-15-level-survey.md) |
| E10 store route | Stand-in floor and walls with collision, a generated spawn and placeholder materials |
| Source scenario | Source starts, matching CE placements and named stand-ins, and converted box volumes |
| Source structure | Collision-derived wide render, placeholder materials and retail instanced collision |
| Studio | Route the installed store entry through Studio's level opener |
| Campaign content | Decode textures, lighting, scripting, encounters, audio and mission progression |

## What is left

The source scenario has insertion points, zone transitions, scripts and
script string data, mission dialogue, cinematics and squads. The campaign
script and transition port covers checkpoints and insertion selection.
Dialogue and cinematics need their referenced assets, and squads need
the AI and object ports.

The [geometry converter](geometry.md) derives render triangles from collision
polygons. Source render meshes, materials, lighting, portals and pathfinding
are outstanding. The importer prints each BSP's named losses and counts each
scenario omission by source class and path.

## Stand-in game proof

The clang stand-in reached campaign gameplay and the controller probe walked
three world units with an upward ground normal on all 60 sampled ticks.

The debug live-in checker stopped the placement-respawn call to the object
collector (`bf380`) because it marks EBX live when the collector saves it on
entry. The collector initializes BL before the loop reads it, and the
diagnostic applies regardless of the spawn or placements. The proof ran with
`H2_GUEST_LIVE_IN=warn`, which logs the diagnostic and continues. Release
builds omit the checker. [Runtime switches](../../runtime/switches.md)

## Studio import

In the Imports drawer, choose Campaign Evolved and select E10. **Import**
uses the discovered source `.utoc` or asks for it, and asks for the
definitions directory on first use. The path is remembered in the selected
data root. The list and the selected level show the background stages,
counts, losses and errors; **Open** opens a completed level from the store
over Halo 2 shared maps. The socket methods and their responses are in the
[Studio agent API](../../apps/studio/agent-api/agent-api.md#campaign-evolved-imports).
After the level entry is committed, Studio sweeps superseded store files
under the shared store lock, using the store's grace period. A stopped run
keeps any level entry already committed; a cleanup failure is reported in
the import's progress.

## Grey-box game check

The clang game built and opened the store campaign image. The agent's
last responsive status reported BSP 0 at the sets loading stage and map
tick 0. Gameplay, a source spawn, walking and a spawn screenshot remain
unverified. [Import and game evidence](notes/2026-12-15-geometry-evidence.md#2026-12-15-e10-store-import-and-game-check)
