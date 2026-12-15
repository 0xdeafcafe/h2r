# Campaign Evolved structure geometry into Halo 2

Status: Partial. `evolved-convert` holds invented triangle soups and builds a single-cluster structure with retail collision. Its render-only twin moves the sections into `wgeo` while leaving the collision and the type-1 MOPP in the `sbsp`. The source-field bridge handles invented raw triangle-list records; its `evolved-tags` implementation, source clusters and portals, and source lighting are not built. No E10 level is converted or verified in the game.
Code: `crates/games/evolved-convert/src/lib.rs` (`stand_in`, `write_structure`, `widen_render_map_with_geometry`, `wide_render_block`), `source::from_fields`, `h1_convert::structure::Structure::write`, `level_geo::twin::write`. Tests: `evolved-convert` unit tests. Evidence: [geometry note](notes/2026-12-15-geometry-evidence.md).
Switch: none.

## Geometry and collision

`Scenario` holds named `Bsp`s; each `MaterialSoup` names its material and source index and contains triangles in source units. The invented stand-in has a floor and three walls. Placeholder UVs are projected from x and y; normals are flat per triangle. `wide_render_block` encodes a wide render section with 32-bit indices and validates the block with the host reader under the supplied `GeoLimits`.

`write_structure` builds collision from the triangles with the retail structure limits and rejects dropped polygons. It uses caller-supplied placeholder shaders and global material indices, builds the type-1 MOPP and writes an `sbsp` and unlit `ltmp` with the Halo 1 structure writer. The guest section is seeded with a few triangles per material, including those that bound the source geometry. The structure has one synthetic cluster, no portals and no lightmap.

After the importer assembles the map, `widen_render_map_with_geometry` invokes the twin without a collision writer, then replaces its seed render sections with the full source geometry, checking the material order against the guest part table. The twin keeps retail collision and its MOPP. A map that places a `wgeo` collision or path refs block is refused under the current caps; see [wide geometry admission](../../engine/wide-geometry.md#admission). Consequently collision remains bounded by retail fields even when render becomes wide.

`source::from_fields` accepts the accessor subset represented by `Fields` and extracts uncompressed triangle-list raw data from a single cluster. It refuses unsupported layouts and invalid indices. An implementation for the parser's `Struct` and container traversal are required before it reads actual tags.

The public [Campaign Evolved definitions](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved) are a reference for the source layout. The structure definition names clusters, portals, materials, pathfinding, render meshes, raw vertex and index blocks and resource buffers. Their presence and encoding in E10 require the parser and source checks; the definition alone does not establish them.
