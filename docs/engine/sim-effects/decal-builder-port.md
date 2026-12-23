# Decal builder port

Status: Reference. The builder is redesigned over a Rust decal store as slice W5 of [wide-geometry.md](../wide-geometry.md), "Decals"; this page is the reference for the island's behaviour, and its lanes A to E and its "no global becomes a Rust-owned store" decision are not the plan. Of that design, the store (`sim_effects::decals`), the builder's setup, shared types, frame, gather, clip and emit (`sim_effects::decal_build`), the shade (`engine::sim_lightmap::decal`), the draw's store source (`scene_extract::decals`), and the entry and its hooks (`sim_bridge::sim_decal_build`) are built: the game runs the Rust builder over the store at `0x17ee20` and draws from the store ([The entry and its hooks](#the-entry-and-its-hooks)). On a wide map the builder reads the installed wide BSP ([wide-geometry.md](../wide-geometry.md), "Decals"), the lifecycle makes no guest call (`0x17d350` walks entry A in Rust, `0x17d440` runs `0x23aa70` in Rust), and the texture cache `0x12ccf0`, `0x12ce00` are the guest calls left. The entry's differential against the lifted island, the leaves' checks against their lifted bodies and the wide tests are written and have not run.
Code: `crates/engine/sim-effects/src/decals/` (the store, its lifecycle `0x17d190..0x17d860`, `record_new`, `keep_trim`, `record_clone`, `spread_clusters`), `crates/engine/sim-effects/src/decal_build/` (`DecalWorld`, `DecalRng`, `Fpu`, `Frame`, the work list, `setup.rs`: `0x17ef10`, `sprite_rect`, `basis_from_plane`, `VECTOR_PERPENDICULAR`; `frame.rs`: `frame_build`, `plane_point`, `surface_plane_reach`, the leaves `0x120850`, `0x11cf50`, `0x14a300`; `clip.rs`: `clip_surface`, `clip_polygon`, `0x11e5e0`, the kind table; `gather.rs`: `gather`, the bend; `emit.rs`: `0x180d80`, `pack_vertex_word` `0x180c60`, the absorbed normalise `0x30bf0` and colour leaves `0x131c20`, `0x1318d0`, `0x131a00`, `0x131ed0`), `crates/engine/engine/src/sim_lightmap/decal.rs` (`0x0d47d0`), `lightmap_sample` in `crates/engine/engine/src/sim_lightmap/sample.rs` (`0x0d16d0`), the store source in `crates/engine/scene-extract/src/decals.rs`, the entry and its hooks in `crates/engine/sim-bridge/src/sim_decal_build/` (`mod.rs` the points and sync hooks, `arena.rs` the gather and write-back, `world.rs` `DecalWorld`, `DecalShade` and `Allocator` over guest memory, `entry.rs` the async entries with `place_clusters` and `scenario_clusters`, `init.rs` init `0x17d220`), entry A's Rust call `leaf_at` in `crates/engine/sim-collision-bridge/src/bsp/point.rs`, the installed source in `crates/engine/render-bridge/src/native_decals.rs`. Tests: `crates/engine/sim-effects/src/decals/tests.rs`, `crates/engine/sim-effects/src/decal_build/tests.rs`, `crates/engine/sim-effects/src/decal_build/geometry_tests.rs`, `crates/engine/sim-effects/src/decal_build/emit/tests.rs`, the tests in `sim_lightmap/decal.rs` and `scene-extract/src/decals.rs` (`the_store_draws_what_the_guest_draws`), `X87::acos` in `crates/engine/sim-core/src/det/guest87/tests.rs`, `crates/engine/sim-bridge/src/sim_decal_build/tests.rs` (the hooks on a fake guest, a whole call, the wide world, seed, flood and cluster placement against their guest-BSP runs, the leaves against their lifted bodies, the entry against the lifted island; the last two need `H2_XBE`).
Switch: none.

The decal builder is the single-entry island under `0x17ee20`: 18 lifted functions, about 16 KB, called only by `DECAL_CREATE` (`0x17e670`), from four sites. Given a `deca` tag and a hit on a collision BSP surface, it projects the decal's sprite quad onto that surface and its neighbours, clips it to each surface's edges, and writes the result as quads into the decal vertex pool with one record per cluster the decal touches. It then follows the tag's `next_decal` chain. The port replaces the island whole under the method of [translated-tier.md](../../apps/cli/translated-tier.md); the one rule is bar E, the same bits as the lifted code for every guest-visible write.

Evidence labels are those of [docs-style.md](../../meta/docs-style.md). Every address is a research point read from the island's brief (`h2 graph brief --island 0x17ee20`), label **E** unless a row says otherwise. The review that settled the open points read `h2 disasm` of the image for the code outside the island (`DECAL_CREATE`, its callers, the callouts, the CRT).

## How it works

```mermaid
flowchart LR
  T[tick: EFFECT_UPDATE, EFFECT_PART_CREATE 0x17a8a0] --> C[DECAL_CREATE 0x17e670]
  V[cluster activation callback 0x17d5e0, 0x23aad0: scenario decals] --> C
  C --> A[add_chain 0x17ee20]
  A --> S[setup 0x17ef10: overlap gate, basis, sprite, frame]
  S --> G[gather 0x17fd20: flood surfaces, clip each, wrap corners]
  G --> E[emit 0x180d80: allocate, record, shade, pack, spread]
  E -- next_decal --> A
  E --> P[(decal records, vertex pool: guest arena)]
  P --> X[scene_extract::decals, per view]
```

### The 18 functions

Names are ours. "Rust name" is the function in `sim_effects::decal_build`; `surface_shade` lives in `engine::sim_lightmap::decal`, `lightmap_sample` beside the sampler in `engine::sim_lightmap::sample`.

| Address | Bytes | Rust name | What it does | Evidence |
|---|---:|---|---|---|
| `0x17ee20` | 240 | `add_chain` | Entry. Zeroes its 28-byte draw cache once, then loops while emit returns a tag: zero the `0x110`-byte frame, setup, gather, emit. `al` is 1 if any link left a soup count above 0 | `ecx` tag, `ebx` placement (`+0x20` cluster word), `ret 0x1c`; `and esp,-8`, frame `0x5938`; loop at `0x17ee65..0x17eefe` |
| `0x17ef10` | 3591 | `setup` | Overlap gate, tangent basis from the caller's direction, sprite and radius draws, bitmap residency, then `frame_build`. `al` 0 refuses the link | `deca +6`, `+0x14`, `+0x18`, `+0x38`, `+0x8c`, flags bits 8 and `0x20`; history at `[0x4ea94c]+0x380c`; `ret 0x24` |
| `0x17d9a0` | 983 | `frame_build` | Copies the 4x3 basis and the four sprite extents into the frame, derives the projection plane, its dominant axis and sign, the four corners in 2D, two edge vectors and the inverse determinant | frame `+0x34..+0x88`; axis table `0x440b94` |
| `0x142390` | 350 | `basis_from_plane` | Builds a 4x3 matrix from a plane: a normalised perpendicular, its cross with the normal, the normal, and `normal * d` | calls `VECTOR_PERPENDICULAR` |
| `0x17cb00` | 337 | `sprite_rect` | Looks up a sprite of the tag's bitmap (`deca +0x8c`, sequence, sprite) and returns its texture rectangle and the four extents scaled by radius over `maximum_sprite_extent` | `bitm +0x3c/+0x40` sequences, `+0x34/+0x38` sprites, `+0x44/+0x48` images; `deca +0xa4` |
| `0x17fd20` | 3622 | `gather` | Clips the seed surface (`placement +0x50`), then every surface queued by a clip. For a kind whose table byte `0x444a44` is set, groups the surfaces that failed the angle test by plane, bends the frame round the shared edge (`acos` of a clamped dot, then `fsin` and `fcos` of the angle times a sign of 1.0 or -1.0 from `(G x F) . hinge`) and clips those too | `and esp,-8`, frame `0x21dc`: work lists of `0x400` surfaces; kind table `0x444a38`, 16 bytes a kind; `acos` at `0x180010`, `0x1804b6`; `fsin`, `fcos` at `0x1804f1`, `0x18050b` |
| `0x17dd80` | 1793 | `clip_surface` | Tests one surface's plane against the frame (angle, distance), clips the decal quad by each surface edge's half-plane, lifts the polygon back to 3D with a small offset along the normal, and queues edge neighbours a sphere test reaches | `COLLISION_PLANE_FETCH`, `COLLISION_GEOMETRY_TEST`, the angle `0x11cf50`; scratch `0x55ec10` at `0x17deae`; soup counts at `+0x5000`, `+0x5802` |
| `0x23a6f0` | 887 | `clip_polygon` | Clips a 2D polygon of up to 12 points by one half-plane; returns the new count and two flags (any inside, any outside) | caller passes capacity `0xc`; `and esp,-8`, frame `0x1014` |
| `0x17d900` | 151 | `surface_plane_reach` | Least absolute distance from a surface's vertices to a plane, walking the surface's edge ring | BSP `+0x2c` surfaces, `+0x34` edges, `+0x3c` vertices |
| `0x120790` | 128 | `plane_point` | Rebuilds a 3D point from two in-plane coordinates, the plane and its dominant axis | axis table `0x440b94` |
| `0x180d80` | 2683 | `emit` | Lifts the quads `1/256` along the mean normal when the covered normals spread at most 0.5 an axis, counts quads (`(n-1)/2` per polygon), allocates 64 bytes a quad, makes the root record, takes the shade for layers 0 and 1, packs each vertex, fills the record (`+0x2c` is its own tag datum), fans polygons into quads `(v0, vj, vj+1, vj+2)`, transforms them by the object matrix if there is one, sets the draw cache byte to the tag's flag bit 0, spreads to clusters by the greatest squared distance from the placement. Returns `deca +0xc`, the next tag | record `+0xc..+0x2c`; allocator `[0x509448]`; frame `0x4040`; lift `0x180dd4..0x180ee0`; cache byte `0x181792` |
| `0x180c60` | 274 | `pack_vertex_word` | Clamps (u, v, shade) to -1..1 and floors them into 11:11:10 signed lanes, u lowest (`NORMPACKED3`); emit's u and v are already 0..1 | scales `[0x45de2c]`, `[0x45de28]` |
| `0x0d47d0` | 84 | `surface_shade` | Lightmap colour under a point: a default colour, then the surface found by `0x14ac60` and sampled by `lightmap_sample`. AL is 0 on every path, so emit never reads the colour and its shade is 1 | default at `[0x4686d4]+4`; `xor al,al` at `0x0d481b` |
| `0x0d16d0` | 370 | `lightmap_sample` | Samples the lightmap page under a structure hit (page and palette, lightmap UV, the texel over the default `[0x468714]`) and clamps each channel to 0..1; AL 0 for an object hit, a block not resident or a page that does not read | `[0x4e0344]+0x84`, tables `+0x2c`, `+0x4c` |
| `0x17cfa0` | 349 | `record_new` | `datum_new`, sets allocation, root and chain links, the allocation's owner word, the keep flag (a draw, or forced), trims when over 256 kept, links the bucket | `[0x4c8798 + 4*allocation]`; counts `[0x4ea94c]+0x3804`, `+0x3808` |
| `0x17ce60` | 317 | `keep_trim` | While more than 128 roots are kept, draws and clears the keep flag down a root's chain; gives up after 100 passes | flag byte `+2` bit 0; RNG `[0x4e7408]+4` |
| `0x17d100` | 136 | `record_clone` | Copies a record into a new datum for another cluster, keeps the new salt, sets root `+0x38`, links its bucket | `rep movsd` of 16 dwords |
| `0x180b60` | 243 | `spread_clusters` | Floods clusters within the decal's reach (at most `0x200`) and chains a clone per cluster other than its own through `+0x3c` | `COLLISION_CLUSTER_FLOOD`; `[0x4e7414]`, `[0x4e7411]` |

`DECAL_VERTEX_SPACE` (`0x439d0`) is the island's 19th member and is already Rust (`render_bridge::decal_pool`).

### Inputs and working data

| Thing | Where | Shape |
|---|---|---|
| Entry arguments | `ecx` tag datum, `ebx` placement; seven stack words, below | `ret 0x1c` |
| Placement | guest, `DECAL_CREATE`'s frame | `+8` position, `+0x20` cluster (`0xffff` refuses), `+0x28` normal, `+0x50` seed surface |
| Draw cache | `add_chain`'s stack, 28 bytes, zeroed once a call | byte 0 "drawn", then radius, colour, lifetime, decay fractions, angle, sprite. A chain's later links reuse the first link's draws |
| Frame | `add_chain`'s stack, `0x110` bytes | basis, plane, corners, sprite rectangle, tag pointers |
| Polygon soup | `add_chain`'s stack, `0x5804` bytes | up to `0x400` vertices of 20 bytes (position, u, v), polygon vertex counts at `+0x5002`, counts at `+0x5000`, `+0x5802` |
| Clip scratch | static, `0x55ec10`, two buffers of `0x60` bytes | the ping-pong buffers of `clip_surface`, chosen by the pass counter's low bit |

The seven stack words, read at the four call sites of `DECAL_CREATE` and from their use in `setup` and `emit`:

| Stack | What | Sites pass | Used |
|---:|---|---|---|
| 0 | collision BSP | `[0x4e0340]` (structure), or an instance definition's `+0x70` | `gather` |
| 1 | matrix or null: a scale f32, then a 4x3 matrix | 0 for the structure, the instance's matrix otherwise | `setup` moves the position by it; `emit` transforms the quads |
| 2 | pointer to a direction, a vec3 | the caller's normalised direction | `setup`, the tangent basis (`[esp+0x7c]`) |
| 3 | a radius scale, f32; 0 is none | 1.0 for a scenario decal, else `DECAL_CREATE`'s own argument | `setup` `0x17fa94` |
| 4 | a flag byte | 1 for a scenario decal; 0 at sites 3 and 4 | `setup` skips the bitmap residency test when set (`0x17fc34`); `emit` |
| 5 | a forced sprite word; `0xffff` draws one | `0xffff` for a scenario decal | `setup` `0x17fa1d` |
| 6 | skip the overlap gate when not 0 | 0 for a scenario decal and at sites 3 and 4 | `setup` `0x17f03d`; the slot is then the gate's hit count |

`DECAL_CREATE` stays lifted and does three things around the call that the port relies on. With its own flag argument set (the scenario route) it seeds the stream word `[0x4e7408]+4` from the position (`x ^ y ^ z ^ 0xdeadc0de`) before the call and puts the old seed back after, so those draws never move the shared stream. It writes the site's number, 0 to 3, to `0x46dd4c` at every site. It writes the hit position to `0x510c80..0x510c88` at sites 1 and 2 only, so at sites 3 and 4 the island reads the last decal's value.

**The placement on each route** (E, `h2 disasm 0x17e670`; the callers by a scan of the image for `call rel32` to `0x17e670`). `DECAL_CREATE` is called from the effect part arm (`0x17ab0b`, `ECX` `[0x510c78]`, the record the effect was made with, `[edi+0x5c]` stored at `0x1761a9`) and the scenario decals (`0x23abfc`, `ECX` 0). With no record, or one of type 4, it runs J (`0x1697c0`) into its frame at `+0x6c` and uses that.

| Site | Hit type | BSP (stack 0) | Placement (`EBX`) | J's own record? |
|---|---|---|---|---|
| 0 `0x17e81a` | 1, structure | `[0x4e0340]` | the caller's record, or J's at `+0x6c` | the effect part's: a record the effect was made with, which its maker may have copied; the scenario's: yes |
| 1 `0x17e909` | 3, instance | the definition's, `+0x70` | `+0x6c`: a copy of the caller's record (`0x17ed70`), position and plane moved into the definition's space (`0x142700`, `0x1428b0`) | no |
| 2 `0x17eb52` | 3, a nearby instance (`0x17e490`) | the definition's | J's record at `+0xc8`, moved into the definition's space | yes, moved |
| 3 `0x17ed24` | 1, six axis probes | `[0x4e0340]` | J's record at `+0x124` | yes |

On a wide map the seed is the `WideHit` J kept at the placement's address in the tick when it is on the BSP the call names; on the other routes the placement still holds the hit's position and plane, and the seed is the surface a segment `1/64` either side of the position along the plane's normal meets on that BSP (`world::Wide::probe`). A placement under which no surface lies builds no decal and logs a gap once.

## The entry and its hooks

`sim_bridge::sim_decal_build` installs one row of `typed_entries::ALL`. Every entry replaces the guest; none falls back to the lifted body.

| Entry | Kind | Rust |
|---|---|---|
| `0x17ee20` `add_chain` | async | per link: `setup`, `frame_build_own`, gather, emit; AL 1 when a link's gather left a polygon |
| `0x17d220` init | async | the record array (`sim_objects::pool_setup::make`: `0x100cc` bytes from `[[0x510c2c]]`, `0x16b5f0` at `0x400` records, the contiguous flag), the group block (`0x3c2c` arena bytes and their size checksum, `guest_layout::game_state::allocate_record`, the size word kept in the scratch slot below the entry's `ESP`; the record array calls the guest allocator only when `[[0x510c2c]]`'s slot 0 is not the game-state one), then `0x43890` (`init.rs`) |
| `0x17d690` update | async | `Decals::update`; the stamp step and the releases write the pool inside the step |
| `0x17d520` flush | async | `Decals::flush` |
| `0x17d710` cluster release | async | `Decals::release_permanent` |
| `0x17d330` map end | async | `Decals::dispose_map`: the flags dropped, every allocation released in the pool's index order, the array invalid |
| `0x17d350` place | async | entry A in Rust per unclustered record (`sim_collision_bridge::bsp::leaf_at`; on a wide map the installed wide BSP walks), the leaf's cluster word from the structure's leaf table, then `Decals::place_unclustered` |
| `0x17d440` unplace | async | `0x23aa70` in Rust (`scenario_clusters`: the structure's clusters whose `+0x7c` word is set and `+0x7e` count above zero, when `+0xf4` is set), `Decals::release_permanent` for each as `0x17d710` would, then `Decals::unplace_all`, in one step |
| `0x17d190`, `0x17d2e0`, `0x17d5f0`, `0x17d810` | sync | `rebuild_owners`, `reset`, `drop_flags`, `delete_chain` |
| `0x43820` owner callback | sync | `Decals::allocation_released`; an owner already cleared changes nothing |
| `0x43850` eviction test | sync | retail's read of the owner's flags, ECX and EDX as retail leaves them |

**The arena is the saved form.** Each step gathers a `Decals` from the record array `[0x4ea950]`, the group block `[0x4ea94c]`, the owner table `0x4c8798` and, when it writes vertices, the pool `[[0x509444]+4] | 0x80000000` (`arena.rs`). After the step it writes back only what changed: header words, 4-byte runs of records, the live bitmap bit on a liveness change, the debug fill on a freed slot when the array asks for it, the groups, the owners, 16-byte runs of vertices. Checkpoint save and revert, the full restore, snapshots and the arena hash carry the store with no hook of their own. The draw reads a copy of the last step's store (`lend`); `CACHE_TAGS_LOAD`, `GAME_STATE_REVERT`, `GAME_STATE_FINISH_CALLBACKS`, a snapshot load and a lifecycle step that skips the vertices drop it until the next step.

**Guest calls around the Rust.** The builder's traits are synchronous, so a guest call cannot sit inside them. The entry makes each one that may reach guest code before or after the Rust step, at retail's stack depth below `A = (entry_esp - 4) & !7`; the pool's calls are Rust ([page-pool.md](page-pool.md)):

| Trait call | Retail | Here | Depth below `A` |
|---|---|---|---|
| `image_resident` | `0x12ccf0`, `0x12ce00` inside setup | answered yes and noted; the entry checks the image's stamp after setup and calls the two, refusing as retail does | `0x59d8` |
| `allocate` | `0x13d370` inside emit | `page_pool::allocate` before emit, for the bytes emit will ask (counted by emit's own early refusals), the store's two callbacks in Rust; a mismatch logs a gap and drops the decal, and an allocation emit did not take is released through the store | `0x99ac` |
| `release` | `0x13d830` | the store's half of the callback (`Decals::release`), then `page_pool::unlink`, inside the step | none |
| `next_stamp` | `0x43990` | `page_pool::next_stamp`, the renumber `0x13d230` at the ceiling | none |
| `flood_clusters` | `0x14a5b0` from the spread | the collision kernel's Rust body (`clusters::spatial::dispatch`) on a frame written as the spread writes it: epoch, return `0x180bbd`, five arguments, the active byte; on a wide map the portal planes come from the wide BSP the structure names (`PlaneSource::Wide`). A decline logs a gap and drops the decal | `0x9dd8` |
| `shade` | `0x0d47d0` | `surface_shade` with `Under::Retail { esp, placement }`; on a wide map the twin's leaf runs are empty, so it answers the default colour. AL is 0 on every path, so no decal byte depends on it | `0x99b4` |

The vertex pool at `[0x509448]` is a page pool ([page-pool.md](page-pool.md)): its record and blocks stay guest words, and `GuestPool` and the page pool's entries write them as retail does. The arena's gather refuses a pool whose units or shift are not `DecalLimits::RETAIL`'s. Init `0x17d220` is a typed entry (`init.rs`) that makes the array and the group block and calls `0x43890`, which makes the pool (`render_bridge::front_end`). Dispose `0x17d2a0` is `engine::native_cache_flush`'s register-level body (`TARGET_HOLD_RELEASE`): the stream released, `[0x4ea950]` cleared, the pool's record freed through its heap.

Departures from retail's guest-visible state: the MXCSR and x87 sticky flags the Rust arithmetic raises are not written back; dead stack differs (`0x13d370`'s frame, the flood's first argument carries the cluster with a zero high half where retail leaves the radius's, the shade's colour slot in emit's frame).

## State and ownership

The brief lists 19 globals the island touches that code outside it writes. The island itself writes three of them directly and four more through their pointers.

| Global | What | Island | Owner after the port | Kind |
|---|---|---|---|---|
| `0x4ea950` | decal datum array header | writes records through it | guest arena, written by `DecalSink` | guest |
| `0x4ea94c` | bucket table, overlap history (24 entries of `0x2c` at `+0x380c`: tag, position, radius, `0x510c80` vec3 at `+0x14`, site at `+0x20`, expiry at `+0x24`, stamp at `+0x28`), kept counts | writes history and counts; reads the stamps back | guest arena | guest |
| `0x509448` | the vertex pool's record | reads `+0x34`, `+0x38`, `+0x64`; allocates through `0x13d370` | guest; written by `sim_effects::page_pool` ([page-pool.md](page-pool.md)) | guest |
| `0x509444` | vertex stream header | read by `DECAL_VERTEX_SPACE` | guest | guest |
| `0x4c8798` | allocation's owning decal, `0x400` words | **writes** | guest | guest |
| `0x4e7408` | RNG block pointer | **writes** the seed at `+4` | guest; draws through `sim_effects::random` | guest |
| `0x4e7414` | cluster flood epoch | **writes** (increment) | guest, `sim_collision::layout::FLOOD_EPOCH` | guest |
| `0x4e7411` | flood-active byte | **writes** (1 then 0) | guest, `FLOOD_ACTIVE` | guest |
| `0x510c54` | game time pointer | reads tick `+8`, seconds per tick `+4` | guest | guest |
| `0x510c80`, `0x510c84`, `0x510c88` | the hit position `DECAL_CREATE` left at its site 1 or 2, copied into each history entry | reads | guest; `DECAL_CREATE` is the only writer (`h2 graph touches`) | guest |
| `0x46dd4c` | `DECAL_CREATE`'s site number, 0 to 3, copied into each history entry | reads | guest; `DECAL_CREATE` is the only writer | guest |
| `0x485aa0` | the present counter's low word: each history entry's stamp, and the key that picks the entry to overwrite (the least stamp, `0x17f16c..0x17f1a4`) | reads | guest; written on the logical frame clock by `engine::render_loop::tick_writes` in every mode | guest |
| `0x4e3b44` | tag table | reads | `guest_layout::tags::tag_data_raw` reads the metadata pointer. `sim_tags::generated::layout` supplies the `Deca`, `Bitm`, sequence, sprite and image fields. | static |
| `0x4e0344` | structure lightmap data | reads | `engine::sim_lightmap`'s store | static |
| `0x4e6488` | texture cache frame stamp, compared with the image's `+0x70` | reads | guest; the cache stays lifted; render-paced, risk 4 | guest |
| `0x407488`, `0x408648` | device words | read only by `DECAL_VERTEX_SPACE` | not read: `decal_pool` drops the device step | none |

**Decision: no global becomes a Rust-owned store in this port.** Records, pool, buckets, history and the owner table are persistent sim state that the decal lifecycle, checkpoints, the world teardown and the renderer read in guest memory, so rule (c) of [sim-rewrite.md](../sim-rewrite.md) "Who owns state" keeps them there. Their move to a store is lane L7 of [world-teardown.md](../engine/world-teardown.md), which flips every reader at once. The builder writes through one trait so that move changes one implementation.

| Rust state | Kind (sim-rewrite §2) | Replaces |
|---|---|---|
| `Frame`, `Soup`, draw cache, surface work lists, clip buffers | transient, inside one call | the island's stack frames and `0x55ec10` |
| kind table, axis table | static, read once from the image | `0x444a38`, `0x440b94` |
| `Tuning` | static: named constants, `Tuning::RETAIL`, checked against the image's bytes by a test | the `0x45d...`, `0x43f17c`, `0x44aed4` floats |

**Render side.** `scene_extract::decals` has two sources ([native-decals-research.md](../native-render/objects/native-decals.md), "Creation"). The guest source reads the records and the pool from guest memory per view; the store source reads `sim_effects::decals::Decals` and the pool through `decals::Allocator::offset`, and is the one the game installs (`render_bridge::native_decals`, `scene_extract::decals::install_store`). Both make the same items in the same order, and a test builds a store from a guest arena and compares the two (`the_store_draws_what_the_guest_draws`). The record's `+0x2c` is the decal's own `deca` tag datum: the draw reads the bitmap from that tag (`+0x8c`), not from the record. **Clip scratch.** `0x55ec10..0x55ecd0` is not state: the port keeps the two buffers as Rust locals, writes nothing there, and the range joins `DEAD_SCRATCH` in `sim_parity.rs`. Evidence (**E**): a scan of the image for every 32-bit immediate in `0x55ec10..0x55ecd0` finds one, the `add ebx,55EC10h` at `0x17deae`; `0x55ec0c` below and `0x55ecd0` above are other code's words; the pointer goes only to `clip_polygon`; `h2 graph touches` reports no function, as the address is computed. `clip_surface` writes each buffer before it reads it: the first pass clips the frame's corners into buffer 0, and each later pass reads the buffer the one before wrote (`decal_build::clip`).

## Module layout

```text
crates/engine/sim-effects/src/decal_build/
  mod.rs      add_chain, Limits, Tuning, Fpu, Soup, DrawCache, the DecalWorld and DecalSink traits
  frame.rs    frame_build, plane_point, surface_plane_reach, the plane fetch, the absorbed leaves
  setup.rs    setup, overlap gate, draws, sprite_rect
  clip.rs     clip_polygon, clip_surface, the segment test, the kind table
  gather.rs   gather, corner wrap
  emit.rs     emit, lift, quad fan, object transform, pack_vertex_word, the colour leaves, DecalShade
  record.rs   record_new, record_clone, keep_trim, spread_clusters
crates/engine/engine/src/sim_lightmap/decal.rs     surface_shade over the store
crates/engine/engine/src/sim_lightmap/sample.rs    lightmap_sample, beside the object sample
crates/engine/scene-extract/src/decals.rs         the draw, from the guest or from the store
crates/engine/sim-core/src/det/guest87.rs          X87::acos
crates/engine/sim-bridge/src/sim_decal_build/   the entry and hooks, the arena, the traits over guest memory
```

| Type | Holds |
|---|---|
| `Limits` | `soup_vertices` 1024, `work_surfaces` 1024, `clip_points` 12, `flood_clusters` 512, `overlap_history` 24, `kept_high` 256, `kept_low` 128, `trim_passes` 100 |
| `Frame` | the `0x110` bytes as named fields, f32 bits kept exactly, with `to_words` and `from_words` for the guest's 68 dwords (layout below) |
| `Soup` | `Vec<SoupVertex>`, `Vec<u16>` polygon counts |
| `Tuning` | the float constants by name (below), `RETAIL` holding the image's values, `image()` listing each with the address retail reads it from so a test compares them to the image |
| `Fpu` | the guest's SSE state (`det::Fp::guest`) and x87 state (`det::X87`) under the entry's MXCSR and control word; `Cc` reads a compare's result as `ja`, `jae`, `jb`, `jbe` and `je` do |
| `DecalWorld` (trait) | reads: tag fields, BSP surfaces, edges, vertices and planes, game time, the three caller words (`0x510c80`, `0x46dd4c`, `0x485aa0`); calls: the lifted callees below |
| `DecalShade` (trait, `emit.rs`) | `shade(placement)`: the lightmap colour under the placement and whether it lit |
| `DecalSink` (trait) | `allocate`, `record_new`, `record_clone`, `link_bucket`, `vertex_space`, history and count writes |

**Headroom** ([sim-rewrite.md](../sim-rewrite.md) §1), row by row:

| Row | Here |
|---|---|
| Pool sizes and slot counts | every retail cap is a `Limits` field, not an array length or loop bound; buffers are `Vec`s sized from it. The caps are behaviour under bar E (a full soup drops polygons), so `Limits::RETAIL` is the default and what parity runs |
| 16-bit indices | surface, cluster and polygon indices are `u32` or newtypes inside the builder; the 16-bit words exist only in `DecalSink` and the guest views |
| World extents, BSP counts | read through `DecalWorld`, never a constant |
| Tag field layout | `deca` and `bitm` fields through `sim-tags` views |
| Serial walks, no globals | every function takes `&dyn DecalWorld`, `&mut dyn DecalSink`, `&Limits`, `&Tuning`; no statics. The surface flood is order-dependent and stays serial |
| Guest memory as the store | **not followed**: the records, pool, history and owner table stay guest bytes behind `DecalSink` until L7. The history's 24 entries, the `0x400` owner words and the pool's `0x14000` bytes are guest layout until then |
| Behaviour constants | `Tuning`, one place |

**`Frame`** holds the `0x110` bytes `add_chain` zeroes for each link. `frame_build` writes the first `0x8c`; `setup` stages the rest before it calls.

| Offset | Field | Written by |
|---|---|---|
| `0x00` | `basis`: scale, perpendicular, cross, normal, normal times `d` (13 dwords) | `frame_build`, a copy of `basis_in` |
| `0x34` | `extents`, four `f32` | `frame_build`, a copy of `extents_in` |
| `0x44` | `plane`, `(a, b, c, d)` | `frame_build` |
| `0x54` | `axis` `u16`, `sign` `u8`, one pad byte | `frame_build` |
| `0x58` | `corners`, four 2D points | `frame_build` |
| `0x78`, `0x80` | `edge_a`, `edge_b`, corners 1 and 3 minus corner 0 | `frame_build` |
| `0x88` | `inv_det`, 0 when either edge's length squared is not above `Tuning::close` | `frame_build` |
| `0x8c` | `setup_words`, seven dwords | `setup` (`0x17fcbe..0x17fcff`) |
| `0xa8`, `0xdc` | `basis_in`, `extents_in`: what `setup` passes `frame_build` | `setup` |
| `0xec` | `rect`, the sprite's texture rectangle | `sprite_rect` |
| `0xfc` | `tail`: the sequence word, the bitmap pointer, three more dwords | `setup` |

**`Tuning`** names the image's floats. Each has its address in `Tuning::image()`, and the differential file reads them back from the image.

| Field | Value | Address | Used by |
|---|---|---|---|
| `unit` | `1.0` | `0x45dbc0` | the clamps, `basis_from_plane`, `frame_build`, `clip_polygon` |
| `neg_unit` | `-1.0` | `0x45dbcc` | the clamp of the angle's dot and of the packed word |
| `zero` | `0.0` | `0x45dbd8` | `frame_build`, `clip_polygon`, `sprite_rect` |
| `close` | `1e-4` | `0x45dbdc` | the length below which a vector or an edge is degenerate |
| `far` | `f32::MAX` | `0x44aed4` | `surface_plane_reach`'s start |
| `draw_scale` | `0x37800080` | `0x45dc50` | the random draws |
| `angle_scale` | `2 pi` | `0x43f17c` | the angle draw |
| `pack_uv`, `pack_shade` | `1023.5`, `511.5` | `0x45de2c`, `0x45de28` | `pack_vertex_word` |
| `byte_scale` | `255.0` | `0x45dc38` | the colour pack |
| `wrap_unsigned` | `2^32` | `0x45dbb8` | an unsigned draw read as signed |

**`DecalWorld`** answers what the builder reads, and **`DecalSink`** takes what it writes.

| Trait | Methods |
|---|---|
| `DecalWorld` (`&self`) | `decal_tag`, `bitmap`, `image_resident`, `surface`, `edge`, `vertex`, `plane`, `edge_count`, `flood_clusters`, `time`, `caller_words` |
| `DecalShade` (`&self`) | `shade(placement)` |
| `DecalSink` (`&mut self`) | `seed`, `set_seed`; `allocate`, `free`, `vertex_space`; `datum_new`, `datum_delete`, `record_read`, `record_write`, `record_set`, `link_bucket`; `history`, `set_history`, `count`, `set_count`, `set_owner`; `flood_clusters`, `texture_resident`, `colour_interpolate` |

The traits are synchronous and object safe. A callout that has to wait for the guest (`texture_resident` under `setup`) is resolved by the bridge before the call; lane E decides where. `plane`, `sphere_reaches` and `flood_clusters` take the arguments `clip_surface` and `spread_clusters` pass, which lanes C and B confirm when they read those bodies.

### Float rules

**The control word is `0x027f`: 53-bit, round to nearest, all masked.** Every `fldcw` in the image is CRT code, no caller of `_control87` asks for 24 or 64 bits ([fp-census.md](../../recompiler/notes/fp-census.md), "Control words and rounding"), `GAME_TICK` sets the word at its top, and the scenario route runs under the bootstrap's same word. The island has no `fldcw`, `fnstcw` or `ldmxcsr`. The port does not hard-code it: the hook reads the entry's control word and MXCSR, x87 sequences run on `sim_core::det::guest87::X87` and SSE ones on `det::Fp::guest`, so the flags written back are the guest's and another word still gives the guest's bits.

| Retail sequence | Sites | Rust |
|---|---|---|
| SSE scalar (`movss`, `mulss`, `addss`, `subss`, `divss`, `comiss`, `ucomiss`) | most of the island | `det::Fp::guest` operations in instruction order, no `mul_add`; `ucomiss` with `test ah,0x44` keeps its NaN branch |
| x87 length: `fld`, `fmul`, `faddp`, `fsqrt`, `fst m32`, then `fabs` and `fcomip` on `st(0)` | `basis_from_plane`, `clip_surface`, `gather`, `setup` (three), the absorbed normalise `0x30bf0` | `X87` `mul`, `add`, `sqrt`, one `store32`. The compare reads the unrounded `St`, not the stored `f32` |
| x87 dot, `fsub`, `fabs`, `fstp m32`; `fsqrt`, `fstp m32` | `surface_plane_reach`; `spread_clusters`; the absorbed axis pick `0x120850` | `X87`, rounded at the store; the compare reads the stored `f32` |
| `fild`, `fmul [0x45dc50]`, `fmul [0x43f17c]`, `fstp m32` | the draws in `setup` and `emit` | `sim_effects::random::unit` pattern. `setup` `0x17fadd` is the unsigned form: `fadd [0x45dbb8]` when the word is negative |
| `fsin`, `fcos` | `setup`, the random angle; `gather` `0x1804f1`, `0x18050b` | `X87::sin`, `X87::cos`. In `gather` the operand is `acos` times the stored sign (`1.0` or `-1.0`), never rounded to `f32` between |
| CRT `acos` `0x322bd8`, `st(0)` in and out | `gather` twice; the absorbed angle `0x11cf50` (from `clip_surface`) | `X87::acos` in `sim_core::det::guest87` (below) |
| `cvttss2si` with the `cmpneqss`/`cmpltss` floor fix | `pack_vertex_word` | the same integer steps, not `f32::floor` |

**`X87::acos`.** `sim_core::det::X87` holds `sin`, `cos`, `sqrt` and the arithmetic; the float rules of [sim-rewrite.md](../sim-rewrite.md) put every transcendental there, and 29 functions call `0x322bd8`, two of them Rust ports that cross to it (`UNIT_AIM_UPDATE`, `DAMAGE_SECTION_PASS`). The routine is short (**E**, `0x322bd8..0x322c91`, `0x32800c`, `0x328022`, `0x32802f`):

| Step | Code |
|---|---|
| classify | `fst m64`; the high word's exponent picks the arm |
| below 1 in magnitude | `fpatan(fsqrt((1 + x) * (1 - x)), x)`: `fld1`, `fadd`, `fld1`, `fsub`, `fmulp`, `fsqrt`, `fxch`, `fpatan`, under the caller's word |
| exactly 1 or -1 | `fldz` or `fldpi` |
| above 1, infinity | the indefinite NaN `[0x462738]`; a NaN operand goes through `0x327fb0` |
| exit | with the word `0x027f` nothing is restored or raised; another word is forced to `(word & 0x300) \| 0x7f` at entry and put back at exit |

`X87::acos(St) -> St` is those steps on `add`, `sub`, `mul`, `sqrt` and `x87::patan`, the result left at 64 bits as `fpatan` leaves it. A NaN stays a NaN, quieted. The CRT's domain-error report (`0x327f47`, which reaches `_matherr`) is not modelled; the decal's clamps keep every operand in range. Its proof is a unit test against the model's own steps and a differential against the lifted `0x322bd8` on `ir::interp` over random `f32`s in `(-1, 1)` plus the edges, under the three precision controls, with the exception flags compared.

The `sim_bridge::FULL`, `CLOSE`, `FAR`, `SEED_SCALE` and `AMBIENCE_GAIN` names in the brief are the graph's nearest named constant for 1.0, 1e-4, the far limit, the draw scale and the angle scale; here they are `Tuning` fields.

## Interfaces

### The cut

| Edge | How |
|---|---|
| Entry `0x17ee20` | the point `DECAL_ADD_CHAIN`, `fn(tag: ecx, placement: ebx, stack 0..6) -> al, ret 0x1c`, an async entry that replaces the guest (the callouts can wait on a cache load), started by a raw implement that reads the entry's MXCSR and control word. `DECAL_CREATE` stays lifted and calls it unchanged from its four sites |
| Other 17 members | no hook; pruned from the image once the entry flips (`h2 graph reach` finds none) |

The 10 calls into Rust become direct Rust calls on the same guest memory, in retail order.

| From | To | Count | Rust |
|---|---|---:|---|
| `basis_from_plane` | `VECTOR_PERPENDICULAR` `0x11d000` | 1 | `frame::vector_perpendicular`, which `sim-bridge`'s hook of the same point sits above and so cannot lend; proved against the lifted body |
| `record_new` | `datum_new`, `datum_delete`, `DECAL_LINK_BUCKET` | 3 | `guest_layout::datum`, `Decals` link |
| `record_clone` | `datum_new`, `DECAL_LINK_BUCKET` | 2 | the same |
| `clip_surface` | `COLLISION_PLANE_FETCH` `0x14a300`, `COLLISION_GEOMETRY_TEST` `0x11e5e0` | 2 | ported in the builder over `DecalWorld`: `frame::surface_plane` (the plane, negated for a flipped surface) and `clip::segment_reaches_sphere` |
| `spread_clusters` | `COLLISION_CLUSTER_FLOOD` `0x14a5b0` | 1 | `sim-collision` flood; the port sets the epoch and active byte itself, as retail does |
| `emit` | `DECAL_VERTEX_SPACE` `0x439d0` | 1 | `decals::Allocator::vertex_space`, which `GuestPool` answers as `0x439d0` does: the stamp written, the offset returned |
| `emit` | `0x13d370`, `0x13d830` (allocate, free) | 2 | `decals::Allocator::allocate`, and `Decals::release` on failure |

Leaves are absorbed, not called (**E**: each is read whole and calls nothing but `acos`).

| Callee | Called from | What it is | Rust |
|---|---|---|---|
| `0x120850` | `frame_build` | the dominant axis of a vec3 at `eax`, `ax` out | `frame.rs`; the same pick `sim-collision` makes inside its kernels |
| `0x11cf50` | `clip_surface` | the angle between two unit vectors (`eax`, `ecx`), `xmm0` out: 0 when the two are bit-equal, else `acos` of the dot clamped to `[0x45dbcc]..1.0` | `frame.rs`, on `X87::acos` |
| `0x030bf0` | `emit` | normalise in place, the length in `xmm0`, 0 and untouched under 1e-4 | `emit.rs` `normalise`; `sim_net::quantize` holds the same kernel |
| `0x131ed0` | `emit` | three channels times 255 packed to one word, no clamp | `emit.rs` |
| `0x131c20` | `emit` | colour interpolate: per channel, or through HSV (`0x1318d0`, `0x131a00`) taking the short or long way round the hue by the mode | `emit.rs` `interpolate_colour`, `rgb_to_hsv`, `hsv_to_rgb`; a sextant outside 0..5 (an unchecked jump table at `0x131b00`) logs a gap |
| `0x322bd8` | `gather`, `0x11cf50` | CRT `acos` | `X87::acos` |
| `0x320560` | four members | `__chkstk` | none |

The shade has a Rust body already. `surface_shade` and `lightmap_sample` call `0x14ac60`, `0x0d1d70`, `0x0d2bf0` and `0x0d2f90`, which `engine::sim_lightmap` ports for the object sample (`object::ray::structure_hit`, `sample::geometry::block`, `lightmap_uv`, `sample::texture::lightmap`) over its store, where every block is resident ([sim-render-split.md](../sim-bridge/sim-render-split.md), "The simulation's sample"). The guest's four read the geometry cache's residency, which follows the render and the I/O queue, so a decal's vertex shade from them is not the tick's to make. `engine::sim_lightmap::decal::surface_shade` holds the first member and `sim_lightmap::sample::lightmap_sample` the second, on those bodies; `emit` reaches them through the `DecalShade` trait in `emit.rs`, which the bridge implements. The bridge asks with `Under::Retail` on a retail map and `Under::Wide` when a wide level is installed. On a wide map the twin's leaf triangle runs are empty, and `0x14ac60` takes its wide arm: the leaf and plane from the `WideHit` J kept for the placement, the run from the `wgeo` `lit` block ([wide-geometry.md](../wide-geometry.md), "Lightmap leaf runs"). A placement J kept no wide hit for (a copied record) logs a gap once and takes the default colour. As `surface_shade` returns AL 0 on every path, the colour never reaches a vertex; emit packs a shade of 1. `0x14ac60` reads a byte of its own frame it may not have set (`[esp+0x12]` at `0x14ae25`), so `structure_hit` takes the retail `esp` of the call at `0xd4803`, as its object caller does.

Lifted callees that stay are `GuestCall`s through the module's `Callout`.

| Callee | Called from | Arguments | Note |
|---|---|---|---|
| `0x12ccf0`, `0x12ce00` | `setup` | `esi` the bitmap image in the tag, `edx` 2 | texture cache get and request; a refusal here refuses the decal; can wait |

They are the only guest calls left. The lifecycle makes none: `0x17d350` walks entry A in Rust and `0x17d440` runs `0x23aa70` in Rust (the table above). The two texture cache functions stay guest calls. A port of them is the texture cache itself: `0x12ccf0` (about 260 bytes) reads and stamps the cache's entries through `[0x4e6454]`, `[0x4e6464]` and the stamp `[0x4e6488]` and calls `0x12ccb0` and `0x12c960`; `0x12ce00` (about 700 bytes) also requests pages through `0x12c820` and `0x12cb10`. Both write the texture and geometry cache globals `0x4e6440..0x4e64bf` that the render front-end also writes ([pipelined-render-census.md](../render-bridge/notes/pipelined-render-census.md)), and each has 15 callers. Rust reads of the lookup exist for one caller each (`render_bridge::water_end::ocean::cache`, `engine::sim_lightmap::sample::texture`), not as an entry.

**Stack rule.** Every callout, and `structure_hit`, runs with `esp` at retail's value for its site, and a slot a callout takes by pointer sits at its retail address. The value is not a constant below the entry `esp`: `add_chain`, `gather` and `clip_polygon` align their frames (`and esp,-8`), so the bridge computes it as retail does, `base = ((entry_esp - 4) & !7) - 0x5938` for `add_chain`, then each member's `sub` and pushes down to the call. The deepest site is under `emit` (`0x5938 + 0x4040` and three small frames, about 40 KB), and the hook's `GuestCall::reserve` covers it. The port's own frames are not written to the guest stack; the dead stack is outside every comparison.

**The `ref` edges.** The graph's `ref` kind is a function holding a value that falls inside another function's bytes. Both edges here are constants that happen to land in a function's range (**E**, `h2 graph` `calls` table, `h2 disasm`):

| Edge | Holder | The constant | What it is |
|---|---|---|---|
| `0x196470` (`0x196470..0x196778`, an event flush) | `0x17ce60`, `0x17cfa0`, `0x17ef10` (three times) and `0x180d80` (three times) | `imul eax, 0x19660D` | the multiplier of the shared random stream's LCG, inlined at each draw. `0x19660D` is inside the flush; nothing calls it |
| `0x41640` (`0x41640..0x4197a`, the scene extract's list builder) | `0x439d0` `DECAL_VERTEX_SPACE`, the island's 19th member | `mov [eax], 0x41710` | a vertex format constant written into the stream header |

Neither is a call, a jump table or an address taken, so the cut has no edge there and the port has nothing to route. The 18 members' own immediates hold no other value inside either range.

## Proof

| Rung | What | How |
|---|---|---|
| 1a. Kernel differential | the pure members (`clip_polygon`, `plane_point`, `surface_plane_reach`, `basis_from_plane`, `frame_build`, `pack_vertex_word`, `sprite_rect`), the absorbed leaves and `X87::acos`, each against its lifted body on `ir::interp` from hand-built states | a test under `crates/engine/engine/tests/` on the `sim_effects_differential.rs` pattern (`FlatMemory`, `Cpu`, the image's code); each lane adds its members' cases |
| 1b. Entry differential | `add_chain` whole: at each call of `0x17ee20` in a parity trace the oracle snapshots the machine, runs the lifted island and the port from it, and compares memory outside the dead stack and `DEAD_SCRATCH`, `al`, the stream word, FP state | an interception in `sim_parity.rs`, the mechanism its `RUST_OWNED` entries use; needs no entry-state capture |
| 2. Tick parity | whole ticks holding decal creations, Rust against lifted `GAME_TICK` | `scripts/sim-parity.sh` on the existing traces and the two new scenarios |
| 3. Run digests | `h2 sim diff` on a firefight run | arena digests cover the records and the pool, both in the game-state arena |

Rung 1 does not wait for the per-function entry-state capture of [translated-tier.md](../../apps/cli/translated-tier.md): 1a builds its states by hand and 1b takes them from the trace's own RAM. When the capture exists, the stateful members (`setup`, `gather`, `emit`, the record functions) gain their own rows.

The lifted side of 1b and 2 runs the guest's shade, which reads the cache's residency as the trace holds it; the port reads the store. The oracle runs the four shade callees over the store's view on both sides, as it runs the sound entries, so the comparison is of the builder and not of which blocks were resident at capture.

The scenario route needs no shot: a map with scenario decals builds them when its clusters activate, so the first ticks of such a trace enter the island with the seeded stream. `grenade` and `ai-combat` in `scripts/sim-parity-scenarios.tsv` are likely to enter it too; `sim_parity.rs` reports which traces do.

Two rows join `scripts/sim-parity-scenarios.tsv`:

| Scenario | Map | Ticks | Do | Reaches |
|---|---|---:|---|---|
| `decal-wall` | cyclotron | 90 | fire a battle rifle burst into a flat wall, then into an inside corner and an outside edge | setup, clip, emit, the wrap path, `next_decal` chains |
| `decal-object` | cyclotron | 120 | throw a plasma grenade at a crate and at the floor under it | the object matrix path, scorch kinds, cluster spread, the overlap gate |

Capture on the shared `h2 serve` through the agent API, with no rebuild:

```sh
h2 agent session.methods                       # confirm sim.parity.capture, input.*
scripts/sim-parity-capture.sh decal-wall       # state.save, input.record, sim.parity.capture
scripts/sim-parity.sh                          # every trace in <agent out>/sim-parity
```

The shots are driven with the agent API's input methods while the capture runs, so a recapture is `state load` plus `input.replay`. A member no trace enters ships `unreached` and logs a gap by name on first call; the keep trim (more than 256 kept roots) is the likely one, and a hand-built 1a state covers it.

## Lanes

Each lane takes the brief of its own functions only (`h2 graph brief --island 0x17ee20`, cut to the listed addresses), stays under 100k context, proves its members with rung 1a cases, and writes no hook. Bytes are the lifted code the lane reads.

| Lane | Functions | Bytes | Delivers |
|---|---|---:|---|
| A. Types and kernels | `0x23a6f0`, `0x120790`, `0x17d900`, `0x142390`, `0x17d9a0`, `0x180c60`, `0x17cb00`; leaves `0x120850`, `0x11cf50`, `0x030bf0`, `0x131ed0`; CRT `0x322bd8` | 3,110 and about 600 | `mod.rs` with `Limits`, `Tuning`, `Frame`, `Soup` and the full signatures of `DecalWorld` and `DecalSink`; `frame.rs`, `clip_polygon`, `surface_plane_reach`, `pack_vertex_word`, `sprite_rect`; `X87::acos`; the differential file and its harness; the `ref` edges explained |
| B. Setup and records | `0x17ef10`, `0x17cfa0`, `0x17ce60`, `0x17d100`, `0x180b60` | 4,636 | `setup.rs`, `record.rs`; RNG draw order; the history's slot choice |
| C. Clip and gather | `0x17dd80`, `0x17fd20` | 5,415 | `clip_surface`, `gather.rs`; the write-before-read check on the clip scratch |
| D. Emit and shade | `0x180d80`, `0x0d47d0`, `0x0d16d0` | 3,137 | `emit.rs`, `engine::sim_lightmap::decal` on the existing bodies |
| E. Entry and bridge | `0x17ee20` | 240 | `add_chain`, `sim_decal_build.rs` (the point, the hook, both traits over guest memory, the stack rule), the `sim_parity.rs` interception and `DEAD_SCRATCH` row, the two scenario rows, the doc updates |

None of the lanes is scheduled (see Status). When they run, A goes first and fixes the interfaces. B, C and D run in parallel on A's types; D calls B's record functions through the signatures A wrote. E lands last and flips the entry. The coordinator captures the traces and runs rungs 1b to 3.

## Rules and limits

- The island flips whole. No member stays lifted and no case routes back to the lifted body.
- Draws stay on the game thread in retail order, on the stream word `[0x4e7408]+4` as the entry finds it: `setup` draws angle, sprite and radius; `emit` then runs `record_new` (its keep draw, then any `keep_trim` draws), the lifetime and decay draws, and the colour draw. A link whose cache byte is set draws only in `record_new`. The seeding and restoring of the word is `DECAL_CREATE`'s.
- The three caller words (`0x510c80`, `0x46dd4c`, `0x485aa0`) are read from guest memory where retail reads them, never derived from the placement.
- A refusal is retail's: a `0xffff` cluster, zero `max_overlapping` hits, a bitmap not resident, an empty soup, a failed allocation or datum. None logs a gap.
- `emit` sets the draw cache byte to its tag's flag bit 0 (`0x181792`), so the next link of a chain draws only in `record_new` when the first link's tag has it.
- An unreached arm logs once by name (`logging::gap!`) and carries on. So does the unset-byte arm of `structure_hit` when the byte it reads was left by a frame the port does not write.

## Settled

| Point | Answer | Evidence |
|---|---|---|
| x87 precision | 53-bit, word `0x027f`, on both routes; the port still runs under the entry's word | Float rules |
| `acos` | `X87::acos` in `sim_core::det::guest87` | Float rules |
| `0x55ec10` | one referencing instruction in the image, in `clip_surface`; `DEAD_SCRATCH` | State and ownership |
| Escaping frame slots | six leaves absorbed (with `0x131c20` and its two), the four shade callees on `engine::sim_lightmap`; no frame slot is left. Retail `esp` at every callout, through the three aligned frames | Interfaces, "Stack rule" |
| Present counter `0x485aa0` | no break of tick parity or lockstep: `tick_writes` makes it on the logical frame clock, drawn or headless, and it does not move inside a tick. The history also picks its entry to overwrite by it, so it is read from guest memory | `engine::render_loop::tick_writes`; [sim-render-split.md](../sim-bridge/sim-render-split.md) "7. Frame counters"; `0x17f16c..0x17f1a4` |
| Differential before the entry-state capture | yes: rungs 1a and 1b | Proof |
| Stack 2 to 6, `0x510c80` | read at the four sites and the scenario caller `0x23aad0` | Inputs and working data |
| The `0x131c20` family, the allocator pair | the colour family is read whole and absorbed into `emit.rs`; the allocator pair is `decals::Allocator` | Interfaces |
| Emit's shade | `surface_shade` sets AL 0 on every path (`0x0d481b`), so every vertex packs a shade of 1 and the colour is unused | `0x0d47d0` |

## Open questions and risks

| # | Question or risk | Resolve by |
|---|---|---|
| 1 | `gather` is the largest and least regular member (two worklists, in-place compaction, plane grouping). A wrong visit order still yields plausible decals | parity on the corner shots; rung 1b compares the soup's effect on the pool, and lane C adds a 1a case per worklist arm |
| 2 | The record flag bit 0 ("kept") and the counts at `+0x3804`, `+0x3808` are named from the trim logic; the update ports may read them | check `sim_effects::decals::lifecycle` |
| 3 | The oracle must answer the four shade callees from the store on the lifted side, or 1b and 2 differ wherever a block was not resident at capture | lane E, with the `sim_lightmap` hook's owner; until then 1b and 2 pass only on traces with the blocks resident |
| 4 | Texture residency in the tick: with stack 4 clear, `setup` refuses a decal whose bitmap the texture cache does not hold (`0x4e6488`, `0x12ccf0`, `0x12ce00`). The cache is render-paced, so two peers, or a drawn and a headless run, can differ in records and in draws on the `+4` stream. Retail does the same and bar E keeps it | run the render-blind gate on `decal-wall`; if it differs, `DecalWorld` answers residency for the tick (always resident) as a named, switchable departure, decided by the coordinator |
| 5 | The stamp is the present counter's absolute low word. Loading frames add to the counter outside gameplay, so two peers can enter the first tick with different words, and the history sits in the arena | `h2 sim diff` of two runs of one scenario with different load times; if the digests differ, the counter's start is `tick_writes`' to fix, not the builder's |
| 6 | The unset byte `0x14ac60` reads can have been left by an island frame the port does not write (`record_new`, an earlier vertex's shade) | the arm needs a triangle with an out-of-range vertex index; it logs a gap. If a trace reaches it, the bridge writes that one byte as retail's frame would |

## Decal allocation comparisons

The `sim_decal_build` differentials compare a single link on a two-surface
BSP, eviction from a full pool, and the lifecycle entries over seeded
stores. The full-pool case evicts slot 0. Deletion lowers the scan cursor
to that slot (`0x16baa4`), so the new block reuses it (`0x16b843`).

The vertex-space stub stamps the selected block (`0x43a01`). The test
checks the block’s slot and start unit against the stub and compares the
entire watched range of six allocation records, including unused slots.

## Cluster placement comparisons

Placement `0x17d350` skips the cluster read for a solid leaf. For any
other leaf it reads the guest word at `table + leaf * 8` before the next
walk (`0x17d3c6`). The structure’s published leaf count does not bound
this read. An unmapped word faults and `0xffff` leaves the decal unplaced.

`the_cluster_placement_is_the_lifted_one` compares random stores and
BSPs, including cluster words and unplaced sentinels beyond the published
count. `the_unplace_is_the_lifted_one` compares unplace `0x17d440` over
random stores and cluster tables.

## Not verified

- The single-link differential does not cover a chain, a flood that declines, the residency calls, the shade’s lightmap path or an eviction the locked test refuses. A unit test covers release when emit’s gather refuses the arena.
- `surface_shade` and the store draw source have unit tests only.
- The wide tests compare the wide run with the guest-BSP run on synthetic BSPs (the two-square floor, the past-caps wall, random BSPs and portal graphs). They do not cover a wide twin of a disc map in a game.
- That `0x17d5e0` is driven by cluster activation: it is an address-taken callback (world-teardown.md row 37) whose body compares two cluster bit vectors; its driver was not read.
- The meaning of stack 4 beyond its two uses, and `emit`'s use of it.
- That the `0x5938`, `0x21dc`, `0x4040` and `0x1014` frames fit the reserve on every guest thread that reaches `DECAL_CREATE`; retail's stack held them.
- That `cyclotron` has surfaces of a wrap kind and a `next_decal` chain on the battle rifle's impact effect.
- That the two scenarios reach `record_clone` and the object matrix path.

## Related

- [translated-tier.md](../../apps/cli/translated-tier.md): the method, the cut rules, the exactness rungs.
- [sim-rewrite.md](../sim-rewrite.md): state ownership, float rules, Headroom, the verification ladder.
- [native-decals-research.md](../native-render/objects/native-decals.md): the record, the pool and the render side.
- [sim-effects.md](sim-effects.md), [effects-parts.md](effects-parts.md): the decal update ports and the part that calls `DECAL_CREATE`.
- [sim-render-split.md](../sim-bridge/sim-render-split.md): the lightmap store the shade reads, the frame counters.
- [fp-census.md](../../recompiler/notes/fp-census.md): the control word census.
- [world-teardown.md](../engine/world-teardown.md): lane L7, the decal store.
