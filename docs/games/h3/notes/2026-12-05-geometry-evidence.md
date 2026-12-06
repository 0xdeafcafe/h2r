# Geometry and collision evidence

Evidence and measurements for [geometry.md](../geometry.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3-convert` (the rows that name a `disc_*` test), or the script named in the row.

#### Checking the render geometry

Collision is an independent copy of each shape: an instance definition's collision BSP sits on its render mesh, and a cluster's structure collision on its world mesh. The checks compare the decoded render geometry against it, and the written `sbsp` against the conversion.

| Check | How |
|---|---|
| Rigid values are unsigned | Guardian's rigid buffers hold the bounds' ends, 0 and `0xffff`, as 5,738 and 2,716 of 171,078 position values; a signed encoding's ends, `0x8001` and `0x7fff`, are 5 and 581 |
| Each definition's render mesh lies on its collision | mean distance of 40 sampled vertices from the collision surfaces: 0.002 units over Guardian's 185 definitions with both (the worst 0.07); a signed reading gives 0.87 (90th percentile 2.4), since a value past `0x7fff` lands on the far side of the bounds and an edge across the middle spans the whole mesh |
| A known part | definition 169 (mesh 169, compression 169): 1,340 triangles, a third of its parts' index counts; render bounds equal its collision bounds |
| Every part's triangles | a third of its index count, every mesh (lists) |
| The written sections | each cluster section read back through `tags::geometry` (`readback::cluster_section`) draws the converted section's triangles in order, every part a list |
| By eye | `cargo run --release -p h3-convert --example h3_geometry_view -- <dir> [cluster] [placement]` draws a cluster's collision, Halo 3 render mesh with its baked placements and written section, and one placement's collision and render mesh, top-down and from the side |

Numbers: [notes/2026-12-05-rigid-vertex-encoding.md](2026-12-05-rigid-vertex-encoding.md).

| Guardian | Count |
|---|---|
| Halo 3 clusters, portals | 26, 51 (all flags 0) |
| cluster 1 (the outdoor cluster, the respawn points' cluster) | about 130,000 vertices with its baked instances: the extra clusters' parent |

### Evidence

| Claim | Label | Where |
|---|---|---|
| Fixup address spaces, segment fields, the two resources and their roots | V (read with a script on the owner's disc) | `disc_guardian_converts_with_the_source_s_triangles_and_vertices` reads through them |
| The sbsp's render geometry slot is empty; the lighting tag's resource holds the cluster and definition meshes | V (script) | the same test |
| Vertex declarations and `DHEN3N`: unit frames, the tangent along increasing u | V (script) | `dhen3n_reads_each_axis_and_sign` |
| Rigid positions and texture coordinates expand as `min + u / 65535 (max - min)` | Test (disc) | `disc_guardian_rigid_positions_are_unsigned`, `disc_guardian_instance_meshes_lie_on_their_collision`, `disc_guardian_definition_169_matches_its_collision`; on invented data `rigid_vertices_expand_over_the_compression_bounds`, `rigid_values_either_side_of_0x8000_stay_neighbours` |
| The written sections read back through the game's section reader draw the converted triangles | Test (disc) | `disc_guardian_written_sections_read_back_as_converted` |
| Node child order: the spawn is in an open leaf, a point far below is solid | V (script) | `disc_guardian_answers_downward_queries_above_the_floor` |
| Placement transform: every definition collision vertex, moved, lies in the placement's world sphere | V (script) | `a_placement_moves_points_and_turns_directions` |
| Leaf flags in the first byte, the second zero | V (script) | `a_leaf_halo_2_cannot_hold_is_an_error` |
| Havok reaches an instance only through a type 2 key of the level MOPP | E (lifted `0x001eea50`: keys with `key & 0xe0000000 == 0x40000000` go to placement `key & 0xffff`, its definition (`sbsp+0x13c`, `+0x34`) and the definition's surface count at `+0x98` against `0x2000`) |
| The level MOPP keys each collidable placement at its floor | Test | `the_level_mopp_keys_each_collidable_placement`, `disc_guardian_resolves_instances_through_the_written_sbsp` |
| An instance resolves through the written placement, cluster MOPP, definition BSP and BSP physics slot | Test | `a_query_resolves_an_instance_through_the_written_sbsp`, `disc_guardian_resolves_instances_through_the_written_sbsp` |
| Collision materials index Halo 2's globals; unmapped names are errors | Test | `global_materials_map_by_an_explicit_table_and_unmapped_ones_are_named_errors`, `a_collision_material_is_written_with_its_halo_2_global_material`, `disc_guardian_collision_materials_map_to_halo_2_global_materials` |
| Buffers, meshes, strips, BSP layouts and store tags on invented data | Test | `crates/games/h3-convert/src/tests.rs` |
| Portal layout: `cluster_portals` and each cluster's `portals`; Guardian's 51 portals name 26 clusters, plane indices 0 to 39, all flags 0; polygons wind counter-clockwise seen from the front cluster's side (42 of 51 by cluster box centres) | V (script) | `disc_guardian_s_portals_reach_every_cluster` |
| Link portals: the written structure links an extra cluster from its parent; every link plane faces out of the world; Halo 3 polygons wind to their plane; one off its plane is an error | Test | `an_extra_cluster_is_linked_from_its_parent_by_the_link_box_s_faces`, `a_halo_3_portal_keeps_its_clusters_and_winds_to_its_plane` |

### Resources

A resource is an entry of `zone`; its structs are in the zone's definition data, its bulk bytes in a page ([map-format.md](../map-format.md)).

| Piece | Where | Rule |
|---|---|---|
| Definition bytes | zone `+0x13c` data reference; entry `+0x14` offset, `+0x18` size | `MapSet::read_resource` reads them once |
| Root struct | entry `+0x24`, a fixup address | must be a definition offset |
| Fixups | entry `+0x28` block of 8-byte (definition offset, address) | address top nibble: 2 definition, 4 primary page, 6 secondary page; any other is an error (`Target::decode`) |
| Page bytes | entry `+0x22` segment: primary page `+0`, secondary `+2`, their offsets `+4`, `+8` | pages inflate once into `MapSet::cache` |
| A block in a definition | 12 bytes: count, address (a fixup), a word not read | a count with no fixup is an error (`ResourceData::block`) |

#### Instance physics

The engine reaches an instance's Havok shape through the definition: the query's key filter hands the transform shape the collection at `[definition + 0xb4]` with its tree at `+0x40` ([collision-queries-entries.md](../../../engine/sim-collision/collision-queries-entries.md), entry J's collection table). That is a block at `definition+0xb0` of one `0x70` slot, the same slot a `coll` permutation carries per BSP ([collision.md](../../../formats/tags/collision.md), "BSP physics"): a Havok shape over the definition's BSP (box at `+0x10` and `+0x20`, the MOPP wrapper at `+0x40`, the code at `+0x64` keying each surface by index, the tag's own datum at `+0x30`). `write_instances` writes one per definition with `h1_convert::bsp_physics::slot` (shared with `h1_objects::coll`), so the Halo 2 sim collides with an instance as it does with retail instanced geometry: the cluster's instance MOPP names the placement, the placement's transform takes the ray into the definition, the definition's BSP and slot answer. The Havok instance transform has no scale (entry J), so a collidable placement whose scale is not 1 (141 of Guardian's 479) takes a copy of its definition scaled to match (`Definition::scaled`: vertices and plane and 2D-node distances times the scale; the MOPP and slot are built from the copy), one per distinct (definition, scale), and is written with scale 1. The render geometry is baked at the placement's scale and is not touched. `Converted::scaled_definitions` counts the copies.

### Instance floors: what is read and what is left zero

- The type 2 key path (`0x001eea50`, `0x001ef3e0`, `0x001ef950`) is read from the lifted code; the slot's place (`+0xb0`) from the engine's `[definition + 0xb4]` collection and its `+0x40` tree, not from a retail `sbsp` dump.
- The 13-bit field retail type 2 keys carry at `key >> 16` ([mopp.md](../../../formats/mopp/mopp.md), "Keys") is written zero; nothing on that path reads it.
- `sbsp+0x140` bytes `+0x38` and `+0x4c` to `+0x58`, and a definition's `+0x68` and `+0xb8` on, are written zero.
- The slot test reads the written blocks back with `mopp::query_aabb` and `h1_convert::query` (the models the engine's own tests use); the engine's own query is guest ABI over a guest image.
