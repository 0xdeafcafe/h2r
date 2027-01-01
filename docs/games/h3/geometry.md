# Halo 3 structure geometry and collision into a Halo 2 `sbsp`

Status: Built (slices 4 and 7 of [import.md](import.md)); disc tests pass. `h3-convert` reads a level's structure BSP and writes a Halo 2 `sbsp` and `ltmp` through the Halo 1 structure writer ([asset-store-levels.md](../h1/asset-store-levels.md)). Render geometry comes from the lighting tag, collision from the BSP's own resource, the MOPP is built afresh; material keys are placeholders under `halo3\`.
Code: `crates/games/h3-convert/src` (`structure::convert`, `Converted::to_store`, `structure::wide`; `geometry`, `collision`, `visibility`, `readback`), `h3_map::resource::MapSet::read_resource`, `crates/games/h3-convert/examples/h3_geometry_view.rs`. Tests: `h3-convert/src/{tests,render_geometry_tests,visibility_tests,structure/wide_tests}.rs`, `h3-map/src/tests.rs`; disc tier `cargo xtask test --disc -p h3-convert`.
Switch: none. Evidence, checks and offsets: [notes/2026-12-05-geometry-evidence.md](notes/2026-12-05-geometry-evidence.md).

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
  sbsp -->|cluster_portals| vis[portals]
  defs --> mopp
  sections & coll & mopp & inst & vis --> out[sbsp + ltmp as h1_store::Built]
  sections -->|a cluster past one section| wgeo[wgeo render block]
```

## Resources

A resource is a `zone` entry; `MapSet::read_resource` reads its definition, root and fixups ([map-format.md](map-format.md), "Pages"). Byte offsets: the evidence note.

## Render geometry

The structure BSP's own render geometry slot is empty; the level draws the lighting tag's `lightmap_bsp_s` element (the scenario's `lightmaps` reference). A BSP entry's `structure_lighting` (`stli`) is null on multiplayer maps; meshes carry the lightmap coordinates. `clusters.mesh_index` and a definition's mesh index name the same meshes.

| Resource struct | Fields (big-endian) |
|---|---|
| root | `+0x00`, `+0x0c` PC buffers (empty; non-empty refused); `+0x18` Xenon vertex, `+0x24` Xenon index buffers, 12-byte wrappers whose first word points at the buffer |
| vertex buffer `0x1c` | `+0` count, `+4` declaration `u16`, `+6` stride `u16`, `+8` size (count x stride, checked), `+0x14` data |
| index buffer `0x18` | `+0` primitive type, `+4` size, `+0x10` data, `u16` indices |

| Declaration | Stride | Vertex |
|---|---|---|
| 1 world (`DECL_WORLD`) | 32 | `f32` position x3, `f32` uv x2, normal, tangent, binormal as `DHEN3N` |
| 2 rigid (`DECL_RIGID`) | 24 | `u16` position x4 and uv x2, unsigned normalised (0 the bound's minimum, `0xffff` its maximum, `geometry::unorm16`) over the mesh's `compression_info`, then three `DHEN3N` |
| 3 skinned (`DECL_SKINNED`) | 32 | a rigid vertex's 24 bytes, then `u8` node x4 and `u8` weight x4 ([animation.md](animation.md), "Skinned vertices") |
| 4 lightmap (`DECL_LIGHTMAP`) | 4 | `u16` x2 over `[0, 1]` |
| 9 ambient PRT | 4 | one byte a vertex, four to an element (`ceil(n / 4)`); slot 3 |
| 10 linear PRT | 4 | one element a vertex; slot 3 |
| 11 quadratic PRT | 12 | one element a vertex; slot 3 |
| 14 vertex colour | 12 | `f32` rgb in `[0, 1]`; slot 2 |
| 26 water triangle (`DECL_WATER_TRIANGLE`) | 12 | one element a water triangle: three corners, each `u16` vertex index then `u16` water vertex index ([Water streams](#water-streams)); slot 6 |
| 27 water vertex (`DECL_WATER_VERTEX`) | 36 | `f32` x9 a water vertex; slot 7 |
| other | | not read; a mesh naming one is an error |

Declarations 9, 10, 11, 14 are side streams (`geometry::side_stream`): `decode_mesh` checks stride and count. The first vertex colour stream it decodes into `Mesh::colours` (clamped to `[0, 1]`, `geometry::decode_colours`), which a render model carries as its sections' colour stream ([objects.md](objects.md), "Render models"); the rest it names in `Mesh::left_out`: Halo 2 has no PRT stream, and a structure's sections no colour stream. 26 and 27 are checked against the mesh's water parts (`geometry::check_water_streams`) and named the same way. A render model records each as a loss ([objects.md](objects.md)); a structure counts them per piece in `Converted::left_out`, which the import prints under the `sbsp` key. Slots: 0 vertices, 1 lightmap coordinates, 2 colour, 3 PRT, 6 and 7 water ([notes/2026-12-05-model-vertex-streams.md](notes/2026-12-05-model-vertex-streams.md)).

### Water streams

A part of type 5 (`geometry::LIGHTMAP_ONLY`) is left out. It lit the level while the lightmaps were made and is never drawn: lamp glows, the quads named `z_invis_lightquad` on Guardian and Last Resort, and the logo in front of Crow's Nest's big screen.

A mesh with a water part (`part_flags` bit 3 `is_water_surface`, part type 3, an `rmw ` material) names two more streams. Riverworld's river is eleven cluster meshes so; Guardian has none. Evidence: [notes/2026-12-06-water-streams-evidence.md](notes/2026-12-06-water-streams-evidence.md).

| Stream | `D3DVERTEXELEMENT9` (water vertex type) | Elements | Read by |
|---|---|---|---|
| 0, the mesh's world vertices | stream 0: `POSITION0`, `TEXCOORD0`, `NORMAL0`, `TANGENT0`, `BINORMAL0` | the vertices | every pass |
| 1, lightmap coordinates | stream 4: `TEXCOORD1`, `USHORT2N` | the vertices | shading |
| 6, declaration 26 | stream 2: `COLOR0..2` at 0, 4, 8, `USHORT2` | one a triangle of the water parts, in index order | `water_tessellation` (corner vertex indices, then their `POSITION0`), shading (both indices) |
| 7, declaration 27 | stream 3: `POSITION1..3` at 0, 12, 24, `FLOAT3` | one a water vertex, `budget_vertex_count` of the water part | shading (`POSITION1`, `POSITION3` by the water vertex index) |

The water parts' triangles are also in the mesh's index buffer, as a list over the world vertices; the index buffer `index_buffer_tessellation_index` names is runtime-filled (`0xcdcd` on disc, six indices a water triangle). `check_water_streams` reads each vertex's water values (the nine floats of the water vertex its corners name) into `Mesh::water`. A cluster mesh's water parts leave its section (`water::split`) as the BSP's water surfaces, which the water pack carries and the native renderer tessellates and draws ([water.md](../../engine/native-render/water.md)); an instance mesh's water parts leave its section the same way and `water::place` moves them by the placement, so the water pack carries instance water beside the clusters' (converter 96). `check_water_streams` refuses streams that disagree with the parts: a triangle count other than the water parts', a corner set other than its triangle's, a vertex naming two water vertices, a water vertex named by none or past the stream, a non-finite value.

`DHEN3N`: x bits 0-9 over 511, y 10-20 and z 21-31 over 1023 (`geometry::dhen3n`); Halo 2 packs 11:11:10 the other way (`structure::pack_normal`). Index buffers are lists (primitive 3) or strips (5, `0xffff` restart, degenerates dropped); a part is an index range of one material.

| Halo 3 | Halo 2 |
|---|---|
| cluster `c`'s world mesh | section of cluster `c` |
| placement's definition mesh (rigid) | moved by the placement (`position + scale (x forward + y left + z up)`, frames renormalised); each triangle baked into every cluster its samples lie in, by point location in the structure collision BSP ([Visibility](#visibility)); one piece per placement and cluster, its vertices compacted with every stream |
| triangles past one section (65,535 vertices or indices) | the cluster's further sections (`Converted::overflow`); the level is written wide ([Wide levels](#wide-levels)) |
| part materials | one Halo 1 writer mesh per piece and material; `fix_winding` flips all if most disagree with normals |
| lightmap coordinates (mesh's, or the placement's `per_instance_lightmap_texcoords`) | stream `0x1f` of each section; `Piece::lightmap_texture` keeps the page |

### Checking the render geometry

The checks compare the decoded render geometry with each shape's independent collision copy, and the written `sbsp` with the conversion: [notes/2026-12-05-geometry-evidence.md](notes/2026-12-05-geometry-evidence.md), [notes/2026-12-05-rigid-vertex-encoding.md](notes/2026-12-05-rigid-vertex-encoding.md). By eye: `cargo run --release -p h3-convert --example h3_geometry_view -- <dir> [cluster] [placement]` draws a cluster's collision, render mesh with baked placements and written section, and one placement's collision and render mesh.

## Collision

`collision::decode` reads a BSP's eight blocks and checks it against `h1_convert::collision::check_bounds`. Planes, 2D references, 2D nodes and edges keep their fields. The converter rejects counts and indices that exceed Halo 2's limits.

| Block | Halo 3 | Halo 2 |
|---|---|---|
| vertex, 16 | position, incident edge `u16` at `+0xc`, separate word at `+0xe` | position, edge widened to `u32` at `+0xc` |
| 3D node, 8 | big-endian `u64`: plane 0-15, back 16-39, front 40-63 | same, little-endian |
| leaf, 8 → 4 | flags `u8` (bit 0 only), zero byte, count `u16`, first `u32` | flags `u8`, count `u8`, first `u16`; first's bits 16-22 in flags bits 1-7 (up to 2^23 - 1); empty -1 becomes `0xffff` |
| surface, 12 → 8 | plane, edge, material `i16`, breakable set `i16`, breakable surface `i16`, flags `u8`, unread byte | plane, edge, flags, breakable `u8`, material `u16` |

Surface flag bits 0-5 carry over; bit 6 `slip` and bit 7 `plane negated` (Assembly's names, not proven) have no Halo 2 field and are counted in [Losses](#losses). A surface with material -1 gets one extra collision material with no shader.

### Global materials

Halo 3's global materials come across as themselves. The import reads every material of the map's globals (`h3_convert::materials::read_globals`, `h3-map` `defs/matg.txt`) and indexes them after Halo 2's. Halo 3 material `k` has export index `N + k`, where `N` is the material count from the exported Halo 2 multiplayer `globals\globals.matg`.

| Step | Rule |
|---|---|
| Halo 3 name | the render method's `global_material_name` (`rmsh`, `rmfl`, `rmcs`, `rmhg`); a terrain's four told apart by the collision material's `global_material_index` (one of `global_material_index_0..3`); none or empty is `default_material`. An object's collision material names it through the model's material table (`hlmt +0x7c`, `characters::hlmt_materials`, `objects::by_table`); a vehicle's friction point and a projectile's material response by name |
| Index | `materials::index` over `materials::globals` (Halo 2's names, then Halo 3's): Halo 3's own element first, so a name both games have (`hard_metal_thin`) is Halo 3's; a name Halo 3's globals lack (`metal`, `collision`) takes its `materials::TABLE` alias, Halo 2's element |
| Written | `sbsp+0x0c` collision materials `+0x08`, `hlmt +0x58` materials `+0x10`, vehicle friction points, projectile material responses: `i16` |
| Unmatched | one error from `to_store` naming all; never index 0 |
| Names from | `h2 import halo3` reads the exported Halo 2 multiplayer material names in order and the Halo 3 map’s own globals |

A build appends the materials whenever it reads Halo 3 tags (`Resolved::takes_halo3_tags`): on a Halo 3 level, and on any level whose mix takes a Halo 3 axis, such as Halo 3 weapons on a Halo 2 level. Their projectile material responses and material effects hold indices `N + k`; without the appended materials those rows name no material of the level and the weapon plays no impact effect or decal. Under a `materials` row (Halo 3 gameplay) the elements keep Halo 3's own values; under any other gameplay each is its Halo 2 alias.

The level step stores the materials as a sheet, `halo3\globals\materials` (`matg`; `h3_store_level::material_step`, `materials::port`, `materials::sheet_out`). Its element is Halo 2's `0xb4` element followed by a `0x60` extension (`h1_convert::materials::sheet`):

```text
+0x00 name           +0x04 parent name    +0x10 general armor   +0x14 specific armor
+0x1c friction       +0x20 restitution    +0x24 density
+0x38 14 sweeteners (sound small, medium, large, rolling, grinding, melee*, -;
                     effect small, medium, large, rolling, grinding, melee, -)
+0xa8 inheritance flags (0: resolved at import)
---- extension, past every retail byte ----
+0xb4 i16 export index (N + k)   +0xb6 i16 Halo 3 index   +0xb8 alias (Halo 2 name)
+0xbc u16 Halo 3 flags          +0xc0 u32 physics flags
+0xc4 f32 x8 water drag (k, q, e, super floater .. super sinker)
+0xe4 5 sweeteners: sound melee small, melee large; water ripple small, medium, large
+0x10c u32 Halo 3 inheritance flags   +0x110 i16 x2 first underwater proxy (export indices)
* Halo 2's one melee sound takes Halo 3's medium melee
```

| Halo 3 field | Sheet |
|---|---|
| name, parent, general and specific armor | their Halo 2 slots |
| friction, restitution, density | their Halo 2 slots |
| sweeteners | inherited down the parent chain first (`materials::inherit`: an empty slot whose inheritance bit is clear takes the parent's); each `effe`, `snd!` and `lsnd` (the rolling and grinding loops) converted as an item's are (`arsenal::convert_refs`), and each `rwrd` water ripple left to the map's ripple pack (`water::ripples`; named by design); one that does not convert is left empty and named; the render models those tags store (a sweetener effect's projectile) report their shader keys (`Converted::materials`), so the level stores those shaders too |
| flags, physics flags, water drag, melee small and large, water ripples, Halo 3 inheritance flags, first underwater proxy | the extension |
| breakable surface (`bsdt`), material effects (`foot`) | not converted, named: the alias's Halo 2 ones stand |
| water drag and underwater proxies past the first | named |

A build appends the sheet after the `M` Halo 2 materials in the level's globals (`workspace::sandbox_globals::append_for_level`). Each new element starts as a copy of its Halo 2 alias under the Halo 3 name.

For cinematic globals containing only `default_material`, such as `00a_introduction`, `MaterialRemap::prepare` preserves that row and copies rows 1 through `N - 1` from the loose shared globals, including their string and tag references. This gives the sheet its full alias table with `M = N`. Other short tables are errors.

`SandboxSource::prepare_materials` checks that the first `N` names match the export in order. Map Pack levels such as Turf have an extra native material at index 182, `tough_inorganic_plastic_container`. When `M > N`, `MaterialRemap` moves Halo 3 global references from `N + k` to `M + k` in collision, model materials and damage, units, friction points, projectiles and material effects. Halo 1 and Halo 2 indices, local palettes, Halo 2 aliases and `-1` keep their values.

| Build | Appended element `M + k` |
|---|---|
| sandbox naming `materials` (`halo3.sandbox.yaml`) | the alias's bytes with Halo 3's parent, armor names, physics, sweeteners and inheritance flags over them |
| a Halo 3 level under the Halo 1 or Halo 2 sandbox | the alias's element, renamed: Halo 2's substance under the old mapping |
| any other level and sandbox | none |

The extension stays in the sheet: the engine strides the block by `0xb4`. A sheet element whose export index differs from `N + k` or whose Halo 3 index differs from `k`, an alias the globals lack, and a Halo 3 level whose store has no sheet are build errors.

| Limit | Evidence |
|---|---|
| Index width | `i16` in every field that names a global material (collision material `+0x08`, `hlmt` material `+0x10`, friction point, material response) |
| Count | the havok contact callback reads `index * 0xb4` from the block's data after checking `index < count` (E `0x00182b90`; `sim-havok/src/halo/callback.rs`, `surface`): friction `+0x1c`, restitution `+0x20`. No runtime bound below `0x7fff` was found; the PC kit's maximum of 256 is an editor limit. `materials::port` refuses past `i16::MAX` |

`disc_every_multiplayer_maps_materials_resolve_to_ported_elements` (`h3-convert/src/materials_tests.rs`, disc tier) checks on all eleven multiplayer maps that Halo 3's globals list the same materials in the same order, and that every name the structures, model material tables, physics models and vehicles give resolves to its ported element with Halo 3's friction, restitution and density; it prints the counts.

| Halo 3 | Halo 2 |
|---|---|
| structure resource root `+0x00` (exactly one BSP) | `sbsp+0x14`; `sbsp+0x1e0` is `Converted::level_mopp`: surfaces plus collidable placements |
| `leaves` | `sbsp+0x2c`, each leaf's cluster |
| root `+0x0c` definitions (`0xb8`: checksum `+0`, sphere `+4`, BSP `+0x14`, mesh `+0xb0`, compression `+0xb2`) | `sbsp+0x138` definitions (`0xc8`): subpart count 0 (renderer skips), checksum `+0x54`, sphere `+0x58`, BSP `+0x70`, BSP physics block `+0xb0` |
| `instanced_geometry_instances` BSP physics rows (`+0x60`, `0x70`; 454 of 479) | one BSP physics slot a definition |
| `instanced_geometry_instances` | `sbsp+0x140` placements (`0x58`): first `0x34` bytes, sphere `+0x3c` |
| placement flag bit 3 (collidable) | a key (its index) of each reached cluster's instance MOPP (`+0xa8`), and a type 2 key (`0x40000000` + index) of the level MOPP (`sbsp+0x1e0`) over its world box |

Instance collision cannot join the structure BSP: Halo 2's surface and edge indices are 15 and 16 bits, and the instances hold more.

### Instance physics

| Query | Finds the placement through | Then |
|---|---|---|
| Collision ray (projectiles, camera, sight) | the instance MOPP (`+0xa8`) of each cluster the ray passes; key = placement index | the placement's inverse transform and the definition's BSP (`+0x70`) |
| Havok box (a biped's ground, vehicles, crates) | the level MOPP (`sbsp+0x1e0`); key = `0x40000000 \| index` (type 2) | box query `0x001eea50` takes it to the definition's surfaces under the placement (type 5 keys) if under `0x2000` surfaces; collection `0x001ef950` builds each polygon |

The cluster instance MOPPs are not Havok's: a placement the level MOPP does not key has no contacts (a biped falls through, rays still hit). `Converted::level_mopp` keys the structure's surfaces (type 1) and each collidable placement with collision, over the world box of its definition's collision vertices.

The engine reaches an instance's Havok shape through a definition's BSP physics slot (one `0x70` slot a definition, written by `write_instances` with `tag_writers::bsp_physics::slot`), so the sim collides with an instance as with retail instanced geometry. A collidable placement whose scale is not 1 (141 of 479) takes a scaled copy of its definition (`Definition::scaled`, counted by `Converted::scaled_definitions`) and is written with scale 1; render geometry keeps the placement's scale. Engine path and slot layout: the evidence note, "Instance physics".

### Losses

`Converted::losses` counts what collision cannot carry; none is silent.

| Loss | Why | Count |
|---|---|---|
| surface flag `slip` (`0x40`) | no such flag in Halo 2 | `losses.structure.slip`, `losses.definitions.slip` |
| `plane negated` (`0x80`) | Halo 2 keeps the sign in the plane word | `plane_negated`, same places |

### World bounds

`structure::world_bounds` writes one box to `sbsp+0x34` (`x0 x1 y0 y1 z0 z1`) and `+0x1ec` (`x0 y0 z0 x1 y1 z1`): the collision and render vertices' box, grown by each Halo 3 cluster box (`bounds_x/y/z`) that `bounded_box` keeps. A result that is not a finite box is an error.

| Cluster box | Joins |
|---|---|
| finite, short of `f32::MAX`, no axis inverted | yes |
| a value at `±f32::MAX` or not finite (Riverworld has clusters whose maxima are `f32::MAX`) | no |
| inverted (empty) | no |

Why it matters (E): Havok's world is built from `+0x1ec` grown by 64 (`0x001c2d9b`), and `0x002784c0` adds six border phantoms from 1e8 out to that box's faces. Their overlap callback `0x002789f0` deletes (`0x000b8540`) any body that enters one, unless `0x000a7670` holds (game mode 4 only). With a maximum of `f32::MAX` the broadphase spans 3.4e38, every body quantises into the border phantoms, and every biped, vehicle, crate and machine is deleted as it is made: the player never has a unit, while weapons (no body) stay.

## Visibility

Halo 2's main view draws the clusters its portal flood reaches from the camera's cluster (mode 0, [native-visibility.md](../../engine/native-render/world/native-visibility.md)), not the potentially visible set; `visibility::build` writes Halo 3's portals.

| Halo 3 `sbsp` | Halo 2 `sbsp` |
|---|---|
| `cluster_portals` (`+0x6c`, `0x28`): back and front cluster, plane, centroid, radius, flags, vertices | `+0x5c` portals (`0x24`), same fields; the plane indexes the structure collision BSP's planes |
| a cluster's `portals` (`+0x3c`, `i16`) | cluster `+0x8c` portal list |
| flags (AI can't hear, one way, door, no way, one way reversed, no one can hear) | same bits; the flood reads `0x2` and `0x10` as closed from back and front (`scene_extract::visibility::graph::portal_flags`) |
| no visible-set rows | every row all visible (`h1_convert::structure::Structure::visibility`), mode 2 |

| Rule | Why |
|---|---|
| vertices within `PLANE_FIT` (0.01) of the plane, else an error naming the portal | the flood faces a portal by its plane |
| a polygon clockwise from its plane's front is reversed (`Converted::rewound_portals`) | the flood clips front views in stored order, back views reversed |
| at most 512 portals (`h1_convert::clusters::MAX_PORTALS`) | the flood's crossed set |

The flood draws a section only when it reaches its cluster, so an instance's triangles go to the clusters they lie in (`structure::instance_clusters`), not one cluster for the whole placement:

| Step | Rule |
|---|---|
| samples | each triangle's centroid and its corners pulled 10% toward it, after the placement |
| locate | each sample moved 0.001 off the face along its normal, then point, leaf, cluster in the structure collision BSP (`h1_convert::collision::locate`, `Converted::leaf_clusters`); in solid, the other side of the face |
| write | the triangle in every distinct cluster a sample lands in: one across a portal is drawn from either side |
| fallback | a triangle no sample locates goes to the cluster most of its placement's triangles took, else the cluster whose box holds the placement's sphere centre, else the nearest (`structure::cluster_of`) |
| water | an instance's water surfaces take the cluster most of its triangles took |

`Converted::instance_clusters` counts the placements split over several clusters, the triangles written to more than one (and the extra copies), and the triangles that fell back; the import writes them to its log beside the structure's losses.

### Active campaign zones

Halo 2's renderer and collision walk each read one active structure.
`structure::zone::compose_slots` checks the active BSPs in scenario
order against the mission’s keys and counts. A single BSP keeps its keys
and checksum. Joined geometry uses a zone path and hashes every source
index, tag ID and checksum.

| Source | Zone |
|---|---|
| Active seam identifiers | Match the index and ID, then pair collision faces with identical planes, opposite signs and reversed vertex rings. Corresponding vertices may differ by up to 0.0001 world units. Ambiguous pairings fail the join. |
| Seam cluster mappings | For each portal, locate the first cluster just inside its face and match the opposite cluster by its authored centre. If no centre matches, probe 0.001 world units into the opposite collision tree and require exactly one mapping for the open cell’s cluster. Multiple centre matches fail the join. |
| Open collision cells | Clip each successive tree into the solid cells of the accumulated tree. Preserve existing open leaves and prune unreachable branches. |
| Collision surfaces | Remove the paired interior faces and their 2D references. Rebase the surviving rings, signed planes, materials and leaf references. |
| Render sections | One section a cluster in member order, each member's further sections (`Converted::overflow`) rebased to the joined clusters and materials; portal lists, placement lists, camera slots and sound palette references follow the same order. The join preserves all source and seam portals and rejects zones past 512. |
| Instance collision | Include collidable placements from the adjoining member when their sphere bounds overlap a cluster's box. |

`Geometry::members` maps each source to its cluster, placement and
material ranges and each original face to its surviving index, if any.
The lighting pass uses the original member indices and checksums. The
normal structure writer builds MOPPs from the joined geometry.

When the collision tables exceed the Halo 2 index limits, the importer
builds overlapping structure slots. Each member has full collision in at least one
slot. Disconnected members stay resident in every slot.

Each slot normally retains complete clusters on both sides of a paired
seam. If a full member and the crossing clusters exceed a table limit,
`structure/zone/partition/cut.rs` selects whole collision cells from the
neighbouring members. The render layout stays the same across slots.

The importer tries five world units of clearance around each paired face.
If the slot would overflow or claim every cluster of a partial member,
it retries in whole units down to two. The slot checksum distinguishes
different margins even when their cluster masks match.

For each face the importer walks the source BSP and clips a temporary
polygon against each split plane expanded by the selected distance.
The surviving pieces select whole leaves, including cells that only
touch the margin.

The slot keeps the union of those leaves and every leaf referencing
a paired face. Original split planes, polygon rings and navigation
references stay intact. Nearby clusters reached by the margin are also
marked resident, while their full member stays in its home slot.

The importer rejects a cut if a crossing cluster is missing, a partial
member would claim every cluster or the slot still exceeds a table limit.

`campaign_slots.rs` appends cluster-qualified switch volumes after the
source volumes. A switch uses the destination member’s cluster range.
Adjacent members in the same destination share a volume. A member
with complete collision in every slot needs no switch of its own.

Each zone occupies a contiguous group of structure slots. Authored
entry volumes take priority over internal partition switches. Every
partition of the previous zone can reach the landing slot.

The importer
first looks for a slot with full collision for all retained members. If
the members span slots, a static commit volume can narrow that set.

Its oriented box must touch at least one retained member. A single slot
must hold all retained members whose cluster bounds intersect its world
bounds. Invalid cluster bounds give no basis to exclude a member.

The importer rejects ambiguous coverage. Lighting and texture packs have
the same absolute slot numbers as the scenario. A placement belongs to its
first complete collision slot.

The game uses
the active root object’s location and waits for the team to regroup before
requesting a switch. Persistence of off-section actors needs in-game checks.

### The zone sets of a mission

A mission has the zone sets it is played in, in its own order
(`h3_map::campaign::played`):

| A zone set | Taken |
|---|---|
| it opens in, or a trigger volume commits | yes |
| a script loads, which starts by itself or is called or woken by one that does | yes |
| loaded before the film that ends the mission, and by nothing else | no |
| only a developer's script loads, which nothing calls | no |

`transition::opening_switches` has the first of them, the route that the
encounters linked by hand go. `scenario/campaign/reached.rs` appends the
rest. One with the same rooms as another has no structures of its own.

A scenario holds 16 structures: the game state has 32 bytes of panes for each,
and the panes of the instances start right after the sixteenth (`0x183fc0`,
`0x184000`). When the zone sets need more, one whose rooms are all in another
becomes that one, the smallest difference first (`Reached::fit`). A set of the
route only becomes an earlier one with the very same rooms.

| Mission | Zone sets | Structures | Shared |
|---|---|---|---|
| `010_jungle` | 9 | 9 | |
| `020_base` | 12 | 11 | 3 is 1 |
| `030_outskirts` | 6 | 10 | |
| `040_voi` | 9 | 9 | |
| `050_floodvoi` | 8 | 9 | |
| `070_waste` | 13 | 14 | |
| `100_citadel` | 13 | 16 | 2 is 1, 8 is 6 |
| `110_hc` | 7 | 13 | |
| `120_halo` | 8 | 15 | 5 is 4 |

These are worked out from the disc's tags. The import settles how many parts a
zone set's collision needs.

A commit volume gets a switch row from every structure whose zone set has a
room the volume's box reaches. It leads to the part that has most of those
rooms whole. From a zone set that comes later in the mission it leads back only
if a volume leads on to that one and none of those overlaps it, or the two
would take turns. A row the route has stays, and a volume the route leaves to a
script gets none. A volume that takes vehicles along is held to the room it
crosses in only when it leads from one zone set, and that is the one room both
have.

An object is in every structure that has its room
(`campaign_objects.rs`, `follow`):

| Object | In several structures |
|---|---|
| Unnamed scenery and sounds | a copy for each. The game makes them with their structure and deletes them with it (`0xd5640`, `0xd4e60`) |
| Named scenery, machines, controls | placed always (`+0x30` is 1). With an origin alone they are put away while another structure is loaded (`0xd5a70`) |
| Anything else | as it is: the game keeps it |

Unnamed scenery that can break is made as the level starts, each copy of it,
and is put right at the first switch.

Members without a shared seam stay disconnected. A shared seam requires
a unique opposite ring for each face. Composition rejects a 2D search tree
mixing a seam with a solid face, incompatible atmosphere tables and counts outside Halo 2's limits.

Each structure maps a breakable set and local surface index to one Halo 2 bit.
A structure with more than 255 panes gives each set one bit, so the panes of a
set break together (`structure::PANES_JOINED`). 020_bsp_070 has 4,032 panes in 168 sets.
The join allocates independent bits to retained panes of each member.
Both faces share a bit, with 255 reserved for surfaces without a pane.
The collision mask preserves standing panes.

Fracture effects and runtime damage still require separate bindings.

`disc_sierra_chief_crater_joins_both_sides` checks the opening zone's
source geometry, ground under the player start and collision across each
shared face against the two source trees.

### Campaign navigation

`structure::zone::navigation` reads each active member’s authored graph
from Halo 3 `sbsp+0xf0`. The composed structure writes one Halo 2
[`PathfindingData`](../../formats/tags/pathfinding.md) at `sbsp+0xc4`
through `pathfind::build::element`. The active structure includes navigation even for
single-member campaign zones. The composer accepts missing navigation
only when all input graphs are absent.

`Member::sectors` records the joined sector interval for each whole graph. Partial projections have no such interval. Scenario firing positions use this interval and the member’s cluster range, including when a source area moves to a different row in the exported zone.

If the combined link count or door boundaries exceed the 16-bit link
budget, each switchable BSP gets a home slot with its complete graph.
Members without a crossing stay whole in every slot.

In the overlap, `navigation::components` keeps whole connected groups of
sectors and links rooted at any terrain surface, hint owner or hint
target, including both sides of doors and all seam links. It follows
the terrain 2D trees, preserves source order and remaps each reference.
Members with jump rails keep their full graph.

Disconnected groups with no terrain or hint binding stay in the home
slot. The composer rejects slots that still exceed the limits.

| Source records | Zone indices |
|---|---|
| Sectors and links | Keep the source rings. Rebase each side’s sector and successor, preserving the absent side. |
| Surface refs and 2D nodes | Keep one ref per surviving collision surface. Rebase node and sector targets separately, preserving the high bit and null values. |
| Compiled hints | Rebase intersection links (kind 0), jump and wall-jump vertices and landing sectors (1 and 6), hoist sectors, endpoints and directions (5), and their chains. |
| Seam hints (9) | Require matching seam identifiers, slot tables, reversed endpoints and an unused side on each edge. Both rings share the joined link and vertex indices. |
| Door hints (10) | Validate the scenario machine and retain its link mapping in `Geometry::door_links`. Split a crossing into two closed AI boundaries while keeping the player collision mesh intact. The joined Workertown and Warehouse section retains the three crossings whose open positions the source scripts establish for that section. Other sections keep their own boundaries. A door marked as a seam stays on its original boundary only if it has one occupied side and no seam mapping. |
| Geometry identity | Check the source checksums, surface and placement counts. Write the combined structure checksum. |

`Converted::left_out` counts unjoined navigation seam ends and unsupported
object projections. A mismatched or already occupied edge keeps its own
sector adjacency. Halo 3’s instance projections can name noncontiguous
sectors through additional 2D trees. Halo 2’s object records require
sector ranges.

The home graph retains those sectors, with each
placement’s object reference set to none. This leaves actor lookup on
instance surfaces and in-game traversal of hints unverified. AI door boundaries stay closed even when a machine moves. The
converter reports jumps attached to mobile endpoints as losses and
rejects unknown hint kinds and nonempty giant tables.

`navigation::detached` reads the auxiliary 2D root at pathfinding
offset `+0x70`. It accepts one isolated tree of walkable floors in
the XY plane. The converter rejects shared subtrees, links to other
sectors, hinted floors and references from terrain or object surfaces.

Every slot keeps the nodes, sectors and link rings. Halo 2 has one
root per collision surface and no separate entry for this tree.
`Converted::left_out` counts the unbound root. The converter never
assigns it to a terrain surface.

A jump seam stores one take-off rail in each BSP. The importer checks
the local hint chain and pairs rails by scenario user-jump index. When
both sides are active, it splits the rails at the combined sector
boundaries and writes a pair of ordinary Halo 2 jump hints for each
overlap. A rail without its partner remains closed and contributes to
the navigation loss count. The jump seam index never becomes a vertex
or mobile-object reference.

## Wide levels

A cluster whose triangles pass one retail section (65,535 vertices or indices) is packed into several retail sections: its first in `Converted::sections`, the rest in `Converted::overflow` with their cluster. A level with any is written wide ([wide-geometry.md](../../engine/wide-geometry.md), "What the guest keeps"); a level with none stays in retail form. The gate is per level: on a wide level every cluster's section is in the `wgeo` tag.

| Written | From |
|---|---|
| `wgeo` render block, one section a cluster | the cluster's sections joined (`structure::wide::cluster`): streams end to end, `u32` indices and ranges, one subpart a part, the section info's opaque-vertex count summed |
| `wgeo` sections after the clusters | a none per instanced definition (they have no render geometry) |
| `wgeo` root | the scenario structure slot (`Converted::structure_slot`: the BSP index, or the composed zone slot's index the import sets); retail limits with the section vertices and indices raised to the largest section's, 256 parts a section; no collision or path refs block |
| `sbsp` cluster section | the guest part table: each part's record with its index and subpart ranges zero, the visibility code and reorder table over the parts' boxes; no subparts, indices, descriptors or vertices (`structure::wide::cut`) |
| `sbsp` cluster info | part counts, bounds and predicted shaders from a proxy section of one box a part (`wide::Cluster::proxy`), which the Halo 1 writer is given in the cluster's place; then the vertex, triangle and subpart counts zero (`structure::wide::apply`) |
| `sbsp` leaf runs | each leaf keeps its cluster with no run; no surface references (`+0x4c`) |
| store | `[sbsp, ltmp, wgeo]`; the `wgeo` key is the `sbsp`'s path, out of the BSP region |

The collision is not split: it stays in the guest (`sbsp+0x14`), in retail form.

Refused, naming the cluster: more than 256 materials in one cluster (a guest layer item names a part by a byte, and parts of two materials cannot join), and sections on two lightmap pages.

### Joined parts

A cluster has a part for each material of each instance baked into it, so most campaign levels have clusters past the 256 parts a guest layer item can name: up to 1,381 in the missions, of at most 169 materials ([measured](notes/2026-12-29-cluster-parts.md)). `structure::wide::parts::groups` joins parts of one material until 256 are left, and no further. A cluster of 256 parts or fewer is written as it is.

| Rule | Why |
|---|---|
| the pair with the smallest joined box goes first | a small box keeps the visibility test useful |
| opaque parts before decals, decals before see-through parts | an opaque part's place in the order does not show |
| a decal or see-through part is not moved past one it overlaps, until nothing else is left to join | the order seen stays the same |
| the joined part holds its members' triangles in their order, and its record their box and sphere | nothing is left out of the picture |

Objects on a wide level read no lightmap under them: the leaf runs are empty, so the sample under an object (`engine::sim_lightmap::object::ray`) and the decal shade (`0x14ac60`) resolve no triangle. A converted Halo 3 `ltmp` names no lightmap bitmap, so that sample already reads the structure as unlit on every Halo 3 level, retail or wide. Halo 3 objects light from the native `h3_render::probe::Probes::at_sphere` stand-in, built from the native world's draws, which a wide level takes from the `wgeo` render block; Halo 2 and Halo 1 objects on Halo 3 levels take `h3_render::object_light`. A wide level loses nothing there that a retail one has.

The `sbsp` keeps no geometry, so a reader of `sbsp` sections (`level_geo::store::StructureSections`) takes the `wgeo` section in retail form and refuses one past 16 bits; `readback::cluster_section` reads the `wgeo` section itself.

## Interfaces

| Call | Gives |
|---|---|
| `structure::convert(set, bsp, prefix)` | `Converted`: sections, each cluster's further sections (`overflow`), pieces, collision, MOPP, definitions, placements, materials, portals, source counts |
| `visibility::read`, `visibility::build` | Halo 3's portals and cluster lists, checked; Halo 2 `Visibility` and the rewound count |
| `structure::wide::{pieces, cluster, cut, apply, add_tag}` | a wide level's cluster joined, its proxy and guest part table, the `sbsp` cut in place, the `wgeo` tag ([Wide levels](#wide-levels)) |
| `Converted::to_store(globals)` | `[sbsp, ltmp]`, and a wide level's `wgeo` after them, as `h1_store::Built` in the BSP region; each material a `Ref` to `<prefix><render method path>` (`shad`), and a material naming no render method (Construct has one) to the placeholder `<prefix>shaders\invalid` (`structure::NO_RENDER_METHOD`); each collision material's global material index ([Global materials](#global-materials)); every cluster's atmosphere (`+0x6f`) element 0, the authored fog ([scenario.md](scenario.md)) |
| `Converted::written(globals)` | `sbsp` root and `ltmp` payload before layout, and the `wgeo` tag's datum on a wide level |
| `geometry::read_buffers`, `decode_mesh` | a resource's buffers; a mesh's vertices and parts |
| `readback::cluster_section(written, cluster)` | a written section's parts and triangles, read through `tags::geometry` as the game loads them; on a wide level, the `wgeo` section's (`wgeo::decode_render`) |
| `readback::collision_triangles`, `point_triangle` | a BSP's surfaces fanned to triangles; point-to-triangle distance |
| `collision::read_blocks`, `decode`, `decode_counted`, `worst_plane_fit` | a BSP in Halo 2's layout; the largest ring-vertex distance from its plane |

`to_store` builds with `Built::new_in(Game::Halo3, ..)`, so `templates` is empty. A material no native family covers gets a copy of Halo 2's `shaders\invalid` under its key ([scenario.md](scenario.md), "The import's level step"; [materials.md](materials.md)). `CollisionMaterial` keeps Halo 3's index and name beside the Halo 2 index.

## Rules and limits

- One structure collision BSP per resource; more is `Error::Unsupported`.
- Halo 3 part types are unmapped; a part's Halo 2 kind comes from its render method's group (`rmd ` decal, `rmhg` transparent, else opaque).
- A wide section holds at most 256 parts (`level_geo::store::GUEST_PARTS`); a cluster past it has parts of one material joined ([Joined parts](#joined-parts)).
- The `ltmp` has every cluster unlit; SH is the lightmap bundle ([lighting.md](lighting.md)).

## Not verified

Rolled up in [import.md](import.md), "What's left".

- A wide Halo 3 level built into a map and played: the map build takes the tags the scenario reaches, and nothing names the `wgeo` tag; the guest's volume pass over a part table with no subparts (the twin's form).
- Halo 3's portal plane index names the structure BSP's planes and its back cluster is behind the plane (the conversion refuses an off-plane polygon; `disc_guardian_s_portals_reach_every_cluster` checks winding). Guardian plays with its portals drawn.
- World bounds: the border-phantom deletion is read from the code (`0x001c2d9b`, `0x002784c0`, `0x002789f0`); no run has shown a Riverworld spawn with the bounds fixed.
- Vehicles on instance floors (a biped stands on them in game): the type 2 key path (`0x001eea50`, `0x001ef3e0`, `0x001ef950`) and slot place (`+0xb0`) come from lifted code, not a retail `sbsp` dump; zeroed fields are listed in the evidence note.
- `slip` and `plane negated` meanings; the Halo 3 to Halo 2 material table's Halo 3 names (the disc test prints any missing).
- The lightmap coordinate format (unsigned or signed normalised) and what each addresses ([lighting.md](lighting.md)).
- `render_geometry_zone_asset_datum_2` (the slot after an empty one, unused); the surface's last byte; the leaf's second byte.
- Halo 3 part types and transparent sorting.
- What declaration 27's nine floats are (the first is 3.178 on every Riverworld water vertex), and the tessellation the water family does with them.

## Related

[import.md](import.md), [map-format.md](map-format.md), [tags.md](tags.md), [structure-bsp.md](../../formats/tags/structure-bsp.md), [mopp.md](../../formats/mopp/mopp.md), [asset-store-levels.md](../h1/asset-store-levels.md).
