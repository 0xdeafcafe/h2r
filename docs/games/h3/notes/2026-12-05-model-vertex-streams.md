# Guardian's render model vertex streams

Dated survey of the vertex buffer declarations Guardian's render models name, by mesh slot.

## 2026-12-05, commit 998015519e

Method: a read-only script port of `h3-map`'s reader (disc partition, header, tag index, `zone`/`play`, resource fixups) walked every `mode` tag of `maps/guardian.map` on the owner's `halo3.iso` and listed each mesh's eight vertex buffer slots with their declaration, stride and element count. Reproduce with `disc_guardian_s_render_models_read_with_their_side_streams` (`crates/games/h3-convert/src/model_tests.rs`).

| Slot | Declaration, stride | Meshes | Elements | Mesh field it goes with |
|---|---|---|---|---|
| 0 | 2 rigid, 24 | 259 | the vertices | `vertex_type` 1 |
| 0 | 3 skinned, 32 | 111 | the vertices | `vertex_type` 2 |
| 0 | 24, 16 | 4 | the vertices | `vertex_type` 15 (decorator: vines, ferns) |
| 1 | 4 lightmap, 4 | 24 | one per vertex | |
| 2 | 14, 12 | 5 (the sky) | one per vertex | `mesh_flags` bit 0, `mesh_has_vertex_color` |
| 3 | 9, 4 | 223 | `ceil(n / 4)` for `n` vertices, on every mesh | `prt_vertex_type` 1, ambient |
| 3 | 10, 4 | 25 | one per vertex | `prt_vertex_type` 2, linear |
| 3 | 11, 12 | 97 | one per vertex | `prt_vertex_type` 3, quadratic |

- Declaration 14 read as three big-endian `f32` per vertex: every value in `[0, 1]` (the sky's first mesh spans about 0.001 to 1.0; one mesh is all zero). A vertex colour.
- Declaration 9: the element count is `ceil(n / 4)` on all 223 meshes (867 vertices take 217), so one byte per vertex, four to an element: ambient occlusion for PRT.
