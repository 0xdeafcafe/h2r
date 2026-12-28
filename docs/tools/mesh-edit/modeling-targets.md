# Modeling targets: the Halo 2 round trip

Status: Partly built. Structure render geometry and render models are
read and written in place and grown (`crates/tools/geometry-edit`,
`crates/formats/tags/src/geometry_write.rs`, `MapEditor::patch_raw` and
`append_raw`). Collision models, a level's collision and a physics
model's shapes are edited and saved (`crates/tools/collision-build`).
Lightmap rebakes are a design, and portals are shown and not edited.
Code: `crates/tools/mesh-edit`, `crates/tools/geometry-edit`,
`crates/formats/tags/src/geometry_write.rs`,
`crates/formats/map/src/writer.rs`.
Switch: none in the environment. The session switches **Allow growing full blocks** and **Allow unverified geometry writes** (both off by default) gate the write classes below.

How each thing the Modeling tool of [modeling.md](modeling.md) edits is
read into a mesh and written back: structure BSP render geometry, its
collision, portals and clusters, lightmaps, render models, collision and
physics models. For each: the read path, the edit model, the write path,
what is recomputed, the limits, what is risky and what is deferred. The
rule that must hold: an unedited target writes back byte for byte, and
an edit changes only the bytes it has to.

Evidence labels are those of [docs-style.md](../../meta/docs-style.md);
**V** and **E** facts are cited from the format pages, which hold their
evidence. The slices that build this are in modeling.md, "Slices".

## The session and the save

`geometry_edit::Target` names what a mesh came from; `GeometrySession`
holds the open targets, their source bytes, the meshes and the checks,
with no UI, as `scenario_edit::Session` does for placements. Its edits
join the map's save: `Session::set_geometry_changes` hands
`scenario_edit::Changes` three more lists, so the dirty mark, **Save map
as...** and packages count them as they count tag patches.

| List | Written by | Rule |
|---|---|---|
| `tag_patches`: `(TagId, offset, bytes)` | `MapEditor::patch_tag` | fixed length, in the tag's own space, so it reaches `sbsp` and `ltmp` in a BSP region |
| `raw_patches`: `(file offset, bytes)` | `MapEditor::patch_raw` | fixed length, inside one local raw block, never the header, index or tables |
| `raw_appends`: bytes, alignment, and the tag word that takes its raw pointer | `MapEditor::append_raw` | placed where the tag index starts, as `map::build` places raw data; the index and metadata follow it, header `+0x10` and `+8` grow by the bytes padded to a page; the metadata still ends the file, so `append_metadata` still works. Refused on a map whose metadata does not end the file, or with a BSP region or string table past the index (`Map::raw_append_refusal`) |

Three write classes follow from them. A target's edit is in the lowest
class that holds it, and the status bar and `geometry.check` name it.

| Class | When | Writes | Gate |
|---|---|---|---|
| **In place** | no element count changes: verts moved, coordinates or normals changed | `raw_patches` over the old block, `tag_patches` for bounds | Allow unverified geometry writes, until a game run has loaded one |
| **Grown raw** | vertex, index or part counts change | a new raw block in `raw_new`; `tag_patches` for the block info, resource entries and counts | Allow unverified geometry writes, until a game run has loaded one |
| **Grown blocks** | a tag block gets more elements (collision, a new material) | `raw_new` as needed, and the block appended to the ordinary metadata with its `(count, address)` pointed there (`Changes::tag_grown`; a structure's level collision through `Changes::geometry_grown`, whose pair may lie in a BSP region) | Allow growing full blocks, and for a block of an `sbsp` also Allow unverified geometry writes |

A package of such a map is a BPS patch when the length changed, as for
grown scenario blocks, and its `[result] geometry` hash
(`scenario_edit::package::geometry_hash`) differs from its base's.

The section encoder in `tags` is the one section
encoder: `encode_section(layout: &SectionLayout, data: &SectionData)`
returns the framed raw block (`blkh`, struct, `rsrc` resources, `blkf`)
and its resource entries, for `STRUCTURE_SECTION` and `MODEL_SECTION`. It
keeps every resource it does not interpret from the source block. Its
test is the decoder: `decode_section(encode_section(x)) == x`, and on a
source block `encode(decode(block))` is the block.

## Structure BSP render geometry

- **Read.** `tags::structure::StructureRender::read`, then each
  cluster's and instanced geometry definition's section through
  `level_geo::store::StructureSections` (`GeometryHeader::load` on a
  retail map; a wide twin's `wgeo` render block, which the session opens
  for viewing and refuses to write,
  [wide-geometry.md](../../engine/wide-geometry.md#what-the-guest-keeps)).
  One mesh per section; a part is a face group; the part's
  material is the face material. Instances are objects placing a
  definition's mesh (`InstancedGeometryInstance::transform`).
- **Edit.** Positions are `f32` (stream `01`), texture coordinates `f32`
  (`18`), the frame three packed 11:11:10 vectors (`1b`), the lightmap
  coordinate two normalised `i16` (`1f`), the incident direction packed
  (`30`). An instance moves, turns and scales as an object, with no mesh
  edit.
- **Write, in place.** Changed vertices' stream bytes; each touched
  part's sphere (`+0x10`, `+0x2c`) and box (`+0x30`); the cluster's
  bounds (`+0x54`). An instance: the `0x58` placement's scale, basis and
  translation, kept rigid (`InstancedGeometryInstance::is_rigid`).
- **Write, grown.** The whole section through `encode_section`. Parts
  keep their source order and kinds, a new face stays in its group, and
  each part has one subpart. Recomputed: the section info counts (`00`
  to `26`, filled as `h1_convert::structure::Structure::write` fills
  them), the block info sizes and resource entries, the visibility MOPP
  and its `2n` table (`h1_convert::structure::visibility_mopp`, checked by
  `check_visibility`), part spheres and boxes, cluster bounds. The
  cluster's predicted resources stay, since no material is added.
  A repainted triangle moves to the unique part for its new material.
  When there is no unique receiver, repainted opaque faces get a separate
  part with their source part's draw settings and the new material from
  the structure's material block. Other faces require a unique receiver.
  When the room did not use the new material, collision rebuilds use the
  source part's material to recover the face's original collision attributes.
  Built in `geometry_edit::grow`: a part left with no face is dropped,
  a new vertex starts from the bytes of a source vertex at the same mesh
  vertex (so the incident light stream carries over), the code and table
  are rebuilt only when the source section has them, and an encoding
  that still fits the old block is written over it in place. The
  cluster's bounds grow to hold the new vertices; the block info word
  takes the appended block's pointer, and the old block stays,
  unreferenced.
- **Limits.** 65,535 vertices and 65,535 indices a section (`u16`
  counts; `h1_convert::structure::SECTION_MAX`); a raw block under 16 MiB
  (`geometry::MAX_BLOCK_SIZE`); a material index below the count at
  `sbsp+0xa4`; the map under `map::writer::cache_size_limit`; raw file
  offsets under 2^30.
- **Risky.** The visibility MOPP and table: a wrong table made the engine
  write past a view's mask and fault
  ([multiplayer.md](../../games/h1/multiplayer/multiplayer.md), "The converted structure
  BSP"). `unknown_0c`, the opaque vertex count, sizes lightmap bucket
  ranges ([structure-bsp.md](../../formats/tags/structure-bsp.md)): an
  instanced definition that a lightmap bucket reaches through a placement's
  reference keeps its vertex count and order, so an edit that changes either
  is refused when it is made (`GeometrySession::stage`), and a selection or a
  move never is. No bucket lights a cluster: its section has its own lightmap
  coordinates, and the group's cluster references are for objects
  ([native-world.md](../../engine/native-render/world/native-world.md)), so a
  cluster's counts can change.
- **A material the structure does not list** goes after those it does
  (`GeometrySession::add_material`): the save writes a longer block at
  `sbsp+0xa4`, inside the structure (`geometry_edit::material_list`). The
  cluster's predicted resources stay, so they do not name the new
  shader's pictures.
- **Deferred.** New clusters, new instanced
  definitions, the second visibility code (`0x1000` entries), in-tag
  sections (`GeometryHeader::embedded_section`, 44 on the disc).

## Structure collision

The collision BSP is the block at `sbsp+0x14`
(`Bsp::decode_structure`): planes, a 3D tree, leaves, 2D references, 2D
trees, surfaces, a winged-edge table and vertices. A render edit does
not touch it. **Editing render geometry leaves the collision as it was**
and the session marks the target collision-stale; the viewport's
collision overlay shows the difference. Changing the collision is three
steps of rising risk.

1. **The compiler** (`crates/tools/collision-build`, built; modeling.md,
   "The collision compiler"). `build(polygons: &[Polygon]) ->
   Result<Compiled>` (the `Bsp` and each surface's source polygon) from
   convex, planar polygons with a material and flags each:
   - weld vertices; build the winged-edge table (each edge names its two
     surfaces, forward and reverse edges, so `Bsp::surface_ring` closes);
     split polygons over eight vertices (**V**: retail rings have at most
     eight, and Havok's surface shape copies a ring with no count check);
   - gather unit planes, one per distinct plane, a surface naming its
     plane with bit 15 for the flipped side;
   - build the 3D tree by recursive partition on a surface's plane
     ([fewest splits and even sides](modeling.md#the-depth-of-a-tree)),
     splitting straddling polygons; a side with no polygon left is
     solid when a one-sided polygon on the node's plane faces away from
     it and none faces it, else an open leaf;
   - give each open leaf one 2D reference per plane it borders that has
     surfaces, its flip bit saying the leaf is on the plane's back, and
     a 2D tree over those surfaces in the plane's projection
     (`collision_build::query::PROJECTION`, `dominant_axis`);
   - set leaf flag bit 0 where a reference reaches a two-sided surface.

   It refuses what the packed fields cannot hold
   (`collision_build::Limits::HALO2`: 32,767 surfaces behind a 2D child,
   65,535 edges or vertices, 2^23 nodes, 2^23 - 1 leaves, 255 references
   a leaf). Acceptance is the engine's
   own walks as `collision_build::query` models them (the same model as
   `h1_convert::surface_query`), in `collision_build::verify::check` and
   the crate's tests: `Bsp::validate` passes; every surface's centroid walks
   its reference's 2D tree back to it; every reference is on its leaf's
   path on the side its flip bit says; and for a set of random segments
   the first hit of `vector` equals a brute-force ray against the
   polygons.
2. **Adding solids** to a level (`collision_build::{merge, level}` and
   `geometry_edit::level_collision`, built; modeling.md, "The collision
   compiler"). A closed mesh compiles to its own small `Bsp` and unites
   with the level's through `collision_build::merge::merge` (the method of
   `h1_convert::scenery_collision::merge`, with `collision_build::cell` shared by both), which appends and so keeps
   every existing plane, surface and leaf index. Each added leaf takes the
   cluster of the leaf it stands in (`Merged::stand_ins`): its element of
   the per-leaf block at `sbsp+0x2c` is a copy of the stand-in's. Then
   the structure's MOPP is rebuilt (`mopp::build` over every structure
   surface plus retail's other keys, as the test `replaced_retail_levels`
   does) and written over the old program when it fits, else as a grown
   block. A level with pathfinding (`sbsp+0xc4`) keeps its sectors; the
   new solid has none. This is the grown-blocks class: every collision
   block that gains elements and the per-leaf block move to the ordinary
   metadata.
3. **Rebuilding** a level's collision from its edited surfaces (moving or
   deleting a wall). Every table that indexes the collision must follow:
   the per-leaf block (cluster per leaf, by locating each new leaf's
   centre in the old tree), portals' plane indices (their planes are
   appended first, in order), the MOPP, pathfinding
   (`pathfind::generate`, which has no instanced or object sectors),
   surface materials and breakable-surface bytes (carried as face
   attributes). A sculpt stroke on a cluster does this
   (`geometry_edit::level_rebuild`; [modeling.md](modeling.md),
   "Sculpting"): leaves take the old leaf their cell's centre stood in,
   portal planes are kept and renumbered, and pathfinding is generated
   again, refused while hints or object references name sectors. Named
   fields cover under 15% of `sbsp`
   ([editor.md](../../apps/studio/editor.md), "The field registry"), so other holders of a
   surface, leaf or plane index may exist (**S**). This step is built
   for converted Halo 1 maps first, where `h1-convert` writes every field
   ([modeling.md](modeling.md), "Converted Halo 1 maps"), and for retail maps only when a disc survey shows no other
   holder.

## Portals, clusters and visibility

The engine draws a structure by flooding portals from the camera's
cluster and draws a cluster's section only when the flood reaches it
(**E**, multiplayer.md "Clusters and portals"). So a face is seen from
where its *section's* cluster is seen, wherever the face is.

- A face stays in its section. `geometry.check` reports
  `OUT_OF_CLUSTER` for a vertex whose point locates
  (`surface_query::locate`, then the leaf's cluster) in another cluster,
  and the viewport tints it: it is drawn, but culled with the wrong
  room. Moving faces between sections (a cut and a paste, both sections
  written) is the fix.
- Portals, the cluster graph, the visibility rows (`sbsp+0x54`,
  `+0x58`), sky indices and sound palettes are shown (an overlay of
  portal polygons and cluster colours) and not edited by hand. A sculpt
  stroke lays a portal's ground edge along the new surface, and refuses a
  cut that leaves a gap under it. A wall moved past a portal leaves a
  hole in the flood's seal; the check reports a portal whose polygon no
  longer touches collision surfaces on all its edges.
- Portal and cluster editing, and new clusters, are out of scope. They
  need the cluster split, the portal limits (512, and 256 flood nodes:
  `h1_convert::clusters::MAX_PORTALS`, `h1_convert::flood`) and the sound
  and sky tables rebuilt together.

## Lightmaps

A cluster's lightmap is a page of the `ltmp` group's bitmap sampled at
each vertex's `1f` coordinate; instances and placed scenery are lit per
vertex from bucket streams (`2e`, `2f`), reached by first-vertex offsets
([lighting.md](../../formats/tags/lighting.md)). Three policies, in the order
they are built (**Design**):

1. **Keep, marked stale.** Moved vertices keep their lightmap
   coordinates, so they keep their baked light. New faces copy the
   coordinates of the corners they came from. Every such face is
   lightmap-stale: the viewport can tint them, `geometry.check` counts
   them, and the save's log line says how many. Nothing is invalidated,
   because a level with its lightmap dropped is drawn by another shader
   path and looks worse than a stale one.
2. **Checksum.** A grown or collision write gives the structure a new
   checksum in each place that holds it (`sbsp+0x08`, each cluster's
   `+0x94`, the lightmap group's `+0x04`, the pathfinding element's), so
   the engine still pairs BSP and lightmap, and offline caches keyed by
   it (the split pages of
   [dynamic-lighting.md](../../engine/native-render/lighting/dynamic-lighting.md)) miss instead
   of serving the old level's light.
3. **Rebake.** `geometry_edit::Relighter` is a trait the session calls
   with the stale faces' world triangles and their page:
   `relight(&StaleRegion) -> Result<PagePatch>`. An implementation
   assigns new faces free texels (a chart per connected stale patch,
   packed into the page's unused area, else a new page through the
   Textures tool's grown path), lights them, and returns pixels and
   coordinates; the session writes them as a bitmap edit and `1f`
   changes. The first implementation is direct sun plus a flat ambient
   fitted to the page's neighbours; the transport of
   [live-gi.md](../../engine/native-render/lighting/live-gi.md) replaces it when that work
   lands. A level rebaked this way is a relight, not Bungie's bake
   (dynamic-lighting.md, "Approaches").

A vertex lit from a bucket keeps its place: its section is in-place
only (above). Rewriting bucket streams is deferred.

## Render models (`mode`)

- **Read.** `tags::model::RenderModelGeometry::read`; each section
  through `MODEL_SECTION`. The Modeling tool lists a model's regions,
  permutations and the six LOD sections each names, and opens one
  section as a mesh, drawn on the model's other sections in the bind
  pose.
- **Edit.** Positions are `s16` in the model's one compression box
  (types `02`, `04`, `06`, `08`, `0a`), texture coordinates `s16` in its
  UV box (`19`) or `f32` (`18`), the frame packed (`1b`). A vert carries
  its nodes and weights; copies and cuts copy or interpolate them, and
  a result with more influences than the section's vertex type holds
  keeps the largest, renormalised to 255. The weight ops write a row
  wide enough instead
  ([the rig](../anim-edit/animation-documents.md#weights)). Markers (the
  groups at `+0x58`) are points with a rotation in their node's space,
  edited through the tag (`rig.markers`).
- **Kept apart.** A model a package makes of a mesh file opens and is edited
  as any other, and no write is of it (`GeometrySession::set_apart`): its
  shape is saved in the file
  ([structure-import.md](../../apps/studio/structure-import.md#in-studio)).
- **Write, in place.** Requantised positions and coordinates, and weights
  whose bones the section's node map and row type hold. A vertex
  outside the compression box, or a texture coordinate outside its UV
  box, grows that box (`ModeCompression`, patched)
  and then every section of the model is requantised, each still its own
  size.
- **Write, grown.** The section through `encode_section`, keeping the
  node map and the uninterpreted blocks (`10`, `44`, `54`, `5c`) from
  the source, the map longer where the weights need another bone
  (`geometry-edit/src/skin.rs`); the section record's counts and block
  info; parts as
  triangle lists (flag `0x8`) with one subpart each, as
  `h1_assets::models::mode` writes them. A part that was a strip becomes
  a list, except in a sky's model, which is refused (the sky draw draws
  every part as a strip, [sky.md](../../games/h1/assets/sky.md)).
- **LODs.** An edit changes one section. The others are stale, and the
  session offers **Use for lower LODs**
  (`GeometrySession::set_use_for_lower_lods`, one undo step; the
  section's checkbox in the window and `geometry.lower_lods` in the agent
  API): in each
  permutation whose highest level naming the section is `k`, every
  present level below `k` is pointed at it, as fixed patches of the
  permutation's LOD indices (`+4`); a level that is -1 stays -1. With
  `auto` (`GeometrySession::auto_lower_lods`, **Fill lower LODs**,
  `geometry.lower_lods auto=`) the indices stay and the sections the
  lower levels name are filled with the section simplified instead
  ([modeling.md](modeling.md), "Retopology, unwrap and LODs"), each a
  grown write with skins through both node maps.
- **Limits.** 65,535 vertices a section; node indices are bytes into the
  section's node map.
- **Shared sections.** The editor never writes the shared caches. A model
  section whose block is in `shared.map` or another cache is written as a
  whole block of the open map's own, with its pointer made local, whether
  the edit grows it or not (`own_writes` and `grown_writes` in
  `geometry-edit/src/session.rs`). Other maps keep the shared block. It is
  refused, with the reason, where the open map can't take raw data.
- **The disc's shape in a save.** A patch copies what is as it was from the
  map and gives the rest itself. `geometry_edit::held` reads what a finished
  patch gives (`content::patch::Patch::literals`) and counts the corners,
  planes and faces in it that the disc's map has too, wherever it has them:

  | Given in the patch | Counted when |
  |---|---|
  | A corner | The disc has one within a ten-thousandth of a unit, or a step of the model's box when that is more |
  | A collision plane | The disc has its equation, from either side |
  | A face: its indices, or its surface and edges | The disc has a face with the same corners |

  The disc's side is every tag the patch writes to and every one whose meshes
  are open. Visibility code and the BSPs' trees are not counted. What the
  disc's map has byte for byte is then copied from the player's own
  (`App::copied_short`, `content::patch::Bps::copying`): a patch can copy a
  few bytes from anywhere in the map, and every reader of patches does. A
  row that is numbered another way, values packed again in another box and
  what only `shared.map` has stay in it. The finished patch is read again:
  over 128 bytes (`held::LIMIT`, some ten corners) the save is marked
  ([built from your disc](../../apps/studio/structure-pack.md#built-from-your-disc)),
  and so is one that can't be read (`App::geometry_patch` in
  `studio/src/app/disc_mark.rs`). Collision compiled again is marked whatever
  the count (`GeometrySession::compiles_collision`). Where there is no patch to
  read, the kind of edit says it (`Patches::from_disc`): a part of a shared
  section, a box that grew, bones renamed, collision compiled again.
- **Bones.** Edited through the tags that keep them (`rig.bones`,
  [the rig](../anim-edit/animation-documents.md#bones)).
- **Deferred.** New sections, regions and permutations, the second
  texture coordinate set, PRT data.

## Collision and physics models

- **`coll`.** One collision BSP per region permutation
  (`tags::collision::Collision`), the same eight blocks as the level's.
  A BSP opens as a polygon mesh (`Mesh::from_polygons` over
  `Bsp::surface_ring`); the save compiles it with `collision-build` and
  writes the blocks as grown blocks (a `coll` is one contiguous payload,
  so a block that still fits is patched where it is). One left with no
  element, as a convex shape leaves no 2D node, has its pair set to
  nothing. A permutation with
  BSP physics slots gets each slot's box and MOPP code again
  (`collision_build::coll::rebuild`, as `h1_objects::coll::bsp_box` and
  `bsp_mopp` write them for converted objects). The object's small trees
  make this the compiler's first user. **From render** makes a
  collision mesh from a render section's faces, welded and joined into
  convex polygons (`collision_build::from_render`). Faces drawn in
  layers (an overlay on a wall) overlap on one plane, which a 2D tree
  cannot hold; `collision_build::disjoint` cuts them apart first. Larger
  polygons are kept first (ties by index); a polygon that overlaps a kept
  one with the same facing (either facing when one is two-sided) loses
  the part under it, its rest cut into convex pieces along the kept
  polygon's edge lines, and one wholly under is left out. The result
  lists each output's source, the inputs cut and the inputs left out. A
  pair the compiler still cannot separate is named in its
  `Overlap` error (`tree2d.rs`). The session opens a BSP as `coll_bsp:<tag>:<n>`
  (`geometry-edit/src/coll_target.rs`); modeling.md, "The collision
  compiler", has its write.
- **`phmo`.** The World's physics pane and `model.physics.set` edit the local
  physics model's spheres, pills, boxes and polyhedra. A primitive edit
  patches the selected radius, half extents, capsule endpoint or
  transform. A hull vertex edit patches its transposed slot and refits
  the affected planes and AABB. The face layout and all block counts
  stay fixed. A shape referenced by a MOPP requires a rebuild. The
  editor reports that rigid-body bounds and mass properties may be
  stale and preserves those fields. The patches save with the map and
  form one step in the tag document's undo history.

  **Shapes it falls by** (`ui/screens/world/physics/shapes.rs`) lists the shapes of
  the physics model picked, and the fields of the one pressed:

  ```text
  v Shapes it falls by
    Model    crate_phmo                v
    Ball 1
    Box 1
    Radius                 0.250 units
    Place     X 0.000  Y 0.000  Z 0.100
    Turned    X 0.0    Y 0.0    Z 30.0
  ```

  A turn is shown in degrees and written as the rotation it is. A number is
  written when it is let go of (`TagAction::SetPhysicsShape`), as one step of
  Undo ([physics-lab.md](../../apps/studio/physics-lab.md#editing-shapes)).

## Evidence

- **Code**: no encoder for sections exists in `crates/formats/tags`; the
  two writers are `h1_convert::structure::raw_block` and
  `h1_assets::models::mode`'s `build_section`.
- **Code**: `MapEditor::queue` takes file offsets and refuses only the
  header, the index and the string and name tables, so a raw patch is
  the same queue behind a new entry point.
- **Code**: `map::build` writes local raw data after the pinned prefix
  and before the index (`TagSet::from_map`, `add_raw`); `append_raw`
  places it the same way.
- **V** ([map-builder.md](../../formats/map/map-builder.md)): retail `sbsp` and
  `ltmp` are not relocated by the schema; a pinned map's BSP space
  cannot grow.
- **V** ([collision.md](../../formats/tags/collision.md), "What the engine does
  with a BSP"): the centroid, reference-side and leaf-flag properties
  hold on every retail structure BSP, so they are the compiler's
  acceptance tests.
- **S**: the engine follows an `sbsp` block pointer into ordinary
  metadata. A map with one loading and colliding verifies it.
- **S**: nothing but the fields listed under "Structure collision" holds
  a collision surface, leaf or plane index. A disc survey of `sbsp`
  words that are valid indices on every map, then the engine's readers,
  verifies it.
- **S**: `unknown_0c` is the opaque vertex count and nothing else reads
  vertex order. The bucket range check of structure-bsp.md is its only
  evidence.

## Not verified

- That the game loads a map with raw data appended before its index by
  `MapEditor::append_raw` (the builder's maps place raw data the same
  way and converted maps load).
- That a grown cluster section draws: its visibility code, table and
  section info as the engine's volume pass reads them.
- That a grown `mode` section draws and skins in game, at every LOD.
- That a compiled collision BSP plays as retail's does: bullets, a
  biped's ground checks, vehicles and Havok contacts on its surfaces.
- That an `sbsp` block in ordinary metadata is accepted, and how much
  tag memory a map really has past the empirical bound.
- That a new structure checksum leaves the lightmap applied and nothing
  else compares it.
- Editing a map-pack map, whose metadata is already past the multiplayer
  bound.

## Related

- [modeling.md](modeling.md): the mesh kernel, the tools, the API and
  the slices.
- [scenario-editor.md](../scenario-edit/scenario-editor.md) §3 and §5: the save these
  changes join.
- [structure-bsp.md](../../formats/tags/structure-bsp.md),
  [map-format.md](../../formats/map/map-format.md) ("Render-model geometry",
  "Growing the metadata"), [collision.md](../../formats/tags/collision.md),
  [mopp.md](../../formats/mopp/mopp.md),
  [pathfinding.md](../../formats/tags/pathfinding.md),
  [lighting.md](../../formats/tags/lighting.md),
  [map-builder.md](../../formats/map/map-builder.md): the formats.
- [multiplayer.md](../../games/h1/multiplayer/multiplayer.md),
  [models.md](../../games/h1/objects/models.md): what the Halo 1 converter writes,
  field by field.
- [dynamic-lighting.md](../../engine/native-render/lighting/dynamic-lighting.md),
  [live-gi.md](../../engine/native-render/lighting/live-gi.md): the lighting work the rebake
  hook meets.
