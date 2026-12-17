# AI pathfinding data (`sbsp` +0xc4) and generating it

Status: Built. Code: `crates/formats/tags/src/pathfinding.rs` (layout), `crates/formats/pathfind` (generator). Tests: `crates/formats/tags/src/pathfinding_tests.rs`. Switch: none.

Halo 2's AI walks on *sectors*: convex polygons joined by *links*. A
structure BSP carries them. Halo 1 maps don't, so a Halo 1 converter has to
generate them from collision. `h2 import halo1` writes generated
pathfinding into each converted campaign BSP (`crates/games/h1-campaign`,
[campaign.md](../../games/h1/campaign/campaign.md) §9); multiplayer maps still leave
`sbsp+0xc4` empty ([multiplayer.md](../../games/h1/multiplayer/multiplayer.md)). This page is the layout as retail levels
carry it, how it relates to the collision BSP, and the generator in
`crates/formats/pathfind`.

Code:

- `crates/formats/tags/src/pathfinding.rs`: decoder, ring walk, surface lookup,
  validator (`PathfindingData`).
- `crates/formats/tags/src/collision.rs`: `Bsp::decode_structure` decodes the
  structure BSP's collision BSP (the `coll` BSP layout without its leading
  word).
- `crates/formats/pathfind`: generator (`generate`), comparison metrics
  (`compare`), trimming (`trim`), merging (`merge`), and the `map::build`
  block tree (`build::element`).
- `crates/tools/scenario-edit/src/nav_view.rs`: the editor's AI
  pathfinding layer, sectors and links drawn over the level
  ([editor.md](../../apps/studio/editor.md), "Navigation").

Evidence labels as in [map-format.md](../map/map-format.md): **V** checked on the
owner's disc (all 64 campaign BSPs that carry pathfinding, unless a level
is named), **S** unverified. No engine code was read
for this page (see "Open questions"), so nothing here is labelled E. Field
names are ours. No disc bytes, dumps or per-map listings are committed;
tests use invented data, and the disc test is `#[ignore]`.

## Where it lives

| Field | Meaning | Evidence |
|---|---|---|
| `sbsp+14` block, stride `40`, count 1 | Collision BSP: eight blocks (nodes, planes, leaves, 2D refs, 2D nodes, surfaces, edges, vertices) with the strides of [collision.md](collision.md) | V: each child block starts where the previous ends; `Bsp::validate` passes on every BSP |
| `sbsp+c4` block, stride `74`, count 0 or 1 | Pathfinding data | V: the first child block starts `0x74` bytes after the element |

The `sbsp` owns the pathfinding block. On retail maps the element and
its arrays sit within the BSP payload. The [Firefight kit](../firefight/firefight.md)
places its generated block in ordinary metadata and sets the BSP field to
its address. `PathfindingData::read` resolves each array against the owning
BSP and ordinary metadata, with a byte budget for each region.

Retail multiplayer maps, `00a_introduction`, `mainmenu` and the shared caches
have none (count 0) (V). So the engine runs without it, at least where no AI
spawns.

## The element (`0x74` bytes)

| Offset | Block / field | Stride | Evidence |
|---|---|---|---|
| `00` | sectors | 8 | V: span / count |
| `08` | links | `10` | V |
| `10` | refs, **one per collision surface** | 4 | V: count equals the collision BSP's surface count on every BSP |
| `18` | 2D BSP nodes | `14` | V |
| `20` | unknown block | ? | V: empty on every BSP; the decoder refuses a non-empty one |
| `28` | vertices, f32 x, y, z | `c` | V |
| `30` | object refs (child blocks) | `1c` | V: span to the first child pointer; not interpreted, kept raw |
| `38` | compiled hints | `14` | V: span; not interpreted, kept raw |
| `40` | instanced-geometry refs, u32 | 4 | V: count equals the BSP's placement count (`sbsp+140`); u16 index or `ffff`, then u16 0 |
| `48` | u32 structure checksum | | V: equals `sbsp+08` on every BSP |
| `4c`..`6c` | four blocks | | V: always empty; refused when not |
| `6c` | user-placed hints, one element | `48` | V: count is 1 on every BSP; nine child blocks of editor source geometry (points, rays, jump-like records). Not interpreted |

### Sector (8)

| Offset | Field | Evidence |
|---|---|---|
| `0` u16 | flags | V: histograms below |
| `2` u16 | hint index, `ffff` none | V: `ffff` on most sectors |
| `4` u32 | first link of the sector's ring | V: every ring closes |

### Link (`10`)

| Offset | Field | Evidence |
|---|---|---|
| `0`, `2` u16 | vertex 1, vertex 2 | V: in range |
| `4` u16 | flags | V: histograms below |
| `6` u16 | hint index, `ffff` none | V |
| `8` u16 | next link around the left sector | V: ring rule |
| `a` u16 | next link around the right sector | V: ring rule |
| `c`, `e` u16 | left sector, right sector; `ffff` none | V |

**Ring rule** (V: every sector ring on every BSP closes within the link
count): from `first_link`, on a link whose left sector is this sector
continue at `+8`, otherwise at `+a`. The sector's polygon is vertex 1 of
links where it is the left sector, vertex 2 where it is the right one.

The retail iterator at `0x001fa779` compares the right sector to the current
sector and reads the next link at `+a` on equality, `+8` otherwise (E).
This is the collision-edge rule of [collision.md](collision.md) with the
roles renamed. Floor sectors wind counter-clockwise seen from above (V:
9442 of the 11191 sectors of `01a_tutorial` are convex and CCW in XY;
1706 are convex and CW and belong to walls, ceilings and objects; 43 are
neither).

Retail data also keeps **orphan links** (no sector either side; 0 to 181
per BSP) and **stale links** that name a sector, are on no ring, and have
next links of `ffff`. No ring reaches them. The validator skips both.

### Refs and the 2D BSP

A ref is a u32: bit 31 set means a 2D BSP node (low 31 bits), clear means a
sector index, `ffffffff` nothing (V: values without bit 31 never exceed the
sector count, values with it never exceed the node count).

`refs[i]` belongs to collision surface `i`. A walkable surface covered by
one sector names it directly; a surface split between sectors names the
root of a 2D BSP over XY. A node (`14` bytes) is a line `a, b, d` (f32 at
`0`, `4`, `8`) and two refs: `+c` where `a*x + b*y - d >= 0`, `+10` where it
is negative. V: with this side rule, the centroid of a surface's
fan triangles lands in a sector whose polygon contains it for 99.1% to
100% of samples per BSP; with the sides swapped, most land outside. Nodes
are stored children first (V: every child node index is below its
parent's).

So the lookup is: find the collision surface under a point (the collision
BSP query), then `refs[surface]`, then walk the 2D BSP with the point's x
and y. `PathfindingData::sector_for_surface` does exactly that.

### What the sectors are (V, from `crates/formats/pathfind/examples/analyze.rs`)

- Only part of the sectors come from the structure's collision. On
  `01a_tutorial`, 3115 of 11191 sectors are reachable from refs; the rest
  belong to instanced geometry and objects (object refs). Sector flag bit 3
  (`0x8`) is set on exactly those 3115 and on 4 others.
- **Walkable** means slope: the steepest surface with a ref and the
  shallowest surface without one meet at a normal z of 0.707 (cos 45°) on
  `01a_tutorial`; on the other levels a few steeper surfaces carry partial
  2D BSP coverage.
- Some sectors lie on walls and ceilings (refs from surfaces with normal z
  near 0 or −1). Their purpose is open.
- Coplanar neighbours are often merged: of the sectors a surface names
  directly, 926 are one surface, 388 cover 2 to 50 surfaces.
- Only 4563 of 15327 vertices on `01a_tutorial` sit at a collision vertex
  (1 cm): object sectors and 2D BSP cuts make new ones.

Flag bits, `01a_tutorial`, for observation only. Sector: bits 0, 3, 4 on
the common floor value `0x19`; bits 2, 5 only on sectors not reached from
collision; bit 13 almost only on sectors that are. Link: bits 6 and 7 only
on two-sided links; bits 0, 1, 9 to 13 on both kinds. What each bit
means is not established here.

## Generator (`pathfind::generate`)

Design, kept simple so the engine's lookups have nothing unusual to meet:

1. A collision surface is walkable when its plane normal (bit 15 of the
   plane index flips it) has z ≥ cos 45°, its edge ring is well formed, and
   its XY area is not tiny.
2. Each walkable surface becomes one sector with the surface's polygon.
   Collision surfaces are convex, and with z ≥ 0.707 their XY projection
   stays convex and CCW (V: collision rings wind with their plane normal
   on 15662 of 15663 surfaces of `01a_tutorial`).
3. Each collision edge of a walkable surface becomes one link, oriented as
   the edge (start → end), left/right sector from the edge's left/right
   surface when walkable, `ffff` otherwise. An unused next-link field
   points at the link itself (in range, never walked).
4. `refs[surface]` names the sector directly; no 2D BSP nodes.
5. Sector flags `0x19`, link flags `0x1`, hints `ffff`; instanced refs
   `ffff` for every placement; checksum `sbsp+08`; one zeroed user-hints
   element; no object refs or compiled hints.

`generate_with_surfaces` also passes valid collision rings in BSP order
to callers that need the non-walkable geometry. The bots' cache builder
uses the same ring to make wall triangles, and adds the rings of the
BSP's instanced geometry (`tags::structure::instance_collision_rings`) to them
(`bots::cache::build_with_pathfinding`), so the nav mesh sees the rocks and
pillars the structure's collision lacks. The generator itself makes sectors from
the structure's surfaces only.

`build::element` turns the result into a `map::build::Block` of `0x74`
bytes with a `Block` fixup per table; a caller writes
`sbsp.block(0xc4, 1, element)` ([map-builder.md](../map/map-builder.md)). It
refuses object refs and non-zero user hints, whose child pointers it would
not know how to relocate. A synthetic test builds a whole map with it and
reads the BSP back through `map::Map` to the same data; the disc test does
the same for every generated BSP of three levels.

## Walking corridors (`pathfind::corridor`)

`crates/formats/pathfind/src/corridor.rs` accepts convex, counter-clockwise
floor quads whose support and headroom the caller checks. `from_quads`
builds collision edge rings for the generator above. The caller must split
T-junctions and avoid overlapping surfaces.

A shared link requires the same two endpoints in reverse order in all
three coordinates. A partial edge, a gap or a different storey gives no
link.

Each quad index is a **local** surface key with a direct sector ref.
The result has checksum zero and no instance refs. Publishing the data
requires matching collision keys and the owning BSP's tables.

The [Studio check](../../engine/sim-ai/actors-on-live-ground.md#incursion-corridor)
passes a sequence of keys and a body diameter to `walk`. Each consecutive
pair must share a link on both rings at least as wide as the body in XY.
Cutting that link can leave both rings valid while breaking the route.

### Packing a walking corridor

`append_quads` rebases the plane, vertex, edge and surface indices onto
an existing collision BSP. It leaves the spatial tree unchanged. The
caller compiles static collision before appending these records.

`crates/formats/pathfind/src/incursion.rs` reserves ten strips per
destination. The 40 strips add 200 surfaces, 200 sectors and 680 links
to the starter pad. Four [road joins](../../engine/sim-ai/actors-on-live-ground.md#two-way-road-joins)
follow the strips and add eight surfaces, eight sectors and 28 links.

Eight [island patrol strips](../../../crates/formats/pathfind/src/incursion/beach.rs)
follow the road joins. They add 16 surfaces, 16 sectors and 56 links.
Each pair shares one portal across the saddle and has no path to a road.
Each strip offset selects a profile in world units.

| Signed y | Turn x from slot origin | Foundation z | Ramp rise |
|---|---:|---:|---:|
| ±23, ±34 | 62 | 4 | 3.5 |
| ±48 | 94 | −4 | 3.5 |
| ±56 | 126 | 4 | 7 |
| ±62 | 94 | 6 | 5 |

The approach crosses a patch seam two units after the turn. The ramp
starts six units after the turn and runs 36 units. The separate stores
aisle below the landing stands 0.03 units above the foundation.

`crates/tools/starter-map/src/incursion.rs` rebuilds the native element
after the Open kit's trim. It reopens the packed map and compares both
the collision records and the decoded pathfinding data.

The [region check](../../engine/sim-ai/actors-on-live-ground.md#binding-a-published-flight)
requires the same tables on the active structure. Only a verified hit
on the published ground can name a strip's surface.

## Trimming (`pathfind::trim`)

`trim::keep_sectors(pf, keep)` keeps the sectors whose flag is set, in
their old order, and returns each old sector's new index (`trim::NONE`
when dropped). A link survives when a kept sector borders it; a side
whose sector went becomes `ffff` and its next-link field points at the
link itself, as the generator writes an unused side.

Vertices are kept
only for surviving links, one per position. Refs keep one entry per
collision surface (the count the engine and the validator expect); a
surface whose sector went gets `ffffffff`, as every non-walkable surface
has. It refuses data with 2D BSP nodes, object refs or compiled hints,
which name sectors in ways it does not rewrite. Use it on generated data.

`trim::cut_links(pf, cut)` splits each two-sided link whose flag in `cut`
(one per link) is set into two one-sided links. The original keeps its left
sector and vertex order. A new link at the end of the links keeps the right
sector with the same vertices, flags and hint, `ffff` on the other side, and
its own side's next link.

An unused side points at its own link. Both sectors' rings stay closed
and walk the same polygons. Sectors, refs and vertices are unchanged. The Firefight kit cuts the links the walls block.

A surface with no sector is normal in retail data: walkable surfaces on
instanced geometry and objects have no ref from the structure, and
`06b_floodzone` BSP 4 leaves 40 % of its walkable area uncovered
("Comparison on retail levels"). The game's actor sector cache is null
for an actor off every sector (`world.ai`'s `sector`,
[agent-api.md](../../extensions/agent/agent-api.md)); what the AI then does was not
read from the engine (S: it has no path to plan). The
[Firefight kit](../firefight/firefight.md) uses the trim to keep the sectors
its AI can use.

## Merging (`pathfind::merge`)

`merge::coplanar(pf)` joins neighbouring sectors that lie in one plane
(unit normals within a dot of 0.9999, every vertex within
`PLANE_TOLERANCE`, 0.001 units, of the first sector's plane) while the
joined polygon stays one convex counter-clockwise ring (collinear
corners allowed, `geom::is_convex_xy`) of at most `MAX_RING` (16) links,
and returns each old sector's new index. It walks the two-sided links in
order and repeats until nothing more joins, so the result is the same on
every machine.

A merged sector keeps its first member's flags, hint and
place in the order; the links between its members go, and the vertices
only they used. Each surface's ref names its merged sector directly, as
retail data does for a sector over several surfaces ("What the sectors
are"). The ring cap is ours: no engine limit on ring length was read.
Like the trim, it takes generated data only.

The [Firefight kit](../firefight/firefight.md) merges after trimming, only on
a map short of tag headroom.

The encoded size of generated data, per BSP: 8 bytes a sector, 16 a
link, 12 a vertex, 4 a collision surface (refs, whatever is kept), 4 an
instanced-geometry placement, `0x74` for the element and `0x48` for the
user-hints element.

## Comparison on retail levels

`cargo run --release -p pathfind --example compare [map ...]` (needs
`H2_DISC` or `disc/halo2.iso`). Samples are the centroids of the fan
triangles of every upward-facing collision surface, weighted by XY area.

- **coverage**: share of the area retail covers (the sample resolves through
  refs and the 2D BSP to a sector containing it) that generated data also
  covers. **excess**: share of the generated area that retail leaves
  uncovered.
- **misplaced**: samples that resolve to a sector that does not contain them.
- **reach agreement**: 20,000 random pairs of samples covered by both; are
  they in the same connected component (sectors joined by two-sided links)
  in both datasets?

Results on the owner's disc, for the levels asked for (all 64 BSPs: generated data
passes the validator on every one, coverage ≥ 0.991, misplaced 0 except
one sample on `06a_sentinelwalls` BSP 1):

| Level, BSP | Retail sectors / links | Generated | Coverage | Excess | Misplaced (retail) | Reach agreement |
|---|---|---|---|---|---|---|
| 01a_tutorial 0 | 11191 / 27488 | 3733 / 10395 | 1.000 | 0.000 | 57 of 13429 | 0.914 |
| 03a_oldmombasa 0 | 6396 / 17346 | 3775 / 10136 | 1.000 | 0.008 | 101 of 11459 | 0.934 |
| 03a_oldmombasa 1 | 5552 / 12377 | 2697 / 5314 | 1.000 | 0.000 | 41 of 5112 | 0.976 |
| 03a_oldmombasa 2 | 6309 / 13308 | 2629 / 6372 | 0.999 | 0.025 | 93 of 9604 | 1.000 |
| 05a_deltaapproach 0 | 5151 / 13854 | 5131 / 10707 | 1.000 | 0.001 | 42 of 11556 | 0.998 |
| 05a_deltaapproach 1 | 3641 / 9632 | 3117 / 7173 | 1.000 | 0.001 | 57 of 8116 | 0.966 |

Where reach disagrees it is nearly always retail connecting what
generated data leaves apart (e.g. 1688 of 1716 disagreeing pairs on the
tutorial). Retail joins areas through sectors on instanced geometry and
objects, and through links across steps and ledges that do not share a
collision edge. Lowest agreement: `05b_deltatowers` BSP 1 (0.693),
`04b_floodlab` BSP 5 (0.735). Largest excess: `06b_floodzone` BSP 4
(0.398), where retail leaves large walkable areas without sectors.

## Engine invariants checked (`PathfindingData::validate`)

The retail sector walker bounds the starting sector by the mesh's sector
count at `0x0026c5fb`. Its neighbour check at `0x0026c3bf` reads the sector
across a link, tests for the absent side and checks flag bit 0 of the
neighboring sector. Generated ground sectors carry this bit (`0x19`).

Retail data keeps these invariants on all 64 BSPs: u16 counts; refs count equals the
collision surface count; every ref and 2D child in range; 2D nodes children
first; finite planes and vertices; every sector ring closes; link vertices
and sectors in range on links that border a sector; no link with the same
sector on both sides. Generated data passes on all 64.

## What only a game run can prove

That the engine accepts generated data, and AI walks on it. To check: patch
one retail level's `sbsp` with a generated element (the BSP region would
grow, so it needs the map builder, not an in-place patch), drop the map in
`H2_MAP_DIR`, play `05a_deltaapproach` (best match: reach 0.998) and watch
Elites and Grunts move, follow, and take cover. Expect them not to jump
gaps, climb, use vehicles' paths or cross instanced-geometry bridges: the
generator has no hints and no instanced or object sectors.

## Open questions

- Whether the engine handles merged sectors (several surfaces, collinear
  corners, rings up to 16 links) as it handles retail ones; the walker's
  ring iterator has no length limit read so far.

- The branch convention in the surface reference's 2D node lookup still
  needs a matching engine read.
- Sector and link flag meanings, and which of them AI movement needs
  (walls, ledges, corners, crouch).
- Wall and ceiling sectors: what uses them, and whether their absence
  matters.
- Instanced geometry and objects: their sectors (most retail sectors) are
  not generated. A Halo 1 level has no instanced geometry, but scenery
  that AI should walk on would need object refs.
- Hints (jump, climb, well) and user-placed hints are not decoded or
  generated.
- Merging coplanar sectors (retail does) would cut sector and link counts
  by about half; the engine's limits are unknown.
- The `+20` block's stride and the four empty blocks at `+4c`.
