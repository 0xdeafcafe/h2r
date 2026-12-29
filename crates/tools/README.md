# crates/tools

The tools domain is offline work on game data: the UI-free cores of the editor's tools, and the profiler. Nothing here hooks a running guest. A crate here may depend on its own domain and on `formats`, `recompiler`, `runtime`, `platform`, `engine` and `live`; only `apps` may depend on it. Tests that read a disc are `#[ignore]`d and take the disc paths from `H2_DISC`. The rules are checked by `cargo xtask crate-graph layers --check` and set out in [crate-structure](../../docs/dev/crate-structure.md).

| Crate | What it is |
|---|---|
| [forge-build](forge-build/) | Local Forge document materialisation and kit allocation |
| [editor-core](editor-core/README.md) | The UI-free parts of `h2studio` shared by its tools. |
| [scenario-core](scenario-core/README.md) | A scenario as data: placement blocks, edits, geometry and art, with no session or renderer. |
| [scenario-edit](scenario-edit/README.md) | The scenario placement editor: the session, packages, recipes and the native viewport. |
| [geometry-edit](geometry-edit/README.md) | The Modeling tool's targets, undo and in-place geometry writes. |
| [hopper-edit](hopper-edit/README.md) | The playlist editor's UI-free logic. |
| [hud-edit](hud-edit/README.md) | The HUD editor's UI-free logic. |
| [bitmap-edit](bitmap-edit/README.md) | The Textures tool's canvas: tiled RGBA8 layers, brush, fill, adjust, resample, PNG and undo. |
| [mesh-edit](mesh-edit/README.md) | The modeling kernel: an editable radial-edge mesh, its operations and stable export. |
| [building-kit](building-kit/README.md) | The building tool's core: a level put together into modules (a stretch of wall, a doorway, a flight of stairs), and the modules that close a join. |
| [structure-pack](structure-pack/README.md) | Whole structures cut from a level: the recipe file, the finder that proposes them, and the cut. |
| [join-pieces](join-pieces/README.md) | What goes between two things that stand in a level: what a rough area is joined to, the question a model is asked, its answer checked, and the faces it makes. |
| [level-picture](level-picture/README.md) | One frame of an open level drawn by the renderer with no game: its stages and its look. |
| [level-palettes](level-palettes/README.md) | The palettes a level is filled from: what the disc's maps place, and the loose rocks and plants in their geometry. |
| [level-read](level-read/README.md) | The game's own levels off the disc, for the tools that build with them: structures, materials, rooms and doorways. |
| [path-array](path-array/README.md) | The curve tool's maths: bezier paths, arc length, rotation-minimising frames and piece fitting into placements. |
| [collision-build](collision-build/README.md) | The collision compiler: polygons to a Halo 2 collision BSP; `coll` BSPs as meshes. |
| [perf](perf/README.md) | Sampling profiler, timeline capture and the benchmark harness. |
| [cine-edit](cine-edit/README.md) | The cinematic document: tracks, clips and keys, and the picture at any time. |
| [sound-edit](sound-edit/README.md) | Waveform edits of a package sound as a list, and its permutation files. |
| [workspace](workspace/README.md) | The package build: builders, `Layered` tag sources and `build` onto a map's `TagSet`. |
