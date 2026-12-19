# Visibility in Rust

Status: Built; mode 0 (the flood, its window frusta and the object list) equals the lifted gather bit for bit over every structure BSP on the disc, from random cameras with random objects. The straddle foot test and modes 1 and 2 are covered too. `render_bridge::one_frame` builds each game view's records (camera, projection, start cluster, mode) in Rust, and `GraphCache::game_sections` walks the view's cluster set, window frusta, placements and object set from them. There is no guest producer to compare with: the one frame never calls the guest's gather. Byte arms still cover the guest's own writes that other code reads: the light frusta at `0x000c1d90`, and the gather's setup `0x00132b80` with its store of the active struct and the reset `0x001348e0`.
Code: `crates/engine/scene-extract/src/visibility/` (`game_sections` in `mod.rs`, `flood`, `sphere`, `pvs`, `objects`, `frusta`, `placements`, `view`, `light`), `crates/engine/engine/src/view_projection.rs`, `crates/engine/engine/src/view_records.rs`, `crates/engine/engine/src/visibility_setup.rs` with its arm in `crates/engine/render-bridge/src/native_scene_lists/visibility_setup.rs`, `crates/engine/engine/src/light_frusta.rs`, and `render_bridge::scene_step::game_record`. Tests: `crates/engine/scene-extract/src/visibility/` (`tests.rs` and each module's own), `engine::view_projection`'s, `crates/engine/engine/tests/view_projection_differential.rs`, `engine::visibility_setup`'s and the bridge module's.
Switch: `impl.render.native.visibility` (on, with `impl.render.native`). Off, the byte arms compare their samples and never answer. It is listed in [switches.md](../../../runtime/switches.md).

Slice R4 of [retire-d3d.md](../../../graphics/retire-d3d.md). For every game view the one frame draws, the view's records (its render camera, projection, start cluster and mode), which BSP clusters the view sees and which objects it lists. At first-person replay it compares the ordered light slots and their records.

| Mode | Guest producer | Clusters | Objects listed when |
|---|---|---|---|
| 0, frusta | `0x00173130`, walk `0x00172840` | portal flood from the start cluster through screen windows | the sphere reaches a window frustum of a cluster it is referenced from |
| 1, sphere | `0x00132d60` | cluster flood `0x0014a5b0` under the view's sphere | `(r + R)² ≥ d²` |
| 2, computed set | `0x001733e0` over `0x0016de20` | the start cluster's visible-set row, at most 128 clusters | always |

```mermaid
flowchart LR
  V[view record: camera, projection, start cluster, mode] --> M{mode}
  M -->|0| F[portal flood + window merge + window frusta]
  M -->|1| S[sphere cluster flood]
  M -->|2| P[visible-set row]
  F --> O[object set]
  S --> O
  P --> O
  O --> G[the view's cluster gather: clusters, objects, source rust]
```

`scene_step::game_record` hands the sections to the view's scene gather and to the world, layer and light stages. A section that declines (`Decline`) panics, named `one_frame: view <n> BSP visibility: <why>`.


## How it works

### The graph

`visibility::graph::read` decodes the active structure (`[0x004e0348]`) into a `PortalGraph`:

| Part | Holds |
|---|---|
| Per cluster | its portal indices, and whether its visible set is computed at run time (flags byte `+0x80` bit 1) |
| Per portal | its two clusters, its plane (from the structure's collision BSP plane block), its flags, its bounding sphere (`+8`) and its polygon |
| Potentially visible set | one bit row of `(clusters + 31) / 32` words per cluster (`+0x58`) |

When the set's byte size (`+0x54`) is above one table, a second table of the same shape follows the first, and a computed row starts from it (`0x0016e150`). A size above one table but short of two declines (`layout`). `GraphCache` keeps the graph for the map epoch, the structure's address and its cluster and portal counts; a structure that declines for its layout is not decoded again.

### The view records

`engine::view_records::build` builds each game view's records the way `render_game_views` `0x002234e0` does through `0x00223080` and `0x0002f800`.

| Part | Rule |
|---|---|
| View | the record at `0x0047f210 + 0x118 · [0x004ba050]`. A record whose `+0` is set is a cinematic view (`cinematic`). Its `+8` names the local player; none, or no structure (`[0x004686c4]` is `0xffff`), takes `0x0002f800`'s default camera (`no_observer`). An active camera override (`[0x004e6948]`, byte `+0x1120` set and `+8` equal to 3) declines (`override`) |
| Camera | the player's observer camera (`0x004e9c8c + 0x358 · player`): position `+0`, forward `+0x20`, up `+0x2c`, and the field of view `+0x4c` times a factor. The factor is `[0x0045083c]`, or `[0x0045dbbc]` and `[0x0044ae88]` for a view whose shape ratio (`width share · 100 / height share`, in whole numbers) is 200 or 50. The shares come from the span in grid cells divided by the grid size, before pixel rounding. The near and far planes are `[0x00485ad4]` and `[0x00485ad8]` |
| Split | the display flag forces one view. Otherwise the local player count at `[[0x004e8c20] + 8]` is clamped to one through four. The split uses columns on widescreen and rows on a standard screen or under the lens override. `0x0002f600` sizes the grid and `0x0002f640` places each view. With three players the first view spans two cells. For the render camera viewport (`+0x30`), `0x0002f6b0` divides the inner rectangle at `0x00485a92` into whole-pixel cells and takes the outside edges from the screen rectangle at `0x00485a8a`. Its HUD frame (`+0x38`) is the cell 4 pixels in at a divider; the render camera takes an even inset instead ([high-resolution.md](../post/high-resolution.md#split-views-hud-frame)) |
| Projection | scales and offsets from `0x0002fb70` with the default extents (see below) |
| Start cluster | `0x0011bed0` from the camera's position: the walk `0x0014a280` over the collision BSP at `[0x004e033c]` from node 0 takes the front child when `((nz·z + ny·y) + nx·x) − d ≥ 0`, and a leaf's cluster is the `i16` at `[[0x004e0348] + 0x30] + 8 · leaf`. Solid is `0xffff` |
| Mode | `0x00132b80`'s: 2 for a view of kind 0 under view flag `0x80`; 1 with no frusta, or with a sphere radius under `[0x0045dbd4]` and no flag `0x100`; else 0 |

**Projection.** The default extents are `[min, one, min, one]` from `0x0045dbcc` and `0x0045dbc0`. `t = tan(fov · half)` (`0x0045dbbc`, the x87's `fptan`, stored once). The aspect is `width / height`, times the anamorphic factor `0x0045dfdc` when the widescreen byte `0x00485ac2` is set and the override's lens test does not hold. Under the display flag (`[0x00510c50] + 5`), `t` is also times that factor and `0x0045e108`.

The x scale is `one / ((xr · aspect) · t)` and the y scale `one / (yr · t)`. The two offsets are `0 - (e1 + e0) / xr · s` and `0 - (e2 + e3) / yr · s` (`s` from `0x0045dbc4`), as `0x0002fd90` stores them at `0x004b9e14 + 0x78`, `+0x8c`, `+0x98` and `+0x9c`.

`game_sections` walks the sets from the Rust record (`guest::ViewInputs`): its start cluster and mode, and its camera in modes 1 and 2. Mode 0 walks the input frustum, including its actual tangent extents. `visibility::view::read_lens` reads the guest's projection terms into the `engine::view_projection::Lens` the flood and the window frusta use.

**The guest's writes.** `engine::view_records::build` ports `0x002234e0` up to its `render_views` call, with `0x00223080`, `0x0002f600`, `0x0002f640`, `0x0002f6b0`, `0x0002f800` and `0x0002c490`: the five records at `0x0047f210`, the split globals, the countdowns, the registers and the three arguments. `render_bridge::one_frame` implements `RENDER_GAME_VIEWS` with it ([render-loop.md](../../engine/render-loop.md#one-frame)): it writes the records and `render_views`' frame counter, and no `render_views` runs. For an active kind-3 override, the builder walks the active widget to its screen. Screens 6 and 9 keep the observer camera. Otherwise, after 200 UI ticks the builder takes position, forward and up from the vectors pointed to by `0x00468788`, `0x004687bc` and `0x004687a8`, keeping the observer lens and split scaling. A refusal (the one-shot, a zero divide or out-of-range tangent, an MXCSR or x87 control other than the default, unreadable memory) panics, named `one_frame: view records: <why>`.

### The projection builder

`0x0002fb70` (`VIEW_PROJECTION_BUILD`) takes the render camera in ECX, the tangent extents in EDX (null for `[min, one, min, one]`) and a 0x40-byte buffer in EAX, and returns with `ret`. Its one caller is `0x0002fd90`. `engine::view_projection::build` computes the whole buffer, ECX and EDX; `terms` and `Lens` give the scales the one frame's view records (`one_frame/game.rs`) and the UI overlay (`scene-extract/src/ui.rs`) use.

| Words | Value |
|---|---|
| `+0x00`..`+0x0c` | the extents `e0`..`e3`; `e2`, `e3` times `height · [0x0045dd50]` under the display flag off the widescreen branch |
| `+0x10`, `+0x14` | width and height of the viewport (`+0x30`) |
| `+0x18`, `+0x1c` | `xr = (e1 − e0) · half`, `yr = (e3 − e2) · half` |
| `+0x20`, `+0x24` | `ox = (e1 + e0) / xr · s`, `oy = (e2 + e3) / yr · s` |
| `+0x28`, `+0x2c` | `sx = one / ((xr · aspect) · t)`, `sy = one / (yr · t)` |
| `+0x30`..`+0x3c` | `0 − (ox + one) · (one / sx)`, `0 − (ox − one) · (one / sx)`, and the same for `oy` with `one / sy` |
| ECX | `t`, popped from the scratch slot |
| EDX | the last extent word when given, its low byte the last flag byte read (`[override + 1]`, then `[display + 5]`) |

`half` is `[0x0045dbbc]`, `s` `[0x0045dbc4]` and `one` `[0x0045dbc0]`. `t` is the x87 tangent of `fov · half` (`x87::tan`, double precision, stored to single). The widescreen branch (the widescreen byte set and the override's lens test not holding) multiplies the aspect by `0x0045dfdc`, and `t` by it and `0x0045e108` under the display flag.

The port declines for an MXCSR other than masked round-to-nearest, an x87 control word other than `0x027f`, a used x87 stack, a NaN among the inputs or results, and a buffer overlapping what the builder reads after writing. The x87 status word and the MXCSR's sticky flags are not modelled. The display fit at `VIEW_PROJECTION_TERMS` (`0x0002fda3`, [high-resolution.md](../post/high-resolution.md#widescreen-projection)) widens the guest's terms.

### The gather's setup

The gather `0x001320f0` (EAX 0 the main struct `0x00547f88`, 1 the light's `0x0054aa68`) calls the setup `0x00132b80` at `0x00132129`, stores the struct at `0x004c0b80`, calls the reset `0x001348e0` and then the mode's producer. `engine::visibility_setup::build` ports the three as one `Proposal`.

| Input | Written |
|---|---|
| ECX, the view flags | `+0x2a60`; flag `0x200` set with a clip plane, cleared without; flag 1 set with a source view |
| BX, the frustum count | `+0x2a64`, and `[[V]]` |
| argument 1, the kind | `+0x2a78` |
| argument 2, the frusta (`0x1bc` bytes each) | copied to `[V]+4` unless already there; with a clip plane its `+0x74` vec4 to `+0x2a88`, and `+0x2a94` plus argument 8 |
| argument 3, the start cluster | its low word at `+8`; -1 locates the centre (`0x0011bed0`: leaf at `+4`, cluster at `+8`, `[0x004686c4]` at `+0xa`) |
| argument 4, the source view | `+0x2ad0`; nonzero zeroes `+0x2a98..+0x2acc` |
| arguments 5, 6, 8 | the centre `+0x2a68`, the radius `+0x2a74`, the clip offset `+0x2a84` |
| the mode (see "The view records") | `+0x2a7c` and EAX |

The reset zeroes the counts at `+4` of the lists `[V+0xc]` to `[V+0x18]`, the cluster bits at `+0x21c` (64 bytes), the `[V+0xa5c]` words at `+0x25c` and the counts at `+0xa5c` and `+0xa5e`, and fills `+0x1c..+0x21c` with `0xff`. After the producer, `0x00134390` sets each region's cluster bit at `+0x21c` and its region index at `+0x1c + cluster`. The native views run neither for the main view: `one_frame::main_vis::publish` writes the bits, the region indices and the region buffer `[V]` from the Rust gather, for the particle code that reads them ([native-particles.md](../objects/native-particles.md), "The per-view update").

`native_scene_lists::visibility_setup` hooks the setup's entry. It takes only the gather's call (return `0x0013212e`, ESI the struct), main and light alike.

| Call | What runs |
|---|---|
| sampled | the guest; compared at the entry of the producer the gather enters (`0x00173130`, `0x00132d60`, `0x001733e0`), which must be the Rust mode's (`_differ_mode`); no producer reached counts `_differ_producer` |
| proven, unsampled | Rust writes the proposal, pops the setup's frame and resumes at the reset's return `0x0013213d` with EAX -1, ECX 0, EDX the struct, EDI the mode and the setup's XMM0, XMM1 and XMM3 |

The counters are `scene_visibility_setup_*` (see "Byte arms").

| Refusal (`scene_visibility_setup_refused_<why>`) | Case |
|---|---|
| `caller` | another return address, or ESI not the struct |
| `float_state` | MXCSR other than `0x1f80`, flags aside |
| `layout` | more than six frusta, frusta overlapping their destination, more than 512 reset words |
| `nan` | a NaN in the clip plane sum |
| `walk` | a location walk past 4096 nodes |
| `unread`, `dispatch` | memory that does not read or write; no resume entry at `0x0013213d` |

### The flood

Mode 0 is `0x00173130`, whose walk is `0x00172840`. `visibility::flood::flood` is breadth first from the view's start cluster (visibility struct `+8`, the location `0x00132b80` stores). A node is a cluster seen through a window: a convex polygon on the screen, its bounding rectangle, and the set of portals its path has crossed. The root is the start cluster with the whole screen. 

Screen units are tangents, `x · (−1 / z)` of the view-space point (the view looks down −z), so the whole screen is the view's tangent extents (`Lens::window`, the record's `+0xa0`). The arithmetic is the guest's, operation for operation (`Lens`, `clip_near`, `clip`).

For each portal of a node's cluster, in the tag's order:

1. The portal is projected once for the view (`project`, the guest's `0x00173520` and `0x00173890`). The camera's signed distance from its plane picks how it faces. Beyond the straddle distance, a camera behind the plane makes it `Back` and one in front `Front`. Its vertices go to view space as `0x001429d0` does (`(x·m0 + y·m1) + (z·m2 + t)` in single precision; the matrix and translation are `0x000441b0`'s with `0x00141590`, from the normalised up and negated forward, their cross product, and the position; nothing is orthogonalised). The polygon is clipped as `0x0011fc80` clips to depth `0.0078125` (`(0 − z) − 0.0078125 >= 0`; the cut at `t = d0 / (d0 − d1)`), whatever the camera's own near distance. Wholly clipped away, it is culled; one or two corners left make it `Straddle`. The plane distance (`0x00173890`) is summed in the x87's double precision; the straddle compare (at or under counts) takes the double, and the facing takes the sign of the single `fst dword` stores. Within the straddle distance it is `Straddle`: when the camera's foot on the plane is inside the polygon, its window is the whole screen; otherwise it is the projected rectangle widened, as a quad. The foot (`0x00173910`) is the eye plus the normal times the negated single-precision distance, `((z·nz + y·ny) + x·nx) − d`. The foot and the polygon are dropped onto the two axes the image's projection row `2 · axis + (n[axis] > 0)` names (`0x00440b94`, read each frame into `Tuning::rows`; `0x00120850` picks the axis as the normal's largest component). The foot is inside unless some edge has `−1e-4 > (py − ay)·(bx − ax) − (px − ax)·(by − ay)` (`0x0023a220`, tolerance `0x38d1b717`); NaN is inside. A `Back` polygon is reversed. A portal whose nearest corner exceeds the view frustum's `+0x88` distance is culled when its `+0x84` byte is set.
2. It is skipped when culled, when the path has crossed it, or when it is shut (the open-portal bits at `[0x004f93a4]`, which doors clear).
3. A `Back` portal is crossed only from its first cluster and only when not closed from the back (flag `0x2`); a `Front` one only from its second and not closed from the front (flag `0x10`). A `Straddle` portal is crossed either way.
4. Its rectangle must overlap the node's (edges touching count). The portal's polygon is clipped to the node's window by `0x0023a2b0` (`clip`): for each window edge from its previous corner to its own, the unit normal comes from an x87 `fsqrt` (an edge shorter than `1e-4` clips nothing), and `0x0023a430` clips by the half plane to a `1e-4` tolerance, cutting an edge only when it is not nearly parallel to the line. The inside is the edge's left, so windows must wind counter-clockwise: a `Back` portal's polygon is reversed, and the root rectangle's corners go counter-clockwise. Three or more corners left make a node in the cluster across, with the path's crossed set plus this portal.

A cluster is visible when a node reaches it. Each cluster's windows are then merged as `0x00172c70` does: per cluster, ascending, its nodes newest first, each merges into the first later one whose union with it is smaller than the merge factor times their two areas, and that one takes the union.

The regions and windows are then listed as `0x001730a0` and `0x00172ee0` list them (`Walk::add_regions`). The nodes are taken in the order made, and a node that is its cluster's newest gives that cluster its region. Then the cluster's nodes, newest first, each take a window slot unless merged. So `Reached::clusters` is in the order of each cluster's newest node, and an object's cluster ordinal is its region's index.

#### Limits

The table gives the guest's sizes. When a pool is full, Rust drops what the guest drops in the guest's order, and the flood still answers.

`render_bridge::scene_step::gather_limits` sizes the native game view's
portal pools from the final gather lens. Widescreen projection, a wider
field of view and headset margins can bring more portals into view.
`flood::Limits::for_window` rounds the tangent area up to a multiple of
the 4:3, 70° view, from 1 to 16, with at most 512 regions.

| Limit | Size | When it is full |
|---|---|---|
| Projected portals (`0x00173520`) | `0x1400` corners, `0x40` reserved per portal | a portal not yet projected is skipped, and is skipped again each time it is met. A portal culled before its polygon is filled keeps its `0x40`; any other takes its polygon's corners |
| Nodes (`0x00172840`) | 256, the root included | the portal makes no node; the walk goes on |
| Node corners | `0x1400`, `0x40` reserved per new node | with under `0x40` free, the portal makes no node |
| Clipped polygon (`0x0011fc80`, `0x0023a430`) | 64 corners | corners past 64 are dropped from each pass |
| Queue (ring of 256) | 255 | the node is kept but not walked from. It cannot fill: the 255 nodes the pool has room for besides the root are queued after the root is taken |
| Regions (`0x00172ee0`) | 128 | the first cluster past it ends the listing, so later clusters get neither region nor windows |
| Windows (`0x00172ee0`) | 512 | any node met with 512 slots taken ends the listing. A cluster new to the list still gets its region first. A window whose rectangle makes no frustum takes a slot all the same |

At the guest sizes one flood makes at most 256 windows, so only a light's faces, which share the lists, reach 512.

The three values the guest's code reads from its data are read from the running image each frame (`guest::tuning`), never committed: the straddle distance (`0x0045e060`, a double), the widening (`0x0045dfa0`) and the merge factor (`0x0043ff08`).

### The window frusta

`0x00172ee0` builds one frustum per window left after the merge with `0x00163db0`, from the window's rectangle, not its polygon. `visibility::frusta::Frustum::build` does the same from the rectangle in tangent units and the lens as the view matrix (scale one; `Lens::frame`: right, up and back as the view record holds them), out to the distance `k` at view frustum `+0x88`:

- An empty rectangle (max not above min, or NaN) makes no frustum.
- The box is the six floats `[0x004687e0]` points at, grown by the eye and the rectangle's four corners `(x·k, y·k, −k)` taken to the world.
- The side planes are local `(c, 0, −x0)`, `(u, 0, x1)`, `(0, c, −y0)` and `(0, u, y1)`, each normalised by `0x00030bf0` (left as is when its length is under the epsilon `0x0045dbdc`, else scaled by `u / length`); `u` is `[0x0045dbc0]` and `c` `[0x0045dbcc]`.
- The eye plane is local `(0, 0, u)`, or, when the view frustum's byte `+0x6c` is set (`0x000441b0` always sets it), its clip plane `+0x74` negated: the camera's forward and `((f.z·p.z + f.y·p.y) + f.x·p.x) + near`, which `game_sections` passes. The far plane is local `(0, 0, c)` at `k`.
- A local plane goes to the world as `n = (r2·z + r1·y) + r0·x`, `d = ((t.y·n.y + d) + t.z·n.z) + t.x·n.x`.

The object spheres, object types, the view's player unit and the split-screen player count are read through `sim-state` views (`object`, `local_player`, `local_player_count`) over the sim's object and player tables (`GuestRead::with_sim_objects`, `with_sim_players`), one way from sim to render; the same views serve `layout::objects` (kind, definition, sphere, nodes, render-state handle), `nearby_casters`, the lighting root walk and the HUD's player reads. The camera kind test, the render-state cache and the cluster reference lists are still guest words. In mode 0 an object is listed when its sphere reaches a frustum of the cluster it is referenced from (`0x00165010` over `0x00181800`): it is out when wholly past a side of the box, or when `((nz·cz + ny·cy) + nx·cx) − d > r` for a plane. NaN does not reject. `guest::window_inputs` reads the image's values each frame.

### Past the region cap

`main_vis::publish` writes at most 128 regions and 512 windows because the struct the guest reads is laid out for them (`scene_extract::visibility::guest::regions`, `engine::visibility_setup::vis`). `render.stats`' `vr_cull.clusters_dropped` and `windows_dropped` count what that leaves out in a headset game, whose flood reaches up to 512 clusters (`flood::Limits::for_window`). The layout, read from those constants and the consumers named in [native-particles.md](../objects/native-particles.md#the-per-view-update):

| Part | Where | Size | Read by |
|---|---|---|---|
| frusta | `[V]+4..+0xa6c` | up to six frusta of `0x1bc` bytes; the view's window at `+0x94` | `0x00174785` |
| region count, rows | `+0xa6c`, `+0xa6e` | rows `0x1a` bytes, 128 of them, to `+0x176e` | `0x00165010` (from `0x00174776`) |
| sorted region order | `+0x1770` | `0x200` bytes, to `+0x1970` | none left to the native views |
| window count, windows | `+0x1970`, `+0x1974` | `0x108` bytes, 512 of them, to `+0x22974` | `0x00165010`, `0x00181800` |
| cluster bits | `V+0x21c` | 64 bytes: 512 clusters | `0x001742a9`, `0x0017471e` |
| cluster to region | `V+0x1c` | 512 `u8`, `0xff` for none | `0x00174759` |

Every field after the rows is reached by a fixed displacement, and the region index is a byte with `0xff` for none. A larger count therefore needs, in the guest image: (1) a bigger `[V]` allocation, with the allocation site found (not yet read: the size the guest asks for `[V]` is not in the repo's notes); (2) every displacement past `+0xa6e` in `0x00165010`, `0x00181800`, and the flood's writers `0x00172ee0` and `0x001730a0` and `0x0013de30`'s sorted order moved with it, since the windows would no longer sit at `+0x1974`; (3) the region index widened past 255 (`V+0x1c` is `u8`, `0xff` is the sentinel), which also moves `V+0x21c`; (4) the light struct `0x00547fxx` shares the layout, so it grows too. All of that is a patch of retail's consumers, which this port does not rewrite.

Setting a cluster's bit with no region is not safe: `0x00174759` reads `V+0x1c[cluster]` as a row index once the bit is set, and `0xff` would index past the rows. The other route is to rewrite the particle selection `0x00174420` and the light gather's use of the bits in Rust over the full cluster list, which removes the struct from the headset's path; that is a port, not a cap change.

### The outside mode

The location (`engine::visibility_setup::locate`) returns no leaf when the eye is outside every BSP leaf (above the structure's vertical bound, or in solid). `one_frame::game::environment` then sets the outside flag (`[0x004b9ee8]`) and picks the cluster nearest the eye by cluster bounds (`visibility::graph::nearest_cluster`, `+0x54` of each cluster record, distance to the box, lowest index on a tie) for the sky and the fog and for `[0x004b9ee4]`; it never reuses the cluster of an earlier frame, so the same eye draws the same sky whatever the camera did before.

`one_frame::game::visibility_inputs` reads the flag and sets mode 3 (`guest::MODE_OUTSIDE`). `GraphCache::game_sections` then skips the portal flood and takes every cluster of the structure, with its objects and placements unclipped by windows (`Clip::All`); the world draw culls its parts by the view frustum itself (`display_section_parts`). The result depends on the structure alone. `render.scene` reports per view `visibility_start` (null here), `eye_outside`, `visibility_clusters_list` and `structure_cluster_total`.

### The sphere mode

Mode 1 is `0x00132d60`. A start cluster of `0xffff` lists none. A radius (`+0x2a74`) not above `[0x0045dbd8]` lists the start cluster alone. Otherwise `visibility::sphere::sphere_clusters` is the cluster flood `0x0014a5b0` from the start, capacity `0x200`: depth first, through each portal of a cluster to a cluster not yet reached, in the tag's order.

`0x00132d60` makes a region of every cluster the flood returns, with no check against the region list's 128, so `view_clusters` keeps them all. Past 128 the guest's records run into its region index list and windows; Rust does not copy that.

A portal is crossed when the sphere (`+0x2a68`) straddles the portal's plane (its distance under the radius either way), reaches the portal's bounding sphere, and its cross-section on the plane is not wholly outside an edge of the portal's polygon (`0x0023a160`). The polygon is dropped onto the two axes the image's projection rows (`0x00440b94`, read each frame) pick for the normal's largest component. The plane distance and the cross-section radius are taken in double precision, the rest in single, in the guest's order.

An object is listed in mode 1 when `(r + R)² ≥ d²`, `d` from the view's centre to the object's, `R` the view's radius (`0x00132e60`).

The sphere flood `0x00132d60` is the renderer's: the sim shares its region writes and marks with `one_frame`, and a stamp already equal to the next epoch, differing collision BSPs, or a region count beyond the table's capacity is a named refusal.


### Computed visible sets

Mode 2 is `0x001733e0` over `0x0016de20`: the start cluster's row, ascending, at most 128 clusters. For a cluster whose visible set is computed at run time, `visibility::pvs::row` computes it as `0x0016de20` does. The row starts from the cluster's row of the second table.

Each pass walks the clusters the row holds, ascending (`0x00044690`), and each of their portals not yet looked at. A portal with flag `0x4` that is open adds the union of its two clusters' second-table rows, masked by the start cluster's row of the first table. Each portal is looked at once.

A pass that adds nothing ends it. The result is the smallest row closed under that rule, whatever the walk's order.

### Objects

The cluster placement lists at `cluster+0x98` use 16-bit instance indices.
`scene-extract/src/visibility/placements.rs` validates each index against
the structure’s placement count. The 11-bit lighting selector in a render
record has its own encoding and sentinel.

`visibility::objects::object_set` is `0x00132220` with its per-object test `0x00133050`. For each visible cluster in region order, the first reference partition (heads `[0x004de2e0]`, pool `[0x004de2e4]`) and then the second (`[0x004de2d4]`, `[0x004de2d8]`) are walked. Under view flag `0x400` the first keeps only objects of type 7 (body `+0xaa`).

| Rule | Detail |
|---|---|
| Once | an object is listed once, by its datum index. A rejected object can be listed through a later cluster |
| Clip | the mode's clip admits its sphere (body `+0x30`, `+0x3c` for the main view; `+0x50`, `+0x5c` for a view of another kind): the window frusta in mode 0, the view's sphere in mode 1, always in mode 2, and always under view flag `0x80` |
| Sky | the sky cluster's objects (`0x004b9ee9`, `0x004686c4`, `0x004b9eec` and the structure's table at `+0xb0`) are added unclipped |
| No objects | view flag `0x40` lists none |
| Player unit | the view's player unit is appended when it is not listed, as `0x0003f33c` does |
| Full list | the list holds one fewer than its capacity. An admitted object past that is dropped, not stamped, and the walk goes on, so the set is the first that fit in the walk's order |

`0x004b9ed8` holds the view's local user index, not a unit. `0x0002b990` maps it to a unit when the user has a player (`[0x004e8c20] + 0xc + 4 · user`) and `0x00155760` answers 0 for the user's camera: kind `0x0023c110` (the first-person camera, `+0xc` of the user's `0x140`-byte record at `0x004e8c44`) with `+0x4` equal to the image's `0.0`. The unit is the player's `+0x2c` (players at `[[0x004e8c24] + 0x44]`, `0x21c` bytes each). Any other case appends nothing (`guest::view_player_unit`). `guest::object_world` reads the references and spheres into Rust-owned maps first.

#### The guest's list rows

`visibility::object_rows::object_rows` is the same walk as the guest's, over what `native_scene_lists/object_rows.rs` reads of it, and gives the rows the guest's object list holds besides the handles. Its object list, clip masks, stamps and the main view's light list are the writes of the `0x001320f0` replacement.

| Rule | Detail |
|---|---|
| Row | handle, flags and mask; the extra column is 0 |
| Flags | `0x200` the sky pass listed it, `0x400` its cluster shows the sky, `0x800` wholly inside the clip, `0x1000` first side (rejected, no prior list, or in the prior list under view flag 1), `0x2000` second side (first side, and the main view or a body `+6` bit 0 of 0), `0x4000` and `0x8000` the sides of the clip plane (view flag `0x200`) it reaches |
| Inside | the clip answers 2 (`Clip::classify`), or the main view's portal clip answers 1 and the radius is within `0x0045dbf4` |
| Mask | a partly clipped object whose body `+7` has `0x80` takes the next clip mask (`+0xa5e` counts them, the words from `+0xa60`, 16 bytes each) with its cluster's ordinal bit; a listing through another cluster adds its bit. Mask 0 when all 512 are used |
| Full list | the list holds one fewer than its capacity, but a mask is allocated all the same |
| Declines | a slot stamped with the epoch, a slot under two salts, an unmapped body, and the sky pass's ordinal for a mask |
| Stamps | the object visit marks: the epoch is the generation `[0x4de2fc]`, a slot's stamp its mark in the installed array (`sim_objects::marks::current()`, retail's `0x4de300 + 4 · slot`). A slot past the array reads as unstamped and refuses the write (`Layout`); see [object-update.md](../../sim-objects/object-update.md), "Visit marks" |
| Lights | `lights::gather::gather` over a world whose `stamped` holds the lights whose `+0xc` is the epoch; each listed light is stamped |

### The light views

The light frame (`0x00031c80`) runs the gather `0x001320f0` with EAX 1 for each drawn light, so one struct, `0x0054aa68`, holds the light being drawn. `0x00132b80` fills it with kind 1, the flags `(definition flags >> 12) & 0x400`, the frusta `0x000c1d90` builds (six cube faces for a volume of kind 0, else one projective frustum), the light's cluster (or the one its centre is in), its centre and its radius. A light never takes mode 2: no frusta, or a radius under `[0x0045dbd4]`, is mode 1; otherwise mode 0.

`engine::light_frusta::build` ports `0x000c1d90`: the count and each frustum's 0x108-byte window, basis, lens and points. Step 10 of the light frame (`light_gather::frame`) writes them through the byte arm described under "The shadow arms".

In mode 0, `visibility::light_frusta` derives the six cube lenses or the projected lens from the pose and volume passed to the light's draw. Each lens floods from the light's cluster. The faces share one region list and one window list, each face adding to them in turn (see "Limits"), and a sphere can reach any window for its cluster. A projected light with an unusable tangent rectangle declines.

The source-window intersection at `0x00132900` writes overlap records at visibility struct `+0x2a98`; Rust does not port it.

`visibility::light::compute` takes mode 1: the sphere mode's clusters, the objects whose second sphere reaches the light's, no sky cluster and no player unit. Under flag `0x400` step 13 (`0x00031c20`) appends the owner's first ancestor of type 0, or with no parent, when the list has room, and so does the Rust set.

### First-person lights

The loop at `0x000404b0` replays each nonempty slot in order. It has no BSP traversal of its own.

At the dynamic passes' constants call (`0x000311c8` return site), the source record tail includes the attachments that the item walk processes. Rust assigns one slot per dynamic light in order, copies each bit-10 record, and stops copying when the slot fills. Lights past the slot cap contribute records to the last slot.

At first-person entry, `first_person::slots` compares the number of slots, light handles and complete record sequences with the guest table. The Vibey light choice uses the Rust handles when equal and the guest handles otherwise. The replay and its mode filter are described in [native-light-gather.md](../lighting/native-light-gather.md#the-first-person-lights-e-0x000404b0-0x000402b0-0x0003fd70).

### The differential

`parity::compare` walks two ascending sets and counts what only one side has, clusters before objects, naming the first. `guest::window_frusta` reads the guest's region windows in mode 0 (per region, the `0x108`-byte windows `first..first + count` from `[vis] + 0x1974`, as `0x00165010` reads them), and `frusta::compare` compares the box and six planes bit for bit, as a multiset per cluster, since the merge's order is not the regions'. The one frame has no guest gather to read, so the main view does not run either; they are the differential's tools for a captured guest struct.

`crates/engine/scene-extract/tests/visibility_differential.rs` is the oracle over the disc (`cargo xtask test -p scene-extract --disc -E 'test(the_rust_flood_equals)'`; `H2_VIS_MAPS`, `H2_VIS_CAMERAS`, `H2_VIS_SEED` narrow it; the report is `/tmp/h2-vis-report.txt`). For each structure BSP of each map it maps the tag at its own address in the XBE's RAM, runs the game's start-up rectangle init `0x00376f00`, and for random cameras (either side of and near portal planes, looking at portals or anywhere, wide and square views, axis-aligned and tilted ups) runs the lifted view projection `0x0002fd90` and gather `0x0003f2c0` (view frustum `0x000441b0`, `0x001320f0`, `0x00132b80`, `0x001348e0`, mode 0's `0x00173130`) on the IR interpreter under the game's control words.

It compares the start-cluster walk (`0x0014a280`), the region list in order, and every window's box and six planes by bit. The producers are not pruned from the lifted image.

Per camera it also places 3 to 10 objects (headers, bodies, and cluster references in either partition). Spheres straddle a portal's plane and are referenced from one or both of its clusters, sit ahead of the camera in the start cluster and a neighbour, or sit at a portal, with radii from 0.05 to 8 and a second sphere offset from the first. The guest's object list (`[vis + 0x14]`, count `+4`, handles `+0xc`) is compared with `object_set`'s handles.

A second set of cameras tests the straddle foot: the camera's foot on a portal's plane is inside the polygon, on and just either side of an edge (0, ±1e-5, ±1e-3, ±0.3), beside a vertex, and at distances from 0 to 1.5 times the straddle distance (0.015625 on the disc).

A third of the cameras run again in mode 1 or 2. The gather's arguments are changed as it is entered: mode 1 has no frusta and a view sphere (radius 0 to 300, its centre up to 6 units from the camera; shrunk until the Rust flood holds under 100 clusters, since the guest's region rows overrun its index list past 123); mode 2 has the view flag `0x80`. The guest's cluster list and object list are compared with Rust's; the guest's own mode is checked.

A fourth set, on 06a_sentinelwalls only, puts cameras around two scenery objects the game's view did not list from their cluster (cluster 20 of that structure) and references them from it.

Counts, 30 random and 30 foot cameras per structure over the disc's structures: 4290 cameras in mode 0 (lists, frusta and object lists bit-equal; 7099 objects listed by the guest), 715 in mode 1 and 715 in mode 2 (cluster lists in the guest's order and object lists equal). Of 30 cameras around the lost objects, the guest's gather reaches their cluster from 20 and lists them from those 20; Rust does the same.

The visible-set mode reads the start cluster argument as passed (`0x001733e0`'s EAX), where the flood and the sphere mode read the cluster the setup stores at `+8`. They differ only when the argument is -1 and the setup locates a cluster from the centre: mode 2 then lists nothing.

### The shadow arms

`engine::shadow_arm::ByteArm` proves a producer of guest bytes over a `Proposal` of named fields.

| Arm state | Sampled frame (`FRAME % 64 == 0`) | Other frames |
|---|---|---|
| learning | compute and compare; the guest answers | the guest answers; nothing is computed |
| proven (16 clean samples) | compute and compare; Rust answers when equal | Rust answers, uncompared |
| fallen (any difference) | compute and compare, counted; the guest answers | the guest answers |

A difference falls the arm back for the rest of the map. A map load (`scene_step::map_changed`) or snapshot restore (`scene_step::forget`) sets every arm to learning; the counts stay. With `impl.render.native.visibility=off` an arm compares its samples and never answers.

A sample compares each byte with the guest's at the guest's return, and each differing field counts by name. The counters are `<prefix>_matched`, `_differ`, `_answered`, `_guest`, `_declined`, `_proven`, `_fallen`, `_refused_<why>` and `_differ_<field>`, with the prefixes `scene_light_frusta` and `scene_visibility_setup` (compared at the producer's entry).

## Interfaces

- Called from `render_bridge::scene_step::game_record` at each game view of the one frame (`render_bridge::one_frame`).
- Reads, all through `GuestRead`: the visibility struct `0x00547f88` for the sphere (`+0x2a68`, `+0x2a74`), `[0x004c0b80]` (the active struct), the structure tag and its collision BSP, the open-portal bits, the object and reference datum arrays, the sky globals, the view's local user, the local player map, the users' camera kinds, the players' units, the observer cameras, and the image's values named above.
- `render.scene` reports it ([agent-api.md](../../../extensions/agent/agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes)): per game view `visibility_source` and `visibility_objects`, the top level `first_person_visibility_first_mismatch`, and the `scene_first_person_visibility_*`, `scene_light_frusta_*` and `scene_visibility_setup_*` counters.

## Rules and limits

- **Membership and draw order.** The scene's Rust membership sets are ascending, and a consumer that needs the guest's order reads it from a `guest` view.
- **A decline is a panic.** A view whose record or computation refuses stops the frame, named, so the gap is fixed rather than answered by the guest.
- **A full list is not a decline.** Each pool and list drops what the guest drops (see "Limits" and "Objects").
- **Not ported.** The overlap records for light windows against source-view windows (`0x00132900`, a merge over both region lists calling `0x00132780` and `0x001648d0`); cinematic and override cameras, which refuse.

| Decline | Cases |
|---|---|
| `unread` | memory that does not read |
| `layout` | counts, links or indices past the guest's arrays (more than 512 clusters or portals, more than 64 corners a portal, a short second table, projection rows past 2) |
| `mode` | an unknown mode |
| `camera` | a camera that makes no lens |

## Evidence

- The flood, the projection, the facing test, the merge, the mode 2 copy, the computed row, the window frusta, the sphere mode, the view setup and the camera and lens builders: **Code**, read in the disassembly (`h2 disasm`) at the addresses above.
- The open-portal bits are indexed by portal: **Code** (`0x00172927`).
- What each full pool and list drops: **Code** (`0x00172840` at `0x001729d9` and `0x00172af2`, `0x00173520` at `0x0017355a` and `0x00173638`, `0x0011fc80`, `0x0023a430`, `0x00173130` ignoring the walk's answer at `0x001732c6`, `0x001730a0`, `0x00172ee0` at `0x00172f10` and `0x00172fad`, `0x00132d60` at `0x00132dc1`). **Test**: the flood's limit tests, `sphere`'s 201-room corridor and `objects`' full list.
- `0x004b9ed8` holding the view's local user index, and the unit `0x0002b990` appends: **Code** (`0x0002ba10`, `0x0002bc6b`, `0x0002b990`, `0x00155760`).
- `0x0002fb70` has one caller (`0x0002fd99`): **Code**, a scan of `.text` for calls and jumps to it.
- `0x0002fb70`'s buffer and registers equal the lifted original's over seeded cameras, extents, override and display states: **Test** (`view_projection_differential`, needs the XBE).
- Every behaviour above on invented fixtures: **Test** (`visibility::tests`, and the `flood`, `frusta`, `sphere`, `pvs`, `objects`, `view`, `light`, `parity` and `graph` tests).
- The setup, the store and the reset, their mode, location and refusals, on invented fixtures: **Test** (`engine::visibility_setup::tests`, `native_scene_lists::visibility_setup::tests`). The argument layout and the producers' return addresses and frame offsets: **Code** (`0x00132b80`, `0x001320f0`, `0x001348e0`, `0x0011bed0`, `0x0014a280`).
- `engine::view_records` and `engine::light_frusta` write what the lifted `0x002234e0` (to the `render_views` call) and `0x000c1d90` write, over seeded states: **Test** (`view_records_differential`, `light_frusta_differential`, need the XBE).
- The cluster list and the window frusta of mode 0 equal the lifted gather's, bit for bit, over every disc structure: **Test** (`scene-extract/tests/visibility_differential.rs`, needs the XBE and the disc).
- The sets walked from the record, not the guest's struct: **Test** (`visibility::tests::the_rust_cluster_set_from_the_view_record_equals_the_guests`).

## Not verified

- That modes 1 and 2, the placements and the object lists equal the guest's on real scenes: the differential places no objects and runs mode 0 only. Straddling portals (camera within the straddle distance of a portal plane, `0x00173910`'s foot test) are drawn by the random cameras too rarely to count as covered.
- That the render camera and projection at layer 3 are the lens the gather used: the display copy can change the projection after the gather (occlusion-culling.md).
- Which maps use modes 1 and 2, how often a start cluster's set is computed, how many lights take mode 0, and whether any view has more than one frustum.

## Related

- [retire-d3d.md](../../../graphics/retire-d3d.md): slice R4 and the "Visibility" and "Views and cameras" rows.
- [occlusion-culling.md](../../engine/occlusion-culling.md): the gather's call tree, the object fields and the camera.
- [render-loop.md](../../engine/render-loop.md): `render_game_views` and the view records.
- [native-light-gather.md](../lighting/native-light-gather.md): the light frame whose step 11 fills the light's struct.
- [native-renderer.md](../native-renderer.md#scene-list-builders): the Rust scene lists that consume the guest's regions.
- [framescene.md](../../frame-scene/frame-scene.md): the scene and its `cluster_gathers`.
- [collision-queries.md](../../sim-collision/collision-queries.md): the sphere flood (entry G) and the location (entry B) over the same structure, for the sim.
