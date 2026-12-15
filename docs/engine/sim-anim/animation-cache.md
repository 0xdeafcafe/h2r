# The animation cache's size

Status: Built. The cache's carve and its fit to the loaded map are Rust; the page allocator (`0x13d170`, `0x13d370`, `0x13d8b0`) is Rust ([page pool](../sim-effects/page-pool.md)).
Code: `crates/engine/engine/src/sim_anim/manager/resource_size.rs` (`Limits`, the `0x123230` body, `fit_to_map`), `crates/engine/sim-bridge/src/sim_native.rs` (`fit_anim_cache`). Tests: `crates/engine/engine/tests/sim_native_differential/manager_differential/resource_size.rs`, the unit tests in `resource_size.rs`.
Switch: none.

The guest plays an animation from its resource, read whole into the
animation cache's data store; the get `0x1237e0` returns
`[0x4e3b50] + (first page << 11)`, and lifted and native codecs read the
blob there. The store is guest memory carved from the physical arena. Its
size is the mode store's (retail's) unless the loaded map has a resource
the mode store cannot hold; then the map gets a store sized to it, at its
own arena depth. A retail map always runs on retail's store.

## How it works

```text
memory mode changes (0x18ef00)          map start (0x18e8b0)
  0x1232e0 dispose rows                   0x18ec20  push the map's arena depth
  0x123230 carve the mode store           0x1228f0  load the map's tags
     = Limits::RETAIL.bytes(mode)         0x18ec60
     at the mode's depth                     0x1233a0  cache on
                                             fit_to_map         <- Rust, after 0x1233a0
                                             0x12c1e0  free pages to the pool
                                          teardown 0x18eb80: pop the map depth
```

| Step | What it does |
|---|---|
| `0x123230(stack mode)` (manager body, `replaces_guest`) | Retail's carve: `Limits::RETAIL.bytes(mode)` (`0x400000` for mode 1 and below, `0x300000` for 2 to 5), rounded to `0x1000`, off the high cursor `[0x4e6440 + 4·depth]`; none when it would cross the low cursor `[0x4e642c + 4·depth]`. `XPhysicalProtect(base, bytes, 4)`, then `[0x4e3b58]` bytes, `[0x4e3b5c]` pages (`bytes >> 11`), `[0x4e3b50]` base, and a tail jump into the allocator's resize `0x13d8b0`. Records the mode store (`HOME`) |
| `fit_to_map` (`after` on `ANIMATION_CACHE_MAP_START`, `0x1233a0`) | Walks the loaded map's tag index for `jmad` tags and their resource blocks (`+0xac`, `0x14` each, `+4` size) for the largest resource. `fit_arm(mode bytes, largest)`: the mode bytes when the resource fits their pages, else the mode bytes plus the resource rounded up to `0x1000`. Equal: the mode store (restored if the last map moved off it). Larger: a store of that size carved off the map depth's high cursor, `[0x4e3b50]` pointed at it and the allocator's page count `+0x30` set to `bytes >> 11` |

The map store lives exactly as long as the map's other carves: the map's
teardown pops its depth, and the next map start restores the mode store
or carves again. `[0x4e3b58]` and `[0x4e3b5c]` keep the mode store's
figures throughout.

## Interfaces

| Entry | Owner | Calls |
|---|---|---|
| `0x123230` | `resource_size::size` (manager body) | `XPhysicalProtect` `0x2d15da`; tail jump `0x13d8b0` |
| `0x1234a0` (blocking load: allocate, three flushes) | `resource_services::ensure` (manager body, before this page) | allocator `0x13d370`, ages `0x13d230` |
| `0x1237e0` (get) | `resource::get` (manager body, before this page) | `0x123680`, `0x16ba40`, `0x1234a0`, `0x16b910`, `0x1235b0`, `0x1237a0` |
| `0x1233a0` | lifted; `fit_anim_cache` runs after it | none from the hook |

What pins the size:

| Pin | Where | Size it sets |
|---|---|---|
| The two arms | `0x123244`, `0x123255` immediates | `0x300000` / `0x400000`, pages `0x600` / `0x800` |
| The carve | `0x123264..0x1232a8`: arena cursors at the current depth | the arena room left at the mode change; the grown arena (`map::arena::GROWTH`) is the bound |
| The allocator's page count | lruv `+0x30` (`0x13d8b0`), an `i32` | none beyond the carve; `+0x34` shift `0xb` fixes the page at `0x800` bytes |
| Entry count | the allocator's entry array, `0x200` entries (`0x123180`, `push 200h`); placed `0x200`, requests `0x80` | how many resources are resident, not their size |
| Indices | an entry handle's low 16 bits (`and 0FFFFh` at `0x12388a`, `0x13d49d`) | `0x200` entries; no 16-bit page or byte offset anywhere |
| The eviction walk | `0x13d370`: 256 candidate windows on a `0x1054`-byte frame | window count, not bytes |
| A resource over the store | `0x1234a0` gives -1 after three flushes; `0x1237e0` stores it as the record's `+0xc` and `0x1235b0` reads to an address built from entry `0xffff` | the stop this page removes for a map's own resources |
| Checkpoints | the cache is not in the game-state arena; a revert or restore keeps it (`engine::sim_anim::invalidate` drops only Rust copies) | none |

## Rules and limits

- A retail map's resources fit retail's arms, so `fit_to_map` keeps the
  mode store: retail's pages, evictions and returned addresses.
- The map store takes its pages from the map depth before `0x12c1e0`
  gives the rest to the texture and geometry pool, so the pool is smaller
  by the store's size for that map only.
- `fit_to_map` leaves the cache as it is, and logs once, when the
  allocator still holds entries or the map depth has no room; the map's
  oversized resource then fails as retail's does.
- The map store is not protected through the kernel: the arena is
  allocated read-write (`push 4` at `0x12b403`), and every carver's
  protection is read-write (4) or read-write write-combined (`0x404`).
- After a snapshot loads into a new process the mode store is not known
  until the next mode change; a retail-fitting map then gets a
  retail-sized store at its own depth (same pages and evictions, other
  addresses), logged once.

### The clip index

| Holder | Width | Reader |
|---|---|---|
| `jmad` mode-tree leaves, `+0x30`/`+0x32` links, overlays, suspension | `i16` graph and animation | the tag format |
| An animation id: `(animation << 16) \| graph`, in object animation channels | two `i16` halves | lifted `0x1dd7c0` (`sar eax,10h`, `movsx`), the manager bodies that mirror it, `render_bridge::native_scene_lists::setup::overlay` |
| Animation `+0x24` resource index | `u32` | `0x1dd7c0` (`lea edx,[eax+eax*4]`) |
| A resource record's `+0xc` (the cache's key) | `u32` handle, low 16 bits index | `0x1237e0`, `0x1235b0` |
| The clip store (`sim_anim::ClipStore`) | keyed by the data-sizes address, `u32` | Rust only |

No Rust-only holder carries the clip index in 16 bits; the 32767-animation
limit is the tag format's and `0x1dd7c0`'s.

## Evidence

- **E** `h2 disasm 0x123230`: the arms, the carve and the tail jump; `0x18ef00` runs the dispose rows (`0x453c00`, 8 bytes a row) only when the mode from `0x18eeb0` changes, then the init rows (`0x453c04`), `0x123230` among them.
- **E** `0x18e8b0` calls `0x18ef00` before `0x18eaa0` loads the tags; `0x18ec20` pushes the map depth before the load; `0x18ec60` calls `0x1233a0` (`0x18ec67`) before `0x12c1e0` (`0x18ecbf`); `0x18eb80` pops the depth (`0x18ebee`).
- **E** `0x13d170` record layout: `+0x30` pages, `+0x34` shift, `+0x38` frame, `+0x64` the entry array (`0x18` each: `+4` pages, `+8` first page, `+0x14` age).

## Not verified

- Which game states the memory modes are: `0x18eeb0` returns 1 with no game options, for options whose `+0` is not 1, and for `+0` 1 with byte `+4` 4 or 5; 2 to 5 otherwise (the Live check `0x6cd50` and byte `+0x12c` pick among them).
- That the `after` hook on `0x1233a0` fires on the clang tier's direct call from `0x18ec60`, and that the H3 Spartan's graph plays on Guardian under `halo3`: a game run.

## Related

- [animation-manager.md](animation-manager.md): the request, get and load bodies.
- [map-format.md](../../formats/map/map-format.md#the-tag-arena): the arena and its growth.
- [Halo 3 animation](../../games/h3/animation.md#resources): the import's resources.
