# Campaign Evolved geometry evidence

Supports [geometry](../geometry.md).

## 2026-12-15: E10 mesh and collision census

Commit: `0fc0d78742`, with parser merge `51c71b1665`. On the owner's install, `EVOLVED_PAKS` names `Meteorite/Content/Paks` and `EVOLVED_DEFINITIONS` the external `haloce_evolved` definitions. Build `scripts/agent-build cargo build -p evolved-convert --example e10_census`, then run `target/debug/examples/e10_census` with those variables. The install-gated `scripts/agent-build cargo xtask test -p evolved-convert` reads all eleven BSP tags.

All eleven have a nonempty `meshes` block and an empty `per mesh temporary` block. Thus the raw vertices and raw 16- and 32-bit indices in that block are absent. Their `api resource` fields are 20-byte `Value::Raw` values, including the empty resource chunks described in [tag evidence](2026-12-15-tag-payload-evidence.md); they do not supply decoded vertex or index buffers. This is not a census of other Unreal packages.

BSP 1's payload is 46,706,596 bytes. It has 772 meshes, 858 parts, 1,852 placements and 771 instance definitions. Its inline structure collision has 65 surfaces, 124 edges, 61 vertices and 22,447 planes; the extracted 65 faces compile with no drops.

Summing the source collision faces of every referenced instance gives 880,397 surfaces, 1,354,364 edges and 464,785 vertices with no unresolved definition references. Those sums describe a hypothetical flattening before collision splits and exceed retail's 32,767 surface and 65,535 edge and vertex limits. Keeping each instance as an instance avoids that particular aggregate limit, but the writer does not yet do so.

The E10 container's `Levels/Halo1/Solo/Extra/E10/E10.umap` has names for static-mesh and terrain actors, and its sibling `E10.ubulk` is 198,009,344 bytes. The map name table alone does not establish which assets contain the BSP's geometry or how to decode them.

## 2026-12-15: wide render and retail collision

Commit: `290e688c4d`. Method: inspect `docs/engine/wide-geometry.md` at Admission and `level-geo/src/twin.rs`; check `native-render/src/load.rs`'s `wide_collision`. The twin with no collision writer leaves the `sbsp` collision and MOPP in place and writes no wide collision or path refs. The wide collision loader returns none when that block is absent. `GeoCaps::BUILT` refuses a placed wide collision block because `hit_readers`, `physics` and `guest_planes` are false, and refuses path refs because `hit_readers` is false.

The stand-in has eight triangles, 24 independent render vertices and one material. Its collision is built with `collision_build::Limits::STRUCTURE`. The wide-render test uses 22,000 repeated invented triangles, 66,000 independent vertices and indices, and a declared limit of 66,000. The assembled-map test also installs this large render over the stand-in's retail collision to exercise the reader; that mismatched pair is a format test, not a level.

Run `scripts/agent-build cargo check -p evolved-convert --tests`, then `scripts/agent-build cargo xtask test -p evolved-convert`. These are host-reader checks, not a game boot or a measurement of E10.

The public `scenario_structure_bsp.json` from [camden-smallwood/definitions](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved) names `clusters`, `cluster portals`, `materials`, `pathfinding data`, and `render geometry` on the root. Render geometry names meshes, compression information, per-mesh temporary data and an API resource; the temporary data names raw vertices and 16- and 32-bit indices. This survey reads the definition only, not decoded E10 records.
