# The game-state block: allocator, pool and size checksum

Status: Built. `crates/hooking/guest-layout/src/game_state.rs`; callers `sim_objects::object_storage::initialize` (`b67c0`) and `engine::game_shared::netgame::initialize` (`0x157450`).

The game-state block is `[0x4e6080]` (base), `[0x4e6084]` (bytes used) and `[0x4e6088]` (bytes taken from the top). Its checksum register is `[0x4e608c]`, apart from the sound arena's at `[0x510808]` (`sim_bridge::sim_sound::lifecycle`).

## Functions

| Retail | Rust | Behaviour |
|---|---|---|
| `0x163ba0` size checksum | `crc_update`, `crc_bytes`, `size_crc` | reflected CRC-32 (`0xedb88320`), no inversion, through the guest table `[0x55e788]` (256 dwords), which the first call builds and marks with `[0x55e755] = 1`; `len <= 0` folds nothing and stores the register back |
| `0x124700` allocator, slot 0 of the vtable `0x453498` at `[0x510c2c]` | `allocate` | size rounded up to a word, taken at the cursor (unaligned start), the rounded size folded into the register |
| `0x123dd0` `game_state_pool_new` | `pool_new` | `bytes + 0x53` rounded down to a word taken and folded; the `0x18e250` header at its start: `0x40` bytes cleared, signature `0x706f6f6c`, name (32 bytes, NUL at `+0x23`), heap start `(at + 0x4f) & !0xf` at `+0x28`, `bytes` at `+0x2c` and `+0x30` |
| inline bump + `0x163ba0` (`b67c0`'s phase state, handle table, cluster heads; `0x157450`) | `allocate_record` | exactly `bytes` taken, the cursor moved first, `bytes` stored at the caller's stack `slot`, its four bytes folded |
| `0x16b570` `data_new` | `data_new` | `datum::allocation_size` through `allocate`, `DatumArray::initialize_contiguous`, `CONTIGUOUS` set; not made valid |
| `0x296270` `data_new_named` | `data_new_named` | `"%s reference"` (`0x45a8e8`) of the name into a `0x100`-byte buffer, then `data_new` with element `+ 0xc`, alignment 5 when that is `0x20` |
| `0x11c9c0` `string_format` | `string_format` | `_vsnprintf(buffer, capacity - 1)`, last byte NUL |
| `0x1cabc0` `cluster_partition_new(out, name, element)` | `cluster::partition_new` | the heads (`0x800` bytes, `allocate_record` with the size word at `e1 - 0x104`) at `[out]`; then, for `"cluster %s"` (element `element`, `[out+4]`) and `"%s cluster"` (element 0, `[out+8]`), `string_format` into `e1 - 0x100` and `data_new_named` of `count` elements with its buffer at `e1 - 0x21c`; answers the last array. `e1` is its entry `ESP` (`cluster::Frame`); `count` is the table's (`0x800` in retail, any raised count for the objects) |

## What falls back to the guest

`data_new` and `data_new_named` read the allocator's slot 0 first. Any other function than `0x124700` is a different allocator: they answer `Ok(None)` before any write, and the caller makes the guest call with retail's registers. `string_format` models `%s` and `%%` only, a format of at most `0x400` bytes and a capacity of `1..=0x1000`; it reads no more of an argument than the cut keeps. Anything else answers `Ok(None)`.

`sim_bridge::sim_object_callouts::storage` therefore keeps `DATA_NEW` (the arrays) and `cluster::GUEST_CALLS` (`STRING_FORMAT`, `DATA_NEW_NAMED`) in its `GUEST_CALLS`; at retail's allocator none is called.


A caller that lays a block out in advance sizes it with the callees' own arithmetic: `data_new_bytes(count, size, alignment)` (`allocation_size` rounded to a word as `allocate` rounds it) and `named_array_bytes(count, element)` (`data_new_named`'s record of `element + 0xc` bytes, alignment 5 at `0x20`, through `named_array_shape`). `data_new` and `data_new_named` take their shape from the same functions.

`cluster::partition_new` is the one cluster-table maker. It is generic over a `ClusterHost` (guest memory and a guest call made with `ESP` at the frame's calls, `e1 - 0x114`), takes the table's `out`, `name`, first-list `element` and `count`, and falls back per callee exactly as above: `0x11c9c0` or `0x296270` is a guest call with retail's registers (`esi`, `edi`; `eax`, `ebx`), its answer stored at `[out+4]` or `[out+8]`. The lights (`sim_objects::lights::setup`) pass `element` 0 and `0x800`; a caller that raises the count passes the raised one. `cluster::{take_heads, format_name, make_list}` are its steps for a caller that cannot await.

## Tests

`game_state::cluster::tests` (heads, both lists, element sizes, other allocator, unmodelled format, faulting frame, call words) and `game_state::tests` (synthetic guest): table built once, register folds, allocator rounding, pool header, contiguous array, other allocator declines untouched, format cut and bounded read, named arrays, `allocate_record`'s fault order. `object_storage::tests` (plan over a fake host) and `sim_object_callouts::tests::the_typed_objects_initialize_matches_b67c0` (against the lifted `b67c0` running every callee but `1088e0` and `bffa0`) cover the objects' pool. The differential compares each name buffer (`1cabc0`'s at `E - 0x11c`, `296270`'s at `E - 0x238`) through the string's NUL and its last byte only: retail's `11c9c0` writes just those, and the rest is dead stack left by earlier calls' frames. The lengths come from the image's strings.
