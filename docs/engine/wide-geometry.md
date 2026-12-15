# Wide geometry: a level past the retail polygon caps

Status: Design. Of the decal slice, the store and the builder's setup, gather and clip are built and not yet called (see "Decals"); the rest is not built.
Code: the decal store `crates/engine/sim-effects/src/decals/`, the builder `crates/engine/sim-effects/src/decal_build/`; the geometry store goes in `crates/engine/level-geo`, its tag group in `crates/formats/tags`. Tests: the decal store's and the builder's, beside them.
Switch: none. A map is wide when it carries a `wgeo` tag; a map without one loads as it does today.

A wide level keeps its drawn and collision geometry in blocks only Rust
reads, with 32-bit ids, so a map's size is set by `GeoLimits` and not by
the Xbox's field widths. Retail maps keep their retail data and their
bit-exact results. The one rule: lifted code may carry a geometry id, and
only Rust turns an id into geometry.

| Cap today | Value | Held by | Slice |
|---|---:|---|---|
| Vertices and indices in a cluster's section | 65,535 | `tags::geometry::Section` (`indices: Vec<u16>`), `u16` part ranges, `u8` part index (`native-render/src/world.rs`) | W1 |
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
| Wide map | the `wgeo` render block | the `wgeo` collision block, in `sim_collision::Bsp`'s decoded layout | the `sbsp` with empty geometry blocks: no section resource, zero collision counts |

The kernels are the ones retail maps run. A wide map differs only in
where the arrays come from and in having no guest copy to read.

Live hulls and terrain patches (`sim_collision::hulls`, `patches`) are the
other geometry outside the BSP: what the editor publishes while a game
runs. A wide level is the stored form, written into the map by a converter
or Studio. Both reach the lifted code the same way: as a hit with no
surface word and as keys of a type retail never emits.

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
| `0x38..0x58` | four reserved raw pointer and size pairs, none (`-1`, 0) |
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

| Block | Holds | Ids |
|---|---|---|
| `limits` | the `GeoLimits` the map needs | |
| `render` | sections: vertex streams, `u32` indices, parts with `u32` ranges | `SectionId`, part `u32` |
| `collision` | the structure BSP and each instance definition's: nodes, planes, leaves, references, 2D nodes, surfaces, edges, vertices | all `u32` |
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
`WideHit`, a Rust record keyed by the result's address and the tick, read
by the Rust consumers: the decal builder and `sim_lightmap`'s structure
hit.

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
`decals`; `GeoCaps::BUILT` has `render` alone); a `wgeo` block with no
matching cap refuses the map by name at load (`wgeo::Root::admit`, from
`native_render::load::wide_geometry`). A reserved reference that is not
none has no block defined and is always refused. No slice can ship a map
that half works.

## Slices

| Slice | Builds | Lifted code that leaves | Proof |
|---|---|---|---|
| **W0** census and baseline | no engine code. `h2 graph build` on the tree, then the lifted callers of each Rust entry that turns an id into geometry; `profile.entries` over those ranges, `render.frame` and `sim.ledger` on one retail map and one Halo 3 map | none | a dated note under `docs/engine/notes/` |
| **W1** wide render sections | `level-geo` with `GeoLimits`, the `wgeo` render block and decoder, `u32` section and part ranges through `native-render` and `frame-scene`; `sim_lightmap`'s surface ray reads `LevelGeo` | the section's guest cache residency (`touch` in `render_loop/world_walk.rs`) on wide maps | render twin |
| **W2** typed ids | the id newtypes and boundary functions through `sim-collision`, `sim-collision-bridge`, `scene-extract` and `sim-havok::structure`; no behaviour change | none | the existing differentials, unchanged |
| **W3** wide collision | `Bsp` with `u32` ids, the `wgeo` collision block as a decode source, `WideHit`, the three readers of "Ids at the guest boundary" | none; no entry has a lifted fallback ([collision-queries.md](sim-collision/collision-queries.md), "Bails and stats") | collision twin, subdivision twin |
| **W4** physics on wide surfaces | `StructureGeo`; type 7 keys answered by the two entries that answer live faces (`HAVOK_LEVEL_KEYS` `0x1eece0`, `HAVOK_LEVEL_CHILD` `0x1ef950`), the polygon written as `sim_havok::structure::build_live` writes one; then the level-mesh agents (`0x2ea410`, `0x2eb990`, `0x2fa2f0`, `0x2faa60`, `0x2fb150`) and the builder `0x1edd00` as a full replacement | on a wide map the lifted key filter and getter are never reached; the five agents and the builder's decline path leave for every map | disc polygon sweep through both sources; the weld oracle (`sim_physics`) installed against a trace |
| **W5** decals | the `Decals` store and the builder over `LevelGeo` ([Decals](#decals)) | the island under `0x17ee20` (18 functions), the pool allocator | decal differential |
| **W6** clusters past 512 | visible-set rows and flood pools sized from the map; object marks in Rust | the guest's 512-entry mark array | left out until a map needs it |
| **W7** converters | `h1-convert` and `h3-convert` write `wgeo` for a level past a cap; delete spill clusters, the zone partition and cut, the campaign slot switches and the merge budgets | none | each converted level's render census and query sweep |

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
| Init, dispose, the map's reset and end, the owner rebuild, the cluster moves, the flush, the flag drop, the tick, the cluster's release, the chain delete | `decals::lifecycle` | `0x17d220`, `0x17d2a0`, `0x17d2e0`, `0x17d330`, `0x17d190`, `0x17d350`, `0x17d440`, `0x17d520`, `0x17d5f0`, `0x17d690` (`0x17cc60`, `0x17ccd0`), `0x17d710`, `0x17d810` |
| `record_new`, `keep_trim`, `record_clone`, `spread_clusters` | `decals::records` | `0x17cfa0`, `0x17ce60`, `0x17d100`, `0x180b60` |
| `DecalWorld`, `DecalRng`, `Fpu`, `Frame`, `DrawCache`, `WorkList`, `ClipScratch`, `Refusal` | `sim_effects::decal_build` | `add_chain`'s frames, the stream word, the BSP reads |
| Setup: the overlap gate and history slot, the basis, the three draws, the sprite or square extents, the residency refusal | `decal_build::setup` | `0x17ef10`, `0x17cb00`, `0x142390`, `0x11d000` |
| The frame, the plane point, a surface's plane and reach | `decal_build::frame` | `0x17d9a0`, `0x120790`, `0x17d900` (`0x120850`, `0x11cf50`, `0x14a300`) |
| Clip: the angle and distance tests, the edge half-planes, the lift, the neighbour queue, the kind table | `decal_build::clip` | `0x17dd80`, `0x23a6f0` (`0x11e5e0`), `0x444a38` |
| Gather: the surface flood and the bend round a shared edge | `decal_build::gather` | `0x17fd20` |

Nothing calls them yet: the game runs the lifted island and the lifted
updates over the guest arena. The vertex pool's allocator (`0x13d170`
at `[0x509448]`) stays outside the store, reached through
`decals::Allocator`; the store answers its two callbacks (`0x43820`,
`0x43850`). Emit, the shade, the draw over the store, the entry, the
hooks and the checkpoint save are not built.

## Interfaces

| Caller | Calls | Change |
|---|---|---|
| `native_world_glue::load_ready` | `native_render::load::load_world` | takes sections from `LevelGeo`; fills it from `tags::geometry` or the `wgeo` render block |
| collision entries A to J | `sim_collision` kernels | the BSP slot comes from `LevelGeo`; a wide BSP is still named by the guest pointer of its empty header |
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
  cache `touch` and draws of materials the native renderer refuses.
- Frame time, collision cost and memory on a Halo 3 level at run time.

## Related

- [sim-rewrite-collision.md](sim-collision/sim-rewrite-collision.md): the collision world and its decoded layout.
- [sim-rewrite-havok.md](sim-havok/sim-rewrite-havok.md), [havok-structure.md](sim-havok/havok-structure.md): the Havok world and the polygon builder.
- [native-world.md](native-render/world/native-world.md), [native-map-load.md](native-render/world/native-map-load.md): the world's load and draw.
- [geometry.md](../games/h3/geometry.md): how a Halo 3 level is split to fit today.
- [graph.md](../apps/cli/graph.md): the census tool for W0.
