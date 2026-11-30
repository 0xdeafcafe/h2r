# Decal builder port

Status: Design. Nothing is built; this is the plan the implementation lanes follow.
Code: `crates/rewrites/sim-effects/src/decal_build/` (new), entry in `crates/rewrites/sim-bridge/src/sim_decal_build.rs` (new). Tests: `crates/rewrites/engine/tests/decal_build_differential.rs` (new).
Switch: none.

The decal builder is the single-entry island under `0x17ee20`: 18 lifted functions, about 16 KB, called only by `DECAL_CREATE` (`0x17e670`). Given a `deca` tag and a hit on a collision BSP surface, it projects the decal's sprite quad onto that surface and its neighbours, clips it to each surface's edges, and writes the result as quads into the decal vertex pool with one record per cluster the decal touches. It then follows the tag's `next_decal` chain. The port replaces the island whole under the method of [translated-tier.md](translated-tier.md); the one rule is bar E, the same bits as the lifted code for every guest-visible write.

Evidence labels are those of [docs-style.md](../meta/docs-style.md). Every address is a research point read from the island's brief (`h2 graph brief --island 0x17ee20`), label **E** unless a row says otherwise.

## How it works

```mermaid
flowchart LR
  C[DECAL_CREATE 0x17e670] --> A[add_chain 0x17ee20]
  A --> S[setup 0x17ef10: overlap gate, basis, sprite, frame]
  S --> G[gather 0x17fd20: flood surfaces, clip each, wrap corners]
  G --> E[emit 0x180d80: allocate, record, shade, pack, spread]
  E -- next_decal --> A
  E --> P[(decal records, vertex pool: guest arena)]
  P --> X[scene_extract::decals, per view]
```

### The 18 functions

Names are ours. "Rust name" is the function in `sim_effects::decal_build`.

| Address | Bytes | Rust name | What it does | Evidence |
|---|---:|---|---|---|
| `0x17ee20` | 240 | `add_chain` | Entry. Zeroes a `0x110`-byte frame, then loops setup, gather, emit while emit returns a tag; `al` is 1 if any link emitted a vertex | `ecx` tag, `ebx` placement (`+0x20` cluster word), `ret 0x1c`; loop at `0x17ee65..0x17eefe` |
| `0x17ef10` | 3591 | `setup` | Overlap gate, tangent basis, sprite and radius draws, bitmap residency, then `frame_build`. `al` 0 refuses the link | `deca +6`, `+0x14`, `+0x18`, `+0x38`, `+0x8c`, flags bits 8 and `0x20`; history at `[0x4ea94c]+0x380c` |
| `0x17d9a0` | 983 | `frame_build` | Copies the 4x3 basis and the four sprite extents into the frame, derives the projection plane, its dominant axis and sign, the four corners in 2D, two edge vectors and the inverse determinant | frame `+0x34..+0x88`; axis table `0x440b94` |
| `0x142390` | 350 | `basis_from_plane` | Builds a 4x3 matrix from a plane: a normalised perpendicular, its cross with the normal, the normal, and `normal * d` | calls `VECTOR_PERPENDICULAR` |
| `0x17cb00` | 337 | `sprite_rect` | Looks up a sprite of the tag's bitmap (`deca +0x8c`, sequence, sprite) and returns its texture rectangle and the four extents scaled by radius over `maximum_sprite_extent` | `bitm +0x3c/+0x40` sequences, `+0x34/+0x38` sprites, `+0x44/+0x48` images; `deca +0xa4` |
| `0x17fd20` | 3622 | `gather` | Clips the seed surface (`placement +0x50`), then every surface queued by a clip. For a kind whose table byte `0x444a44` is set, groups the surfaces that failed the angle test by plane, bends the frame round the shared edge (`acos`) and clips those too | work lists of `0x400` surfaces on its frame; kind table `0x444a38`, 16 bytes a kind |
| `0x17dd80` | 1793 | `clip_surface` | Tests one surface's plane against the frame (angle, distance), clips the decal quad by each surface edge's half-plane, lifts the polygon back to 3D with a small offset along the normal, and queues edge neighbours a sphere test reaches | `COLLISION_PLANE_FETCH`, `COLLISION_GEOMETRY_TEST`; soup counts at `+0x5000`, `+0x5802` |
| `0x23a6f0` | 887 | `clip_polygon` | Clips a 2D polygon of up to 12 points by one half-plane; returns the new count and two flags (any inside, any outside) | caller passes capacity `0xc` |
| `0x17d900` | 151 | `surface_plane_reach` | Least absolute distance from a surface's vertices to a plane, walking the surface's edge ring | BSP `+0x2c` surfaces, `+0x34` edges, `+0x3c` vertices |
| `0x120790` | 128 | `plane_point` | Rebuilds a 3D point from two in-plane coordinates, the plane and its dominant axis | axis table `0x440b94` |
| `0x180d80` | 2683 | `emit` | Counts quads (`(n-1)/2` per polygon), allocates 64 bytes a quad, makes the root record, shades and packs each vertex, fills the record, fans polygons into quads, transforms them by the object matrix if there is one, spreads to clusters. Returns `deca +0xc`, the next tag | record `+0xc..+0x2c`; allocator `[0x509448]` |
| `0x180c60` | 274 | `pack_vertex_word` | Clamps (u, v, shade) to 0..1 and packs them 11:11:10 with a floor | scales `[0x45de2c]`, `[0x45de28]` |
| `0x0d47d0` | 84 | `surface_shade` | Lightmap colour under a point: a default colour, then the surface found by `0x14ac60` and sampled by `lightmap_sample` | default at `[0x4686d4]+4` |
| `0x0d16d0` | 370 | `lightmap_sample` | Samples the lightmap at a surface hit and clamps each channel to 0..1 | `[0x4e0344]+0x84`, tables `+0x2c`, `+0x4c` |
| `0x17cfa0` | 349 | `record_new` | `datum_new`, sets allocation, root and chain links, the allocation's owner word, the keep flag (a draw, or forced), trims when over 256 kept, links the bucket | `[0x4c8798 + 4*allocation]`; counts `[0x4ea94c]+0x3804`, `+0x3808` |
| `0x17ce60` | 317 | `keep_trim` | While more than 128 roots are kept, draws and clears the keep flag down a root's chain; gives up after 100 passes | flag byte `+2` bit 0; RNG `[0x4e7408]+4` |
| `0x17d100` | 136 | `record_clone` | Copies a record into a new datum for another cluster, keeps the new salt, sets root `+0x38`, links its bucket | `rep movsd` of 16 dwords |
| `0x180b60` | 243 | `spread_clusters` | Floods clusters within the decal's reach (at most `0x200`) and chains a clone per cluster other than its own through `+0x3c` | `COLLISION_CLUSTER_FLOOD`; `[0x4e7414]`, `[0x4e7411]` |

`DECAL_VERTEX_SPACE` (`0x439d0`) is the island's 19th member and is already Rust (`render_bridge::decal_pool`).

### Inputs and working data

| Thing | Where | Shape |
|---|---|---|
| Entry arguments | `ecx` tag datum, `ebx` placement; stack: BSP, object matrix or null, a scale, a forced sprite word, a forced flag, the caller's draw cache, one more word | the meaning of stack 2 to 6 is **S**, read from use in `setup` and `emit` |
| Placement | guest, `DECAL_CREATE`'s frame | `+8` position, `+0x20` cluster (`0xffff` refuses), `+0x28` normal, `+0x50` seed surface |
| Draw cache | guest, the caller's | byte 0 "drawn", then radius, colour, lifetime, decay fractions, angle, sprite. A chain's later links reuse the first link's draws |
| Frame | `add_chain`'s stack, `0x110` bytes | basis, plane, corners, sprite rectangle, tag pointers |
| Polygon soup | `add_chain`'s stack, `0x5804` bytes | up to `0x400` vertices of 20 bytes (position, u, v), polygon vertex counts at `+0x5002`, counts at `+0x5000`, `+0x5802` |
| Clip scratch | static, `0x55ec10`, two buffers of `0x60` bytes | the ping-pong buffers of `clip_surface` |

## State and ownership

The brief lists 19 globals the island touches that code outside it writes. The island itself writes three of them directly and four more through their pointers.

| Global | What | Island | Owner after the port | Kind |
|---|---|---|---|---|
| `0x4ea950` | decal datum array header | writes records through it | guest arena, written by `DecalSink` | guest |
| `0x4ea94c` | bucket table, overlap history (24 entries of `0x2c` at `+0x380c`), kept counts | writes history and counts | guest arena | guest |
| `0x509448` | pool allocator | reads `+0x34`, `+0x38`, `+0x64`; allocates through `0x13d370` | guest; allocator stays lifted | guest |
| `0x509444` | vertex stream header | read by `DECAL_VERTEX_SPACE` | guest | guest |
| `0x4c8798` | allocation's owning decal, `0x400` words | **writes** | guest | guest |
| `0x4e7408` | RNG block pointer | **writes** the seed at `+4` | guest; draws through `sim_effects::random` | guest |
| `0x4e7414` | cluster flood epoch | **writes** (increment) | guest, `sim_collision::layout::FLOOD_EPOCH` | guest |
| `0x4e7411` | flood-active byte | **writes** (1 then 0) | guest, `FLOOD_ACTIVE` | guest |
| `0x510c54` | game time pointer | reads tick `+8`, seconds per tick `+4` | guest | guest |
| `0x510c80`, `0x510c84`, `0x510c88` | a vec3 copied into each history entry | reads | guest; meaning **S** | guest |
| `0x46dd4c`, `0x485aa0` | a word and the present counter, copied into each history entry | reads | guest | guest |
| `0x4e3b44` | tag table | reads | `sim-tags` views | static |
| `0x4e0344` | structure lightmap data | reads | guest | static |
| `0x4e6488` | bitmap residency stamp | reads | guest; the cache stays lifted | guest |
| `0x407488`, `0x408648` | device words | read only by `DECAL_VERTEX_SPACE` | not read: `decal_pool` drops the device step | none |

**Decision: no global becomes a Rust-owned store in this port.** Records, pool, buckets, history and the owner table are persistent sim state that the decal update ports (`engine::sim_effects::decals`), checkpoints, the world teardown and the renderer read in guest memory, so rule (c) of [sim-rewrite.md](sim-rewrite.md) "Who owns state" keeps them there. Their move to a store is lane L7 of [world-teardown.md](world-teardown.md), which flips every reader at once. The builder writes through one trait so that move changes one implementation.

| Rust state | Kind (sim-rewrite §2) | Replaces |
|---|---|---|
| `Frame`, `Soup`, surface work lists, clip buffers | transient, inside one call | the three stack frames and `0x55ec10` |
| kind table, axis table, float constants | static, read once from the image | `0x444a38`, `0x440b94`, the `0x45d...` constants |

**Render side.** Nothing changes: `scene_extract::decals` reads the records and the pool from guest memory per view ([native-decals-research.md](../graphics/native-decals-research.md), "Creation"), and the builder leaves the same bytes there. `0x55ec10` has no reader outside `clip_surface` (**S**, to verify with `h2 graph touches`); the port either writes it identically or it joins `DEAD_SCRATCH` with that evidence.

## Module layout

```text
crates/rewrites/sim-effects/src/decal_build/
  mod.rs      add_chain, Limits, the DecalWorld and DecalSink traits
  frame.rs    Frame, frame_build, basis_from_plane, plane_point
  setup.rs    setup, overlap gate, draws, sprite_rect
  clip.rs     clip_polygon, clip_surface, surface_plane_reach
  gather.rs   gather, corner wrap
  shade.rs    surface_shade, lightmap_sample, pack_vertex_word
  emit.rs     emit, quad fan, object transform
  record.rs   record_new, record_clone, keep_trim, spread_clusters
crates/rewrites/sim-bridge/src/sim_decal_build.rs   hook, guest views, callouts
```

| Type | Holds |
|---|---|
| `Limits` | `soup_vertices` 1024, `work_surfaces` 1024, `clip_points` 12, `flood_clusters` 512, `overlap_history` 24, `kept_high` 256, `kept_low` 128, `trim_passes` 100 |
| `Frame` | the `0x110` bytes as named fields, f32 bits kept exactly |
| `Soup` | `Vec<SoupVertex>`, `Vec<u16>` polygon counts |
| `DecalWorld` (trait) | reads: tag fields, BSP surfaces, edges, vertices and planes, lightmap, game time; calls: the lifted callees below |
| `DecalSink` (trait) | `allocate`, `record_new`, `record_clone`, `link_bucket`, `vertex_space`, history and count writes |

**Headroom.** Every retail cap is a `Limits` field, not an array length; buffers are `Vec`s sized from it. The caps are behaviour under bar E (a full soup drops polygons), so the defaults are retail's and parity runs with them. Caps bound by guest layout (the 24-entry history, the `0x400` owner words, the pool's `0x14000` bytes) lift when L7 moves the store.

### Float rules

| Retail sequence | Sites | Rust |
|---|---|---|
| SSE scalar (`movss`, `mulss`, `addss`, `subss`, `divss`, `comiss`, `ucomiss`) | most of the island | `f32` operations in instruction order, no `mul_add`; `ucomiss` with `test ah,0x44` keeps its NaN branch |
| x87 length: `fld`, `fmul`, `faddp`, `fsqrt`, `fst m32`, then `fabs` and `fcomip` on `st(0)` | `basis_from_plane`, `clip_surface`, `gather`, `setup` (three) | 53-bit: `f64` products and sums, `f64` sqrt, one rounding to `f32` at the store. The compare reads the unrounded `f64`, not the stored `f32` |
| x87 dot, `fsub`, `fabs`, `fstp m32`; `fsqrt`, `fstp m32` | `surface_plane_reach`; `spread_clusters` | `f64`, rounded at the store; the compare reads the stored `f32` |
| `fild`, `fmul [0x45dc50]`, `fmul [0x43f17c]`, `fstp m32` | the draws in `setup` and `emit` | `sim_effects::random::unit` pattern: integer to `f64`, products at 53 bits, one store rounding |
| `fsin`, `fcos` | `setup`, the random angle | `x87::abi`, as `effect_update` does ([collision-queries.md](collision-queries.md)) |
| CRT `acos` `0x322bd8`, `st(0)` in and out | `gather`, twice | lifted callout with an `F80` crossing, unless `sim_core::det` already has the exact routine |
| `cvttss2si` with the `cmpneqss`/`cmpltss` floor fix | `pack_vertex_word` | the same integer steps, not `f32::floor` |

This is the scheme the sim crates use (`sim_core::det`, the path search of `sim-ai`). The `sim_bridge::FULL`, `CLOSE`, `FAR`, `SEED_SCALE` and `AMBIENCE_GAIN` names in the brief are the graph's nearest named constant for 1.0, 1e-4, the far limit, the draw scale and the angle scale; the port reads the values by address.

## Interfaces

### The cut

| Edge | How |
|---|---|
| Entry `0x17ee20` | a new point `DECAL_ADD_CHAIN`, `[fn(tag: ecx, placement: ebx, stack 0..6) -> al ret 0x1c]`, hooked `replaces_guest()`. `DECAL_CREATE` stays lifted and calls it unchanged |
| Other 17 members | no hook; pruned from the image once the entry flips (`h2 graph reach` finds none) |

The 10 calls into Rust become direct Rust calls on the same guest memory, in retail order.

| From | To | Count | Rust |
|---|---|---:|---|
| `basis_from_plane` | `VECTOR_PERPENDICULAR` `0x11d000` | 1 | the existing perpendicular kernel |
| `record_new` | `datum_new`, `datum_delete`, `DECAL_LINK_BUCKET` | 3 | `guest_layout::datum`, `engine::sim_effects::decals` link |
| `record_clone` | `datum_new`, `DECAL_LINK_BUCKET` | 2 | the same |
| `clip_surface` | `COLLISION_PLANE_FETCH` `0x14a300`, `COLLISION_GEOMETRY_TEST` `0x11e5e0` | 2 | `sim-collision` queries |
| `spread_clusters` | `COLLISION_CLUSTER_FLOOD` `0x14a5b0` | 1 | `sim-collision` flood; the port sets the epoch and active byte itself, as retail does |
| `emit` | `DECAL_VERTEX_SPACE` `0x439d0` | 1 | `render_bridge::decal_pool::vertex_space` |

Lifted callees that stay are `GuestCall`s through the module's `Callout`. A pointer argument that retail takes from its frame is a `GuestCall::reserve` slot at the retail offset below the entry `esp`.

| Callee | Called from | Arguments | Note |
|---|---|---|---|
| `0x120850` dominant axis | `frame_build` | `eax` plane pointer, `ax` out | also a callee of the flood port: reuse its Rust body if `sim-collision` has one |
| `0x11cf50` | `clip_surface` | `eax`, `ecx` vector pointers, `xmm0` out | a dot product (**S**); candidate to absorb |
| `0x030bf0` | `emit` | `eax` vector pointer, in place | a normalise (**S**) |
| `0x131c20`, `0x131ed0` | `emit` | tag colour bounds, a fraction in `xmm5`, a mode; then a pack to one word | colour interpolate and pack |
| `0x13d370`, `0x13d830` | `emit` | allocator `[0x509448]`, bytes, 1; free on failure | the pool allocator |
| `0x12ccf0`, `0x12ce00` | `setup` | bitmap image, `edx` 2 | residency and request; a refusal here refuses the decal |
| `0x14ac60` | `surface_shade` | a point, an out record | surface under a point |
| `0x0d1d70`, `0x0d2bf0`, `0x0d2f90` | `lightmap_sample` | surface record and locals | lightmap lookup |
| `0x322bd8` | `gather` | `st(0)` | CRT `acos`, see Float rules |
| `0x320560` | none | | `__chkstk`: the port has no call |

The `ref` edges to `0x196470` (four members) and `0x41640` are not calls; lane A reads what they are before the entry flips.

## Proof

| Rung | What | How |
|---|---|---|
| 1. Function differential | `add_chain` and each member with an entry state, against `ir::interp`: all memory outside the dead stack, `al`, the RNG seed, FP state | `crates/rewrites/engine/tests/decal_build_differential.rs`, entry states recorded by the oracle from the trace |
| 2. Tick parity | whole ticks holding decal creations, Rust against lifted `GAME_TICK` | `scripts/sim-parity.sh` on the two new scenarios |
| 3. Run digests | `h2 sim diff` on a firefight run | arena digests cover the records and the pool, both in the game-state arena |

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

The shots are driven with the agent API's input methods while the capture runs, so a recapture is `state load` plus `input.replay`. A member no trace enters ships `unreached` and logs a gap by name on first call; the keep trim (more than 256 kept roots) is the likely one, and a synthetic differential state covers it.

## Lanes

Each lane takes the brief of its own functions only (`h2 graph brief --island 0x17ee20`, cut to the listed addresses), stays under 100k context, and writes no hook until lane D.

| Lane | Functions | Bytes | Delivers |
|---|---|---:|---|
| A. Geometry kernels | `0x23a6f0`, `0x120790`, `0x17d900`, `0x142390`, `0x17d9a0`, `0x180c60`, `0x17cb00` | 3,110 | `frame.rs`, `clip_polygon`, `surface_plane_reach`, `pack_vertex_word`, `sprite_rect`, `Frame`, `Limits`; unit tests; the `ref` edges explained |
| B. Setup and records | `0x17ef10`, `0x17cfa0`, `0x17ce60`, `0x17d100`, `0x180b60` | 4,636 | `setup.rs`, `record.rs`, `DecalSink`; RNG draw order |
| C. Clip and gather | `0x17dd80`, `0x17fd20` | 5,415 | `clip_surface`, `gather.rs`, the `acos` crossing |
| D. Emit, shade, entry | `0x180d80`, `0x0d47d0`, `0x0d16d0`, `0x17ee20` | 3,377 | `emit.rs`, `shade.rs`, `add_chain`, the hook and point, the differential test, the two scenarios, the doc updates |

A runs first; B and C run in parallel on A's types; D lands last and flips the entry. The coordinator captures the traces and runs rungs 1 to 3.

## Rules and limits

- The island flips whole. No member stays lifted and no case routes back to the lifted body.
- Draws stay on the game thread in retail order: `setup` draws angle, sprite and radius; `emit` then runs `record_new` (its keep draw, then any `keep_trim` draws), the lifetime and decay draws, and the colour draw. A link whose cache byte is set draws only in `record_new`.
- A refusal is retail's: a `0xffff` cluster, zero `max_overlapping` hits, a bitmap not resident, an empty soup, a failed allocation or datum. None logs a gap.
- An unreached arm logs once by name (`logging::gap!`) and carries on.

## Open questions and risks

| # | Question or risk | Resolve by |
|---|---|---|
| 1 | The x87 precision control at these sites is taken as 53-bit. If a site runs at 64-bit the length compares differ in the last place | rung 1 on the x87 sites first (lane A) |
| 2 | `acos` exactness: is the CRT routine in `sim_core::det`, or does it stay a lifted callout for good | lane C reads [x87-transcendentals.md](../lifter/x87-transcendentals.md) |
| 3 | `0x55ec10` clip scratch: a second reader would make it state | `h2 graph touches 0x55ec10` (lane A) |
| 4 | Stack arguments 2 to 6 of the entry and the `0x510c80` vec3 are named from use only | read `DECAL_CREATE`'s call site (lane D) |
| 5 | Escaping frame slots: at least nine callouts take pointers into the island's frames. Each needs its retail address, or the callee absorbed | lanes list each slot; absorb `0x11cf50`, `0x030bf0`, `0x120850` if they are leaves |
| 6 | `gather` is the largest and least regular member (two worklists, in-place compaction, plane grouping). A wrong visit order still yields plausible decals | parity on the corner shots; the differential compares the soup, not only the records |
| 7 | The record flag bit 0 ("kept") and the counts at `+0x3804`, `+0x3808` are named from the trim logic; the update ports may read them | check `engine::sim_effects::decals` (lane B) |
| 8 | The entry-state capture of rung 1 and `h2 port plumb` are designs in [translated-tier.md](translated-tier.md). Without them the differential uses hand-built states from one trace tick | coordinator decides before lane D |
| 9 | The overlap history copies the present counter `0x485aa0`, a render-rate word, into sim state | confirm the parity trace holds it steady, or the oracle sets it |

## Not verified

- Everything above is read from disassembly; no function has run under a differential.
- That `cyclotron` has surfaces of a wrap kind and a `next_decal` chain on the battle rifle's impact effect.
- That the two scenarios reach `record_clone` and the object matrix path.

## Related

- [translated-tier.md](translated-tier.md): the method, the cut rules, the exactness rungs.
- [sim-rewrite.md](sim-rewrite.md): state ownership, float rules, Headroom, the verification ladder.
- [native-decals-research.md](../graphics/native-decals-research.md): the record, the pool and the render side.
- [sim-effects.md](sim-effects.md), [effects-parts.md](effects-parts.md): the decal update ports and the part that calls `DECAL_CREATE`.
- [world-teardown.md](world-teardown.md): lane L7, the decal store.
