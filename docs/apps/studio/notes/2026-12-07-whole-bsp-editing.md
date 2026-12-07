# Whole-BSP editing: plan

Evidence and plan for [bsp-editing.md](../bsp-editing.md#the-whole-bsp).
The design page says what the code does; this note says why, what is not
built and what could go wrong.

## 2026-12-07: the owner's ask, and the code it meets

Branch `lane/bsp-whole`, from `4925953d2d`. Method: reading
`crates/apps/studio/src/app/bsp_edit.rs`, `app/bsp_areas.rs`,
`app/modeling.rs`, `ui/areas.rs`, `ui/bsp_edit.rs`, `viewport/bsp_area.rs`,
`crates/tools/geometry-edit/src/session.rs`, `bsp_step.rs`, `areas.rs`,
`crates/tools/mesh-edit/src/{mesh,op,ops/sculpt}.rs` and
`crates/tools/collision-build/src/rebuild.rs`. Timings below were not
measured: no coagulation map was at hand.

The ask: open the whole BSP as one mesh, retexture it, paint its textures
in place, remodel it with Blender-style tools. The use case: "highlight
the top of the almost-square mountain on coagulation and just curve it."

### What exists

| Piece | Where | State |
|---|---|---|
| One cluster as a `Mesh`, one op log, one `GeometrySession` over many opened targets | `geometry-edit::GeometrySession` | Many targets can be open at once; the window shows one (`active`) |
| Level collision, portals, pathfinding rebuilt from every edited cluster of a structure | `session::stroke_collision`, `level_rebuild`, `collision_build::rebuild` | Whole-structure already: one rebuild covers all edited clusters |
| Every cluster open drawn live | `GeometrySession::previews` | One `Preview` per open structure target |
| The Blender-style panel, keys, gizmo | `ui/modeling/tools.rs`, `app/mesh_tool.rs`, `viewport/mesh_tool.rs` | Bound to `session.active`, one mesh |
| Per-face material index, `MeshOp::SetMaterial` | `mesh-edit` | No picker in the window |
| UV projections and island moves | `ui/uv.rs`, `MeshOp::Uv*` | One mesh at a time |
| Bitmap painting | `app/textures.rs`, `texture_editor.rs`, `bitmap-edit` | By bitmap tag; no brush onto a surface |
| Sculpt brush | `MeshOp::Sculpt` | One cluster; refines faces (changes counts) |
| Lightmap rebake note | `bsp_step::lightmap_stale` | Per cluster, counted |

### Gaps

1. No way to see or select more than one cluster, and every command
   names one target.
2. `Mesh::apply` clones the whole mesh; `apply` rebuilt the level after
   every edit once any rebuild had happened, selections included.
3. Opening a cluster reads the structure's render data, tag bytes,
   level and lightmap once per cluster (hundreds of times for a BSP).
4. No proportional (soft) edit, no smooth or round-off, no select by
   normal, no grow or shrink across clusters.
5. No material picker, no per-surface painting, no map-local copy of a
   shared bitmap.

### Design

Keep the cluster split. Each cluster stays one `Mesh`, one section and one
write, so every save path, the write classes and the lightmap bucket
checks stand. A whole-BSP edit is a **fan-out**:

```text
bsp.whole.* ─► WholeAction ─► geometry_edit::whole  (reads every cluster)
                                   │ one MeshOp list per cluster
                                   ▼
              GeometrySession::apply_many  (one undo step, one rebuild)
                                   ▼
        each cluster's mesh ─► Preview (only changed ones re-exported)
```

- **Seams.** Clusters do not share vertices; the copies along a seam are
  separate. `whole` keys vertices by position (1 mm) and computes every
  new place from position and the selection alone (soft edits) or once
  per welded group (smoothing, brush). Both copies land together, so no
  crack opens. `MeshOp::MoveVerts` carries the result into each cluster's
  op log, so undo, replay and save need nothing new.
- **Topology ops** (extrude, delete, subdivide) run per cluster on that
  cluster's selection. A cut on one side of a seam leaves a T-junction
  with the other side. Not handled: see Risks.
- **Performance** (about 15k faces on coagulation, a few hundred
  clusters). Dirty regions are the clusters: an edit touches only
  clusters with a selection or a moved vertex; the rest keep their
  `Arc<Mesh>`. `classify`'s export is cached per mesh (`Weak` identity),
  so a preview redraw re-exports only changed clusters. The structure's
  data is read once for all clusters (`open_structure`). A selection-only
  step no longer rebuilds the level, and the rebuild reads only clusters
  whose log holds a surface op. The viewport re-uploads one preview per
  changed cluster, not the BSP: GPU buffers are per cluster and updated in
  place by the existing preview path. A drag's steps merge and rebuild the
  level once when sealed.

### Phases

| Phase | What | State |
|---|---|---|
| 1a | `open_structure`, `apply_many`, the classify cache, `MoveVerts` | built, tested |
| 1b | `geometry_edit::whole`: soft transform, raise, smooth, round off, brush, select by normal / grow / shrink / linked / sphere | built, tested on two clusters with a seam |
| 1c | `bsp.whole.*` and the strip in the Geometry tool | built, tested on the invented map |
| 1d | Viewport: click, box, lasso and paint selection; the keymap; G/R/S as a live drag with axis constraints and typed numbers; the gizmo; proportional editing with the falloff circle and the wheel changing its radius | built; the drag and keys tested through `bsp.whole.drag` and `bsp.whole.key`, the gestures not run in a window |
| 2 | Retexture: the BSP's materials read at open (`bsp.whole.materials`), a picker with search in the strip, `set_material` by index or shader name | built, tested on the invented map. Adding a shader the BSP lacks (a grown materials block) and UV tools on the whole selection are not built |
| 3 | Paint through UVs onto the face's base map (`bsp.whole.paint`, P in the World), saved into a package as a `raw` patch | built, tested on the invented map. A map-local copy of a shared bitmap, a separate paint layer and the Edit in this map / everywhere choice are not built: the paint lands in the shader's bitmap |
| 4 | Re-clustering when an edit moves faces across a cluster's volume; T-junction repair; sculpt brush with refinement across clusters | not built |

### Risks

- **Lightmaps.** Edited faces get `LIGHTMAP_STALE`; the tab says "Needs
  rebake" with the count. A rebake runs on the background bake lane
  (`lane/bake-incremental`); this lane only reports the count. A bucket-lit
  cluster keeps its vertex count and order, so an extrude or subdivide on
  one is refused by name at save (`bucket_lit`), where a move is not.
- **Collision rebuild time.** `Level::rebuild` compiles the level whole
  and rebuilds the MOPP. It is not measured here. It runs once per step
  (not per cluster) and once per sealed drag. If it is seconds on
  coagulation, the soft-edit drag needs a preview without collision and a
  rebuild on release: `apply_many` already defers with `merge`.
- **Seams.** Subdividing selected edges cuts them in one cluster only.
  Smoothing then moves the new vertex while the neighbour's edge stays:
  a hairline T-junction. Phase 4 cuts the twin edge with it.
- **Instances.** Their own collision is not rebuilt; with Keep collision
  in step a surface edit of one is refused. Opening them is optional.
- **Shared bitmaps.** Painting writes the shader's bitmap, which every
  face with that shader shows; Save writes it into a package as a `raw`
  patch, so no shared map file is written. A face-only paint needs a
  copied bitmap and shader (not built).
- **Re-clustering.** A face moved out of its cluster's bounds keeps its
  cluster; the cluster's bounds grow to hold it. The visibility
  (portals, cluster membership of a point) is the level's own and is
  rebuilt only as far as `level_rebuild` follows it.
- **Verification.** No game run has loaded a saved whole-BSP edit.

## How to repeat

`cargo xtask test -p geometry-edit -p studio` (the tests named in
[bsp-editing.md](../bsp-editing.md)); `bsp.whole.open` on the invented
level map, then `bsp.whole.select`, `bsp.whole.shape`.
