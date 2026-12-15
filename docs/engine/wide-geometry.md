# Wide geometry: a level past the retail polygon caps

Status: Partly built. Built: the store, its ids and limits, the `wgeo` tag with its render block, the loader that reads it with admission, and `u32` section and part indices through the renderer (slice W1, less its converters and the readers of "What the guest keeps"); of W3, the `wgeo` collision block's codec and its query side (`Bsp::from_wide`, `u32` hit ids, `WideHit` and its store, `wide_level::install`), which no loader installs and no entry reads yet, so admission refuses a map that places one. Of W5, the decal store, the builder's setup and emit, the decal shade and the draw over the store are built and not yet called (see "Decals"). Not built: the rest of W3 (the loader's install, entries A to J on a wide BSP, J's wide result, the three readers), W4, the rest of W5, W6 and W7.
Code: `crates/engine/level-geo` (`LevelGeo`, `GeoLimits`, `GeoCaps`, `WideSection`, `wgeo::Root`, `wgeo::encode_render`), `crates/formats/tag-defs-data/defs/wgeo.txt`, `crates/engine/sim-collision/src/bsp/wide.rs` (`encode_collision`, `decode_collision`, `Bsp::wide`, `Bsp::from_wide`), `crates/engine/sim-collision/src/wide_level.rs` (`WideLevel`, `install`, `WideHit`, `WideHits`), `native_render::load::wide_geometry`, the decal store `crates/engine/sim-effects/src/decals/` and builder `crates/engine/sim-effects/src/decal_build/`. Tests: the decal store's and setup's beside them, `level-geo`'s unit tests, `a_retail_bsp_answers_the_same_through_the_block` and `a_bsp_past_every_retail_cap_answers_with_its_ids` (`crates/engine/sim-collision/src/bsp/wide/query_tests.rs`), `every_disc_section_survives_the_wide_block` (`crates/engine/native-render/tests/wide_twin.rs`), `every_disc_bsp_survives_the_wide_block` (`crates/engine/engine/tests/sim_collision_differential/disc/wide_block.rs`), both on the disc.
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
| Decal vertices, kept decals, work list, spread | `0x14000` bytes, 128 and 256, `0x400` vertices, `0x200` clusters | the lifted builder and its guest pool ([decal-builder-port.md](sim-effects/decal-builder-port.md)) | W5 |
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
| The lightmap sample under an object (`engine::sim_lightmap::object::ray`, `sample`) and the decal shade's lifted `0x14ac60` | the leaf triangle runs (`bsp+0x30`, `+0x50`; a definition's `+0xbc`, `+0xc4`), then the section's `u16` indices and vertices | the runs are written empty, so a hit resolves no triangle and no section is read; the object takes its game's probe light |
| Readers of the map file (`tags::structure::GeometryHeader::load`): the lightmap bake's scene (`cmd-live`), Studio's geometry tools, `structure-import`, the debug views | whole sections | read `LevelGeo` through `native_render::load::wide_geometry`; a reader not moved finds sections with parts and no triangles |

`wide_geometry` refuses a map whose guest part table and wide section
disagree on a section's part count. Sampling a lightmap under an object
on a wide map needs the leaf runs in a wide form, a `lit` block no slice
builds: a level whose objects are lit that way stays inside the caps or
keeps its retail sections.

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
| `0x0` | version, 1 |
| `0x4..0x2c` | the `GeoLimits` fields, in their order |
| `0x2c` | section count |
| `0x30`, `0x34` | `render` block: raw pointer, size |
| `0x38`, `0x3c` | `collision` block: raw pointer, size |
| `0x40..0x58` | three reserved raw pointer and size pairs, none (`-1`, 0) |
| `0x58` | structure: the scenario's structure slot (`scnr+0x210` element) whose BSP this is |

The `render` block (`level_geo::wgeo::encode_render`, `decode_render`)
holds offsets from its own start: a section table (offset, vertex,
index, part, subpart and stream counts), then per section its parts and
subparts with `u32` ranges, its `u32` indices and its vertex streams as
`tags::geometry` decodes them (type, stride, bytes). `decode_render`
checks every offset and count against the block's length and the
root's limits. Its sections are the structure's clusters in index
order, then its instanced geometry definitions in index order, the order
`native_render::load::load_world` walks them, an owner with no geometry
having a section with no vertices and no parts.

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
| `collision` | the structure BSP and each instance definition's: nodes, planes, axis, leaves, references, 2D nodes, surfaces, ring edges, edges, vertices (`sim_collision::bsp::wide`); built into queryable BSPs by `Bsp::from_wide`, which no entry reads yet | `u32` ids; a leaf's first reference 23 bits |
| `tree` | the box and ray tree over the collidable surfaces, in `sim_collision::mopp::Tree`'s decoded layout; no bytecode | key `u32` |
| `polygons` | each collidable surface's convex polygon, built once (`StructureGeo`) | `SurfaceId` |

### Ids at the guest boundary

Inside Rust an id is its newtype. A retail packing exists in one boundary
function per record, and `narrow` of a value that does not fit is a named
gap (`geo: <record>: <field> <value>`), never a truncation.

| Guest field | Width | Wide map |
|---|---|---|
| J's result record: plane `+0x28`, material `+0x24` | four `f32`, `u16` | the hit's plane and material, as written for any hit |
| J's result record: leaf `+0x4c`, surface `+0x50`, plane word `+0x54`, breakable `+0x58` | 32 bits, 32 bits, 15 bits and a flip bit, `u8` | none, as `Record::write_extra` writes a live hull's hit; the ids go in the `WideHit` side record |
| Location's cluster (object `+0x28`, entry B) | `i16` | the id; `GeoLimits::clusters` stays at or under 32,767 |
| Physics key | 3 type bits, 16-bit fields | type 7: a 29-bit index into `LevelGeo::collidables` (W4) |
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
| `forget` | J wrote a result that is not a wide hit to the record |
| `copy` | the guest copied the record (the rest record `0x10b850`) |
| `plane`, `surface` (`plane_of`, `surface_of` on the installed level) | the hit's plane (its words and flip) and its BSP and surface |
| `clear` (`clear_hits`) | drops the hits of every earlier tick |

The store holds `MAX_WIDE_HITS` (256); past it the oldest goes and
`dropped` counts it. Installing a level drops every hit.

Inside the kernels a hit carries its ids at 32 bits
(`sim_collision::Hit`: `crossed`, `leaf`, `surface`, `surface_plane`,
`flip`). The 15-bit plane word R and J hold is packed only for a guest
BSP, whose ids it was widened from; on a wide BSP it is 0.

A wide BSP has no breakable surfaces: the breakable mask and its `u8`
index are the guest's.

Three lifted readers do not take such a hit as it is
([geometry id sinks](notes/2026-12-14-geometry-id-sinks.md)), and W3 answers each in Rust:

| Reader | Does with no surface word | Wide map |
|---|---|---|
| The item impulse `0x10cf80`, from the rest record `0x10b850` copies out of a hit | reads the surface table's row -1 and fetches that plane | replaced: the plane is `WideHit`'s |
| The pathfinding sector of a hit `0x1fa3a0` | returns no sector, so an actor stores none | replaced: the sector is found from `WideHit`'s surface |
| The face record `0x245850`, under the volume query | never sees the hit: it takes surfaces from the guest BSP's volume search | the volume query's wide arm writes the face records |

### Admission

A wide map loads only when every reader its blocks need is Rust.
`GeoCaps` lists what the build has (`render`, `collision`, `physics`,
`decals`; `GeoCaps::BUILT` has `render` alone: the `collision` block has
its codec and its query side, and no entry reads it); a `wgeo` block with no
matching cap refuses the map by name at load (`wgeo::Root::admit`, from
`native_render::load::wide_geometry`). A reserved reference that is not
none has no block defined and is always refused. No slice can ship a map
that half works.

## Slices

| Slice | Builds | Lifted code that leaves | Proof |
|---|---|---|---|
| **W0** census and baseline | no engine code. `h2 graph build` on the tree, then the lifted callers of each Rust entry that turns an id into geometry; `profile.entries` over those ranges, `render.frame` and `sim.ledger` on one retail map and one Halo 3 map | none | a dated note under `docs/engine/notes/` |
| **W1** wide render sections | `level-geo` with `GeoLimits`, the `wgeo` render block and decoder, `u32` section and part ranges through `native-render` and `frame-scene`; the part-count check of "What the guest keeps"; the map-file readers there moved to `LevelGeo` | none | render twin |
| **W2** typed ids | the id newtypes and boundary functions through `sim-collision`, `sim-collision-bridge`, `scene-extract` and `sim-havok::structure`; no behaviour change | none | the existing differentials, unchanged |
| **W3** wide collision | `Bsp` with `u32` ids; the `wgeo` collision block as a decode source (`Bsp::from_wide`) and the level's install (`sim_collision::wide_level::install`); `WideHit` and its store; entries A to J on a wide BSP, J writing its hit as a live hull's; the three readers of "Ids at the guest boundary" | none; no entry has a lifted fallback ([collision-queries.md](sim-collision/collision-queries.md), "Bails and stats") | collision twin, subdivision twin; on synthetic BSPs, `a_retail_bsp_answers_the_same_through_the_block` and `a_bsp_past_every_retail_cap_answers_with_its_ids` |
| **W4** physics on wide surfaces | `StructureGeo`; type 7 keys answered by the two entries that answer live faces (`HAVOK_LEVEL_KEYS` `0x1eece0`, `HAVOK_LEVEL_CHILD` `0x1ef950`), the polygon written as `sim_havok::structure::build_live` writes one; then the level-mesh agents (`0x2ea410`, `0x2eb990`, `0x2fa2f0`, `0x2faa60`, `0x2fb150`) and the builder `0x1edd00` as a full replacement | on a wide map the lifted key filter and getter are never reached; the five agents and the builder's decline path leave for every map | disc polygon sweep through both sources; the weld oracle (`sim_physics`) installed against a trace |
| **W5** decals | the `Decals` store and the builder over `LevelGeo` ([Decals](#decals)) | the island under `0x17ee20` (18 functions), the pool allocator | decal differential |
| **W6** clusters past 512 | visible-set rows and flood pools sized from the map; object marks in Rust | the guest's 512-entry mark array | left out until a map needs it |
| **W7** converters | `h1-convert` and `h3-convert` write `wgeo` for a level past a cap. With W1: the render block, the part-table sections and empty leaf runs, and the spill clusters go (their link portals, sound, atmosphere and sky inheritance, zone relinking and lighting layout). With W3: the zone partition and cut, the campaign slot switches and the merge budgets, which the collision caps hold | none | each converted level's render census and query sweep |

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
| Records, buckets, overlap history, kept counts | guest arena (`0x4ea950`, `0x4ea94c`) | `sim_effects::decals::Decals`, saved with checkpoints (lane L7 of [world-teardown.md](engine/world-teardown.md)) |
| Vertices | `0x14000` bytes at the top of the game-state arena, through a lifted allocator | a `Vec` in the store, sized by `DecalLimits::vertex_bytes` |
| Builder | 18 lifted functions on stack frames of `0x5938` bytes | `sim_effects::decal_build`: setup, gather, clip, emit as functions over slices |
| Neighbour surfaces | flood by edge with a sphere test per surface | the same flood over `LevelGeo`'s edge-to-surface pairs |
| Shade | lightmap sample through four callees | `sim_lightmap`'s store |
| Draw | `scene_extract::decals` reads guest records and the pool per view | reads the store |

`DecalLimits::RETAIL` holds the kept counts (128 and 256), the work list
(`0x400` vertices), the clip capacity (12 points), the cluster spread
(`0x200`) and the vertex bytes. Under it the store holds the records and
vertices retail would.

Three things stay retail's on every map: the order of random draws on the
stream word (setup's angle, sprite and radius; the keep draw and any trim
draws; lifetime, decay and colour), the refusals (no cluster, the overlap
gate, a bitmap not resident, an empty work list), and the bend round a
shared edge.

| Built | Where | From |
|---|---|---|
| `Decals`, `DecalLimits::RETAIL`, guest bytes both ways | `sim_effects::decals` | the arena blocks, the owner table `0x4c8798` |
| Init, dispose, the map's reset and end, the owner rebuild, the cluster moves, the flush, the flag drop, the tick, the cluster's release, the chain delete | `decals::lifecycle` | `0x17d220`, `0x17d2a0`, `0x17d2e0`, `0x17d330`, `0x17d190`, `0x17d350`, `0x17d440`, `0x17d520`, `0x17d5f0`, `0x17d690` (`0x17cc60`, `0x17ccd0`), `0x17d710`, `0x17d810` |
| `record_new`, `keep_trim`, `record_clone`, `spread_clusters` | `decals::records` | `0x17cfa0`, `0x17ce60`, `0x17d100`, `0x180b60` |
| `DecalWorld`, `DecalRng`, `Fpu`, `Frame`, `DrawCache`, `WorkList`, `ClipScratch`, `Refusal` | `sim_effects::decal_build` | `add_chain`'s frames, the stream word, the BSP reads |
| Setup: the overlap gate and history slot, the basis, the three draws, the sprite or square extents, the residency refusal | `decal_build::setup` | `0x17ef10`, `0x17cb00`, `0x142390`, `0x11d000` |
| Emit: the lift, the quads, the record, the vertex words, the fan, the object transform, the colour, the spread | `decal_build::emit` | `0x180d80`, `0x180c60`, `0x30bf0`, `0x131c20`, `0x1318d0`, `0x131a00`, `0x131ed0` |
| The shade: the default colour, the structure hit, the lightmap texel; a wide surface logs a gap and takes the default | `engine::sim_lightmap::decal`, `sim_lightmap::sample::lightmap_sample` | `0x0d47d0`, `0x0d16d0` |
| The draw over the store, chosen by `install_store` | `scene_extract::decals` | the guest walk of `0x4c152c` and the pool |

Nothing calls them yet: the game runs the lifted island and the lifted
updates over the guest arena. The vertex pool's allocator (`0x13d170`
at `[0x509448]`) stays outside the store, reached through
`decals::Allocator`; the store answers its two callbacks (`0x43820`,
`0x43850`). Gather, clip, the entry, the hooks and the checkpoint save are
not built.

## Interfaces

| Caller | Calls | Change |
|---|---|---|
| `native_world_glue::load_ready` | `native_render::load::load_world` | takes sections from `LevelGeo`; fills it from `tags::geometry` or the `wgeo` render block |
| collision entries A to J | `sim_collision` kernels | the BSP slot comes from `LevelGeo`; a wide BSP is still named by the guest pointer of its empty header (`sim_collision::wide_level::WideLevel::named`) |
| lifted `DECAL_CREATE` `0x17e670`, four sites | `0x17ee20` | a new point, replaced whole; on a wide map the seed surface is `WideHit`'s `SurfaceId` |
| lifted Havok agents | the key pass `0x1eece0` and the child getter `0x1ef950`, as for a live face ([havok-structure.md](sim-havok/havok-structure.md), "Live hull faces") | keys of type 7 on a wide map; the getter answers from `StructureGeo` with no tail |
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
| Render twin | each disc map re-emitted with a `wgeo` render block; both loaded | section streams and draw lists are equal; frames from fixed cameras are pixel-equal |
| Collision block round trip | `every_disc_bsp_survives_the_wide_block`: each disc structure and instance definition BSP through `Bsp::wide`, `encode_collision` and `decode_collision` under `GeoLimits::RETAIL`, then `Bsp::from_wide` | every array equals the guest decode's; rays and points answer as the guest decode does under the same `Consts` |
| Collision twin | each disc BSP re-emitted as a `wgeo` collision block; the differential harness's queries run on both sources | every result is bit-equal after `narrow` |
| Subdivision twin | a disc BSP with each surface cut into four coplanar pieces, past 32,767 surfaces | every hit point, plane and material equals the source BSP's; ids map back through the cut |
| Polygon sweep | `every_disc_surface_polygon_matches_the_lifted_builder` through `StructureGeo` | shapes equal the lifted builder's |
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
- That a BSP past the caps from a converter answers correctly: the query
  side is checked on synthetic BSPs past every cap and on the disc's
  retail BSPs, under `synth::CONSTS` rather than the image's constants.
- Frame time, collision cost and memory on a Halo 3 level at run time.

## Related

- [sim-rewrite-collision.md](sim-collision/sim-rewrite-collision.md): the collision world and its decoded layout.
- [sim-rewrite-havok.md](sim-havok/sim-rewrite-havok.md), [havok-structure.md](sim-havok/havok-structure.md): the Havok world and the polygon builder.
- [native-world.md](native-render/world/native-world.md), [native-map-load.md](native-render/world/native-map-load.md): the world's load and draw.
- [geometry.md](../games/h3/geometry.md): how a Halo 3 level is split to fit today.
- [graph.md](../apps/cli/graph.md): the census tool for W0.
