# Page pool

Status: Built. The differentials against the lifted functions are written and have not run.
Code: `crates/engine/sim-effects/src/page_pool/mod.rs` (the kernel), `crates/engine/sim-bridge/src/sim_page_pool/mod.rs` (the six entries). Tests: `crates/engine/sim-effects/src/page_pool/tests.rs`, `crates/engine/sim-bridge/src/sim_page_pool/tests.rs` (the registry, and seeded sequences against the lifted functions, which need `H2_XBE`), `crates/engine/sim-bridge/src/sim_decal_build/tests.rs` (the decal entry against the lifted island over a real pool).
Switch: none. The entries install with the typed entries (`sim_bridge::typed_entries`, row `sim_page_pool`).

Retail's allocator of runs of fixed-size units: an owner asks for bytes, gets a block of whole units and its handle, and the pool evicts old blocks to make room. Seven owners make one each, kept at `[0x487b08]`, `[0x509448]` (the decal vertices), `[0x4e3b54]` (the resource cache), `[0x4e6464]`, `[0x4e649c]`, `[0x54d580]` and `[0x50210c]`. The record and its block array stay in guest memory, so checkpoints, snapshots and the lifted readers see the bytes retail writes, and every function writes exactly those bytes.

## How it works

```
record (owner's memory)                    block (datum, 24 bytes)
+0x00 name[32]                             +0x00 salt
+0x20 released callback (stdcall, handle)  +0x04 units
+0x24 locked test (stdcall, handle) -> al  +0x08 first unit
+0x28 context                              +0x0c next in address order
+0x2c policy: 0, 1 or other                +0x10 previous
+0x30 units      +0x34 shift (log2 bytes)  +0x14 stamp
+0x38 stamp (present)
+0x3c / +0x40 first / last block
+0x44 8 bounds (priority 8 reads +0x64)
+0x64 block array header -> +0x70
+0x6c heap word
+0x70 block array: header, blocks, bitmap
```

| Retail | Kernel | Owner callback |
|---|---|---|
| `0x13d170` constructor | `page_pool::create` | none |
| `0x13d230` renumber | `page_pool::renumber` | none |
| `0x13d2b0` release of every block | `page_pool::release_all` | per block, index order |
| `0x13d370` allocate | `page_pool::allocate` | the locked test per block walked; the released callback per block evicted |
| `0x13d830` release | `page_pool::release`; `page_pool::unlink` past the callback | the released callback |
| `0x13d8b0` resize | `page_pool::resize` | per block past the new end, index order |

`allocate` rounds the bytes up to units and fails at once when the priority's bound says the request cannot fit. It walks the blocks in address order with a ring of up to 255 windows, one opened at each span. A span extends every open window. A window that reaches the request is closed and offered under the policy (youngest block first, banded ages `0x13d320`, or length times age). A locked block closes them all: the test said so, or its stamp plus the priority reaches the present stamp. It then releases every block over the best window in index order, evicts the oldest unlocked block when the array is full, and links a new block after the window's block before. With no window or no datum it lowers the priority's bound and answers -1.

`resize` walks the live blocks in index order, releases each whose end (first unit plus units, signed) lies past the new count, and stores the count at `+0x30`. Its `EAX` is the slot the walk stopped at, or the count when a bitmap scan runs out below the high water.

`renumber` restarts the stamp at `0x101`. A block within `0x100` of the ceiling keeps its distance; every other block's stamp goes to 0. `page_pool::next_stamp` is the decal pool's step `0x43990` over any record: renumber at the ceiling, else step, then the bounds reset.

## Interfaces

| Entry | Registers and stack | Callers |
|---|---|---|
| `PAGE_POOL_NEW` `0x13d170` | stack `(record, name, units, shift, blocks, released, locked, context, heap)`, `ret 0x24`; `EAX` the stamp's ceiling | `0x1c88a`, `0x43946` (decals), `0x123201`, `0x12c177`, `0x12d957`, `0x141163`, `0x21863f`; `render_bridge::front_end` |
| `PAGE_POOL_RENUMBER` `0x13d230` | `EAX` the record | `0x439a6`, `0x12345f`, `0x1234f2`, `0x125d2b`, `0x12c5d3`, `0x12db56`, `0x12dd97`, `0x1406c9`, `0x17d53f`, `0x218826`; the resource services, the front end |
| `PAGE_POOL_RELEASE_ALL` `0x13d2b0` | `EAX` the record | `0x123407`, `0x12d0ee`, `0x12e0f2`, `0x17d33c`, `0x18ee0e`; `engine::native_cache_flush` |
| `PAGE_POOL_ALLOCATE` `0x13d370` | stack `(record, bytes, priority)`, `ret 0xc` | `0x1234b1`, `0x123520`, `0x12356a`, `0x12d309`, `0x12d5d3`, `0x12e3d1`, `0x141393`, `0x180f1f` (decals), `0x218a23`; the resource services |
| `PAGE_POOL_RELEASE` `0x13d830` | `EBX` the handle, `EDI` the record | `0x12c7e1`, `0x12d573`, `0x12d589`, `0x12de4b`, `0x13d922` (the resize), `0x140d23`, `0x1817d7` (decals), `0x2187fc` |
| `PAGE_POOL_RESIZE` `0x13d8b0` | `EAX` the record, stack `(units)`, `ret 4` | `0x1232cc` (a tail jump from the resource cache's carve `0x123230`; `engine::sim_anim::resource_size`) |

Callbacks. A callback is a guest call at retail's `ESP` with the registers retail holds at its `call eax`, unless its address is one an owner answers in Rust. The decal store answers its two (`0x43820` released, `0x43850` locked) through `sim_bridge::sim_decal_build::NATIVES`, so a decal allocation runs without a guest call. Each kernel function takes `base`, how far the retail function's entry `ESP` lies below the caller's, so a callback lands where retail's would:

| Callback | Callee `ESP` below the retail entry | Registers |
|---|---|---|
| locked test, from `0x13d370` | `0x106c` | `eax` callback, `ecx` block data, `edx` block stamp, `ebx` walk position, `esi` block, `edi` handle |
| released, from `0x13d830` | `0xc` | `eax` callback, `ecx` block array, `edx` its data, `ebx` handle, `esi` block, `edi` record |
| `0x13d830` from `0x13d370` | `0x1068` | as above |
| `0x13d830` from `0x13d2b0` | `0x14` | as above |
| `0x13d830` from `0x13d8b0` | `0x14` | as above |

In the plan. The six entries are replaced in every profile, so the lift leaves their bodies out. The Rust that calls them as guest calls (`render_bridge::front_end`'s `0x43890` and `0x43990`, `engine::native_cache_flush`, `sim_anim::resource_services`, `sim_anim::resource_size`'s jump to the resize) keeps its declarations: a call to a hooked entry runs the entry. The other owners' callbacks are `sim_page_pool::GUEST_CALLS`, so the lift keeps them whatever holds their address; the boot test `the_replacing_features_are_replaced_in_every_profile` checks the six.

The decal store's steps reach the pool through `GuestPool` (`sim_decal_build::world`): its releases run the store's half of the callback first (`Decals::release`), then `page_pool::unlink`, inside the step.

## Rules and limits

The pool's size is the owner's. The decal pool is made at `0x43890` (called by decal init `0x17d220`): `0x14000` bytes of vertices taken from the top of the game state arena, `0x500` units of 64 bytes, `0x400` blocks, a record of `0x613c` bytes (`page_pool::record_bytes`). `DecalLimits::RETAIL` names them (`vertex_bytes`, `pool_shift`, `pool_units`, `allocations`), and the decal entry refuses a pool of any other shape (a gap, once).

### Limits

The pool does not grow. A larger decal pool needs all of these, in one change:

| Piece | Where | What changes |
|---|---|---|
| The vertices | `0x43890`'s arena take (`[0x4e6088]`) and the stream header `[0x509444]` | more bytes from the game state arena, which is fixed in size and saved whole, so the arena or the checkpoint layout grows |
| The record | `0x43890`'s `0x13d170` call and its `0x613c`-byte record | more units, more blocks (`record_bytes`) |
| The owner table | `0x4c8798`, one word a block | a table past `0x400` words, which is image data, so a new home |
| The store | `DecalLimits` | `vertex_bytes`, `allocations` and the arena gather's checks |
| The draw | `scene_extract::decals` and the GPU's view of the pool | the larger range |

Departure: `0x13d370` keeps its window ring and locals in its `0x1054`-byte frame; the kernel keeps them as Rust locals, so the frame's dead bytes differ.

## Evidence

- **E** The callers above are every direct call in the image (a scan of `default.xbe` for `call rel32` to each entry); the graph database folds the first five into one function at `0x13d120`.
- **E** `0x13d320` is called only from `0x13d606`, inside `0x13d370`.
- **E** The decal pool's callbacks are stored by `0x43890` (`0x43929`, `0x4392e`) and again by `0x43970` (`0x43978`, `0x4397f`).

## Not verified

- The seeded sequences and the constructor cases against the lifted functions, and the decal island differential over a real pool, have not run.
- The other owners' callbacks run as guest calls from Rust; no game run has exercised them.

## Related

- [decal-builder-port.md](decal-builder-port.md), "The entry and its hooks": the decal store over this pool.
- [wide-geometry.md](../wide-geometry.md), "Decals".
