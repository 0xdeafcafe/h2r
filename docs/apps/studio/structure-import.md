# Structure import and export

Status: Built. The disc tests build, replace and export ([notes/2026-12-14-structure-import-disc-run.md](notes/2026-12-14-structure-import-disc-run.md)) and write rooms and portals ([notes/2026-12-14-structure-import-rooms-run.md](notes/2026-12-14-structure-import-rooms-run.md)); not opened in a window or a game. One structure an import: no second BSP, no instanced geometry ("Not built").
Code: `crates/tools/structure-import/src/` (`lib.rs`, `scene.rs`, `gltf.rs`, `obj.rs`, `picture.rs`, `names.rs`, `build.rs`, `glb.rs`, `level.rs`, `doc.rs`, `model.rs`, `gltf/pack.rs`, `gltf/skin.rs`), `crates/apps/studio/src/api/structure.rs` (`structure.*`), `crates/apps/studio/src/app/structure.rs` (what the API and the File menu share), `crates/apps/studio/src/ui/menu_commands.rs` (the File items), `crates/apps/studio/src/app/new_map.rs` (`start_new_map_from`, `start_restructure`), `crates/tools/starter-map/src/build.rs` (`Mesh`, `build_with`, `restructure`). Tests: `crates/tools/structure-import/src/*_tests.rs`, `crates/apps/studio/src/api/tests/structure_tests.rs`.
Switch: none.

A mesh file becomes the structure of a map, and a map's structure becomes a mesh file. A mesh is imported once: from then the level lives in Studio and is edited there. Importing a mesh over a map made by New map (Replace) puts its structure in place of the old one. The level as it was is kept whole first, and **Undo it** on its entry in [History](design/history.md#maps) puts it back. The importer sits between a modelling tool and the same `Brushed` structure the block-out build produces, so the stage installs it as the level's structure BSP. The rule that must hold: the build is deterministic, so the same scene and options give the same structure and report.

## Pipeline

```
.glb .gltf .obj
      |  structure_import::read   (gltf.rs, obj.rs; pictures by picture.rs)
      v
    Scene            meshes of triangles + materials + pictures, in the file's axes and units
      |  structure_import::build  (build.rs; names.rs reads each material name)
      v
    Brushed          faces, materials, per-corner normals, collision BSP, rooms and portals
      |  content_kit::stage::kit::install_with
      v
    package          map.new's layout over the template; sources/<map>/structure.glb + structure.yaml
      |  App::bake_imported -> light_bake_start   (BSP 0, the Bake button's tier)
      v
    GPU bake         job bake-lightmaps: h2 lighting lightmaps <map> --bsp 0 --tier standard

    map on disk -> level::export -> Scene -> glb::write -> .glb      (the way out)
```

## What goes in

| Item | Rule |
|---|---|
| Formats | `.glb`, `.gltf`, `.obj` (`structure_import::EXTENSIONS`). Another extension is `Unsupported` |
| glTF | Default scene's node tree (every scene's roots when none is default); node matrices applied; a mirroring matrix flips the winding. Triangle lists, strips and fans; what is not a triangle is left out (see "What is left out"); compressed or sparse data and a required extension are refused; other extensions are noted and ignored. A `.gltf`'s buffers and images are read from its folder (a path that climbs out is refused) |
| OBJ | `o` and `g` start a mesh; a face of more than three corners is triangulated (a fan from the first corner when every triangle of it turns the face's way, else ear clipping, `mesh_edit::triangulate`); the `.mtl` is read from the folder with each `map_Kd` picture; a missing one is a note |
| Pictures | PNG or JPEG, decoded to RGBA8 (`picture::decode`) |
| Unit | glTF is metres. OBJ has no unit and is read as metres, with a note |
| World unit | 1 world unit = 3.048 m. The default `scale` is `metres / 3.048`, world units per file unit |
| `scale` | World units per file unit; replaces the file's own metres. Must be a finite positive number |
| Up axis | glTF and OBJ are Y up. `up` is `y` or `z` and replaces the file's. Y up turns `(x, y, z)` to `(x, -z, y)`; Z up is the game's |
| `max_picture` | Largest side of a material's picture, a power of two from 4 to 2048, default 1024 |
| Winding | Counter-clockwise from the front, right-handed (`scene.rs`) |
| Collision mesh | A mesh named `collision` (any case; Blender's `.001` suffix off) is the level's collision: its faces collide as their names say and are never drawn, and a drawn face of any other mesh does not collide. Without one, collision comes from the drawn faces (`build::is_collision_mesh`, `uses`) |
| Room meshes | A drawn mesh named exactly `cluster_<n>` (as an export writes them) puts its faces in its own room, and the rooms come from those names ("Rooms by name") |

A triangle of area under `1e-8` after scaling is dropped as degenerate and counted in the report.

### What is left out

A scene may hold things that are not triangle meshes: Blender exports curves, loose edges, empties, cameras and lights. The import reads the meshes, notes what it left out in the report's notes (`Report.notes`), and refuses a file only when no triangle is left.

| Object or statement | The import | The note |
|---|---|---|
| glTF node with no mesh and no children (a curve with no surface, an empty, a camera, a light) | Left out, one note for the file naming the first 5 | `N objects with no mesh left out (a curve with no surface, an empty, a camera or a light): names` |
| glTF node with no mesh and children | Passed over; its children are walked with its transform | none |
| glTF mesh whose primitives are all points (`mode` 0) | Left out | `mesh N (name): points, no triangles: left out` |
| glTF mesh whose primitives are all lines (`mode` 1 to 3; a curve or loose edges) | Left out, one note per mesh | `mesh N (name): lines, no triangles: left out` |
| glTF mesh with no or an empty `primitives` array | Left out | `mesh N (name): no primitives, no triangles: left out` |
| glTF primitive with no `POSITION` | Left out | `mesh N (name): no positions, no triangles: left out` |
| glTF mesh with triangles and also points or lines | Triangles read, the rest left out | `mesh N (name): lines left out` |
| glTF primitive of another `mode` | Left out as above | `mesh N (name): mode M` in the same line |
| glTF triangle strip (`mode` 5) or fan (`mode` 6) | Read as triangles | none |
| OBJ `l`, `p`, `cstype`, `curv`, `curv2`, `surf`, `parm`, `trim`, `hole`, `scrv`, `sp`, `end`, `deg`, `bmat`, `step` | Counted, left out | `N line, point or curve statements left out` |
| OBJ face of fewer than three corners | Counted, left out | `N faces with fewer than 3 corners left out` |
| A file with no triangle and at least one of the above | Refused with `Error::NoTriangles`, from the reader (`read_kept` names the file) | `<file> holds no triangles: N objects were left out (curves, points or empties)`; an OBJ counts `statements` |

A file with no objects at all is not refused by the reader; the build says `nothing is drawn`.

Odd input does not panic. An error is a refusal of the file; a skip is a note:

| Input | Result |
|---|---|
| glTF index past the primitive's positions, an accessor reading past its buffer, an accessor of over 2^28 elements, a non-finite number | `Error::Read` |
| OBJ position, texture coordinate or normal index of 0 or past the data (negative indices count from the end), a number that is not a finite number, a position with fewer than three numbers | `Error::Read` |
| glTF primitive with no `POSITION`, an unsupported `mode`, a mesh with no primitives | Skipped with a note |
| glTF indices that are not whole triangles | The remainder is dropped, with a note |
| OBJ face of fewer than three corners | Skipped with a note |

## Materials

Each scene material is matched in this order (`build::resolve`):

| Order | Match | Result (`MaterialRow.kind`) |
|---|---|---|
| 0 | A special name, or a name that neither draws nor collides | `special`: left out of the structure |
| 1 | The material's whole name, else its base name after a collection prefix, names a shader of the base map | `shader`: the base's shader, kept in the map |
| 2 | The file gives the material a picture | `picture`: a bitmap and a shader built from it |
| 3 | Neither | `dev`: the stage's ruler, with a row in `imported.problems` |

A shader match is the `shad` tag whose path equals the name, ignoring case and reading `/` as `\`; else the one whose last path segment equals it, when exactly one does (`starter_map::shader_of`). Triangles with no material take the ruler and a problem row.

A picture is fitted to the nearest power-of-two sides within `max_picture` (`picture::fit`) and multiplied by the material's base colour. Equal pictures share one tag; names are the base name's last path segment, `a-z 0-9 _` only, made unique with `_2`, `_3`. The stage installs each as a DXT5 `bitm` at `<dir>\bitmaps\import\<name>` and a `shad` at `<dir>\shaders\import\<name>` (`Material::Picture`, `Brushed::picture_keys`, `stage/kit.rs`).

### Material names

`names::parse` reads a name in five steps: lightmap parameters at either end (`lm:2.5`) come off; Blender's duplicate suffix (`.001`) comes off; the symbols trailing the rest are collected; a shader collection prefix (a first word followed by a space and more, as in `city metal_roof`) is split off, unless the name starts with `+`; what is left, lower case, is the base name. Step 1 of the match above looks up the whole name (`Name::full`, prefix and base) first, then the base alone. A picture is named for the whole name.

The symbols are the Halo 2 Editing Kit's. Each row gives the kit's meaning and what the import does with it.

| Symbol | Kit's meaning | Import |
|---|---|---|
| `+portal` | Portal between clusters | Not drawn, no collision. Splits the level into rooms ("Rooms and portals") |
| `+sky`, `+sky<n>` | Sky | Not drawn; collides with no material (`0xffff`), and marks its room as showing the sky. `+sky1` and up are read as sky 0, with a note: a scenario holds one sky |
| `+seamsealer` | Seam sealer | Not drawn; collides with no material (`0xffff`) |
| `+weatherpoly`, `+media`, `+unused` | Weather polygon, media surface, unused | Not drawn, no collision |
| `%` | Two-sided | A back face is added and collision is two-sided (surface flag `0x01`) |
| `?` | Two-sided transparent | As `%`; the draw kind comes from the shader's template, not the symbol |
| `-` | Breakable, two-sided | As `%`. Breaking is not built: the note lists `- (breakable: two-sided only)` |
| `#` | One-sided transparent, collides | Read, no effect; listed in a note. The draw kind comes from the shader's template |
| `!` | Render only | Drawn; no collision |
| `@` | Collision only | Not drawn; collides, with surface flag `0x02` (invisible) |
| `*` | Sphere collision only, not drawn | As `@`. Sphere collision is not built; the surface collides as a plane |
| `$` | Fog plane | Not drawn, no collision |
| `^` | Ladder | Drawn; collision has surface flag `0x04` (climbable) |
| `=` | No real-time shadow | The material's part is drawn with the part kind that does not cast one (`MaterialProps::no_shadow`, `Brushed::props`). A transparent shader keeps its own kind |
| `.` | Shadow only, not visible | Not drawn, no collision (ignored surface) |
| `;` | Lightmap only, not drawn, no collision | Not drawn, no collision (ignored surface) |
| `)` `>` `(` `{` `[` | Precise; conveyor; dislikes photons; ignored by the lightmapper; decal offset | Read, no effect; listed in a note |
| `<` `\|` `~` `}` `&` | Portal: one-way; door; blocks sight; blocks sound; AI deafening | On a `+portal` material, the portal's flags ("Rooms and portals"). `\|` is read and listed in a note: doors are not built |
| `lm:` `lp:` `hl:` `ds:` | Lightmap parameters | Read and kept in `Name`; not used by the build |

Collision is compiled in one group per set of surface flags (two-sided, invisible, climbable), so faces of different flags never join. `Report.climbable` and `Report.invisible` count the collision polygons that carry each flag.

A base shader's draw kind and physics material come from the base's tags, not the name: the part kind is the one its template gives (`h1_convert::structure::part_kind`, so a transparent template draws as a transparent part), and the collision material row takes the global material the shader's material name (`shad +0x8`) names, falling back to the floor's stone when the globals have none of that name (`Facts::read_shaders`, `kit::install_with`). Pictures and the ruler are stone.

A file's own double-sided flag (glTF `doubleSided`) also makes the faces two-sided.

A picture is drawn whole, whatever alpha it has: the game keeps masks for shine there. A material that says its picture has holes (`Material::cut_out`; glTF `alphaMode` `MASK`, or a level's shader on an alpha-tested template) is drawn with `opaque\tex_bump_alpha_test_single_pass`. That stem cuts its colour by the picture and its depth and shadow by its bump map, so the build makes a second bitmap beside the picture's (`bitmaps\import\cut\<name>`): a flat bump, clear where the picture's alpha is under 128 (`h1_assets::bitmaps::picture::cut_out`). A base without the stem is refused with its name.

## The build

| Part | Rule | Code |
|---|---|---|
| Clusters | One when the mesh has no `+portal` face and fits one room; else the drawn meshes named `cluster_<n>` when there are any ("Rooms by name"), or rooms joined by portals ("Rooms and portals") | `build::build`, `named_zone`, `zone` |
| Drawn faces | Triangles in file order; two triangles of one mesh and material join into a four-corner face when they make a flat convex quad that shares its corners and coordinates | `build::quad`, `join` |
| Room cap | 65,535 corners and 65,535 indices a room, two-sided copies counted. A mesh over it is cut into rooms | `ROOM_CAP` |
| Texture coordinates | The file's; a mesh without them is projected from the world along each face's dominant axis over a 2.56 unit tile, with a note | `texture_coordinates` |
| Normals | The file's per corner; a glTF primitive without them gets one per vertex from the triangles that share it | `gltf.rs`, `Brushed::normals` |
| Collision | The colliding triangles, joined (`from_render`), corners within a weld made one, cut apart where faces overlap on one plane (`disjoint_welded`: a face over a larger one, such as an overlay drawn on a wall, keeps only its parts outside the larger, and is left out when wholly under it; mark an overlay `!` to keep it out of collision) and compiled by `collision-build`. `overlaps_cut` and `overlaps_covered` count those faces, with one note. A pair the compiler still refuses as overlapping loses its smaller face, with a problem, up to 32 times; then the build fails | `build::Collider`, `collision_build::disjoint_welded` |
| Report | Counts, bounds in world units, one row per material, `dropped` by reason, `notes`, `problems` | `build::Report` |
| Lighting | Every face has its own lightmap chart filled with flat grey. The importer casts no shadow rays (`Brushed::lighting` is `Lighting::Flat`, `light::bake_lit`). Studio's GPU bake then lights the level ("Lighting") | `build::build`, `content_kit::stage::light` |

Errors: `nothing is drawn` when no face is drawn, `no triangle collides` when nothing collides, and `Build` when a room is still over the cap after six rounds of automatic portals (it says what the room is made of), when the scale is not finite and positive, the collision does not compile, or the rooms pass a limit.

The collision is compiled from the colliding faces with `collision_build::Limits::STRUCTURE`: 32,767 surfaces, and 2D references up to the 23 bits a leaf holds. A dense mesh passes the surface limit before it passes the room cap: give it a `collision` mesh, or name detail materials with `!` and add simpler faces named with `@`. The error says so. A map with a whole level or a sliced thing in it is counted against this and the other limits before it is built ([whole-levels.md](whole-levels.md#what-fits)).

### Placed objects

A mesh may be the solid faces of one placed object (`Mesh::object`). While the structure's collision can hold them all they are part of it. Past that, objects leave it and each has a BSP of its own, as a level's instanced geometry has. No file says so: only [structures of the pack](#structures-of-the-pack) do. A scene with none builds as if there were no such thing.

```
 solid faces ─┬─ of no object ──► the structure's BSP (sbsp +0x14) ─► level MOPP, key type 1
              └─ of object n ───► a definition (+0x138) and a placement (+0x140)
                                  ├─► level MOPP (+0x1e0), key type 2: bodies
                                  └─► the MOPP of each cluster it reaches into (+0xa8): shots
```

| Part | Rule | Code |
|---|---|---|
| Which stand apart | None while the structure's faces, planes, edges and corners stay under nine tenths of what one BSP holds. Past that all do, but for as many as there is room for, those with the most floor for their faces first: computer players walk on the structure's own faces only. `Options::objects_apart` parts them all | `Apart::of`, `Apart::keep_floors` |
| Overlaps | Cut apart within an object only. Two objects in each other stay whole | `apart::Apart::of` |
| Faces | Fewer than 0x2000 to a BSP: a body's query names a face of one in 13 bits. An object with more is halved across its longest side until each part has fewer, with a note | `apart::parts_of`, `tag_writers::instances::DEFINITION_SURFACES` |
| Where it stands | Its faces are about the middle of its box, to a whole unit; the placement is there, unturned, at scale 1 | `Brushed::placed`, `content_kit::stage::kit` |
| What is drawn | In the clusters, with everything else. The definition draws nothing | `build::make_faces` |
| What does not compile alone | The whole object is the structure's, with a note | `Apart::build` |
| What closes the level | A sky or a seam sealer face is the structure's, whoever has it | `build::gather` |
| A structure with nothing solid of its own | Keeps the object with the fewest triangles, with a note: a level cannot be without a surface | `Apart::of` |
| The level's body | Reaches as far as the objects do: two corners no face has are added to the structure's vertices | `kit::extend_level_shape` |
| Rooms | An object in the way does not close a room. The first cluster's MOPP names every object, since collision sent to a running game has all its leaves there | `content_kit::stage::kit` |
| What does not see them | The volume query `0x16a440` and the sphere contact on it go by a list of placements a cluster has (`+0x98`), which is not written, as with the imports of other games | `tag_writers::instances` |
| AI and bots | An object is a wall to them. They do not walk on it | `starter_map::navigation`, `tags::structure::instance_collision_rings` |

`placed_objects`, `placed_parts`, `placed_surfaces` and `placed_largest` in the report count them; `collision_surfaces` is the structure's alone.

### Rooms and portals

A structure is drawn a room (cluster) at a time: from the camera's room the engine floods through portals and draws the rooms it reaches. One room holds at most 65,535 drawn corners and 65,535 indices (`ROOM_CAP`).

```
no +portal faces, fits one room  ->  one cluster, no portals (Brushed::zones = None)

drawn meshes named cluster_<n>   ->  collision_build::build_zoned once (portal polygons split the tree)
                                       |  by_name: faces whole in their mesh's room, leaves by named-face area
                                       v
                                     Zones { clusters, face, leaves, portals, sky }

+portal faces, or over the cap   ->  collision_build::build_zoned (portal polygons split the tree)
                                       |  place: each drawn face to its room, cut where it spans rooms
                                       |  rooms: keep rooms with a face or a portal, number them
                                       |  any room over the cap? add portal planes, compile again (6 rounds)
                                       v
                                     Zones { clusters, face, leaves, portals, sky }
                                       |  kit::install_with
                                       v
                                     one section a cluster, the portals, each leaf's cluster, each cluster's sky
```

| Part | Rule | Code |
|---|---|---|
| Portal polygons | Per material, `+portal` triangles that share edges and lie within 0.01 world units of the first one's plane (`PORTAL_PLANAR`; a level's own portals are not flat to less) are one polygon when their outline is a convex loop of 3 to 64 corners; otherwise they are split into convex pieces, grown in file order: a piece takes the first unused edge-joined triangle that keeps its outline one convex loop of at most 64 corners, so neighbouring exported fans on one plane mostly come back as one polygon each. A piece of one triangle is that triangle | `portal_polygons`, `convex_pieces`, `outline` |
| Rooms | Leaves of the collision BSP joined by open space are one room; a portal that closes its opening separates two. A portal floating in a room, short of its opening, or on a level open around it joins nothing: it is a problem row and the build goes on | `collision_build::build_zoned`, `Zoned::idle` |
| An idle portal | Its problem row says why, at its centroid: "lies in solid" (no part of it between open space is wide enough), or "the space meets round it through a gap about W wide at (x, y, z)" with the open links from one side to the other. W is the widest way round: of every route from one side to the other, the one whose narrowest link is widest, as twice that link's area over perimeter, and the point is that link's middle. Gaps up to W closed, the portal joins two rooms. `idle_leaks` holds the same as data, one `IdleNote { portal, solid, links, narrowest, at, widest, widest_at }` an idle portal in portal order (`narrowest` and `at` are the fewest-links route's narrowest link, `widest` and `widest_at` the widest way round, both as area over perimeter). A level that needs automatic planes and still passes 512 rooms is refused with these counted for its `+portal` polygons before any plane: how many joined nothing, how many of those lie in solid, and the rest by gap width (under 0.05 world units, 0.05 to 0.5, wider), with the largest room's share of the drawn corners. Positions and widths are in the file's own units and axes | `idle_words`, `Zoned::idle_whys`, `IdleNote` |
| A face's room | The room holding most of its area (`Zoned::areas`). A face is whole when what lies outside that room is under 2% of it and under 0.02 square units. Otherwise it is cut on the plane of each portal joining its rooms, then down the BSP while a piece still spans rooms; texture coordinates and corner normals are interpolated | `place`, `cut` |
| A face in no open leaf | The room just off it along its normal (0.01, 0.05, 0.2 units), else the nearest placed face's. Counted in `faces_unplaced` | `nudge`, `nearest` |
| Pockets | A room whose leaves see one-sided surfaces from behind over more than a quarter of the one-sided area they see lies inside a solid: solids that poke through one another leave sealed pockets of open space. Placing a face takes a pocket as solid, so no face is cut where it passes into one, and a portal with an end in a pocket is dropped. `pockets` counts them | `pockets`, `POCKET`, `Open` |
| Rooms kept | Those a portal names that are not pockets, and the one with the largest drawn load. Every other cluster folds into the room of the face nearest its first drawn face, so its faces draw with the room around it. `clusters_folded` counts them, with a note | `rooms`, `fold` |
| Automatic rooms | While a room is over the cap: planes across the axis the over-full rooms' faces lie widest along (the middle nine tenths of them, so a mast or a sea far below does not count), between the quantiles of the room's face centroids, so each share is about 60% of the cap. Every plane of an import crosses the same axis, so the rooms are slabs: the flood makes a node for each chain of portals and stops at 256, and a grid's chains multiply. Six rounds, then `Build`, which says what the fullest room is made of. An automatic portal is written as its plane's rectangle over the level's bounds grown by 1.0 | `zone`, `AUTO_ROUNDS`, `AUTO_FILL` |
| Portal flags | From the portal material's symbols: `&` `0x1`, `<` `0x2` or `0x10` (closed to a camera behind the polygon as wound), `~` `0x8`, `}` `0x20`. Automatic portals have none | `portal_flags` |
| Sky | A room with `+sky` faces shows the sky; a room without takes the nearest such room's through portals (`h1_convert::clusters::spread_skies`). With no `+sky` face every room shows it | `place_sky`, `kit::zoned_visibility` |
| Limits | 512 rooms: past that the lightest rooms join, first with a neighbour that fits one room with them, then with one apart (`join_rooms`), and when no two fit it is an error that says to use fewer `+portal` faces; 512 portals, 64 corners a portal | `MAX_ROOMS`, `Zones::check` |

The report counts `clusters`, `portals`, `portal_faces`, `idle_portals`, `idle_leaks`, `auto_portals`, `faces_cut`, `faces_unplaced`, `clusters_folded`, `pockets`, `rooms_named`, `faces_by_leaf`, `faces_by_nearest`, `leaves_spread`, `leaves_nearest` and `collision_meshes`. Model a portal as one flat face that fills its opening edge to edge and touches the walls, floor and ceiling around it; a level with no closed hull (an open-air ground plane) is one room outside every building, and a portal in a doorway still separates the building.

### Rooms by name

An exported level names each cluster's drawn mesh `cluster_<i>` ("Export"). Its stored portals need not seal against its collision, so the flood can find one room where the level has hundreds; the names already say which room each face is in. When any drawn mesh is named exactly `cluster_<decimal>` (no `.001` suffix, no other case), the rooms come from the names and the flood is not run. A scene with no `+portal` face that fits one room stays one cluster.

| Part | Rule | Code |
|---|---|---|
| Rooms | The meshes' numbers, numbered densely in ascending order: `cluster_3` and `cluster_7` are rooms 0 and 1. More than 512 is an error | `room_names`, `cluster_number` |
| Compile | Once, the `+portal` polygons as splitters: no automatic plane, no face cut, no pocket, no room folded or joined | `named_zone` |
| A named face | Whole, in its mesh's room | `by_name` |
| A leaf | The room with the most named-face area in it (`Zoned::leaf_areas`), the lowest on a tie. A leaf with none takes one breadth first over the open links from the leaves that have one (`leaves_spread`); a leaf still without takes the room of the named face nearest the middle of a link it has, room 0 with no link (`leaves_nearest`) | `by_name`, `Zoned::open_links` |
| A face of another mesh | An `instance_<i>` face, or one the author added: the room of the leaf just off its middle along its normal (0.01, 0.05, 0.2 units, `faces_by_leaf`), else the nearest named face's (`faces_by_nearest`, also counted in `faces_unplaced`) | `leaf_nudge`, `Near` |
| Portals | Per `+portal` polygon, one portal for each pair of different rooms its portal links join (the leaf behind the node's plane, then the one in front), with the polygon as welded, the node's plane and the flags of its material. A polygon that joins no two rooms is idle and reported as in "Rooms and portals" | `named_zone`, `Zoned::portal_links`, `Zoned::portal_points` |
| Sky | A room holding most of a `+sky` triangle's area, else the room just off it, else the nearest named face's | `by_name` |
| Room cap | A room over 65,535 corners or indices is refused, naming its mesh: split the mesh into more `cluster_<n>` meshes with `+portal` faces between them | `named_zone`, `loads` |

A face of a named mesh that crosses a portal is not cut, so a mesh drawn across a doorway counts its area on both sides of the portal for its own room. The report says the rooms came from the names: `rooms_named` is their count (0 for the flood), a note gives the five counts, and `auto_portals`, `faces_cut`, `clusters_folded`, `pockets` and `rooms_joined` are 0.

## Lighting

The importer packs a lightmap chart for each face using the face plane and
its extent. It fills the page with flat grey without tracing rays. Studio's
[GPU bake](light-bake-background.md) uses the chart coordinates to locate
each surface.

A mesh whose corners share a single lightmap coordinate
requires a new import. Rebaking alone cannot recover the missing UVs.

Check the saved bundle with `h2 lighting measure --pages`. A successful job
with zero populated texels has no usable surface lighting.

| Step | What happens | Code |
|---|---|---|
| Build | Separate charts with flat grey, no rays | `Lighting::Flat`, `light::bake_lit` |
| Bake | When the build succeeds, `App::bake_imported` asks `light_bake_start` for BSP 0 of the package's map at the Bake button's tier (`DEFAULT_TIER`, `standard`), at the full GPU share (not `background`) | `app/structure.rs` |
| Answer | `structure.import` gives `bake: {job}` (follow it with `lighting.bake.result`) or `bake: {skipped: "<why>"}`; the File menu's items put the same on the status line | `api/structure.rs`, `app/new_map.rs` |

A bake is skipped, and the import stands lit flat, when `bake` is false, the bake gate refuses the map (`light_bake::gate`: only a map made with New map whose package is written bakes), another bake is running, or the job's `h2` does not start (no `h2` beside a headless Studio). The window's import says so in its status line (`<map> is flat · its lighting is not baked: <why>`), naming the map that is baking when another map's bake is the reason (`ImportBake::line`); the Light tool's Baked light shows that bake under its own map's name ([light-lens.md](light-lens.md)). The block-out build keeps the content stage's quick light (`Lighting::Quick`, `blockout-build`).

## API

| Method | Params | Answers |
|---|---|---|
| `structure.import` | `file` (a path on this machine), `title?`, `base_environment?` (default false), `map?`, `placements?` (`keep`\|`template`, with `map`), `kind?` (`multiplayer`\|`campaign`), `template?` (`courtyard`\|`empty`\|`range`, default `empty`), `scale?`, `up?`, `max_picture?`, `replace?`, `bake?` (default true) | `map`, `dir`, `map_id`, `scenario`, `opened`, `imported` (the build report), `bake` (`{job}` or `{skipped}`, "Lighting"), `replaced`, `seconds`, `timings` |
| `structure.get` | `map?` (default the open package) | `map`, `path`, `document` (`structure.yaml`), `imported` (from `report.json`) |
| `structure.pack`, `structure.placed`, `structure.place` | [Ready-made structures](structure-pack.md#in-a-level) | |
| `structure.export` | `file` (ends in `.glb`, folder exists), `bsp?` (index into the scenario's BSPs, default 0), `collision?`, `portals?` (both default true) | `file`, `bsp` (the structure's tag path), `meshes`, `triangles`, `drawn_triangles`, `collision_triangles`, `portals`, `materials`, `pictures`, `bytes`, `notes`, `seconds`, `timings` |

`structure.import` waits for the build, then starts the GPU bake unless `bake` is false ("Lighting"); it does not wait for the bake. Without `map` it builds a new map: `title` defaults to the file's stem, the placements (spawns, flags, crates) are the template's, and `replace` puts it in the place of the map of that name, which is kept (`replaced`, `map.bring_back`; [editor-scenario.md](editor-scenario.md#in-place-of-another-map)).

On a new map, `base_environment: true` uses the first sky and scenery palette of the base while clearing its placements. A missing first sky fails the build. Supplying `base_environment` with `map` is `INVALID_PARAMS`.

The import is `REFUSED` when no source is open, a build is running, or a package of that name exists; `INVALID_PARAMS` when the file cannot be read or a param is bad; `FAILED` when the build fails. `structure.get` is `NO_DOCUMENT` for a package without `structure.yaml`. `structure.export` is `NO_DOCUMENT` with no map open and `INVALID_PARAMS` for a bad path or BSP. The methods are listed in [agent-api-extensions.md](agent-api/agent-api-extensions.md#structure).

## Timings

The build reports how long each stage took, wall time in seconds, so its speed can be driven down; they are the one part of a report that differs between two builds of the same scene. A row is `{stage, seconds, count}`: `count` is the calls the seconds sum, 1 for a stage that runs once. `structure.import` answers `seconds` (the total, the file read included) and `timings`. `starter_map::Report.timings` and `Written.timings` carry the same rows without `read`, which the caller times; `report.json` keeps them as `timings`, and `imported.timings` and `stage.timings` keep each part's. `structure.export` answers its own rows.

| Stage | From | What it covers |
|---|---|---|
| `read` | Studio | The mesh file read to a scene (`structure_import::read`) |
| `prepare` | `starter_map` | The template made ready: its sky drawn and its ground cut and its materials read. A build into a map made before has the check of its package here too |
| `base` | the same | The base map, or the package's own with its edits, and the shared caches read and parsed |
| `dress` | the same | The pictures laid once over the ground (`Ground::overs`) |
| `gather` | `structure_import::build` | The scene to triangles and materials |
| `faces` | the same | Triangles to drawn faces |
| `placed` | the same | The collision of placed objects; no row when there are none |
| `collision` | the same | The collider's set-up (`Collider::new`) |
| `compile` | the same | Every collision compile, summed, `count` the calls |
| `place` | the same | Faces into rooms (`place`, `rooms`, `join_rooms`), summed over the rounds, `count` the rounds; `by_name` once for rooms by name; 0 for a level of one room |
| `finish` | the same | The collision finished, then the report and the structure checked |
| `light` | `kit::install_with` | `light::bake` |
| `bitmaps` | the same | Every bitmap converted, the lightmap page and the sky's picture included, `count` the bitmaps. One this process packed before is taken as it was (`content_kit::stage::bitmaps`) |
| `render` | the same | The render parts of the faces |
| `structure` | the same | `Structure::write` |
| `closure` | `map::lay_out` | `tags::repo::closure` over the base |
| `pack` | the same | The rest of `lay_out`: the tag set, the scenario and the map file |
| `total` | `starter_map` | The wall time of the build, including the base map's read, with `read` added by the caller |

The disc test `a_disc_level_goes_out_and_comes_back` prints the rows as `level timing: total 1.23 s: read 0.01, gather 0.02, ...` and writes the line to its log.

## Replacing a package's structure

| `structure.import {map, placements}` | What happens |
|---|---|
| `keep` (default) | The package's structure is replaced and its scenario is kept as saved: every placement, palette, script and name (`starter_map::restructure`) |
| `template` | The package is built again from its template (`template` param, else the one `report.json` names) as a new map, in the place of the old one, which is kept ([editor-scenario.md](editor-scenario.md#in-place-of-another-map)) |

A keep rebuild takes the package as saved, so an open package with unsaved edits is `REFUSED`. It needs a package made by `map.new` (with a `report.json`); a map edited from the disc is refused.

The package's map with its edits applied is the base (`content_kit::stage::map::rebuild_over`). The stage's tags are installed again from the new structure and the layout:

| Hidden from the old map | Kept |
|---|---|
| Every `sbsp` and `ltmp`; the map's own sky, light and layout keys except the scenario; every tag under `bitmaps\import\` and `shaders\import\` (`rebuild_hidden`) | The scenario, through `own_scenario`: its one BSP descriptor must name the map's `sbsp` and `ltmp`; its section words and skies block are rewritten |

The hidden shaders are left out of the shader match, so a material named for a shader of the last import takes the file's picture. A new picture whose key names a tag the map keeps is refused (`rebuild_free`). The package keeps its name, list entry, packs and image; its edit layer is empty, the new map being its first layer. `report.json` gets `imported`, `structure: null`, the new `stage` report and the note "structure replaced; the scenario kept".

## Structures of the pack

A structure of [the player's pack](structure-pack.md#in-a-level) stands in a map as part of the scene its structure is built from (`structure_import::join`).

| Step | Code |
|---|---|
| The map's own scene: the mesh its package keeps, or its block-out's brushes with their collision | `starter_map::load_mesh`, `join::of_brushed` |
| Each structure as a scene in the game's axes and units: its faces, and its collision as meshes named `collision`: one for each placed object and one for the rest | `join::mesh_of`, `join::collision_of`, `join::object_of`, `join::solid_name` |
| Put into the first in that scene's own axes and units, so the same options build it. Its objects are numbered after those already there | `join::join` |
| Built as any import is | `structure_import::build` |

A map's own mesh with no collision mesh is solid where it is drawn. A scene with a collision mesh is solid only there, so `join` copies the drawn faces that collide into a collision mesh of their own before it adds a structure that has one.

## Export

`structure.export` reads the open map from its file on disk, so unsaved edits are not in it (`level::export`, `glb::write`).

| Part | Rule |
|---|---|
| Meshes | Each cluster section is `cluster_<i>`, each placed instance `instance_<i>`: the drawn parts |
| Collision | `collision`: the structure's collision surfaces and each rigid instance's, a fan a surface, wound as it faces. A surface is named by its collision material's shader path plus its flags as symbols: `%` `0x01`, `@` `0x02`, `^` `0x04`, `>` `0x20`, and `-` for `0x08` on a two-sided surface. One with no material is `+seamsealer`. A flag no symbol carries is counted in a note. Off with `collision: false` (`level::collision_name`) |
| Portals | `portals`: each portal's polygon as a fan, named `+portal` plus `&` `0x1`, `\|` `0x4`, `~` `0x8`, `}` `0x20`, and `<` for a one-way portal, wound so the import reads the closed side back. Off with `portals: false` (`level::portal_name`) |
| Materials | One per distinct shader, named by its tag path, pictured by its base map (the first of its bitmaps whose name reads as a diffuse map). A shader without a decodable base map has no picture and adds a note |
| Transparent parts | Kept |
| Units and axes | Metres, Y up: the game's Z-up positions and normals turn `(x, y, z)` to `(x, z, -y)` and scale by 3.048; the winding is kept |
| GLB layout | One node and glTF mesh per mesh; one primitive per material used, in first-use order; every scene material is written in order; identical pictures are written once, as PNG at the `png` crate's fastest deflate with every row filtered `Up` (`picture::encode_png`): the file is an intermediate, so speed counts over size |
| Mark | A structure of the disc has the disc mark in a last chunk of type `hdMk`, which readers skip. The structure of a map New map made has none ([structure-pack.md](structure-pack.md#built-from-your-disc)) |
| Refused | A BSP index past the scenario's BSPs (`INVALID_PARAMS`); a BSP with no geometry |

## In the browser

**New scenario from mesh** and **Export structure as GLB** are in the File menu. The browser builds a new multiplayer scenario from one selected mesh and downloads the saved structure of the first BSP. The [browser editor guide](../studio-web/web-editor.md#level-meshes) describes file and rendering limits.

## In the window

Three File menu items and a mesh file dropped on the window run the importer without the agent API. Each item opens a file dialog and calls the `App` method the matching `structure.*` call calls (`app/structure.rs`); a disabled item shows its reason as a tooltip. The window does not wait for a build: it starts it and `poll_new_map` finishes it, opening the map and starting the GPU bake as `structure.import` does ("Lighting"). The result or the refusal goes to the status line.

| Item (id) | Enabled when | Does |
|---|---|---|
| **New map from mesh...** (`import-mesh`) | A Halo 2 disc is open and no new map is building | Picks a `.glb`, `.gltf` or `.obj`; builds a multiplayer map titled by the file's stem over the `empty` template with the default options (`structure.import {file}`) |
| **Replace structure from mesh...** (`replace-structure`) | The open package was made by New map (its directory has a `report.json`), has no unsaved edits, and a disc is open | Picks a mesh, asks (below), then replaces the package's structure and keeps its placements (`structure.import {file, map}`) |
| **Export structure as GLB...** (`export-structure`) | A map is open | Saves a `.glb` of BSP 0 (`structure.export {file}`) |

A mesh (`.glb`, `.gltf` or `.obj`, any case) dropped on the window is checked by `App::drop_check` (`drop.check` and the hover outline say the same):

| State | A dropped mesh |
|---|---|
| No disc open, or a new map building | Refused with the reason of **New map from mesh...** |
| Dropped with any other file | Refused: a mesh is dropped on its own, one at a time |
| Blank Model page in front | Opens the file preview for the object in front, with **Bring it in** to keep the model |
| Clip page in front, GLB or glTF | Imports the file's first clip into the graph in front |
| A disc open, no New map package open | Starts a new map from the mesh, titled from the file's stem, as **New map from mesh...** does |
| A New map package open | Asks (`ui/mesh_ask.rs`): **New map** or **Replace structure**. **Replace structure** is off with its reason when **Replace structure from mesh...** is (unsaved edits) |

The question, for a drop, reads "<file> can start a new map, or replace the structure of <map>." and, for the File item, "Replace the structure of <map> with <file>?". Both go on with "Replacing the structure of <map> puts other walls and floors in. Ground made with the Ground tool stays. The level as it is now is kept: Undo it in History puts it back whole." and offer **Cancel** (Escape too) and **Replace structure**; a drop also offers **New map**. One mesh is taken at a time. The agent API asks nothing: `structure.import` replaces when `map` or `replace` says so.

A scale, an up axis, a template, another kind or another BSP need the API.

Each line of the open package's `imported.problems` (a material drawn with the dev ruler) is a row of the Problems panel: source `build`, area `structure`, code `structure.import` (`App::structure_problem_rows`, read by `problems.list`).

## Round trip with Blender

```
structure.export {file: level.glb}  -> edit in Blender -> export .glb or .gltf (Y up, no compression)
                                                              |
structure.import {file, map, placements: keep}  <------------+
```

A `.glb` or an `.obj` taken from the disc marks the map it is imported into, which then stays on the player's machine. Blender leaves the mark out of the file it writes. A mesh with no mark is taken as the player's own work, on their word ([structure-pack.md](structure-pack.md#built-from-your-disc)).

Material names are shader tag paths, so a material left alone matches its shader on import. In a keep rebuild the hidden import shaders do not match, so a renamed or repainted material takes its picture. Blender's `.001` duplicate suffix, the collection prefix and the symbols above are read from the name.

The file holds three kinds of mesh: the drawn ones, `collision` and `portals`. Edit the collision with the drawn mesh where they should agree, or delete the `collision` mesh to have collision made from the drawn faces. The drawn meshes keep their `cluster_<i>` names, so the rooms come back as they went out ("Rooms by name"): move faces between those meshes, or add a `cluster_<n>` mesh and `+portal` faces round it, to change the rooms. Rename every drawn mesh to have the portals find the rooms instead; such a level over the room cap is cut further by itself.

The disc test sends a level out and back this way: every material finds its shader again and the triangle count is unchanged ([the run](notes/2026-12-14-structure-import-disc-run.md)). It also checks that the rooms that come back are the cluster meshes sent out, and that the portal faces read back are at most twice the portals exported.

A level's rooms come back by name; a portal whose links join no two of them is a problem row. The sky a cluster shows, breakable surfaces and conveyors are not carried ([the rooms run](notes/2026-12-14-structure-import-rooms-run.md)).

## A model of its own

A mesh file can also become a model: something an object is drawn as, hit and
bumped into by, rather than a level. `structure_import::model` reads and
plans it, `content_kit::brought` writes its tags, and a package holds it as a
`model` item whose source is a `.glb`.

```
.glb .gltf .obj  + Take { up, scale, bones, mass }
      |  model::keep      (gltf/pack.rs: one .glb that names no other file, the Take inside it)
      v
 models/<name>.glb        the package's file
      |  model::read, model::plan   (gltf/skin.rs reads its bones)
      v
    Plan             the model, its size, and every change made to it in words
      |  brought::install
      v
 mode  coll  phmo  jmad  hlmt   at the tag's path
 bitm  shad               one of each a material, under it
```

| Item | Rule |
|---|---|
| Parts | An object of the file is a part (a region with one version, `base`). Past 16 the smallest are put together as one |
| Triangles | 21,845 a part: a part with more is split into several of the same name with a number. A file that needs more than 16 is refused |
| Normals | Its own, or made from its faces |
| Wrap (UVs) | Its own, or the pictures laid flat on from its six sides |
| Materials | A `bitm` and a `shad` each, on a shader template the map has. The base picture and colour are kept; the other pictures of a glTF material are not. Sides are cut to a power of two up to 1,024. See-through is drawn solid, and both-sided faces are doubled |
| Bones | Its own, up to 255, or those of a game model (`Take::bones`, `hlmt:<path>`), matched by name without the prefixes tools add. A bone the game model lacks passes what follows it to its parent. The game model's animation graph comes with its bones |
| Damage | `coll`: a BSP a bone a part from its triangles. Where they make no solid shape, a plain one round them |
| Bumps | `phmo`: a solid part's own cells, else the convex shape round it, up to 64 pieces |
| Weight | `Take::mass`, or from its volume |

Every change is a line of `Plan::notes`, and what can't be taken is an error
that says why. The package's file is the source of the build: a rebuild makes
the same tags. A file taken from the disc keeps its mark in the package and in
the built map, so neither is published
([structure-pack.md](structure-pack.md#built-from-your-disc)).

### In Studio

**Bring in a model** on the Model page
([design/model.md](design/model.md#states)) and `model.file.read` and
`model.file.take` ([agent-api-models.md](agent-api/agent-api-models.md)) are
`App::read_model_file`, `App::retake_mesh` and `App::bring_model`
(`app/mesh_model.rs`).

```
file -> Reading { glb, take, plan }      looked at, nothing changed
            |  bring_model               one undo step
            v
 workspace::brought::build               the open map with the model built in
            |                 \
            v                  v
 TagDoc::lay_brought        BroughtMap   what the picture reads: the model's
 its tags in the document                meshes and pictures are in no tag tree
            |  Save
            v
 models/<name>.glb + a `new` patch with it as `source`, the edits after it
```

| Item | Rule |
|---|---|
| What can take one | An object a package adds (`tag.new_from`). A map file can't name a package's model, so one of the level's own is refused |
| What is set on it | `model`, `bounding_radius`, `bounding_offset`, and no look by name |
| Path | The object's own, or that with a number when something of a model has it |
| Ids | By the order the models came in. One that is undone keeps its place, so the ids after it stay |
| Opening the level again | `App::open_brought` builds the packages' models in before their edits are read |
| Playing | The play copy is built with the file and the edits after it (`app/place_bring/play.rs`) |
| Later edits | The model's tags are edited as any others. The picture on the Model page is of the file as it came in, with the shape of its parts as they are |
| A shape changed on Shape or Wrap | None of the map's save (`GeometrySession::set_apart`). A Save writes the package's file again with the changed parts in it (`app/modeling/own.rs`, `model::reshaped`): Z up, in world units, with the pictures as the model has them. A file with bones is refused |
| Built of pieces | **Build it here** (`app/model_build.rs`) writes such a file itself and brings it in the same way |
| On the level | A placed object draws as what it was copied from until the package is built |
| File size | 64 MB, a package's limit for one file |
| In the browser | The page's picker and a drop hand the file over (`App::mesh_came` in `app/browser/pictures.rs`), and the package it is saved in is the page's own. The map with the model built in is looked at by the page, never written: Save patched copy refuses a level with one, and `h2studio` or the game builds it from the package |

## Package files

| File | Holds |
|---|---|
| `sources/<map>/structure.glb` or `structure.gltf` | The imported `.glb` as the file was, or a `.gltf` that names no file beside it as `structure.gltf` (`doc::MESH_GLTF`): `structure_import::read_kept`, `starter_map::Mesh::read`. An `.obj`, a glTF that reads files beside it, or a scene made in code is written once by `glb::write` (`doc::MESH`, `Mesh::settled`), and the build key hashes the same bytes. Read back with `gltf::read` |
| `sources/<map>/structure.yaml` | `structure_import::doc::Document`: `file` (default `structure.glb`), `origin` (the imported path, for display), `scale?`, `up?` (`y`\|`z`), `max_picture` |
| `report.json` `imported` | The build `Report` (`version`, counts, `materials`, `dropped`, `notes`, `problems`) |

`blockout.build` on a package with a `structure.yaml` rebuilds it with the same mesh (`starter_map::load_mesh`). A package built without a mesh has its mesh and record removed on write.

## Not built

| Item | State |
|---|---|
| ASS reader | None |
| `.blend`, `.3ds` | Not read; export a `.glb` |
| Door portals (`\|`), `+sky1` and up | Read, with a note; a scenario holds one sky |
| Weather polyhedra, fog planes, media, breakable and conveyor surfaces, lightmap parameters | Read from the name; the structure writer has no input for them |
| Per-cluster sky, breakable and conveyor surfaces on export | Not carried: every room of a reimported level shows the sky |
| A second BSP in one scenario | One structure per import |
| Replacing a retail map's structure | Only a map made by `map.new` |
| Instanced geometry on import | The importer reads meshes; a placed instance is not rebuilt as an instance |

## Related

[blockout.md](blockout.md) (the other writer of the `Brushed` structure), [agent-api-extensions.md](agent-api/agent-api-extensions.md#structure), [content-stage.md](content-stage.md).
