# Wide geometry: a level past the retail polygon caps

Status: Partly built. Built: the store, its ids and limits, the `wgeo` tag with its render, collision and path refs blocks, the loader that reads it with admission and the part-count check, `u32` section and part indices through the renderer, the map-file readers of "What the guest keeps", and the twin writer (`h2 maps widen`), which writes a retail map's render sections, collision BSPs, surface path refs and opaque-vertex counts into its `wgeo` tags and its `sbsp`'s MOPP over the collidables keyed type 7 ([The twin](#the-twin)): slice W1, less its converters (W7); W3, with the collision block's codec and its query side (`Bsp::from_wide`, `u32` hit ids, `WideHit` and its store with held hits, `wide_level::install`), the collision entries on an installed wide BSP with the volume search and its records ([The entries on a wide BSP](#the-entries-on-a-wide-bsp)), the loader's install ([Loading and naming](#loading-and-naming)), and the item impulse, the item follow and the pathfinding sector of a hit in Rust, with the rest record's hold in `0x10b850` and the sector arms of `0x26d100`, `0xdfdb0` and `0xf1070`, the sector's ref from the path refs block ([The readers of a hit's surface](#the-readers-of-a-hits-surface)). Of W4, the type 7 physics key and the structure's collidables (`level_geo::physics`), built when the level installs, and the key pass `0x1eece0`, the child getter `0x1ef950` and the ray's level callbacks answering them on a wide map ([Physics keys](#physics-keys)), and the polygon builder `0x1edd00` whole, its lifted body pruned ([havok-structure.md](sim-havok/havok-structure.md#the-builders-entry)), and the level agents, which on a wide map walk the structure's program and build a type 7 child from `StructureGeo` with no guest call ([havok-level-agents.md](sim-havok/havok-level-agents.md#on-a-wide-map)). The neutral entry (`level_geo::entry`, `level_geo::wide_bsp`) is the one `wgeo` writer: the twin writes through it, and `h1-convert` writes a render-only `wgeo` tag through it for a multiplayer level or a campaign BSP with a cluster past one section's `u16` indices ([The neutral entry](#the-neutral-entry)). A Halo 1 collision BSP converts to the neutral form whole (`h1_convert::collision::wide`) and its `wgeo` collision writes (`collision::wide_collision`). Admission still refuses a map that places a collision or path refs block: the `hit_readers` and `physics` caps are off until their differentials, the polygon sweep and the disc twin tests have run ([Admission](#admission)). Of W5, the decal store, the builder (setup, gather, clip, emit), the decal shade, the entry `0x17ee20` with the store's lifecycle hooks, the draw over the store, and the builder's world over the installed wide level are built: the game runs the Rust builder over the store, kept in the guest arena, and on a wide map reads the wide BSP's surfaces, edges, vertices and planes, seeds from J's `WideHit` or, for a copied placement, a probe along its plane, floods by the wide BSP's portal planes and places unclustered decals by entry A's Rust walk of the wide BSP (see "Decals"); the shade and the lightmap sample under an object read the `wgeo` `lit` block there, which the twin writes and the loader refuses while the `lit` cap is off ([Lightmap leaf runs](#lightmap-leaf-runs)), and the texture cache stays two guest calls. The `decals` cap is off until those tests have run and a decal lands on a wide twin in a game. Not built: W6, and of W7 the converters' wide collision where it meets the `u16` form (`h1-convert` converts a multiplayer level's collision BSP past a `u16` field to the wide form, `collision::convert_level`, and refuses by name solid scenery merged into it and a campaign BSP past a `u16` field, `collision::past_u16`: the scenery merge, the campaign's pathfinding and its instanced geometry MOPP read the `u16` form), and glass on a wide map ([Glass](#glass)); `h3-convert`'s wide render sections are its own lane's.
Code: `crates/engine/level-geo` (`LevelGeo`, `GeoLimits`, `GeoCaps`, `physics` with `StructureGeo`, `WideSection`, `wgeo::Root`, `wgeo::encode_render`, `store::structure_geo`, `store::render_block`, `store::StructureSections`, `twin::write`, `entry` (`Level`, `entry::write`, `Wgeo::add_to`, `entry::covering`, `CollisionWriter`), `wide_bsp` (`WideBsp`, `WidePlacement`, `read_sbsp`, `from_tags`), `paths` for the path refs block), `tags::repo::companion`, `crates/games/h1-convert/src/structure_wide.rs` (`wide::pack`, `WideRun`, `Structure::write_wide`, `wide::write_wgeo`), `crates/games/h1-convert/src/collision.rs` (`wide`, `wide_collision`, `convert_level`, `LevelBsp`, `Tree`, `past_u16`), `crates/games/h1-campaign/src/structure.rs` (`Prepared::write_wide`), `h2 maps widen` (`crates/apps/h2-tools/src/maps.rs`), `crates/formats/tag-defs-data/defs/wgeo.txt`, `crates/engine/sim-collision/src/bsp/wide.rs` (`encode_collision`, `decode_collision`, `Bsp::wide`, `Bsp::from_wide`, `WideBsp::from_source`), `crates/engine/sim-collision/src/wide_level.rs` (`WideLevel`, `WideEdges`, `install`, `named`, `named_edges`, `WideHit`, `WideHits`), `crates/engine/sim-collision/src/bsp/volume.rs` (`Bsp::volume_search`), `CollisionWorld::bsp`, `crates/engine/sim-collision-bridge/src/bsp/volume_search.rs` (the wide arm), `queries/volume_query/records.rs`, `crates/engine/sim-collision-bridge/src/wide_install.rs` (`structure_geo`, `placed_geo`), `crates/engine/sim-collision-bridge/src/wide_twin.rs` (the collision writer `Writer`, `collision_from_source`, and the guest-decode reference `collision`), `crates/engine/sim-collision-bridge/src/mopp/wide_keys.rs` with the wide arms of `mopp/live_keys.rs`, `mopp/live_child.rs` and `mopp/ray/callbacks.rs` (`level_key_in`, `level_child_in`), `sim_havok::structure::build_live_bits`, `crates/extensions/game-core/src/wide_collision.rs`, `crates/engine/sim-collision-bridge/src/queries/query.rs` (`Record::structure_hit`, `Pending`) and `query/native.rs` (`keep_wide_hit`, `game_tick`), `crates/engine/sim-bridge/src/sim_hit_readers.rs` (`impulse`, `sector`, `sites`), `crates/hooking/guest-layout/src/points/hit_sites.rs`, `native_render::load::wide_geometry` and `wide_collision`. The decal store `crates/engine/sim-effects/src/decals/`, builder `crates/engine/sim-effects/src/decal_build/` and entry `crates/engine/sim-bridge/src/sim_decal_build/`, with their tests beside them. Tests: `crates/engine/sim-bridge/src/sim_hit_readers/tests.rs` (the differentials against `0x10cf80` and `0x1fa3a0`, on the base XBE; the wide reads), `a_wide_hit_past_65535_reads_back_after_the_tick` (`crates/engine/engine/tests/sim_collision_differential/query.rs`), `level-geo`'s unit tests (`the_twin_moves_every_section_into_its_wgeo_tag` and `the_twin_carries_the_collision_block_the_path_refs_and_the_type_7_program` in `src/twin_tests.rs`), `crates/engine/sim-collision/src/wide_level/tests.rs`, `a_wide_bsp_answers_entry_c_with_its_ids_hidden` (`sim-collision-bridge/src/bsp/mod.rs`), `a_wide_structure_hit_writes_a_live_hull_s_words_and_keeps_its_ids_beside` (`queries/query.rs`), `a_wide_structure_bsp_answers_j_with_its_ids_beside_the_record` (`crates/engine/engine/tests/sim_collision_differential/query.rs`), `a_retail_bsp_answers_the_same_through_the_block`, `a_bsp_past_every_retail_cap_answers_with_its_ids` and `a_volume_search_past_every_retail_cap_lists_its_ids` (`crates/engine/sim-collision/src/bsp/wide/query_tests.rs`), `a_wide_bsp_lists_what_the_guest_walk_lists` and `a_wide_instance_bsp_writes_its_records_and_skips_the_lifted_call` (`sim-collision-bridge/src/bsp/volume_tests.rs`), `wide_install`'s tests (`the_level_keys_the_structure_then_each_placement_under_its_transform`), `wide_keys`'s tests, `level_geo::physics`'s tests, `type_7_keys_past_16_bits_come_back_whole` (`crates/formats/mopp/src/build.rs`), `every_disc_surface_polygon_matches_the_lifted_builder` (`crates/engine/engine/tests/sim_collision_differential/disc/wide_polygons.rs`), `every_disc_section_survives_the_wide_block` and `every_disc_map_twin_builds_its_source_world` (`crates/engine/native-render/tests/wide_twin.rs`), `every_disc_bsp_survives_the_wide_block` (`crates/engine/engine/tests/sim_collision_differential/disc/wide_block.rs`), `every_disc_structure_twins_its_collision` (`disc/wide_twin.rs`), the last five on the disc.
Switch: none. A map is wide when it carries a `wgeo` tag; a map without one loads as it does today.

A wide level keeps its drawn and collision geometry in blocks only Rust
reads, with 32-bit ids, so a map's size is set by `GeoLimits` and not by
the Xbox's field widths. Retail maps keep their retail data and their
bit-exact results. The one rule: lifted code may carry a geometry id, and
only Rust turns an id into geometry.

| Cap today | Value | Held by | Slice |
|---|---:|---|---|
| Vertices and indices in a cluster's section | 65,535 | `tags::geometry::Section` (`indices: Vec<u16>`), `u16` part ranges | W1 |
| Collision surfaces, planes, 2D nodes per BSP | 32,767 | the tag's bit-15 flagged `u16` (`h1-convert/src/collision.rs` `MAX_FLAGGED`) | W3 |
| Collision edges and vertices per BSP | 65,535 | `u16` tag fields | W3 |
| Surface in a physics key | 16 bits, 13 under a placement | the key packing ([mopp.md](../formats/mopp/mopp.md), "Keys") | W4 |
| Decal vertices, kept decals, work list, spread | `0x14000` bytes, 128 and 256, `0x400` vertices, `0x200` clusters | the Rust builder over the guest arena and its page pool ([decal-builder-port.md](sim-effects/decal-builder-port.md), [page-pool.md](sim-effects/page-pool.md)) | W5 |
| Clusters and portals per structure, visible clusters | 512, 512, 128 | visible-set row width, the render record's 9-bit field, `visibility::flood::MAX_REGIONS` | W6, left out |
| Structures per scenario | 16 | the scenario's slots | none: W3 ends the need |

## How it works

```mermaid
flowchart LR
  subgraph map file
    T[retail tags: sbsp, coll, ltmp]
    W[wgeo: raw blocks, 32-bit ids]
  end
  T -->|metadata| G[guest memory]
  G --> L[lifted remainder: carries ids only]
  T -->|decode, widen ids| S[(LevelGeo)]
  W -->|decode| S
  S --> R[native-render: sections]
  S --> C[sim-collision: BSP queries]
  S --> H[sim-havok: polygons, keys]
  S --> D[sim-effects: decals]
  L -->|id, through a Rust entry| S
```

### One store, two sources

`level_geo::LevelGeo` holds a structure's geometry as flat arrays with
typed 32-bit ids (`SurfaceId`, `PlaneId`, `EdgeId`, `VertexId`, `LeafId`,
`ClusterId`, `SectionId`, `PlacementId`). It has no guest and no GPU
dependency, so `native-render` and the sim crates both read it and neither
depends on the other.

| Source | Render sections | Collision | Guest copy |
|---|---|---|---|
| Retail map | `tags::geometry`, from the map file, as `native_render::load::load_world` reads it | decoded from the guest-resident bytes on the first query ([sim-rewrite-collision.md](sim-collision/sim-rewrite-collision.md) §4.1) | whole |
| Wide map | the `wgeo` render block | the `wgeo` collision block, in `sim_collision::Bsp`'s decoded layout | the `sbsp` with each section cut down to its part table ([What the guest keeps](#what-the-guest-keeps)); zero collision counts from W3 |

The kernels are the ones retail maps run. A wide map differs only in
where the arrays come from and in having no guest copy to read.

Live hulls and terrain patches (`sim_collision::hulls`, `patches`) are the
other geometry outside the BSP: what the editor publishes while a game
runs. A wide level is the stored form, written into the map by a converter
or Studio. Both reach the lifted code the same way: as a hit with no
surface word and as keys of a type retail never emits.

### What the guest keeps

A wide structure's `sbsp` keeps what names a part and drops what draws
it. Each cluster's and each instanced geometry definition's section block
holds its part table, the `0x48`-byte records in the wide section's part
order, with every index range zero, and no vertices or indices. The
block is a resource the cache loads like any other, so the readers below
work as they do on a retail map.

| Reader | Reads | On a wide map |
|---|---|---|
| The record walk (`engine::render_loop::world_walk`, `touch` and the data pointer at section `+0x50`) | the block's residency | resident: the block is small and loads with the level |
| The light items (`engine::render::light_gather::items`), the light groups (`scene_extract::light_groups`), the layer build (`render_bridge::native_world::scene_build`, `0x4cbf0`) | the part count; a part's type, material and visibility fields | unchanged; the draw's range is the `World`'s, found by owner and part |
| A guest layer item | a part as the low byte of its render argument | `GeoLimits::section_parts` is at most 256 on a wide map |
| The lightmap sample under an object (`engine::sim_lightmap::object::ray`, `sample`) and the decal shade's lifted `0x14ac60` | the leaf triangle runs (`bsp+0x30`, `+0x50`; a definition's `+0xbc`, `+0xc4`), then the section's `u16` indices and vertices | the runs are written empty: each leaf keeps its cluster with a zero run count, and the surface reference blocks (`bsp+0x4c`, a definition's `+0xc0`) hold none. A wide hit takes `structure_hit`'s wide arm: the leaf and plane from the hit's `WideHit`, the run from the `lit` block, the corners and the part from the owner's wide section in the lightmap store ([Lightmap leaf runs](#lightmap-leaf-runs)) |
| Readers of the map file ([below](#readers-of-the-map-file)) | whole sections | read each owner's section through `level_geo::store::StructureSections`, which hands back the `wgeo` render block's section in retail form (`WideSection::to_retail`) and the `sbsp`'s own on a retail map; the renderer reads `LevelGeo` through `native_render::load::wide_geometry`. A reader that took `GeometryHeader::load` straight would find sections with parts and no triangles |

`level_geo::store::structure_geo`, which `wide_geometry` and
`StructureSections` call, refuses a map whose guest part table and wide
section disagree on a section's part count, and a wide section with more
than 256 parts; the load error names the map, the structure and the
section (`cluster 3`, `instanced definition 0`). The lightmap sample
under an object and the decal shade on a wide map read the leaf runs in
their wide form, the `wgeo` `lit` block
([Lightmap leaf runs](#lightmap-leaf-runs)).

### Readers of the map file

Every reader of a structure's sections in the map file goes through
`level_geo::store`: `StructureSections::read` once per structure, then
`cluster(i, ..)` and `definition(i, ..)` per owner. Those hand back retail's
form, which a room of more than 65,535 vertices doesn't have: they refuse it.
`wide_cluster` and `wide_definition` hand back every room at its full width
(`WideSection`). A reader that reads
no section needs nothing: the twin keeps every other `sbsp` field.

| Reader | Takes | On a twin |
|---|---|---|
| The lightmap bake's scene (`cmd-live` `lighting/solver/scene.rs`: `world_geometry`, `gi_geometry`), and live GI through it (`lighting/gi`) | `StructureSections::wide_cluster`, `wide_definition` | the `wgeo` sections, of any size |
| The bake's pages and receivers (`lighting/solver/input.rs`), and through it GI's receiver mesh (`gi/receivers_mesh.rs`, `solver/gi_inputs.rs`) and `h2 lighting seams` (`lighting/seams.rs`) | `StructureSections`; a placement's opaque-vertex count from `StructureSections::opaque_vertices` | the `wgeo` sections; the count from the render block section's opaque-vertex count, which the twin copies from section info `+0xc` (zeroed in the `sbsp`) |
| The lighting census (`lighting/census.rs`) | as above | the `wgeo` sections and their opaque-vertex counts |
| The web viewer's level (`cmd-live` `live_geometry.rs`, `bsp_geometry`) | `StructureSections` | the `wgeo` sections |
| Studio's world view (`scenario_edit::geometry::world_parts_lit`), area pick (`geometry_edit::areas::read_areas`), `structure-import`, `level-read` | `StructureSections::wide_cluster`, `wide_definition` | the `wgeo` sections, of any size |
| The debug views (`agent` `debug_views/debug_static.rs`) | `StructureSections` | the `wgeo` sections |
| Studio's modeling targets and the face inspector (`geometry_edit::list`, `GeometrySession::open`; Studio `app/inspect.rs` through it) | `structure_geo` for the listed counts; `StructureSections` for the opened mesh | the `wgeo` sections, viewed; an edit's check and save are refused with `store::WIDE_WRITE_REFUSAL`, since the `sbsp` block is a part table |
| The browser build's boot load (`h2-web` `boot.rs`) | `StructureSections` | the `wgeo` sections |
| The package's geometry hash (`scenario_edit::package::geometry_hash`) | the raw block bytes, and `store::render_block` | hashes the `wgeo` render block after the `sbsp` blocks, and not the collision or path refs blocks: the hash keys drawn geometry for the 3D viewer, and peers agree on a map by its `MapId` ([maps.md](../formats/content/maps.md#the-geometry-hash)) |
| Forge's world bounds (`forge-build` `placement.rs`, `game-forge` `forge_map.rs`), the cluster lighting inputs (`native_render::level_world::clusters`) | cluster bounds (`+0x54`), sky index, collision | unchanged: no section is read |

### The neutral entry

`level_geo::entry` writes a `wgeo` tag from a level in a game-neutral
form, one that never existed as a retail structure as well as one that
did. The twin and the converters write through it.

```text
Level { limits, slot, sections: Vec<WideSection>, collision: Option<LevelCollision> }
LevelCollision { bsps: Vec<wide_bsp::WideBsp>, placements: Vec<wide_bsp::WidePlacement>, path_refs: Option<Vec<u32>> }
entry::write(&Level, Option<&dyn CollisionWriter>) -> Result<Wgeo, Error>
Wgeo::add_to(self, &mut TagSet, name) -> Result<TagId, Error>
entry::covering(base: GeoLimits, &[WideSection], &[wide_bsp::WideBsp]) -> GeoLimits
CollisionWriter::write(&self, bsps: &[WideBsp], placements: &[WidePlacement], &GeoLimits) -> Result<Collision, Error>
```

| Piece | What it is |
|---|---|
| `WideSection` | a render section with `u32` indices and ranges (`level_geo::render`) |
| `wide_bsp::WideBsp` | a collision BSP with `u32` ids and the meaning the collision block carries: nodes (sign-extended plane index; children as sign-extended 24-bit words, `leaf_child(i)` for a leaf), planes, leaves (flag, count, first reference), references (plane, flip, 2D root), 2D nodes, surfaces (plane, flip, first edge, flags, breakable index, material), edges and vertices (`NONE` is none) |
| `wide_bsp::WidePlacement` | an instanced placement: its definition (`NONE` for none) and the 13 transform words the polygon builder reads |
| `wide_bsp::read_sbsp` | a retail `sbsp`'s collision BSPs and placements in that form, each `u16` widened as the guest reads it |
| `wide_bsp::from_tags` | a tag-layout BSP (`tags::collision::Bsp`, what the converters build) in that form, read as `read_sbsp` reads the same blocks |
| `entry::covering` | the smallest limits at least a base that hold the sections and BSPs: what a level past retail's records |

`entry::write` checks every section and BSP against the level's limits,
encodes the render block, and with collision calls the writer and
encodes the path refs (one per structure surface). It refuses by name a
section or BSP past the limits, collision with no writer, the writer's
refusal, and path refs that do not match the structure BSP's surfaces.
`Wgeo::add_to` places the raw blocks and adds the tag; the MOPP the
writer returns is the `sbsp`'s (`+0x1e0`), placed by the caller.

No field names a `wgeo` tag. A converter adds it at its `sbsp`'s path,
and a build from loose tags reaches it as the BSP's companion
(`tags::repo::companion`, which `tags::repo::closure` follows when the
source holds one). A Halo 1 level's store keeps it with the level's own
scenario, BSPs and lightmaps (`h1_store::LEVEL_OWN`).

The collision writer is `sim_collision_bridge::wide_twin::Writer`, the
`CollisionWriter` over `collision_from_source`:
`WideBsp::from_source` (`sim-collision`) derives each BSP's record as
`Bsp::decode` and `Bsp::wide` derive it from the guest's blocks (the
plane axis, a node's plane and bad bits, a leaf's flags byte, a
reference's row and pick flags, each surface's ring walked as the
guest walks it), then the panes counted ([Glass](#glass)), the
block encoded and read back, the collidables built from the neutral
placements (`wide_install::placed_geo`) and the MOPP compiled. A
retail structure written this way gives the bytes the guest decode
path gives (`wide_twin::collision`, kept as the reference):
`the_neutral_path_writes_the_guest_decode_s_bytes`. A level past every
retail cap writes and reads back under its limits:
`a_level_past_every_retail_cap_writes` and
`a_level_past_a_retail_cap_writes_under_covering_limits`.

### The twin

`level_geo::twin::write` (CLI: `h2 maps widen`,
[cli-tools.md](../apps/h2-tools/cli-tools.md)) turns a retail map into
its wide twin: the same level with every structure's drawn geometry,
collision and surface path refs moved into a `wgeo` tag. It is the twin
tests' input. It reads each structure into the neutral entry
([The neutral entry](#the-neutral-entry)): the sections widened, and the
collision BSPs and placements read from the `sbsp` into the neutral form
(`level_geo::wide_bsp::read_sbsp`); the `wgeo` tag is written through
`entry::write`, the writer the converters share. Level-geo has no
collision codec (`sim-collision` depends on it), so `write` takes a
`twin::CollisionWriter` (the entry's), which takes the neutral form;
`h2 maps widen` passes `sim_collision_bridge::wide_twin::Writer`. Without one
(`None`) the twin carries its render sections alone and leaves the
guest's collision as it was.

| Piece | In the twin |
|---|---|
| `wgeo` tag, one per scenario structure | named as its `sbsp`; root names the structure slot; render block holds every section as the disc `sbsp` has it (clusters in order, then instanced definitions), widened by `WideSection::from_retail`, each with its owner's opaque-vertex count (section info `+0xc`), limits `GeoLimits::RETAIL` with `section_parts` 256 |
| A section's block in the `sbsp` | its part table alone, rewritten in place: index ranges zero, no vertex buffers, no indices; the info's vertex, triangle and opaque-vertex counts zero |
| Leaf triangle runs | empty, as in [What the guest keeps](#what-the-guest-keeps) |
| `wgeo` collision block | the structure BSP (the one element of `sbsp+0x14`) and each instanced definition's (`+0x70` of each `0xc8`-byte element of `+0x138`), read from the source `sbsp` into the neutral form, derived as the guest decode derives them (`WideBsp::from_source`) and encoded by `encode_collision`; each breakable surface keeps its flag and index ([Glass](#glass)), and the command counts them |
| `wgeo` lit block | with the collision block, the source's leaf triangle runs per collision BSP, each entry's node resolved to its plane through the source BSP (`level_geo::lit::retail`; [Lightmap leaf runs](#lightmap-leaf-runs)) |
| `wgeo` path refs block | each structure surface's pathfinding ref, read from the source's pathfinding block (`level_geo::paths::retail_refs`); none when the structure has no pathfinding block |
| The guest's collision | each BSP header keeps its place, every block count and pointer zero, so its address still names the wide BSP; the arrays the headers named and the old MOPP (`+0x1e0` size, `+0x1e4` pointer) are zeroed; the second program's reference (`+0x204`, `+0x208`) is zero and its bytes stay |
| The `sbsp` MOPP (`+0x1e0`) | the writer's program over the collidables keyed type 7 (`mopp::build` over `StructureGeo::keyed_polygons`, the collidables built as `wide_install::structure_geo` builds them, so the keys are the install's), placed 16-byte aligned in the smallest freed run it fits |
| Every other tag and raw block | byte-for-byte; the old geometry's bytes are zeroed, not reclaimed |
| A section that does not decode | left out of both, and listed by the command; the native world drops it on the retail map too |

It refuses a map that already has a `wgeo` tag, a section past 256
parts, a section in a shared resource map, an `sbsp` with other than one
structure collision BSP, a BSP the writer cannot encode under the root's
limits, and a type 7 MOPP that fits no freed run (`the type 7 MOPP (N
bytes) has no room in the sbsp`, with the freed total and longest run).
A twin with a collision block loads only once admission takes it: the
`hit_readers` and `physics` caps are off, so the loader refuses it today
([Admission](#admission)).

### What reads the emptied collision

A twin zeroes the guest's collision: every block field (count and
pointer) of the structure BSP's header and of each definition's, the
arrays they named, the old MOPP, and the second program's reference.
What could read those bytes, read from the lifted C of the image
(`/Volumes/Builds/h2recomp/image/src`, every function's loads at
`0x4e0348`, `0x4e033c`, `0x4e0340` and at offsets `0x1e0`, `0x1e4`,
`0x204`, `0x208`) and from the Rust readers of the same globals:

| Bytes | Readers | On a twin |
|---|---|---|
| The freed arrays (the type 7 program sits in them) | none by address: a tag block's array is reached only through its block field, and the twin zeroes every field that named one; the BSP store keys its cache by the blocks' bytes (`bsp::store`), so no decode of a retail header is served for an empty one | unread |
| The MOPP (`+0x1e0`, `+0x1e4`) | `0x1c3b20` reads `+0x1e4` (`0x1c3b3e`) for the level shape `0x2df760`; `+0x1e0` is never read. Of the 70 lifted functions that load at `0x1e0`..`0x208`, only `0x1c2910` and `0x1c3b20` load the structure; neither `0x122af0` nor `0x12ddd0`, the two that look an `sbsp` up by group, reads those offsets | the type 7 program |
| The second program (`+0x204`, `+0x208`) | `0x1c2910` reads the count (`0x1c2932`) and the pointer (`0x1c2986`) only past `jle 0x1c293a`; its Rust form `engine::havok_level_body` reads the count first as well | count 0: the pointer and the bytes are unread |
| The headers (`[0x4e033c]`, `[0x4e0340]`, a definition's `+0x70`) | the guest's collision entries A to J, the volume search and the plane fetch take the header and answer the installed wide BSP; the shape set `0x1eed40` (vertices, `jle 0x1eedbc`) and `0x1ef6d0` (surfaces) loop over a count, so read nothing at count 0; the pane numbering `0x185630` reads the wide BSP ([Pane numbers](#pane-numbers)) | an empty header whose address names the wide BSP |

The readers that walk a header's arrays themselves, not through an entry:

| Reader | Reads | On a wide map |
|---|---|---|
| `0x86d20`, `0xc0840`, `0x16cee0`, `0x173ee0`, `0x1789f0`, `0x17b940`, `0x17d350`, `0x1a5370`, `0x1af5c0`, `0x21dde0`, `0x261510` and their Rust copies (`sim_sound::entries::map_state`, `sim_seats::targeting`, `sim_ai::props::third`, `sim_projectile_tree`, `trail_spawn`, the decal store's `place_clusters`, which walks through `sim_collision_bridge::bsp::leaf_at`) | entry A (`0x14a280`, a hook call or its Rust), then the structure's own leaves (`+0x30`) | entry A's wide arm |
| `0xbf510`, `0x1f5110`, `0x26d570`, `0x26d9c0` | the volume search `0x1dde10`, entry C `0x1de630` and the AI's path queries, given the header | the entries' wide arms |
| The visibility setup's locate (`engine::visibility_setup::locate`, `0x11bed0` over `0x14a280`) | node and plane arrays | walks the installed wide BSP (`wide_level::named`); a walk it cannot finish declines to the guest, whose entry A answers |
| The cluster flood (`sim_collision::clusters::flood`) | the portal planes of the structure's collision BSP | `PlaneSource::Wide`: the wide BSP's planes |
| The object portal sphere test `0x14a370` (`engine::sim_physics::spatial::portal`) | a portal's plane in `[sbsp + 0x18] + 0xc` and `[0x4e033c] + 0xc` | copies the plane from the installed wide BSP the header names below its frame (`wide_plane`), so the test reads the same four words; a plane the wide BSP lacks is refused as a read fault; the `guest_planes` cap |
| The surface flag readers `0xddf60` (`sim_objects::biped::post::ground_flag`, `biped::seat::ground_flag`), `0x10b850`, `0x10cf80`, `0x1fa3a0` | a hit's surface word into `[bsp + 0x2c]` | a wide hit's surface word is none: the flag readers return before the table, the others are the Rust readers of "The readers of a hit's surface" |
| The Havok readers `0x1822f0` (tail type 1), `0x1d87b0` (contact flag `0x20`), `0x1da550` (flag `0x08`), `0x1ef3e0` | a polygon's structure surface | a type 7 polygon has tail 0 and no surface flags, and the key pass is Rust: unread |
| The decal builder `0x17e670` and its plane fetches `0x17ddd9` | the guest BSP | `sim_decal_build::world::Wide` reads the installed wide BSP; the map loads only with the `decals` cap ([Decals](#decals)) |
| `sim_net::space` | nodes and planes | built only in tests and the network differential, never from the guest |

### The `wgeo` tag

`wgeo` is a group of our own ([tag-definitions.md](../formats/tags/tag-definitions.md),
"Groups of our own"), one per structure BSP, named by the scenario's
structure slot its root holds (`0x58`), not by the tag's name. Its root
is small; every array is a raw resource (`TagSet::add_raw`), so it costs
none of the tag metadata bound
([map-builder.md](../formats/map/map-builder.md)).

The root (`defs/wgeo.txt`, `level_geo::wgeo::Root`, 0x5c bytes, every
field a little-endian `u32`):

| Offset | Field |
|---|---|
| `0x0` | version, 2; a block of another version is refused |
| `0x4..0x2c` | the `GeoLimits` fields, in their order |
| `0x2c` | section count |
| `0x30`, `0x34` | `render` block: raw pointer, size |
| `0x38`, `0x3c` | `collision` block: raw pointer, size |
| `0x40`, `0x44` | `path_refs` block: raw pointer, size |
| `0x48`, `0x4c` | `lit` block: raw pointer, size |
| `0x50`, `0x54` | `shared` block: raw pointer, size; none (`-1`, 0) when the render block stands alone |
| `0x58` | structure: the scenario's structure slot (`scnr+0x210` element) whose BSP this is |

The `render` block (`level_geo::wgeo::encode_render`, `decode_render`)
holds offsets from its own start: a section table of 28-byte entries
(offset, vertex, index, part, subpart and stream counts, and the owner's
opaque-vertex count, at most `section_vertices`), then per section its parts and
subparts with `u32` ranges, its `u32` indices and its vertex streams as
`tags::geometry` decodes them (type, stride, bytes). `decode_render`
checks every offset and count against the block's length and the
root's limits. Its sections are the structure's clusters in index
order, then its instanced geometry definitions in index order, the order
`native_render::load::load_world` walks them, an owner with no geometry
having a section with no vertices and no parts.
`StructureSections::opaque_vertices` answers a placement's opaque-vertex
count from its section on a wide structure and from section info `+0xc` on
a retail one.

The `path_refs` block (`level_geo::paths::encode`, `decode`) maps each
structure surface of the collision block to its pathfinding ref:

```text
0x00  u32 surface count
0x04  u32 ref per surface, in 0x1fa3a0's encoding: a sector, bit 31 set
      for a node, -1 none
```

`decode` refuses a length other than `4 + 4 n` and a count past
`GeoLimits::surfaces`; the loader (`native_render::load::wide_collision`)
refuses a `path_refs` block with no collision block, and
`wide_level::install` one whose count is not the structure BSP's surface
count. The twin writes it from the retail pathfinding block: with
`pf = [sbsp + 0xc8]` when `[sbsp + 0xc4] > 0`, surface `s`'s ref is the
word at `[pf + 0x14] + 4 s` for `s < [pf + 0x10]` (none past it or with no
array); a structure with no pathfinding block gets no `path_refs` block.

The `collision` block (`sim_collision::bsp::wide::encode_collision`,
`decode_collision`, in `sim-collision`, which depends on level-geo) holds the
structure BSP, then each instanced geometry definition's BSP in index
order, in `sim_collision::Bsp`'s decoded layout
([sim-rewrite-collision.md](sim-collision/sim-rewrite-collision.md) §4.2).
Each BSP's columns lie as the mapped BSP cache lays them out (`bsp::store`'s
`Layout`), and the block starts with that cache's magic, `H2BSP002`, so a
change to the decoded layout refuses old blocks. Records are in the host's
layout, little-endian on every target the build has:

```text
0x00  magic H2BSP002, then u32 BSP count, u32 0
0x10  per BSP, 40 bytes: u32 offset (a multiple of 32), u32 counts of
      nodes, planes, leaves, references, 2D nodes, surfaces, ring edges,
      edges, vertices
then  per BSP at its offset, each column on a multiple of 32:
      nodes 32, planes 16, axis 1, leaves 4, references 12, 2D nodes 20,
      surfaces 28, ring edges 24 (the Bsp records); edges 24 (start, end,
      forward, reverse, left, right, u32, -1 none), vertices 16 (x, y, z,
      the guest's u32 edge word)
```

Every surface's ring is held whole (`Surface::ring` and `ring_len` index the
ring edges) and no packed group is: the groups depend on the host's float
path, and a wide BSP has no guest edges to fall back on. `Bsp::wide` writes
a guest-decoded BSP in this form. `decode_collision` checks every offset and
count against the block's length, the surfaces, planes, edges and vertices
against the root's `GeoLimits`, the node and leaf counts against the
layout's 23-bit children, and every value `Bsp::decode` derives (a node's
inline plane and bad bits, a plane's axis, a reference's row, a surface's
ring range) and every edge's indices; it refuses by name
(`geo: <record>: <field> <value>`) and never truncates.

| Block | Holds | Ids |
|---|---|---|
| `limits` | the `GeoLimits` the map needs | |
| `render` | sections: vertex streams, `u32` indices, parts with `u32` ranges | `SectionId`, part `u32` |
| `collision` | the structure BSP and each instance definition's: nodes, planes, axis, leaves, references, 2D nodes, surfaces, ring edges, edges, vertices (`sim_collision::bsp::wide`); built into queryable BSPs by `Bsp::from_wide` | `u32` ids; a leaf's first reference 23 bits |
| `path_refs` | one pathfinding ref per structure surface (`level_geo::paths`); read by `sim_collision::wide_level::path_ref` | a surface's `u32` index |
| `lit` | per collision BSP, each leaf's run of lightmap triangles (`level_geo::lit`); read by the wide arm of `sim_lightmap::object::ray::structure_hit` | `ClusterId`, `PlaneId`, `u32` index and run fields |

#### The shared block

An imported campaign's zones are joined from overlapping sets of source
BSPs, so several `wgeo` tags of one map draw the same rooms. The level build
(`workspace::level_sandbox::shared_geo`) keeps each index and vertex array
once, in one raw that every `wgeo` root of the map names as `shared`, and
leaves each `render` block a recipe over it (`level_geo::shared::split`):

| Bytes | Holds |
|---|---|
| `u32` | run count |
| 8 a run | where it starts in the shared raw, or `0xffffffff` for the recipe's next own bytes; its length |
| the rest | the own bytes: section table, parts, subparts, stream headers |

`level_geo::shared::join` gives back the block's exact bytes, so a reader
past `level_geo::store` sees no difference. A run outside the shared raw, or
a block over the render block's limit, refuses the map. A map with one
structure, or whose structures share nothing, has no shared block.

### Ids at the guest boundary

Inside Rust an id is its newtype. A retail packing exists in one boundary
function per record, and `narrow` of a value that does not fit is a named
gap (`geo: <record>: <field> <value>`), never a truncation.

| Guest field | Width | Wide map |
|---|---|---|
| J's result record: plane `+0x28`, material `+0x24` | four `f32`, `u16` | the hit's plane and material, as written for any hit |
| J's result record: leaf `+0x4c`, surface `+0x50`, plane word `+0x54` | 32 bits, 32 bits, 15 bits and a flip bit | none, as `Record::write_extra` writes a live hull's hit; the ids go in the `WideHit` side record. The surface's flags `+0x58` and breakable index `+0x59` (`u8` each) are written as on a guest BSP ([Glass](#glass)) |
| Location's cluster (object `+0x28`, entry B) | `i16` | the id; `GeoLimits::clusters` stays at or under 32,767 |
| Physics key | 3 type bits, 16-bit fields | type 7: a 29-bit index into the structure's collidables (`level_geo::StructureGeo`, [Physics keys](#physics-keys)) |
| Render record key (9-bit section, 11-bit placement) | 20 bits | not written: the world walk hands `SectionId` and `PlacementId` to the scene lists in Rust |

**A wide hit reads as a live hull's hit.** The whole query already
answers for geometry outside the BSP: a live hull or a terrain patch is
written as a structure hit with its plane and material and no leaf,
surface or plane word ([collision-queries.md](sim-collision/collision-queries.md#extra-hulls)),
and the lifted weapons, damage and camera code take it. A wide BSP's hit
is written the same way. Its `LeafId`, `SurfaceId` and `PlaneId` go in
`WideHit` (`sim_collision::wide_level`), a Rust record keyed by the
result's address and the tick, read by the Rust consumers: the decal
builder, `sim_lightmap`'s structure hit and the readers below.

| `WideHits` | Does |
|---|---|
| `insert` | keeps a hit; one at the same record and tick goes, as J wrote over it |
| `forget`, `forget_record` | J wrote a result that is not a wide hit to the record (in that tick, or in any) |
| `hold`, `release`, `held` | the guest copied the record into one that outlives the tick (the rest record `0x10b850` writes): the hit is held under the record's owner (the item's datum handle, as the pool's compaction moves bodies), with no tick, until its next copy replaces it, a copy with no wide hit releases it, or the item's body is freed (`release_held`, from `OBJECT_BODY_FREE`) |
| `plane`, `surface`, `get` (`plane_of`, `surface_of`, `hit_of` on the installed level); `held_plane`, `held` (`held_plane_of`, `held_surface_of`); `plane_of_hit` | the hit's plane (its words and flip) and its BSP and surface |
| `clear` (`clear_hits`) | drops the hits of every earlier tick; held hits stay |

The store holds `MAX_WIDE_HITS` (256) hits and `MAX_HELD_HITS` (2048,
one per object slot) held ones; past either the oldest goes and
`dropped` or `held_dropped` counts it. Installing a level drops every hit,
held or not.

J keeps its hit (`query::native::keep_wide_hit`) when it commits: under
the result record's address and the game tick, `[[0x510c54] + 8]`
(`guest_layout::global::GAME_TIME`, `GameTime::TICK`, as `sim-effects`
reads it; 0 while the pointer is null), dropping every hit of an earlier
tick first. A result that is not a wide hit forgets the record's hits.

Inside the kernels a hit carries its ids at 32 bits
(`sim_collision::Hit`: `crossed`, `leaf`, `surface`, `surface_plane`,
`flip`). The 15-bit plane word R and J hold is packed only for a guest
BSP, whose ids it was widened from; on a wide BSP it is 0.

Three lifted readers do not take such a hit as it is
([geometry id sinks](notes/2026-12-14-geometry-id-sinks.md)), and W3 answers each in Rust:

| Reader | Does with no surface word | Wide map | Built |
|---|---|---|---|
| The item impulse `0x10cf80`, from the rest record `0x10b850` copies out of a hit | reads the surface table's row -1 and fetches that plane | replaced: the plane is the hit held for the item (`held_plane_of` of its handle) | yes: `sim_hit_readers::impulse`, the hold at `ITEM_REST_WRITE` |
| The pathfinding sector of a hit `0x1fa3a0` | returns no sector, so an actor stores none | replaced; its callers' arms take the sector from `WideHit`'s surface | yes: `sim_hit_readers::sector`, the arms at `PLACE_SECTOR`, `GROUND_SECTOR`, `VEHICLE_SECTOR`; a wide surface's ref has no block yet, so the sector is none ([below](#the-readers-of-a-hits-surface)) |
| The face record `0x245850`, under the volume query | never sees the hit: it takes surfaces from the guest BSP's volume search | the records come from the wide BSP's own arrays ([Volume search and records](#volume-search-and-records)) | yes |

### Glass

A pane is a surface with the breakable flag (`SURFACE_BREAKABLE`, 8) and
a `u8` breakable index. Its state is not in the BSP: it is one bit of the
guest's mask, which stays the guest's on a wide map
(`[0x4ed280]`: byte 0 enables glass; per structure `[0x4686c4]`, 32 bytes
at `+1 + 32 * structure` for its own surfaces and, for instance `i`,
bytes from `+0x201 + 0x400 * structure + i`; a set bit is a whole pane;
`0x183fc0` gives the words, `0x184000` tests a bit).

What a wide level carries, and who writes it:

| Data | Where | Twin | Converter |
|---|---|---|---|
| The pane's flag and index | `WideSurface.flags` bit 3 and `.breakable` in the collision block; `Bsp::from_wide` keeps both | the `sbsp`'s, as the source has them | sets them on each breakable surface; a surface that is not a pane has flag 3 clear |
| The pane of a collidable | `StructureGeo::pane`: the index, and the instance (the placement, `u32::MAX` for the structure) | built at install from the block (`wide_install::placed_geo`) | nothing: built from the block |
| The breakable key table | `sbsp+0x20c` (count) and `+0x210`: `0x20` bytes each, instance `i16`, breakable index `i16`, seed surface `i32`, bounds | kept as the source has it: the seeds are wide surface ids, as the twin keeps the surface order | writes it with seeds as wide surface ids (none does yet) |
| The breakable surfaces' MOPP | `sbsp+0x204` (count) and `+0x208`, over the key table's rows | its reference is none, its bytes stay | none (none writes one yet) |
| The mask | the guest's, filled by map reset | nothing | nothing |

`h2 maps widen` prints how many panes each structure keeps
(`N breakable surfaces (panes) kept`), and the disc test
`every_disc_structure_twins_its_collision` totals them over the disc.

Every step that breaks a pane or skips a broken one, and what it reads on
a wide map:

| Step | Reads | On a wide map |
|---|---|---|
| A shot or contact breaks a pane | J's record `+0x58` (the surface's flags) and `+0x59` (its breakable byte), and `0x1da550` for a contact whose polygon has flag `0x08` (the surface's `+5` byte through `[bsp + 0x2c]`) | J writes both for a wide hit, as for a guest one (`Record::structure_hit`, `InstanceHit::writes`), so the projectile and melee call the break `0x184060` (`PANE_BREAK`) with the hit's seed word, none. The break and its shatter `0x184440` are Rust (`sim_bridge::sim_glass`, [The pane break](#the-pane-break)): they read the wide BSP the empty header names through `sim_collision_bridge::glass::PaneGeometry`, the seed being the tick's wide hit on the pane (`WideHits::latest_pane`), else the pane's first surface; a pane with no surface in the BSP is a gap and stays whole. A type 7 polygon has no flags, so a contact breaks nothing |
| The queries skip a broken pane | the mask `0x4ed280` by the surface's byte, under the breakable count and mask the caller passes | the vector test (C, D, J) and the volume search (`PaneMask`) read the mask the caller passes, as on a guest BSP |
| Havok skips a broken pane | the key filter `0x1ef451` on a type 1 or 5 key (`0x184000` on the surface's byte) | the key pass, the ray's `level_key` and the native level agents drop a type 7 key whose collidable's pane is broken (`KeyAnswer::Broken`, [Physics keys](#physics-keys)) |
| An explosion breaks the panes near it | the second program: at structure load `0x1c2910` builds a MOPP shape over `sbsp+0x204`/`+0x208` into `[0x4f55b0]` (not added to the world); area damage `0x184250` queries it with a sphere and hands each whole pane's key table row to the break `0x184060` | the twin's reference is none, so `[0x4f55b0]` stays null. Area damage is Rust (`PANE_AREA`, [Area damage](#area-damage)): with no shape on a wide map it finds the panes the sphere meets on the wide structure BSP and each instance's BSP and hands each whole one to the break with its seed surface |
| Map reset makes every pane whole | `0x183ec0`, the glass entry of the game-state table (xbe offset `0x43cd88`), sets every bit of the mask (`0x1080` words and a byte from `[0x4ed280]`) and reads no surface | the same fill: every reader above reads the mask, so each pane is whole again |
| Network peers learn a broken pane | `0x185630` (at game start, `0x6af30`, and from `0x183ee0`) walks the guest surfaces with the flag and numbers each pane into groups of 32 (`0x4ea960` the structure's, `0x4eaa60` an instance's, the pairs at `0x4eca80`); the break's message `0xa87a0` and the apply around `0x9d000` and `0x183f50` read them | the numbering is Rust (`PANE_NUMBERS`, [Pane numbers](#pane-numbers)) and reads the surfaces through `PaneGeometry`: a wide structure's panes are numbered from the wide BSP, as a guest one's are |

### The pane break

`crates/engine/sim-bridge/src/sim_glass.rs` replaces `0x184060`
(`PANE_BREAK`) whole, a `replaces_guest` entry on every map, and runs the
shatter `0x184440` in Rust from it. Both read the BSP through one trait,
`sim_collision_bridge::glass::PaneGeometry` (surfaces, planes, edges,
vertices): `GuestBsp` reads a retail header at retail's addresses with
retail's `movsx`/`movzx`; `WideView` reads the wide BSP an empty header
names, with 32-bit ids. x87 runs on the x87 model at 53 bits
(`projectile_hit::fpu`), SSE as scalar instructions in retail's operand
order (`sim_objects::sse`).

```text
184060  glass on? packet? pane whole?           (0x184000, inline)
        seed's material -> 0x188690 -> pane effect tag; health > 0?
        damage = 0x259d0 draw (inline), x87     scale = 0xd5bc0
        break: flag 0x100 ? [0x45dc00] >= health : ratio >= 0x259a0 draw (inline)
        clear the mask bit; shatter; [0x461f08] = 0; 0xa87a0; 0xa8ee0; key row -> 0x1c55e0
184440  flood: surfaces sharing an edge, same breakable index and material
        per surface: polygon (placement applied), u along the first edge (x87), v = n x u
        per effect entry: virtual +0x50, 0x173fd0, 0x175180, then per jittered cell
          inside the polygon (0x23a220, Rust): velocity (0x372d48 pow), 0x175430
        sound at the panes' centre: 0x188dd0, 0x1895f0
```

The shatter keeps retail's frame below `ESP`: the shard's position
(`+0x74`) and velocity (`+0x4c`) and the sound's record (`+0x138`) are
written there before the call that reads them. A polygon of more than
eight vertices or a flood of more than 1021 surfaces would overrun that
frame: the shatter stops, a gap.

The packet's damage tag (its bounds `+0x1c`..`+0x24`, damage names
`+0x50`, `+0x54`, radius `+4` and the shards' falloff `+0xb0`..`+0xc4`)
is read from the typed store's `Jpt` record (`sim_bridge::tag_store`,
[tag-store.md](sim-tags/tag-store.md)), not from the tag's guest words;
a tag the store does not hold as a `jpt!` is a gap, and the break or the
area does nothing.

The shatter reads the live `bsdt` tag through `Bsdt` and passes each
particle effect's guest address to `0x173fd0`. All effects share the
pane's `particle_density` at `+0x1c` as their cell spacing. When its
magnitude falls below the threshold at `0x45dbdc`, the shatter uses the
default spacing at `0x45dc20`. The same offset within an effect holds
the LOD fade width.

Tests (`sim_glass/tests.rs`): against the lifted bodies on retail data,
every call's registers, arguments and the blocks it reads, the mask, the
random stream and the monitor byte; and on a wide map, the same pane
widened, whose calls and mask match the guest BSP's.

### Area damage

`sim_glass` replaces `0x184250` (`PANE_AREA`) whole, a `replaces_guest`
entry on every map. Its frame is retail's (`and esp, -16`, `0x834` bytes):
the sphere and the hits' array are written where the shape's query reads
them.

```text
184250  glass on? damage +0x20 or +0x24 not zero?
        radius = damage +4; [0x4f55b0] shape?
  shape: sphere (packet +0x30, radius >= 0), 0x53f50, [[shape]+0x28] query, 0x53f80
         per row listed: key row [[0x4e0348]+0x210] + 32 * item;
           pane whole (0x184000)? -> 0x184060 (instance, breakable, packet, row +4)
         list grown? -> allocator [[0x480118]] virtual +0x14 frees it
  none, wide header: per BSP (structure, then each instance placed),
         per pane: the first breakable surface whose polygon the sphere meets
           pane whole? -> the break (Rust), that surface the seed
  none, retail header: nothing, as retail
        any break -> [0x461f08] = 0
```

The wide path walks each surface rather than retail's second program,
with the answer that program gives for that surface: the sphere meets
the surface's polygon (its ring of wide vertices, placed for an
instance) when the distance to its plane, or past an edge to the nearest
edge, is within the radius. A ring of more than 4096 edges is a
gap and that BSP's panes take no area damage.

Tests (`sim_glass/tests.rs`): against the lifted `0x184250` on retail
data, the query's rows (one not whole), a grown list, a negative radius,
no area, no shape; on a wide map, the sphere's break matches the direct
break of the same pane, a sphere away from the panes breaks nothing, one
in a pane's box but off its polygon breaks nothing, and a placed pane is
met where its placement puts it.

### Pane numbers

`sim_glass::numbers` replaces `0x185630` (`PANE_NUMBERS`) whole, a
`replaces_guest` entry on every map, retail's calls and writes in order.
The surfaces come through `PaneGeometry` (`surface_count`, then each
surface's flags and breakable byte), so a wide header numbers the wide
BSP's panes.

| Table | Holds |
|---|---|
| `0x4ea960 + b` | the structure's pane `b`'s number (`u8`) |
| `0x4eaa60 + 8 * i + b` | instance `i`'s pane `b`'s number |
| `0x4eca80 + 8 * n` | number `n`'s instance (none: the structure) and pane |
| `0x4eca60` | the eight groups' sync handles (none: not live) |
| `0x4ea95c`, `0x4ea958` | the groups made; the numbers given |

A pane takes a new number when its group is not live; a pane with no
number (`0xff`) reads group 7, as retail does. A group's first number
makes it: `0xa8e90` (`edi` the group) for the structure, and for an
instance on a mode 5 host in network state 4 a sync record (`0x8a110`,
virtual `+0x48`, `+0x4c`, `+0x10`). Game mode 4 marks each group live as
it goes and clears the groups at the end. The pairs' table holds 256
numbers: a 257th would overrun into the glass mask's pointer, so on a
wide map it is a gap and later panes take no number.

Tests (`sim_glass/numbers/tests.rs`): against the lifted `0x185630` on
retail data in modes 1, 4 and 5 (a sync record, none, state 3), a live
group 0 and group 7, forty panes; on a wide map, the structure's panes
numbered as the same surfaces on a guest BSP.

### The readers of a hit's surface

`crates/engine/sim-bridge/src/sim_hit_readers.rs` replaces `0x10cf80`
(`ITEM_IMPULSE`) and `0x1fa3a0` (`PATH_SECTOR_OF_HIT`) whole, each a
`replaces_guest` entry that answers a retail hit as the lifted body does,
with retail's float order and rounding (scalar SSE as `sim_objects::sse`,
x87 at 53 bits as `projectile_hit::fpu`) and retail's frame below `ESP`.
Four interior sites (`guest_layout::points::hit_sites`) take a wide hit
where lifted code reads J's record; each acts only on a wide hit and lets
the lifted code run otherwise:

| Site | In | Reads | On a wide hit |
|---|---|---|---|
| `ITEM_REST_WRITE` `0x10bd78`, an observer | `0x10b850`, the copy of a structure or instance hit into the item's rest record | the item's handle `[esp+0x140]`, J's record `esp+0x58`, the body `ebp` (checked against the handle) | holds the hit for the handle (`WideHits::hold`); any other copy releases it |
| `PLACE_SECTOR` `0x26d1a9` | `0x26d100` | J's record `esi`, the point `esp+0x10` | `eax` the sector, on at `0x26d1c1` |
| `GROUND_SECTOR` `0xdfec3` | `0xdfdb0`, the instruction after `0xdfba0`'s return (`0xdfebf` is a call's continuation, where no hook runs) | the body `ebx`, its words `[ebp]` (`+0x354`), `+0x35c`, `+0x360`; J's record `esp-0xc8` (in `0xdf880`'s frame); the point `esp+0x10` | the point copied to `+0x368`, the sector to `+0x358`, on at `0xdfeed` |
| `VEHICLE_SECTOR` `0xf11bc` | `0xf1070` | `eax` the surface, `ecx` the object, `[esp+0x6c]` the key, `[esp+0x60]` the instance; J's record `esp+0x24`; the point `esp+0x2c` | the lifted stores `+0x3bc`, `+0x3c8`, `+0x3cc`, the sector at `+0x3c0`, on at `0xf11f9` |

The item follow `0x10b850` is itself a `replaces_guest` entry
(`sim_objects::item::follow`;
[object-update.md](sim-objects/object-update.md#the-item-follow)), so its lifted body, and the observer inside it, run
only where nothing replaces it. The `ITEM_REST_WRITE` hook stays
installed; the Rust follow makes the hook's call itself at the same place
(before the rest record's bit 5 is set): `sites::rest_write` with its
frame as `ESP` (J's record at `+0x58`, the handle at `+0x140`) and the
body as `EBP`.

A record holds a wide hit (`sim_hit_readers::record_hit`) when J wrote
one to it this tick, its surface word is none, and its BSP is the one the
record names: the structure BSP `[0x4e0340]` for a structure hit, the
placement's definition BSP (`+0x70`) for an instance hit. A sector site
takes it only when the record names no object and no instance:
`0x1fa3a0` reads those first and needs no surface for them.

`0x1fa3a0`'s structure case finds a sector from the surface's ref, the
word `[pf + 0x14] + 4 s` of the structure's pathfinding block
(`pf = [[0x4e0348] + 0xc8]`, bounded by `[pf + 0x10]`): a sector, or a
node of the block's 2D BSP walked with the point projected along the
surface plane's largest axis. The guest's refs are one per guest collision
surface, so a wide map's guest structure, whose collision BSP is empty,
has none; the `wgeo` `path_refs` block holds one per wide structure
surface, in the same encoding. `sector::wide_sector` takes the ref from a
`SurfaceRefs`; the one a wide map has (`level_refs`, `LevelRefs`) answers
from the block `wide_level::install` set (`wide_level::path_ref`), and
walks it in the guest's pathfinding block as the structure case does. A
level with no block, or a surface past it, has no sector, through the gap
`path sector: the level's path refs block holds no ref for a wide
surface`.

### The entries on a wide BSP

`CollisionWorld::bsp` asks `wide_level::named` before it reads a guest
header: a pointer the installed level names answers with that wide BSP,
and no guest byte behind the name is read. The guest's BSP pointers
(`[0x4e033c]`, `[0x4e0340]`, an instance definition's `+0x70`) hold
those names. A wide BSP's revision is fixed (`sources::revision`, the
query guard's `bsp_revision`): it has no guest bytes to watch.

| Entry | On a wide BSP |
|---|---|
| A, B (point to leaf, location) | the leaf and cluster; `ecx`, the node cursor into guest BSP memory, is 0 |
| C, D (vector test, outer context walk) | R and the context with the ids hidden (`Outcome::hide_wide_ids`): `+4` plane address 0, `+8` leaf and `+0xc` surface none, `+0x10` plane word 0, `+0x15` breakable 0, context `+0x24` none; the leaf list and the previous leaf stay. The crossing exit, whose frame holds node and plane addresses, is not taken: R and the context are committed |
| E (instance trace), the cast collector `0x244c10` | a wide definition BSP's hit written as a live hull's (`InstanceHit::writes`); the plane from the BSP's own planes. E keeps no `WideHit` of its own |
| G (cluster flood) | the portal planes from the wide BSP's planes (`clusters::flood::PlaneSource`) |
| F, I (MOPP box and ray) | the structure's MOPP, whose program on a wide map keys the collidables as type 7; the keys pass through the walks unchanged and the key pass, the child getter and the ray's level callbacks answer them ([Physics keys](#physics-keys)) |
| J (whole query) | a structure hit written as a live hull's (`Record::structure_hit`): fraction, material, the crossed plane flipped as the guest flips it, `+0x4c`, `+0x50` none, `+0x54` 0, `+0x5a` none, the surface's flags and breakable index at `+0x58` and `+0x59` as a guest BSP's hit has them; an instance hit on a wide definition likewise. The `WideHit` keeps the flags and index too. The ids ride in a `Pending` while the record's hit bytes are the ones written, and go in a `WideHit` at commit. A live hit over a wide level takes the level's `WideHit` with its keys (`beneath`). The relocation reads a wide instance hit's model leaf from its `Pending` |
| The volume search `0x1dde10` | the wide BSP's own search (`Bsp::volume_search`): the four lists and `eax` as the guest walk writes them ([Volume search and records](#volume-search-and-records)) |

### Volume search and records

The search's result holds ids only, each a `u32`, so a wide id fits and
no field holds an address:

| Result | Holds | Read by |
|---|---|---|
| `+0`, `+4..` | surface ids, distinct, at most 256 | the records `0x245aa0` (face `0x245850`) |
| `+0x404`, `+0x408..` | edge ids, distinct, at most 256 | the records (edge `0x245540`) |
| `+0x808`, `+0x80c..` | vertex ids, distinct, at most 256 | the records (vertex `0x245400`) |
| `+0xc0c`, `+0xc10..` | leaf ids in walk order, duplicates kept, at most 256 | the volume query's cluster pass (`[[0x4e0348]+0x30] + 8 * leaf`, the structure's leaf table) and the object locator `0xbf510` (the first leaf) |
| `eax` | 1 when a surface, edge or vertex is listed | the volume query, the instance test `0x16a0a0` |

The records `0x245aa0` makes from the lists read the guest BSP's
surface, edge and vertex blocks by id, which a wide BSP does not have,
so both of its callers that can meet a wide BSP write them in Rust
(`queries/volume_query/records.rs`), in the lifted order and float
operation for operation:

| Caller | On a wide BSP |
|---|---|
| The volume query `0x16a440` (Rust), the structure BSP | writes the records from the search's result instead of calling `0x245aa0`, and leaves `eax` and `edx` as its body does |
| The instance test `0x16a0a0` (lifted), a definition BSP | the search writes the records with the test's placement matrix, then returns `eax` 0 so the test skips `0x245aa0`; its one caller, the volume query, reads neither its `eax` nor its `edx` |
| The object-model search `0x1f0230` | never meets one: object models are not wide |

Every record keeps its id in a 32-bit word at `+8` (block `+8` vertex
records, `0x20` each; `+0x2008` edge records, `0x2c`; `+0x4c08` face
records, `0x6c`; `u16` counts at `+0`, `+2`, `+4`, capped at 256). The
sphere contact `0x16a8e0` and the sweep `0x2469b0` read the records'
points, planes and header, not their ids; the lifted `0x245ef0` is
reached only from an object query (`0x19cbb0`, no structure or instance
bit). Named gaps, logged once with no record written: a height above 0
(the extra records no current caller asks for), a face ring past the
body's eight points, an edge or vertex with no surface on a side, and an
operand off the float model.

### Physics keys

Havok finds the level's polygons by key: the level shape's MOPP walk
lists keys for a body's box (entry F) or a ray (entry I), the key pass
`0x1eece0` (`HAVOK_LEVEL_KEYS`) filters them, and the child getter
`0x1ef950` (`HAVOK_LEVEL_CHILD`) turns each into a polygon
([havok-structure.md](sim-havok/havok-structure.md), "Live hull faces").
A wide structure's guest collision BSP is empty, so a retail key names
nothing. Its collidables are keyed as type 7 instead:

```text
 31 29 28                                                    0
 +----+-------------------------------------------------------+
 | 7  | collidable index, 29 bits (0 .. 536,870,911)          |
 +----+-------------------------------------------------------+
 pack / unpack: level_geo::physics (the only place a key is made or read)
```

| Index range | Collidable | Polygon |
|---|---|---|
| `0 .. s` | surface `i` of the structure BSP (`s` its surface count) | the ring the builder `0x1edd00` walks (an edge's end vertex when its right surface is this one, else its start, from the first edge), untransformed |
| then per placement `p` in index order | every surface of its definition's BSP, in index order; a placement whose definition has no BSP keys nothing | the same ring under the placement's transform (`structure::polygon`, the type 5 child's float order, default MXCSR) |

`level_geo::physics::order` is that order, for the install and for any
writer of the program. `sim_collision_bridge::wide_install::structure_geo`
builds the `StructureGeo` (each collidable's BSP, placement, surface,
material row and ring as `x, y, z` bits) when the level installs, from
the level's BSPs and the guest's placements (`sbsp+0x140`, `0x58` bytes,
the definition `i16` at `+0x34`, the transform the first 13 words); the
level holds it (`WideLevel::set_physics`, `wide_level::structure_geo`).
A surface whose ring does not read keeps its index and has no polygon.

**The program is the wide structure's own MOPP, keyed type 7.** The level
shape walks the `sbsp`'s MOPP block as on any map; on a wide map that
program is compiled over the collidables (`StructureGeo::keyed_polygons`
through `mopp::build`, whose terminals take any `u32` key). F and I hand
the keys on unchanged, so the box query, the oriented query and the ray
all reach the collidables with no search of their own. The other choice,
the key pass walking the wide BSP for the query box, was not taken: the
BSP has no box search (its volume search is a sphere and lists at most
256 surfaces), the ray would need a second walk, and the program already
is the tree Havok's queries are built on. The twin writes the program
([The twin](#the-twin)), and a converter's wide collision through the same writer (`h1_convert::collision::wide_collision`, W7); a wide map whose
program still holds retail keys has its keys dropped as gaps.

On a wide map (a level installed with its collidables) every level key is
answered in Rust (`sim_collision_bridge::mopp::wide_keys`), by one
answer, `sim_collision::wide_level::KeyAnswer` and `keeps` (guest-free, in
the crate that holds the collidables and the live faces, so the bridge and
the native level agents reach it with no new dependency; each caller logs
the gap a dropped key is):

| Key | Key pass `0x1eece0`, the ray's `level_key` | Child getter `0x1ef950`, the ray's `level_child` |
|---|---|---|
| type 7 naming a collidable with a polygon, no pane or a whole one | kept | `structure::build_live_bits`: the live face's layout (vtable, one reference, the radius word, the key as the surface word, no tail, flag 1, surface flags 0, owner -1), the collidable's material row and ring |
| type 6 | kept while the face is published | the live face's polygon; stale: the empty shape |
| type 7 naming a broken pane (`KeyAnswer::Broken`: its bit clear in the guest's mask, read as `0x184000` reads it through `wide_level::GuestPanes`) | dropped, as retail's filter drops a broken type 1 or 5 key | its polygon, should a caller ask |
| type 7 naming a pane whose mask word does not read | dropped, a gap logged once | its polygon, should a caller ask |
| type 7 naming nothing, types 0 to 5 | dropped, a gap logged once | the empty shape, a gap logged once |

The pass never hands back to the lifted filter, whose jump table has no
type 7 entry: an array it cannot read or write is answered empty, a grow
that fails leaves the live keys out, each a gap. From the box query it
appends the live faces under the box as on any map. On a retail map
nothing changes: no level is installed, and a type 7 key is refused as
retail's table refuses it.

The level agents' own calls to those two entries are not guest calls on
a wide map ([havok-level-agents.md](sim-havok/havok-level-agents.md#on-a-wide-map)):
when the shape's `vt[+0x30]` is the level's box query `0x1eea50`, the
child-list update walks the structure's program itself (the decoded
`Tree::query_box`, the array grown as entry F grows it), keeps what the
pass keeps and appends the live faces; when the container's `vt[+0x34]` is
the getter `0x1ef950`, a type 7 key's polygon is written from
`StructureGeo::polygon` through `build_live_bits`. A type 6 key's child
still goes to the getter, which the hooks answer.

### Loading and naming

`wide_install::install` (`sim-collision-bridge`) decodes the loaded
structure's collision block under the level's limits and the image's
matcher constants (`bsp::consts`), names each BSP and installs the level.
The names come from the loaded structure (`[0x4e0348]`), in the block's
order:

| BSP | Name | Where the engine reads it |
|---|---|---|
| the structure's | `[structure + 0x18]`, the first element of the `sbsp`'s collision-BSP block | `[0x4e033c]` and `[0x4e0340]`, which the BSP switch copies from it; either names the same BSP when it differs (`WideLevel::alias`) |
| instance definition `i` | `[structure + 0x13c] + 0xc8 * i + 0x70` | the instance test (`ebx + 0x70`), the instance trace E |

A wide `sbsp` keeps zero collision counts, but the elements are there:
each is an empty header whose address names its BSP. A block whose BSP
count is not one plus the definitions is refused by name
(`geo: collision: names <n>`) and nothing is installed.
The level also takes the structure's collidables
(`wide_install::structure_geo`, [Physics keys](#physics-keys)); a
placement count past 65,536 refuses the install. It takes the `path_refs` block too, when
the map has one (`WideLevel::set_path_refs`), refusing a count other than
the structure BSP's surface count (`geo: path refs: surfaces <n>`).

The feature `wide-collision` (`game_core::wide_collision`, registered by
`register_sim` in a `gpu` build) reads the block from the player's map
(`native_render::load::wide_collision`, under `wide_geometry`'s
admission):

| Point | Does |
|---|---|
| before `CACHE_TAGS_LOAD` | uninstalls: the map unloads |
| after `BSP_SWITCH` | installs the new structure's level before its first query |
| after `GAME_STATE_REVERT`, and a snapshot load | installs the loaded structure's level if it changed |

The headless host has no reader for the map file, so it installs
nothing; admission refuses a `wgeo` collision map there as on any build
whose `GeoCaps` lack it.

### Lightmap leaf runs

The structure hit `0x14ac60` (`engine::sim_lightmap::object::ray::structure_hit`),
under the lightmap sample of an object and the decal shade `0x0d47d0`, finds
the triangle under a hit through two `sbsp` tables. A twin writes both empty
(`twin::empty_leaf_runs`): its hits name no leaf in the record, and its
planes are past 16 bits. The `wgeo` `lit` block (`level_geo::lit`) holds
them with 32-bit fields:

| Retail (`sbsp`) | `lit` block |
|---|---|
| leaves `+0x2c`, `+0x30`, 8 bytes: `i16` cluster, `i16` count, `u32` first; a definition's `+0xb8` | a leaf run, 12 bytes: cluster (none `-1`), count, first entry from the owner's first |
| entries `+0x4c`, `+0x50`, 8 bytes: `u16` first index, `u16` triangle word, `i32` node; a definition's `+0xc0` | an entry, 12 bytes: first index, triangle word, plane (none `-1`) |
| the node's plane, the first `i16` of `[[sbsp+0x18]+4] + 8 n` (a definition's BSP at `+0x74`), compared with record `+0x54 & 0x7fff` | resolved once by the writer; the reader compares it with the `WideHit`'s `PlaneId` and walks no node |

```text
0x0   u32 owner count: one per collision BSP, in the collision block's order
      (the structure, then each instanced definition)
0x4   per owner, 16 bytes: first leaf run, leaf run count, first entry, entry count
then  the leaf runs, 12 bytes each, owner after owner
then  the entries, 12 bytes each, owner after owner
```

| Piece | Does |
|---|---|
| `lit::encode`, `lit::decode` | the codec; `decode` checks the length against the counts, the rows are contiguous, each run's range lies in its owner's entries, clusters under `GeoLimits::clusters` and planes under `GeoLimits::planes`, and refuses by name (`geo: lit: <field> <value>`) |
| `lit::retail` | the retail tables of an `sbsp` to the block; a node past its BSP, or a run past its entries, refuses the twin by name |
| `entry::LevelCollision::lit` | a converter's own block; the neutral writer checks one owner per collision BSP and decodes it under the root's limits before it writes |
| `native_render::load::wide_collision` | reads it with the collision block (`WideCollision::lit`); a `lit` block with no collision block refuses the map |
| `wide_level::WideLevel::set_lit`, `wide_level::lit` | the installed level holds it, one owner per BSP (`geo: lit: owners <n>`) |
| `sim_lightmap::install_wide` | the store's sections for a wide structure: each owner's wide section in its retail block (`WideSection::to_retail_block`); an owner with none is absent, so the store never reads the twin's part-table block |
| `structure_hit`'s wide arm | the record's `WideHit` (`wide_level::hit_of`, at the tick `[[GAME_TIME]+8]`) gives the leaf and plane; the owner is the structure or `1 + d` for the record's instance definition `d`; the run's entries with the hit's plane are tried as retail tries them, corners and the part from the owner's section in the store |
| `decal::surface_shade` with `Under::Wide` | the retail path through the wide arm; a placement J kept no wide hit for (a copied record) logs a gap and takes the default colour |

A wide hit with no `lit` block installed, an owner the record and the hit
disagree on, or a leaf past the owner's runs logs a gap once and resolves
no triangle: the object keeps its probe light and the decal the default
colour. The `lit` cap holds the block back from loading
([Admission](#admission)).

### Admission

A wide map loads only when every reader its blocks need is Rust.
`GeoCaps` lists what the build has:

| Cap | Means | `GeoCaps::BUILT` |
|---|---|---|
| `render` | the render block's sections | yes |
| `collision` | the collision block: the entries, the volume search and its records on a wide BSP, and the loader's install | yes |
| `hit_readers` | the Rust readers of a wide hit's ids: `0x10cf80` with the rest record's hold at `0x10b850`, and `0x1fa3a0` with the arms at `0x26d100`, `0xdfdb0` and `0xf1070` | no: built, and off until their differentials have run |
| `physics` | Havok on the collidables: the key pass `0x1eece0`, the child getter `0x1ef950` and the ray's level callbacks answer type 7 keys and never run their lifted bodies on a wide map ([Physics keys](#physics-keys)) | no: built, and off until these have run and passed: the disc polygon sweep; the closest-feature query on a type 7 polygon (`the_query_arm_answers_on_a_type_7_polygon_as_the_lifted_query`, a sphere, a box or a convex shape against it) and the weld pass over type 7 children (`a_type_7_child_welds_as_the_same_child_keyed_the_retail_way`), both against the lifted code; the convex agent `0x2eeb40`'s call on a type 7 polygon (`the_convex_agent_on_a_type_7_polygon_matches_the_lifted_process_call`: contact, manifold, the manager's add and removal) against the lifted call; and until the arm's manager add through the real manager (`commit::ADD`) is compared on a polygon, and a wide twin whose program keys type 7 stands a body on its floor in a game. A level polygon (type `0x18`, an alternate of the convex type 1) never reaches the sphere-triangle agent `0x2f0e70` (`a_level_polygon_never_meets_the_sphere_triangle_agent`) |
| `guest_planes` | the readers of a collision plane by guest address answer a wide BSP: the object portal sphere test `0x14a370` ([What reads the emptied collision](#what-reads-the-emptied-collision)) | no: built, and off until its test has run (`a_wide_header_answers_the_portal_test_from_the_installed_plane`, the wide arm against the retail header on a synthetic wall) |
| `decals` | the decal builder's world over a wide BSP (`sim_decal_build::world::Wide`), the seed by J's `WideHit` or the probe, the flood's wide planes, the cluster placement by entry A's Rust | no: built. Left before it can be on: the `sim_decal_build` tests and the lifted differentials run, and a decal lands on a wide twin in a game (an `h2 agent` check). It does not wait on the shade, whose colour no decal byte reads (AL 0), or on the texture cache, which reads no geometry |
| `lit` | the `lit` block: the wide arm of `structure_hit` under the object lightmap sample and the decal shade ([Lightmap leaf runs](#lightmap-leaf-runs)) | no: built, and off until its tests have run (`a_retail_structure_and_its_twin_resolve_the_same_triangle`, `a_wide_structure_s_owners_are_its_wide_sections`, the codec's and the twin's) and the disc twin's `guest_runs` check has |

A collision block needs `collision`, `hit_readers`, `physics` and
`guest_planes`, since its guest BSPs are empty: the level shape has nothing
else to collide with, and the portal test would read no plane. `GeoCaps::BUILT` meets `collision`; `hit_readers`, `physics` and `guest_planes` hold admission back, so it refuses a map that places one. A `path_refs`
block needs `collision` and `hit_readers`: its only reader is `0x1fa3a0`'s
wide arm. A `lit` block needs `collision`, `hit_readers` and `lit`: its
reader takes the leaf and plane from a wide hit. A `wgeo` block with
no matching cap refuses the map by name at load (`wgeo::Root::admit`,
from `native_render::load::wide_geometry` and `wide_collision`). A
`shared` block needs `render`. No slice can ship a map that half works.

## Slices

| Slice | Builds | Lifted code that leaves | Proof |
|---|---|---|---|
| **W0** census and baseline | no engine code. `h2 graph build` on the tree, then the lifted callers of each Rust entry that turns an id into geometry; `profile.entries` over those ranges, `render.frame` and `sim.ledger` on one retail map and one Halo 3 map | none | a dated note under `docs/engine/notes/` |
| **W1** wide render sections | `level-geo` with `GeoLimits`, the `wgeo` render block and decoder, `u32` section and part ranges through `native-render` and `frame-scene`; the part-count check of "What the guest keeps"; the map-file readers there moved to `LevelGeo`; the twin writer (`h2 maps widen`) with each section's opaque-vertex count | none | render twin |
| **W2** typed ids | the id newtypes and boundary functions through `sim-collision`, `sim-collision-bridge`, `scene-extract` and `sim-havok::structure`; no behaviour change | none | the existing differentials, unchanged |
| **W3** wide collision | `Bsp` with `u32` ids; the `wgeo` collision block as a decode source (`Bsp::from_wide`) and the level's install (`sim_collision::wide_level::install`); `WideHit` and its store; entries A to J on a wide BSP, J writing its hit as a live hull's; the three readers of "Ids at the guest boundary" | none; no entry has a lifted fallback ([collision-queries.md](sim-collision/collision-queries.md), "Bails and stats") | collision twin, subdivision twin; on synthetic BSPs, `a_retail_bsp_answers_the_same_through_the_block` and `a_bsp_past_every_retail_cap_answers_with_its_ids` |
| **W4** physics on wide surfaces | built (W4a): `level_geo::physics` (the type 7 key, `StructureGeo`), the collidables built at install, and type 7 keys answered by the two entries that answer live faces (`HAVOK_LEVEL_KEYS` `0x1eece0`, `HAVOK_LEVEL_CHILD` `0x1ef950`) and the ray's level callbacks, the polygon written as `sim_havok::structure::build_live_bits` writes one; the cap `physics`, off. Built (W4b-1): the builder `0x1edd00` whole, on every map, its lifted body pruned. Built: the reversed agents `0x2eb990`, `0x2faa60`, `0x2fb910` and the child-list update `0x2e96a0`, the BV-tree agent `0x2ea410` (inline in the pair pass too) and the sphere welding agent `0x2fb150` as typed entries ([havok-level-agents.md](sim-havok/havok-level-agents.md)). On a wide map the agents read `StructureGeo` and walk the program themselves, with no guest call for a type 7 child. The weld pass `0x2fa2f0` is a structural port (`engine::sim_physics::weld`), not yet run over a type 7 child | on a wide map the lifted key filter and getter are never reached; the five agents leave for every map | disc polygon sweep through both sources; the weld oracle (`sim_physics`) installed against a trace |
| **W5** decals | built: the `Decals` store and the builder, its world over the installed wide level on a wide map with the copied placement's probe, the flood over the wide planes and the cluster placement by entry A in Rust ([Decals](#decals)), and the shade's lightmap on a wide map through the `lit` block ([Lightmap leaf runs](#lightmap-leaf-runs)); the caps `decals` and `lit`, off | the island under `0x17ee20` (18 functions), the vertex pool in the game-state arena, the lifecycle's guest calls to `0x14a280` and `0x23aa70`; the texture cache `0x12ccf0`, `0x12ce00` stays | decal differential; on synthetic BSPs, the wide and guest runs of the builder, the flood and the placement give the same bytes |
| **W6** clusters past 512 | visible-set rows and flood pools sized from the map; object marks in Rust | the guest's 512-entry mark array | left out until a map needs it |
| **W7** writers | the twin writer carries every block a wide map needs from a retail map (W7a, built: [The twin](#the-twin)): the render block with opaque-vertex counts, the collision block, the path refs block and the type 7 MOPP. The neutral entry, one writer for the twin and the converters (built: [The neutral entry](#the-neutral-entry)). `h1-convert` writes a render-only `wgeo` for a multiplayer level or a campaign BSP with a cluster past one section's `u16` indices, carried to the store and the build as its BSP's companion (built). Its collision: a multiplayer level whose collision BSP is past a `u16` field converts to the neutral form (`collision::convert_level`): the tree checks, leaf triangles and placement searches read either form (`collision::Tree`), the `wgeo` tag carries the collision block, the `sbsp` the empty header and the type 7 MOPP (built); solid scenery merges into such a level in the wide form (`scenery_collision::merge_wide`; a retail level is widened for the merge and narrowed back), and a campaign BSP past a `u16` field is refused by name (`collision::past_u16`: the campaign's pathfinding and instanced geometry MOPP read the `u16` form); admission refuses a `wgeo` collision block until the caps are on, and `h3-convert` writes `wgeo` for a level past a cap. With W1: the render block, the part-table sections and empty leaf runs, and the spill clusters go (their link portals, sound, atmosphere and sky inheritance, zone relinking and lighting layout). With W3: the zone partition and cut, the campaign slot switches and the merge budgets, which the collision caps hold. With W4: the `sbsp`'s MOPP over the collidables, keyed type 7 in `level_geo::physics::order` | none | the twin tests (`the_twin_carries_the_collision_block_the_path_refs_and_the_type_7_program`, `every_disc_structure_twins_its_collision`); the neutral entry's (`the_neutral_path_writes_the_guest_decode_s_bytes`, `a_level_past_every_retail_cap_writes`, `a_level_past_a_retail_cap_writes_under_covering_limits`, `a_level_past_one_section_takes_the_wide_path_and_says_why`, `a_cluster_past_65535_vertices_reads_back_from_the_built_map`, `a_bsp_past_a_u16_field_converts_wide_and_writes`, `a_leaf_first_reference_past_23_bits_is_refused`, `a_structure_brings_its_wgeo_and_a_missing_one_is_no_gap`, `the_wide_geometry_goes_with_its_bsp`); each converted level's render census and query sweep |

W1 and W2 start together. W3 follows W2; W4 and W5 follow W3. W7 lands
per block as its slice does. A level inside every retail cap is still
written in retail form.

Nothing after W1 needs more than 512 clusters in the levels on hand: a
Halo 3 level has about 40 before spilling ([seven-maps-survey](../games/h3/notes/2026-12-06-seven-maps-survey.md)).

## Decals

The decal system becomes a Rust store with a builder that reads
`LevelGeo`. This replaces the register-exact port planned in
[decal-builder-port.md](sim-effects/decal-builder-port.md), whose read of
the 18 functions stays the reference for behaviour.

| Piece | Today | Design |
|---|---|---|
| Records, buckets, overlap history, kept counts | `Decals`, gathered from the guest arena (`0x4ea950`, `0x4ea94c`) each step and written back | `sim_effects::decals::Decals`, saved with checkpoints (lane L7 of [world-teardown.md](engine/world-teardown.md)) |
| Vertices | `0x14000` bytes at the top of the game-state arena, a page pool (`sim_effects::page_pool`) over its guest record | a `Vec` in the store, sized by `DecalLimits::vertex_bytes` |
| Builder | `sim_effects::decal_build`, run by the entry `0x17ee20` over the guest BSP | `sim_effects::decal_build`: setup, gather, clip, emit as functions over slices |
| Neighbour surfaces | `gather`'s flood by edge with a sphere test per surface | the same flood over `LevelGeo`'s edge-to-surface pairs |
| Shade | `engine::sim_lightmap::decal` over the lightmap store | `sim_lightmap`'s store |
| Draw | `scene_extract::decals` reads the store, installed by `NativeDecals::build` | reads the store |

`DecalLimits::RETAIL` holds the kept counts (128 and 256), the work list
(`0x400` vertices), gather's two surface lists (`0x400` each), the clip
capacity (12 points), the cluster spread (`0x200`) and the vertex bytes.
Under it the store holds the records and vertices retail would.

Three things stay retail's on every map: the order of random draws on the
stream word (setup's angle, sprite and radius; the keep draw and any trim
draws; lifetime, decay and colour), the refusals (no cluster, the overlap
gate, a bitmap not resident, an empty work list), and the bend round a
shared edge.

| Built | Where | From |
|---|---|---|
| `Decals`, `DecalLimits::RETAIL`, guest bytes both ways | `sim_effects::decals` | the arena blocks, the owner table `0x4c8798` |
| Init, dispose, the map's reset and end, the owner rebuild, the cluster moves, the flush, the flag drop, the tick, the cluster's release, the chain delete | `decals::lifecycle` | `0x17d220`, `0x17d2a0`, `0x17d2e0`, `0x17d330`, `0x17d190`, `0x17d350`, `0x17d440`, `0x17d520`, `0x17d5f0`, `0x17d690` (with the root update and lifetime step `0x17cc60`, `0x17ccd0`), `0x17d710`, `0x17d810` |
| `record_new`, `keep_trim`, `record_clone`, `spread_clusters` | `decals::records` | `0x17cfa0`, `0x17ce60`, `0x17d100`, `0x180b60` |
| `DecalWorld`, `DecalRng`, `Fpu`, `Frame`, `DrawCache`, `WorkList`, `ClipScratch`, `Refusal` | `sim_effects::decal_build` | `add_chain`'s frames, the stream word, the BSP reads |
| Setup: the overlap gate and history slot, the basis, the three draws, the sprite or square extents, the residency refusal | `decal_build::setup` | `0x17ef10`, `0x17cb00`, `0x142390`, `0x11d000` |
| The frame, the plane point, a surface's plane and reach | `decal_build::frame` | `0x17d9a0`, `0x120790`, `0x17d900` (`0x120850`, `0x11cf50`, `0x14a300`) |
| Clip: the angle and distance tests, the edge half-planes, the lift, the neighbour queue, the kind table | `decal_build::clip` | `0x17dd80`, `0x23a6f0` (`0x11e5e0`), `0x444a38` |
| Gather: the surface flood and the bend round a shared edge | `decal_build::gather` | `0x17fd20` |
| Emit: the lift, the quads, the record, the vertex words, the fan, the object transform, the colour, the spread | `decal_build::emit` | `0x180d80`, `0x180c60`, `0x30bf0`, `0x131c20`, `0x1318d0`, `0x131a00`, `0x131ed0` |
| The shade: the default colour, the structure hit, the lightmap texel; on a wide map the structure hit's wide arm over the `lit` block, and a placement J kept no wide hit for logs a gap and takes the default | `engine::sim_lightmap::decal`, `sim_lightmap::sample::lightmap_sample` | `0x0d47d0`, `0x0d16d0` |
| The draw over the store, chosen by `install_store` | `scene_extract::decals` | the guest walk of `0x4c152c` and the pool |
| The entry, the lifecycle hooks, the arena gather and write-back, the store's view of the pool | `sim_bridge::sim_decal_build` | `0x17ee20`; `0x17d190`, `0x17d2e0`, `0x17d330`, `0x17d350`, `0x17d440`, `0x17d520`, `0x17d5f0`, `0x17d690`, `0x17d710`, `0x17d810`; `0x43820`, `0x43850` |

The game runs them: `0x17ee20` and the lifecycle are Rust entries that
replace the guest ([decal-builder-port.md](sim-effects/decal-builder-port.md),
"The entry and its hooks"). The arena stays the store's saved form, so
checkpoints, snapshots and the arena hash carry it with no hook of their
own. The vertex pool (`0x13d170`'s record at `[0x509448]`) is a page pool in
Rust over the guest record ([page-pool.md](sim-effects/page-pool.md)),
reached through `decals::Allocator`; the store answers its two callbacks
(`0x43820`, `0x43850`) in Rust. A larger pool is in page-pool.md,
"Limits". Init `0x17d220` is a typed entry
(`sim_decal_build::init`) and dispose `0x17d2a0` is
`engine::native_cache_flush`'s body; both keep retail's counts.

On a wide map the BSP a call names is the empty guest header of a wide
BSP, and the placement holds no surface word, as J writes a wide hit's record.
The tests are `the_wide_world_reads_what_the_guest_bsp_holds` and
`a_decal_lands_on_a_wide_surface_as_on_the_guest_one`
(`sim_decal_build/tests.rs`), on the two-square floor widened.
`sim_decal_build::world::Wide` answers the builder's reads of that BSP
(surfaces and planes from its `Bsp`, edges and vertices from its
collision block, 32-bit ids) from the installed level
(`sim_collision::wide_level`, found by `WideLevel::named`), and the
seed surface is the `WideHit` J kept under the placement's address and
the game tick, or, for a placement copied from J's record (the effect
part's, the instance route's; decal-builder-port.md, "The placement on
each route"), the surface a short segment along its plane's normal
through its position meets (`Wide::probe`). A placement with neither
builds no decal and logs a gap once.

The rest of the builder on a wide map:

| Read | On a wide map | Test |
|---|---|---|
| The spread's flood `0x14a5b0` | the kernel's Rust; the portal planes from the wide BSP the structure names (`PlaneSource::Wide`), the clusters and portals from the structure, which a wide map keeps | `the_flood_over_a_wide_bsp_floods_as_over_the_guest_planes` |
| The cluster placement `0x17d350` | entry A in Rust (`sim_collision_bridge::bsp::leaf_at`) on the BSP `[0x4e033c]` names, the wide one on a wide map; the leaf's cluster word from the structure's leaf table | `records_place_by_the_wide_bsp_as_by_the_guest_one`; against the lifted body `the_cluster_placement_is_the_lifted_one` |
| The unplace `0x17d440` | `0x23aa70` in Rust over the structure's clusters; no geometry | `the_scenario_clusters_are_those_with_decals`; against the lifted body `the_unplace_is_the_lifted_one` |
| The shade `0x0d47d0` | the retail path, `structure_hit` taking its wide arm: the leaf and plane from J's `WideHit` for the placement, the run from the `lit` block, the corners from the owner's wide section ([Lightmap leaf runs](#lightmap-leaf-runs)); a copied placement with no kept hit logs a gap and takes the default colour. No decal byte reads the colour (AL 0) | `a_wide_placement_with_no_wide_hit_is_a_gap_with_the_default_colour`; the wide arm's `a_retail_structure_and_its_twin_resolve_the_same_triangle` |
| The texture cache `0x12ccf0`, `0x12ce00` | guest calls, as on a retail map; they read the bitmap, not the BSP | none |

## Interfaces

| Caller | Calls | Change |
|---|---|---|
| `native_world_glue::load_ready` | `native_render::load::load_world` | takes sections from `LevelGeo`; fills it from `tags::geometry` or the `wgeo` render block |
| collision entries A to J | `sim_collision` kernels | `CollisionWorld::bsp` answers a wide BSP by the guest pointer of its empty header (`sim_collision::wide_level::named`) |
| `game_core::wide_collision`, after `BSP_SWITCH` | `native_render::load::wide_collision`, `sim_collision_bridge::wide_install::install` | installs the structure's wide BSPs ([Loading and naming](#loading-and-naming)) |
| lifted `DECAL_CREATE` `0x17e670`, four sites | `0x17ee20` | a new point, replaced whole; on a wide map the seed surface is `WideHit`'s `SurfaceId`, or for a copied placement the surface `Wide::probe` meets |
| lifted Havok agents | the key pass `0x1eece0` and the child getter `0x1ef950`, as for a live face ([havok-structure.md](sim-havok/havok-structure.md), "Live hull faces") | keys of type 7 on a wide map; the getter answers from `StructureGeo` with no tail ([Physics keys](#physics-keys)) |
| the projectile `0xfb2b9`, melee `0xcfe25`, area damage `0x184397`, Havok contacts `0x1da4f5` | the pane break `0x184060` (`PANE_BREAK`, a new point) | Rust on every map, the shatter `0x184440` with it (`sim_bridge::sim_glass`); a wide map's reads go to the wide BSP ([The pane break](#the-pane-break)) |
| the area damage applier (`sim_damage_appliers::area`, after its objects) | area damage `0x184250` (`PANE_AREA`, a new point) | Rust on every map (`sim_bridge::sim_glass`); a wide map's panes are found on the wide BSPs ([Area damage](#area-damage)) |
| game start `0x6af30`, `0x183ee0` | the pane numbering `0x185630` (`PANE_NUMBERS`, a new point) | Rust on every map (`sim_bridge::sim_glass::numbers`); a wide map's panes from the wide BSP ([Pane numbers](#pane-numbers)) |
| converters | `h1_convert::structure::Structure::write` | adds the `wgeo` tag and its raw blocks |

## Rules and limits

- A retail map's results do not change. Its collision still decodes from
  guest bytes; widening an id is the identity on its value.
- No array length, loop bound or mask in `level-geo` or its readers is a
  retail number written in place ([sim-rewrite.md](sim-rewrite.md), "Headroom").
- A wide map has no guest geometry, so a lifted reader of it finds
  nothing. Admission keeps such a map from loading; a reader met at run
  time logs a gap once and carries on.
- A wide section has at most 256 parts while a guest layer item names a
  part by a byte. The `World`'s own part index is `u32`.
- `GeoLimits::clusters` stays at or under 32,767 while a lifted function
  reads a location's cluster.
- Types 1 to 5 are retail's keys and type 6 is a live hull face or a
  terrain patch triangle (`sim_collision::live_faces`); a wide surface is
  type 7.
- The pathfinding block's `u16` sectors, links and vertices are outside
  this design; the AI path port owns them.
- Engine crates name no game: `wgeo` is written by the converters and by
  Studio, and read without knowing which.

## Verification

| Test | Method | Passes when |
|---|---|---|
| Render twin | `every_disc_map_twin_builds_its_source_world`: each disc map's twin written by `level_geo::twin::write` to a temporary directory; source and twin through `native_render::load::load_world` | the twin's checksum is valid, the source has no wide geometry and the twin has; section streams and draw lists are equal |
| Twin writer | `the_twin_moves_every_section_into_its_wgeo_tag` on an invented map | sections out, part tables kept with zero ranges, leaf runs empty, checksum valid, the `wgeo` block decodes to the source sections, each section's opaque-vertex count the source's |
| Twin collision | `the_twin_carries_the_collision_block_the_path_refs_and_the_type_7_program` and `a_collision_the_twin_cannot_carry_is_refused_by_name` on an invented map (a stand-in writer); `every_disc_structure_twins_its_collision` (`disc/wide_twin.rs`, `H2_DISC`) with `sim_collision_bridge::wide_twin::collision` on each disc structure | the root names the collision and path refs blocks, the guest headers are empty, the MOPP sits in freed bytes and the second program's bytes stay, a MOPP that fits nowhere is refused by name; on the disc each decoded BSP equals the guest decode, the MOPP's keys cover every collidable with a polygon once, and every surface's path ref equals the guest's |
| Part-count refusal | `a_part_count_the_guest_table_disagrees_with_is_refused_by_name`, `a_wide_section_past_256_parts_is_refused_by_name` | each is a load error naming the section |
| Map-file readers on a twin | `a_wide_twin_lists_and_opens_its_sections_from_the_wgeo_tag_and_refuses_a_save` (`geometry-edit`, the invented textured map's twin); `a_wide_store_gives_the_same_triangles_with_no_sbsp_section_read` (`cmd-live` `live_geometry_tests.rs`); the wide-store case of `mismatched_group_reports_its_pages_and_a_matched_bitmapless_group_is_measured` (`cmd-live` `lighting/census.rs`) | the twin's listed counts and opened mesh equal the source's and its save is refused; a reader given a `StructureSections::from_wide` store gives the retail store's result with no `sbsp` section read |
| Collision block round trip | `every_disc_bsp_survives_the_wide_block`: each disc structure and instance definition BSP through `Bsp::wide`, `encode_collision` and `decode_collision` under `GeoLimits::RETAIL`, then `Bsp::from_wide` | every array equals the guest decode's; rays and points answer as the guest decode does under the same `Consts` |
| Collision twin | each disc BSP re-emitted as a `wgeo` collision block; the differential harness's queries run on both sources | every result is bit-equal after `narrow` |
| Subdivision twin | a disc BSP with each surface cut into four coplanar pieces, past 32,767 surfaces | every hit point, plane and material equals the source BSP's; ids map back through the cut |
| Agents on a wide floor | `a_box_over_both_quads_gets_both_polygons_and_four_contact_points` and `a_sphere_over_one_quad_gets_its_polygon_and_one_contact_point`, and `the_wide_box_query_grows_its_array_past_128_keys` (200 collidables a chain of splits reaches) (`crates/engine/engine/src/havok_level_agents/wide/tests.rs`): a synthetic floor of two type 7 quads under a program split at their seam, the child-list update for a box over both and a sphere over one; the contact points are the body's against the polygon each child is made with, computed in the test, since the child agents are guest code | no guest call to the box query or the getter; one child per quad under the body, each made with the quad's polygon; four points for the box, one for the sphere; past 128 keys the array doubles through the memory system, keeps the walk's order and its storage is freed after |
| Child agents on a type 7 polygon | `the_query_arm_answers_on_a_type_7_polygon_as_the_lifted_query` (`sim_havok_differential.rs`, `H2_XBE`): a sphere, a box or a convex vertices shape against a polygon written by `build_live_bits` with a type 7 key, through the closest-feature arm and the lifted `0x3048a0` | eax, ecx, edx, the kept registers and every byte outside the dead stack equal, every shape kind answered |
| Weld pass on type 7 children | `a_type_7_child_welds_as_the_same_child_keyed_the_retail_way` (`weld_differential.rs`, `H2_XBE`): the same seeded pass with its children keyed type 7 and type 1 | the port equals the lifted pass at every transfer for both; the same guest calls; the end states differ only in key words |
| Convex agent on a type 7 polygon | `the_convex_agent_on_a_type_7_polygon_matches_the_lifted_process_call` (`sim_havok_differential.rs`, `H2_XBE`): a sphere, a box or a convex vertices shape against a polygon written by `build_live_bits` with a type 7 key (`type7_polygon_pair`), the model `convex::process_full` with the manager stubbed against the lifted `0x2eeb40`; calls with no manager call through the arm too | eax, ecx, edx, esp, the kept registers and every byte outside the dead stack equal; points added for every shape kind; the arm's prediction matches the lifted answer |
| No sphere-triangle agent on a level polygon | `a_level_polygon_never_meets_the_sphere_triangle_agent` (`sim_havok_differential.rs`, `H2_XBE`): the image's registration code | `0x2f0e70` is registered for types 4 and 5 only (`0x2f1ae8`); type `0x18`'s parent is 1 (`0x1c3a40`); no Havok alternate has the triangle as parent (`0x2e6190`) |
| Polygon sweep | `every_disc_surface_polygon_matches_the_lifted_builder` (`crates/engine/engine/tests/sim_collision_differential/disc/wide_polygons.rs`, `H2_DISC`): each disc structure's BSPs through the collision block, its collidables through `wide_install::structure_geo`, each polygon through `build_live_bits`, against the builder's port (`structure::build`) on the guest bytes, a placement's with its transform | every polygon's vertex words equal the builder's |
| Lit block | `a_block_round_trips_and_bad_blocks_are_refused_by_name`, `retail_tables_become_runs_and_entries_with_each_node_s_plane` (`level_geo::lit`); `a_level_s_lit_input_is_its_block_and_a_mismatch_is_refused` (`entry.rs`); `a_lit_block_is_refused_while_its_cap_is_off` (`wgeo.rs`); the twin's in `the_twin_carries_the_collision_block_the_path_refs_and_the_type_7_program`; on the disc, `guest_runs` in `every_disc_structure_twins_its_collision` (`H2_DISC`) | the block round-trips and a bad one is refused by name; the twin's block equals `lit::retail` of its source; on the disc every run and entry equals the guest's words, each entry's plane its node's; the test prints the block sizes |
| Lightmap sample on a twin | `a_retail_structure_and_its_twin_resolve_the_same_triangle` (`sim_lightmap/object/tests.rs`): a synthetic structure, its retail tables and its `lit` block with a `WideHit` per record, 64 seeded points; `a_wide_structure_s_owners_are_its_wide_sections` (`sim_lightmap/tests.rs`) | both arms write the same 14 hit words at every point, and refuse the same misses; the store reads a wide owner's section from `install_wide` and none from the part-table block |
| Decal differential | recorded `DECAL_CREATE` inputs through the lifted island and the Rust builder | records, vertices and the stream word are equal |
| Tick parity | the parity scoreboard's runs on retail maps | unchanged at every slice |

## Evidence

- The renderer reads structure sections from the map file, and the world
  index buffer is `u32` on the GPU: `native_render::load::load_world`,
  `native-render/src/gpu.rs`. **Code**
- Collision entries have no lifted compare or fallback:
  `sim-bridge/src/sim_native.rs`. **Code**
- The lifted geometry code's share of the game thread is from a profile
  older than the collision and Havok ports:
  [sim-attribution.md](../live/sim-bench/sim-attribution.md),
  [guest-tick-ranking](sim-bridge/notes/2026-12-05-guest-tick-ranking.md).
  This design sets no speed target; W0 takes the baseline.
- The lifted Havok agents carry a key of a type retail never emits: live
  hull faces and terrain patches stand under bodies through type 6 keys
  ([havok-structure.md](sim-havok/havok-structure.md), "Live hull faces"). **Code**
- The sites that decode a key's type
  ([physics.md](../retail/engine-map/physics.md#readers-of-a-level-key)) pass a type 7 key
  through unchanged, and the lifted callers of entries C and D read neither
  R's surface nor its plane word:
  [geometry id sinks](notes/2026-12-14-geometry-id-sinks.md). **E**

## Not verified

- What 37 of the 40 lifted direct callers of the whole query read of a
  hit's leaf, surface and plane word; the census read the decal, item,
  pathfinding and lighting paths.
- Whether anything lifted reads a cluster section's vertices beyond the
  decal shade's `0x14ac60` and draws of materials the native renderer
  refuses, and whether anything lifted reads a section's visibility table
  (`0x44f7a`) or a lighting hit's offset in its part (`+0x24`).
- That the record walk, the light items and the layer build draw a wide
  structure from a part table with zero ranges: read from the code, not
  run.
- A twin's frames from fixed cameras against its source's (pixel-equal),
  and a twin running in the game at all. A twin with collision is refused
  at load until the `hit_readers` and `physics` caps are on.
- The `lit` block's wide arm against the lifted `0x14ac60` on a disc
  map: the disc check compares the block with the guest's tables, and
  the arm with the retail arm on synthetic structures only. An instance
  hit (owner `1 + d`) on a wide definition has not run, and no twin with
  a `lit` block has loaded (the `lit` cap is off).
- That every disc `sbsp`'s entries name a node inside their BSP and every
  run lies in its entries: `lit::retail` refuses the twin otherwise.
- `twin::write` with the real collision writer runs only through
  `h2 maps widen`: the unit tests give it a stand-in, and the disc test
  runs the writer on each `sbsp` but not the whole twin.
- Frame time, collision cost and memory on a Halo 3 level at run time.
- That a wide BSP's leaf ids index the structure's own leaf table
  (`[structure+0x30]`), as R's leaf list and J's locations take them:
  the codec keeps the guest's leaf order, and nothing checks a block a
  converter writes against its `sbsp`.
- That no lifted reader takes the node cursor (`ecx` 0 after A and B), R's
  plane address or the context's crossed plane beyond the callers the
  census read (`0x1f5110` reads only AL of C; `0x1eff40` runs D on object
  models only).
- That a live hull's hit carrying a wide level's `WideHit` (the cast
  beneath) is read only for its surface: its plane is the hull's, the
  held `WideHit`'s plane the level's.
- Entry J on a wide BSP is checked against its guest decode on the
  harness's synthetic wall only, and C on the bridge's.
- A wide structure hit's pathfinding sector from the `path_refs` block:
  the reads are unit-tested and the twin's refs equal retail's on the
  disc, but no actor has stood on a twin.
- The sites' frame offsets (`0x10b850`'s record `esp+0x58` and handle
  `esp+0x140`, `0xdfdb0`'s record `esp-0xc8`, `0xf1070`'s record
  `esp+0x24`) are read from the disassembly; the sites have not run in
  the game.
- The instance query `0x169430` and the object query `0x1696d0` write a
  result record without forgetting a wide hit J kept at it in the same
  tick; the sites take a record's hit only when its surface, instance and
  object words are none, which an instance or object hit's are not.
- `sim_ai`'s Rust copy of `0x26d100` (`firing_positions::eval::cast_record`)
  passes `0x1fa3a0` the record's words after J returns, with no record
  address, so it finds no sector on a wide structure hit.
- An item whose rest bit (`+0x12c` bit 5) is set by anything but
  `0x10b850`'s structure or instance copy reads the hit last held for its
  handle.
- The volume search on a wide BSP is checked against the guest walk's
  ports on synthetic BSPs under `synth::CONSTS`, not against the lifted
  bodies and not on disc BSPs. The records are read from the lifted
  bodies (`0x245400`, `0x245540`, `0x245850` and their writers) and
  checked by hand on one placed wall; no differential runs them against
  the lifted code. The flags a subnormal or NaN normal raises in the
  dominant axis's compares do not reach their MXCSR.
- The install has run in unit tests only: no map with a `wgeo` collision
  block loads yet (admission), so the `BSP_SWITCH`, revert and snapshot
  observers have not run against a game.
- The twin writes a type 7 program, but no twin with it loads yet
  (admission), so the key pass and getter have answered type 7 keys in
  unit tests only, and no body has stood on a collidable in a game.
- A placement's polygon is transformed once, at install, under the
  default MXCSR; retail transforms a type 5 child at query time under the
  guest's. They differ only where a product is subnormal and the guest
  flushes it.
- A collidable's material row is its surface's own field, read as a row of
  the structure's material table (owner -1). For a placement's surface
  retail passes the definition's owner instead (`0x1ee410`); that a
  definition surface's material indexes the structure's table is not
  checked.
- The lifted `0x1eea50` rewrites type 2 keys after the pass; on a wide map
  the pass drops them, so a placement collides only through its type 7
  collidables. The oriented query `0x1ee820` and the agents that read a
  polygon's surface word (`0x1da550`, `0x1d87b0`, behind surface flags
  `0x08` and `0x20`, which a wide polygon clears) have not run on one.
- Glass on a wide map has not run in the game: no twin with a pane has
  loaded. The mask readers (the volume search's `PaneMask`, the key
  filter's `GuestPanes`) are tested against invented masks laid out as
  `0x184000` reads them, not against the lifted test. The break and its
  shatter are tested against the lifted bodies on invented retail data
  and on that pane widened, not in a game; area damage likewise, its wide
  path by polygon distance, not retail's query, and the numbering, tested against
  the lifted body and on a wide BSP; no peer has applied a wide pane's
  break. A contact breaks no wide pane (no polygon flags).

## Related

- [sim-rewrite-collision.md](sim-collision/sim-rewrite-collision.md): the collision world and its decoded layout.
- [sim-rewrite-havok.md](sim-havok/sim-rewrite-havok.md), [havok-structure.md](sim-havok/havok-structure.md): the Havok world and the polygon builder.
- [native-world.md](native-render/world/native-world.md), [native-map-load.md](native-render/world/native-map-load.md): the world's load and draw.
- [geometry.md](../games/h3/geometry.md): how a Halo 3 level is split to fit today.
- [graph.md](../apps/cli/graph.md): the census tool for W0.
