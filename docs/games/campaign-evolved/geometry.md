# Campaign Evolved structure geometry into Halo 2

Status: Partial. `campaign-evolved-convert` builds an untextured grey box from E10's structure and instance collision polygons, and retains collision per instance definition beside a wide render section. Its render-only twin leaves retail collision and its MOPP in the `sbsp`. Source portals and lighting are not converted. The campaign image assembles and opens in the game. The gameplay proof is blocked during loading.
Code: `crates/games/campaign-evolved-convert/src/lib.rs` (`write_structure`, `widen_render_map_with_geometry`, `wide_render_block`), `source::{read_gray_box,gray_box,collision_faces}`, `h1_convert::{structure,instances}`, `h3_convert::collision`, `level_geo::twin::write`. Tests: `campaign-evolved-convert` unit tests and `tests/e10.rs`. Evidence: [geometry note](notes/2026-12-15-geometry-evidence.md).
Switch: none.

## Geometry and collision

`source::read_gray_box` reads a BSP through `campaign-evolved-tags`. `gray_box` walks the structure's collision surface rings and each definition's collision rings, fans the polygons into triangles, and transforms instance triangles by their placement basis, position and scale. The resulting `Bsp` groups triangles by collision material and retains source collision and placements separately. Placeholder UVs are projected from x and y; normals are flat per triangle.

`write_structure` writes an `sbsp` and unlit `ltmp` with caller-supplied placeholder shaders and global material indices. It builds structure collision, retains collision definitions and placements through the shared instance writer, and builds the level and cluster MOPPs. Scaled instances use scaled collision definitions. The returned `StructureWritten` carries the section index and named losses, including pathfinding-only source surfaces excluded from rebuilt collision and duplicate or negligible grey-render polygons.

The host's instance physics key limits a definition to 8,191 collision surfaces. The converter uses the Halo 3 collision decoder to preserve a source definition's tree when it has no pathfinding-only faces; for other definitions it rebuilds collision without those faces. Coplanar overlaps the rebuild cannot resolve are refused. E10's BSPs have one cluster and no portals; the writer assigns collision leaves and placements to that cluster and writes no lightmap.

After the importer assembles the map, `widen_render_map_with_geometry` invokes the twin without a collision writer, then replaces its seed render sections with the full source geometry, checking the material order against the guest part table. The twin keeps retail collision and its MOPP. A map that places a `wgeo` collision or path refs block is refused under the current caps; see [wide geometry admission](../../engine/wide-geometry.md#admission). Consequently collision remains bounded by retail fields even when render becomes wide.

`source::read_structure` and `source::from_tag` instead attempt to read uncompressed triangle-list render data. E10's `per mesh temporary` blocks are empty, and its API resources do not supply vertex or index data, so these functions refuse E10. The grey-box route uses inline `resource interface.raw_resources[].raw_items`; it does not decode Unreal StaticMesh assets.

The public [Campaign Evolved definitions](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved) are a reference for the source layout. The structure definition names clusters, portals, materials, pathfinding, render meshes, raw vertex and index blocks and resource buffers. Their presence and encoding in E10 require the parser and source checks; the definition alone does not establish them.
