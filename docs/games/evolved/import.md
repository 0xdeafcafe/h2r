# Campaign Evolved in the tag store

Status: Partly built. E10 uses a stand-in structure and the Halo 2 campaign player.
Code: `crates/games/evolved-import` (geometry input and store writer), `crates/apps/cli/src/evolved_import_cmd.rs` (`h2 import evolved`), `crates/tools/workspace/src/level_sandbox.rs` (build on load).
Switch: `--data DIR` selects the data root. `H2_LEVEL` selects the level in `h2 serve` or `h2 run` ([switches](../../runtime/switches.md)).

## Pipeline

```text
e10_stand_in() -> LevelGeometry -> structure writer -> scenario and BSP tags
                                                     -> evolved/levels/e10.toml
                             game <- Halo 2 image <- store build on load
```

`evolved_import::LevelGeometry` holds named BSPs. Each BSP holds named
material groups with position-only triangles in Halo 2 world units.
The axes are X forward, Y left and Z up. A triangle's vertices are
counterclockwise from the front.

The importer gives the stand-in
structure to the shared [structure tools](../../apps/studio/blockout.md)
and writes the scenario and structure keys under `evolved\\` in the
store.

The level record at `<data>/tags/evolved/levels/e10.toml` selects
the Halo 2 sandbox. The entry uses the store's official-source classification.
The [store game registry](../../dev/multi-game.md#level-sources)
associates the folder and map name with the host's Halo 2 tag format.

## Import and open E10

Extract the Halo 2 store into the selected data root first. The importer
uses its campaign globals, player and placeholder materials.

```sh
h2 import evolved e10 --data "$H2_DATA"
h2 play --level evolved/e10 --data "$H2_DATA"
```

Studio's source picker recognizes the Campaign Evolved Paks folder.
E10's source container is `pakchunk510-Windows.utoc`. The stand-in
import needs only the Halo 2 store. [Campaign Evolved containers](containers.md)

## Source scenario

Pass the container and the runtime definitions directory to read the
source scenario alongside the stand-in.

```sh
h2 import evolved e10 --container "$EVOLVED_UTOC" --definitions "$EVOLVED_DEFINITIONS" --data "$H2_DATA"
```

`evolved_import::source` uses the [typed decoder](tags.md) to file
`<data>/tags/evolved/levels/e10/source-scenario.json`. This file carries
the BSP order and bounds, zone masks, starts, placements with resolved
palette references, and trigger volumes. The stand-in's playable scenario
keeps its generated start until the matching source structures are available.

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
| Decoded E10 geometry | Consume the structure produced by `evolved-convert` on the [wide geometry path](../../engine/wide-geometry.md) |
| Source scenario | Starts, placements and volumes read through `evolved-tags`; host scenario conversion needs the matching source structures |
| Studio | Route the installed store entry through Studio's level opener |
| Campaign content | Decode textures, lighting, scripting, encounters, audio and mission progression |
