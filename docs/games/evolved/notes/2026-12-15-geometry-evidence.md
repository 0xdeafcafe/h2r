# Campaign Evolved geometry evidence

Supports [geometry](../geometry.md).

## 2026-12-15: collision-derived grey box

Commit: `ce87d589d5`. Method: `e10_census` and the install-gated `evolved-convert` tests, with the paths and commands below. The parser branch is merged at `af9c34a056`.

BSP 9's first instance definition has 68 planes, 56 collision surfaces, 90 edges and 36 vertices; its `render bsp`, separate `surfaces` and triangle-mapping blocks are empty. Its first vertex is `[-1.9804788, -12.366538, -0.75094074]`; the first surface uses material 0 and begins at edge 0. Its collision rings fan to 68 triangles.

Across all eleven BSPs, every instance definition has a nonempty `collision info.surfaces` block. Every definition's `render bsp`, separate `surfaces` and `surface to triangle mapping` blocks are empty.

BSP 1 yields 942,197 grey-box triangles, 2,826,591 independent vertices and indices, and nine material parts after duplicate removal. Its 771 source definitions and 1,852 placements avoid the 880,397-surface flattened collision BSP. The largest source definition has 6,590 surfaces, below the 8,191-surface instance-physics key limit. The writer reports 4,176 pathfinding-only source surfaces, one negligible source polygon and 4,220 coincident two-sided source polygons in the definition-level loss counts; these counts do not multiply by placements.

BSP 9 yields 174,999 grey-box triangles, 524,997 independent vertices and indices, and ten material parts after duplicate removal. Its largest source definition has 1,924 surfaces. The converter keeps the original collision tree when it can represent it and rebuilds definitions containing pathfinding-only faces without those faces. Coplanar overlaps it cannot disjoint cause a named refusal.

With both install variables set, `scripts/agent-build cargo xtask test -p evolved-convert` passes all eleven tests. The install test constructs a map for each BSP, writes the retail structure and instance collision, produces a wide twin, and reads the wide section and an instance collision BSP through host readers. This is not a game boot or a visual check.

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

## 2026-12-15: E10 store import and game check

Commit: `8c23812d6b`. The proof data directory used an isolated copy of the
extracted Halo 2 store with Halo 1 object tags installed. `EVOLVED_UTOC` named
`pakchunk510-Windows.utoc`. The definitions directory held `scenario.json`
and `scenario_structure_bsp.json`.

```sh
h2 import evolved e10 --container "$EVOLVED_UTOC" --definitions "$EVOLVED_DEFINITIONS" --data "$H2_DATA"
```

The import published 11 BSPs with 3,193,120 render triangles. Its collision
count of 1,009,029 is the source polygons across the structure and collision
definitions before the reported conversion losses. The scenario and object
counts match the [scenario evidence](2026-12-15-e10-scenario-preview.md).

| Geometry conversion report | Count |
|---|---:|
| Pathfinding-only surfaces excluded from rebuilt collision | 13,972 |
| Coincident two-sided polygons deduplicated in render | 14,214 |
| Negligible polygons omitted from render | 6 |
| Unreachable metadata bytes discarded when extracting the twin | 414 |

The CLI names the affected BSPs in its import report. The temporary twin
uses the store campaign size limit and retains the MOPP and collision
definitions in each structure tag.

The windowed run reused the clang image at `H2_OPT=1`. The debug guest
live-in diagnostic ran in warn mode.

```sh
H2_TIER=clang H2_OPT=1 H2_GUEST_LIVE_IN=warn H2_OBJ_CACHE="$HOME/Library/Caches/h2recomp/obj" H2_AGENT="$E10_SOCKET" h2 play "$HALO2_ISO" --level evolved/e10 --out "$H2_IMAGE" --data "$H2_DATA" --no-import --no-movies --no-audio
```

```sh
h2 agent --socket "$E10_SOCKET" session.methods
h2 agent --socket "$E10_SOCKET" --timeout 120 session.wait '{"until":{"phase":"gameplay","map_ticks":60},"timeout_ms":115000}'
h2 agent --socket "$E10_SOCKET" --timeout 15 session.status
h2 agent --socket "$E10_SOCKET" --timeout 15 host.quit '{}'
```

The game built and opened a 511,483,392-byte campaign image. The last
responsive status named `evolved_e10`, BSP 0, campaign mode, and
`loading` at stage `sets` (70%, map tick 0). The game logged native
world setup and guest spawn and cluster-visibility calls after that status.


The gameplay wait and the next status call returned socket error 35.
`host.quit` acknowledged the close at the same map tick. The run yielded no
gameplay, spawn, movement or spawn screenshot evidence.

The proof logs are `e10-wide-import.log`, `e10-wide-play.log` and
`e10-wide-agent.log` in the session's persistent evidence directory.
