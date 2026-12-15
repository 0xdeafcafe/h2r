# Campaign Evolved geometry evidence

Supports [geometry](../geometry.md).

## 2026-12-15: wide render and retail collision

Commit: `290e688c4d`. Method: inspect `docs/engine/wide-geometry.md` at Admission and `level-geo/src/twin.rs`; check `native-render/src/load.rs`'s `wide_collision`. The twin with no collision writer leaves the `sbsp` collision and MOPP in place and writes no wide collision or path refs. The wide collision loader returns none when that block is absent. `GeoCaps::BUILT` refuses a placed wide collision block because `hit_readers`, `physics` and `guest_planes` are false, and refuses path refs because `hit_readers` is false.

The stand-in has eight triangles, 24 independent render vertices and one material. Its collision is built with `collision_build::Limits::STRUCTURE`. The wide-render test uses 22,000 repeated invented triangles, 66,000 independent vertices and indices, and a declared limit of 66,000. The assembled-map test also installs this large render over the stand-in's retail collision to exercise the reader; that mismatched pair is a format test, not a level. Run `scripts/agent-build cargo check -p evolved-convert --tests`, then `scripts/agent-build cargo xtask test -p evolved-convert`. These are host-reader checks, not a game boot or a measurement of E10.

The public `scenario_structure_bsp.json` from [camden-smallwood/definitions](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved) names `clusters`, `cluster portals`, `materials`, `pathfinding data`, and `render geometry` on the root. Render geometry names meshes, compression information, per-mesh temporary data and an API resource; the temporary data names raw vertices and 16- and 32-bit indices. This survey reads the definition only, not decoded E10 records.
