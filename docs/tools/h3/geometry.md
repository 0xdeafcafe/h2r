# Halo 3 structure geometry and collision into a Halo 2 `sbsp`

Status: Built (slices 4 and 7 of [import.md](import.md)); the disc tests pass (`cargo xtask test --disc -p h3convert`). Lighting is a bundle of its own ([lighting.md](lighting.md)); materials are [materials.md](materials.md).
Code: `crates/tools/h3convert/src` (`structure::convert`, `Converted::to_store`; `geometry`, `collision`, `visibility`, `readback`), with `h3map::resource::MapSet::read_resource`; the offline view `crates/tools/h3convert/examples/h3_geometry_view.rs`. Tests: `crates/tools/h3convert/src/tests.rs`, `crates/tools/h3convert/src/render_geometry_tests.rs`, `crates/tools/h3convert/src/visibility_tests.rs`, `crates/tools/h3map/src/tests.rs`.
Switch: none. The disc tests are the disc tier (`cargo xtask test --disc -p h3convert`).

`h3convert` reads a level's structure BSP from a Halo 3 map and writes it as a Halo 2 `sbsp` and `ltmp` for the tag store, through the structure writer the Halo 1 levels use ([asset-store-levels.md](../h1/asset-store-levels.md)). Render geometry comes from the lighting tag, collision from the structure BSP's own resource; the MOPP code is built afresh. Material references are placeholder keys under the prefix the caller passes (`halo3\`).

```mermaid
flowchart LR
  scnr[scnr structure_bsps] --> sbsp[sbsp]
  scnr -->|lightmaps| sldt[sLdT lightmap_bsp_s]
  sldt -->|zone_asset_datum| geo[render_geometry resource]
  sbsp -->|zone_tag_resources_asset_datum| res[structure resource]
  geo --> meshes[clusters' and definitions' meshes]
  res --> coll[structure collision BSP]
  res --> defs[instanced geometry definitions]
  meshes --> sections[Halo 2 sections, instances baked in]
  coll --> mopp[Converted::level_mopp]
  defs --> inst[Halo 2 definitions, placements, cluster instance MOPPs]
  sbsp -->|cluster_portals| vis[portals + links to extra clusters]
  defs --> mopp
  sections & coll & mopp & inst & vis --> out[sbsp + ltmp as h1store::Built]
```

## Resources

A resource is an entry of `zone`; its structs are in the zone's definition data, its bulk bytes in a page ([map-format.md](map-format.md)).

| Piece | Where | Rule |
|---|---|---|
| Definition bytes | zone `+0x13c` data reference; entry `+0x14` offset, `+0x18` size | `MapSet::read_resource` reads them once |
| Root struct | entry `+0x24`, a fixup address | must be a definition offset |
| Fixups | entry `+0x28` block of 8-byte (definition offset, address) | address top nibble: 2 definition, 4 primary page, 6 secondary page; any other is an error (`Target::decode`) |
| Page bytes | entry `+0x22` segment: primary page `+0`, secondary `+2`, their offsets `+4`, `+8` | pages inflate once into `MapSet::cache` |
| A block in a definition | 12 bytes: count, address (a fixup), a word not read | a count with no fixup is an error (`ResourceData::block`) |

## Render geometry

The structure BSP's own render geometry resource is an empty zone slot; the level draws the lighting tag's `lightmap_bsp_s` element for the BSP. The lighting tag is the scenario's `lightmaps` reference; a BSP entry's `structure_lighting` is a `stli` reference, null on multiplayer maps (its meshes carry the lightmap coordinates). Its mesh indices are the structure's: `clusters.mesh_index` and a definition's mesh index name the same meshes.

| Resource struct | Fields (big-endian) |
|---|---|
| root | `+0x00`, `+0x0c` PC vertex and index buffers (empty; non-empty is refused); `+0x18` Xenon vertex buffers, `+0x24` Xenon index buffers, each element a 12-byte wrapper whose first word points at the buffer struct |
| vertex buffer, `0x1c` | `+0` count, `+4` declaration `u16`, `+6` stride `u16`, `+8` byte size (count × stride, checked), `+0x14` data |
| index buffer, `0x18` | `+0` primitive type, `+4` byte size, `+0x10` data, `u16` indices |

| Declaration | Stride | Vertex |
|---|---|---|
| 1, world (`DECL_WORLD`) | 32 | `f32` position ×3, `f32` texture coordinate ×2, normal, tangent, binormal as `DHEN3N` |
| 2, rigid (`DECL_RIGID`) | 24 | `u16` position ×4 and texture coordinate ×2, unsigned normalised (0 the bound's minimum, `0xffff` its maximum, `geometry::unorm16`) and expanded over the mesh's `compression_info` bounds, then the three `DHEN3N` vectors |
| 4, lightmap (`DECL_LIGHTMAP`) | 4 | `u16` ×2 normalised to `[0, 1]` |
| 9, ambient PRT (`DECL_PRT_AMBIENT`) | 4 | one byte per vertex, four vertices an element (`ceil(n / 4)` elements); slot 3 |
| 10, linear PRT (`DECL_PRT_LINEAR`) | 4 | one element per vertex; slot 3 |
| 11, quadratic PRT (`DECL_PRT_QUADRATIC`) | 12 | one element per vertex; slot 3 |
| 14, vertex colour (`DECL_VERTEX_COLOR`) | 12 | `f32` red, green, blue in `[0, 1]`, one per vertex; slot 2 |
| other | | not read; a mesh naming one is an error |

Declarations 9, 10, 11 and 14 are side streams (`geometry::side_stream`): `decode_mesh` checks each one's stride and element count against the mesh's vertices and names it in `Mesh::left_out`, since Halo 2 has neither PRT lighting nor a model colour stream. A render model records each as a loss ([objects.md](objects.md)); a structure mesh with one is unsupported. A mesh's slot is fixed by kind: 0 vertices, 1 lightmap coordinates, 2 colour, 3 PRT ([notes/2026-12-05-model-vertex-streams.md](notes/2026-12-05-model-vertex-streams.md)).

`DHEN3N` is x in bits 0-9 over 511, y in 10-20 and z in 21-31 over 1023 (`geometry::dhen3n`); Halo 2 packs 11:11:10 the other way round (`structure::pack_normal`). Index buffers are lists (primitive 3) or strips (5, `0xffff` restarting, degenerate triangles dropped); a part is an index range of one material.

| Halo 3 | Halo 2 |
|---|---|
| cluster `c`'s mesh (world) | section of cluster `c` |
| each placement's definition mesh (rigid) | moved by the placement (`position + scale (x forward + y left + z up)`, frames turned and renormalised) and baked into the section of the cluster whose box holds the placement's sphere centre, else the nearest (`structure::cluster_of`) |
| a cluster's triangles past one section (65,535 vertices) | extra clusters after Halo 3's, no collision leaves, reached through link portals from the cluster they spill from ([Visibility](#visibility)) |
| part materials | one Halo 1 writer mesh per piece and material; `fix_winding` turns all triangles if most disagree with their normals |
| lightmap coordinates (the mesh's, or the placement's own buffer through `per_instance_lightmap_texcoords`) | stream `0x1f` of each section; `Piece::lightmap_texture` keeps the Halo 3 lightmap texture each piece addresses, for slice 5 |

### Checking the render geometry

Collision is an independent copy of each shape: an instance definition's collision BSP sits on its render mesh, and a cluster's structure collision on its world mesh. The checks compare the decoded render geometry against it, and the written `sbsp` against the conversion.

| Check | How |
|---|---|
| Rigid values are unsigned | Guardian's rigid buffers hold the bounds' ends, 0 and `0xffff`, as 5,738 and 2,716 of 171,078 position values; a signed encoding's ends, `0x8001` and `0x7fff`, are 5 and 581 |
| Each definition's render mesh lies on its collision | mean distance of 40 sampled vertices from the collision surfaces: 0.002 units over Guardian's 185 definitions with both (the worst 0.07); a signed reading gives 0.87 (90th percentile 2.4), since a value past `0x7fff` lands on the far side of the bounds and an edge across the middle spans the whole mesh |
| A known part | definition 169 (mesh 169, compression 169): 1,340 triangles, a third of its parts' index counts; render bounds equal its collision bounds |
| Every part's triangles | a third of its index count, every mesh (lists) |
| The written sections | each cluster section read back through `tags::geometry` (`readback::cluster_section`) draws the converted section's triangles in order, every part a list |
| By eye | `cargo run --release -p h3convert --example h3_geometry_view -- <dir> [cluster] [placement]` draws a cluster's collision, Halo 3 render mesh with its baked placements and written section, and one placement's collision and render mesh, top-down and from the side |

Numbers: [notes/2026-12-05-rigid-vertex-encoding.md](notes/2026-12-05-rigid-vertex-encoding.md).

## Collision

`collision::decode` reads a BSP's eight blocks and checks it against the Rust walk's bounds (`h1convert::collision::check_bounds`). The trees are Halo 2's; three layouts differ.

| Block | Halo 3 element | Halo 2 element |
|---|---|---|
| 3D node, 8 | one big-endian `u64`: plane bits 0-15, back child 16-39, front 40-63 | the same `u64`, little-endian |
| leaf, 8 → 4 | flags `u8`, a zero byte, reference count `u16`, first reference `u32` | flags `u8`, count `u8`, first `u16`; an empty leaf's -1 becomes `0xffff` |
| surface, 12 → 8 | plane, first edge, material `i16`, breakable set `i16`, breakable surface `i16`, flags `u8`, a byte not read | plane, first edge, flags, breakable surface `u8`, material `u16` |

Planes, 2D references, 2D nodes, edges and vertices keep their fields. A count or index Halo 2's narrower field cannot hold is an error.

Surface flag bits 0-5 carry over. Bit 6 is Halo 3's `slip` and bit 7 its `plane negated` (Assembly's `sbsp` plugin; not proven against the engine); Halo 2's surface has no field for either, so [`Losses`](#losses) counts them (`collision::decode_counted`).

A surface with material -1 gets one extra collision material with no shader.

### Collision materials

| Step | Rule |
|---|---|
| Halo 3 name | the render method's `global_material_name`; a terrain's four names are told apart by the collision material's own `global_material_index`, which equals one of `global_material_index_0..3`; no render method or an empty name is `default_material` |
| Halo 2 field | `sbsp+0x0c` collision materials (`0x14` each), `i16` at `+0x08`: an index into Halo 2's globals' material names (`h1convert::materials::global_materials`) |
| Mapping | `materials::TABLE` pairs the Halo 3 names with the Halo 2 substance (the pairs the Halo 1 conversion makes: `h1convert::materials::MATERIALS`); a name Halo 2's globals also have stands for itself |
| Unmapped | one error from `to_store` naming every such name; never index 0 by default |
| Source of the names | `to_store` takes Halo 2's global material names; `h2 import halo3` reads them from `beavercreek.map` on the Halo 2 disc (`--disc`, `$H2_DISC`, `halo2.iso` beside the Halo 3 disc, `disc/halo2.iso`) |

| Halo 3 | Halo 2 |
|---|---|
| structure resource root `+0x00`, the structure BSP (exactly one) | `sbsp+0x14`; `sbsp+0x1e0` is `Converted::level_mopp`: its surfaces and the collidable placements ([Instance physics](#instance-physics)) |
| `leaves` (cluster per collision leaf) | `sbsp+0x2c`, each leaf's cluster |
| root `+0x0c`, definitions (`0xb8`: checksum `+0`, sphere `+4`, BSP `+0x14`, mesh `+0xb0`, compression `+0xb2`) | `sbsp+0x138` definitions (`0xc8`): no render geometry (subpart count 0, so the renderer skips them), checksum `+0x54`, sphere `+0x58`, the BSP at `+0x70`, the BSP physics block at `+0xb0` |
| `instanced_geometry_instances` BSP physics rows (`+0x60`, `0x70` each; 454 of Guardian's 479) | one BSP physics slot per definition ([Instance physics](#instance-physics)) |
| `instanced_geometry_instances` | `sbsp+0x140` placements (`0x58`): the first `0x34` bytes' fields, sphere `+0x3c` |
| placement flag bit 3 (collidable) | the placement is a key (its index) of the instance MOPP (`+0xa8`) of each Halo 3 cluster whose box its sphere's box reaches, and a key of type 2 (`0x40000000` and its index) of the level MOPP (`sbsp+0x1e0`) over its world box |

Instance collision cannot join the structure BSP: Halo 2's surface and edge indices are 15 and 16 bits, and the instances hold more surfaces and edges than the structure.

### Instance physics

The game finds an instance two ways, and the converter writes both:

| Query | Finds the placement through | Then |
|---|---|---|
| Collision ray (entries E and J: projectiles, the camera, sight) | the instance MOPP (`+0xa8`) of each cluster the ray passes; key = placement index | the placement's inverse transform and the definition's BSP (`+0x70`) |
| Havok box (bodies' contact points: a biped's ground, vehicles, crates) | the level MOPP (`sbsp+0x1e0`), the structure shape's own program; key = `0x40000000 \| index` (type 2) | the structure shape's box query (`0x001eea50`) takes a type 2 key whose definition has fewer than `0x2000` surfaces to that definition's surfaces under the placement (type 5 keys, `0xa0000000 \| surface << 16 \| index`); the level collection (`0x001ef950`) builds each one's polygon |

The cluster instance MOPPs are not Havok's: a placement the level MOPP does not key has no contacts, and a biped falls through it while rays still hit it. `Converted::level_mopp` builds the level MOPP over the structure's surfaces (type 1) and each collidable placement whose definition has collision, as the world box of the definition's collision vertices under the placement.

The engine reaches an instance's Havok shape through the definition: the query's key filter hands the transform shape the collection at `[definition + 0xb4]` with its tree at `+0x40` ([collision-queries-entries.md](../../rewrites/sim-collision/collision-queries-entries.md), entry J's collection table). That is a block at `definition+0xb0` of one `0x70` slot, the same slot a `coll` permutation carries per BSP ([collision.md](../../formats/tags/collision.md), "BSP physics"): a Havok shape over the definition's BSP (box at `+0x10` and `+0x20`, the MOPP wrapper at `+0x40`, the code at `+0x64` keying each surface by index, the tag's own datum at `+0x30`). `write_instances` writes one per definition with `h1convert::bsp_physics::slot` (shared with `h1objects::coll`), so the Halo 2 sim collides with an instance as it does with retail instanced geometry: the cluster's instance MOPP names the placement, the placement's transform takes the ray into the definition, the definition's BSP and slot answer. The Havok instance transform has no scale (entry J), so a collidable placement whose scale is not 1 (141 of Guardian's 479) takes a copy of its definition scaled to match (`Definition::scaled`: vertices and plane and 2D-node distances times the scale; the MOPP and slot are built from the copy), one per distinct (definition, scale), and is written with scale 1. The render geometry is baked at the placement's scale and is not touched. `Converted::scaled_definitions` counts the copies.

### Losses

`Converted::losses` counts what the collision could not carry; none is silent.

| Loss | Why | Count |
|---|---|---|
| surface flag `slip` (`0x40`), structure and definitions separately | Halo 2's surface has no such flag | `losses.structure.slip`, `losses.definitions.slip` |
| surface flag `plane negated` (`0x80`) | Halo 2 keeps the sign in the plane word | `plane_negated`, same places |

## Visibility

Halo 2's main view draws the clusters its portal flood reaches from the camera's cluster (mode 0, [native-visibility.md](../../rewrites/native-render/world/native-visibility.md)); it does not read the potentially visible set. A structure with no portals draws only the camera's cluster, so `visibility::build` writes Halo 3's portals and links each extra cluster to its parent.

| Halo 3 `sbsp` | Halo 2 `sbsp` |
|---|---|
| `cluster_portals` (`+0x6c`, `0x28`): back and front cluster, plane index, centroid, radius, flags, vertices | `+0x5c` portals (`0x24`): the same fields; the plane indexes the structure collision BSP's planes in both |
| a cluster's `portals` (`+0x3c`, `i16` each) | cluster `+0x8c` portal list |
| flags (bits: AI can't hear, one way, door, no way, one way reversed, no one can hear) | the same bits; the flood reads `0x2` and `0x10` as closed from the back and from the front (`scene_extract::visibility::graph::portal_flags`) |
| no visible-set rows | every row all visible (`h1convert::structure::Structure::visibility`), for mode 2 |

| Rule | Why |
|---|---|
| every vertex within `PLANE_FIT` (0.01) of its collision plane, else an error naming the portal | the flood faces a portal by its plane and clips its polygon |
| a polygon winding clockwise seen from its plane's front is reversed (`Converted::rewound_portals`) | the flood clips a portal seen from the front in its stored order, one seen from the back reversed; both must wind counter-clockwise on screen |
| at most 512 portals | `h1convert::clusters::MAX_PORTALS`, the flood's crossed set |

An extra cluster has no collision leaf, so the camera is never in it, and no Halo 3 portal names it. It gets six link portals from its parent cluster (`Converted::spill_parents`): the faces of the world bounds grown by `LINK_MARGIN` (16 units), each facing out, its parent first.

The six planes are appended to the structure collision BSP's planes after the MOPP is built; no node or surface names them. A camera inside the box is behind every face, so a face it sees is a `Back` portal crossed from the parent, and wherever the flood reaches the parent it reaches the extra cluster through the faces in that window. The extra cluster's own list is empty, so the flood goes no further from it.

| Guardian | Count |
|---|---|
| Halo 3 clusters, portals | 26, 51 (all flags 0) |
| cluster 1 (the outdoor cluster, the respawn points' cluster) | about 130,000 vertices with its baked instances: the extra clusters' parent |

## Interfaces

| Call | Gives |
|---|---|
| `structure::convert(set, bsp, prefix)` | `Converted`: sections, pieces, collision, MOPP, definitions, placements, materials, portals and links (`visibility`, `spill_parents`), source counts |
| `visibility::read(root, clusters, planes)`, `visibility::build(..)` | Halo 3's portals and cluster lists, checked; the Halo 2 `Visibility` with the links, and the rewound and link counts |
| `Converted::to_store(halo2_globals)` | `[sbsp, ltmp]` as `h1store::Built`, both in the BSP region; every material a `Ref` to `<prefix><render method path>` (`shad`); every collision material's Halo 2 global material index from `halo2_globals`; every cluster's atmosphere (`+0x6f`) element 0, the level's authored fog ([scenario.md](scenario.md)) |
| `Converted::written(halo2_globals)` | the `sbsp` root and `ltmp` payload before layout (what the written-sbsp tests read back) |
| `geometry::read_buffers`, `decode_mesh` | a resource's buffers, a mesh's vertices and parts |
| `readback::cluster_section(written, cluster)` | a written cluster section's parts and triangles, read through `tags::geometry` as the game loads them |
| `readback::collision_triangles`, `point_triangle` | a collision BSP's surfaces fanned into triangles; a point's distance from a triangle |
| `collision::read_blocks`, `decode`, `decode_counted`, `worst_plane_fit` | a BSP in Halo 2's layout; the largest ring-vertex distance from its surface's plane |

`to_store` builds the pair with `Built::new_in(Game::Halo3, ..)`: the `halo3\` keys (the pair's own and the material keys) are references to tags of the store, so `templates` is empty. A material no native family covers gets a copy of Halo 2's `shaders\invalid` under its key ([scenario.md](scenario.md), "The import's level step"; [materials.md](materials.md)). `CollisionMaterial` keeps Halo 3's index and name beside the Halo 2 index the writer computes.

## Rules and limits

- One structure collision BSP per resource; more is `Error::Unsupported`.
- Halo 3 part types are not mapped; a part's Halo 2 kind comes from its render method's group (`rmd ` decal, `rmhg` transparent, others opaque).
- The sphere flood (mode 1, lights and small views) crosses a portal only when the sphere straddles its plane, so it does not reach an extra cluster through the link faces.
- The background sound and sound environment palettes and each cluster's entries are the BSP's acoustics ([sound.md](sound.md)); the ambience and reverb sound clusters are the writer's one each. No decorators, water or per-vertex lighting.
- The `ltmp` has every cluster unlit; the SH data is the lightmap bundle ([lighting.md](lighting.md)).

## Evidence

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
| Buffers, meshes, strips, BSP layouts and store tags on invented data | Test | `crates/tools/h3convert/src/tests.rs` |
| Portal layout: `cluster_portals` and each cluster's `portals`; Guardian's 51 portals name 26 clusters, plane indices 0 to 39, all flags 0; polygons wind counter-clockwise seen from the front cluster's side (42 of 51 by cluster box centres) | V (script) | `disc_guardian_s_portals_reach_every_cluster` |
| Link portals: the written structure links an extra cluster from its parent; every link plane faces out of the world; Halo 3 polygons wind to their plane; one off its plane is an error | Test | `an_extra_cluster_is_linked_from_its_parent_by_the_link_box_s_faces`, `a_halo_3_portal_keeps_its_clusters_and_winds_to_its_plane` |

## Not verified

Rolled up in [import.md](import.md), "What's left".

- That Halo 3's portal plane index names the structure collision BSP's planes and that its back cluster is behind the plane: the conversion refuses a polygon off its plane, and `disc_guardian_s_portals_reach_every_cluster` checks the winding. Guardian plays with its portals drawn.
- That no view culls a link face by distance: the flood culls a portal whose nearest corner is past the frustum's `+0x88` distance when its `+0x84` byte is set, and a link face's corners are the grown world box's.
- Vehicles on instance floors (a biped stands on them in game): the type 2 key's path (`0x001eea50`, `0x001ef3e0`, `0x001ef950`) is read from the lifted code, and the slot's place (`+0xb0`) from the engine's `[definition + 0xb4]` collection and its `+0x40` tree, not from a retail `sbsp` dump. The 13-bit field retail type 2 keys carry at `key >> 16` ([mopp.md](../../formats/mopp/mopp.md), "Keys") is written zero; nothing on that path reads it. `sbsp+0x140` bytes `+0x38`, `+0x4c` to `+0x58` and a definition's `+0x68` and `+0xb8` on are left zero. The slot test reads the written blocks back with `mopp::query_aabb` and `h1convert::query` (the models the engine's own tests use); the engine's query is guest ABI over a guest image.
- Halo 3's `slip` and `plane negated` flag meanings (Assembly's names).
- The Halo 3 to Halo 2 material table: its Halo 3 names are not read from Guardian yet; the disc test prints them and names any the table lacks.
- The lightmap coordinate format (unsigned against signed normalised) and what each coordinate addresses; [lighting.md](lighting.md) reads them against the lighting data.
- The sbsp's `render_geometry_zone_asset_datum_2` names the slot after an empty one; it is not used.
- The surface's last byte; the leaf's second byte.
- Halo 3 part types and transparent sorting.

## Related

[import.md](import.md), [map-format.md](map-format.md), [tags.md](tags.md), [structure-bsp.md](../../formats/tags/structure-bsp.md), [mopp.md](../../formats/mopp/mopp.md), [asset-store-levels.md](../h1/asset-store-levels.md).
