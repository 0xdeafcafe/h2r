# The path state and the sector-graph search

Status: Built. A search past retail's limits is proven by unit tests only; the game keeps retail's.
Code: `crates/engine/sim-ai/src/path/state.rs` (the storage, `path_node_from_hash_table`), `crates/engine/sim-ai/src/path/build2.rs`
(`path_state_find`, `path_state_traverse`, `path_state_estimated_distance`), `crates/engine/sim-ai/src/path/build.rs` (`path_state_approach_point`),
`crates/engine/sim-ai/src/path/head.rs` (`path_state_build_path`, `build_raw_path`). Tests: `crates/engine/sim-ai/src/path/state_tests.rs`,
`crates/engine/sim-ai/tests/differential/path/build2.rs`.
Switch: none. The bounds are `Limits::path_records` and `Limits::path_cost` (`crates/engine/sim-ai/src/limits.rs`).

The path state is a guest block (`0x1418a` bytes, from the AI's scratch pool) that one sector-graph search fills and
its readers walk: an actor's path request (`270930`), the cost and direction to a sector (`270750`), the walk back
from a sector (`270640`) and the membership test of `1c19b0`. Every function that reads or writes the block's records,
open list or hash is a Rust port. At retail's limits the block is the storage, bit for bit; past them the records,
open list and hash are Rust-owned and the block keeps the header.

## How it works

```text
state + 0x00 .. 0xb0     header: request, start (+0x14), goal (+0x58, key +0x68, limit +0x6c),
                         best record (+0x90, distances +0x94 +0x98, point +0x9c), record count (+0xae)
      + 0xb0             records: 0x400 of 0x44 bytes
      + 0x110b0          open list: count word, then (record word, cost word) from +0x110b2, entry 1 the root
      + 0x120b6          sector hash: 0x1000 record words
      + 0x140b8          movement words (read by 272020), then the header's tail to +0x1418a
```

| Record offset | What | Retail width | Rust-owned width |
|---|---|---|---|
| `+0` | the next record, once `270750` turns the chain about | word | `u32` |
| `+2` | the record it was reached from | word | `u32` |
| `+4`, `+8` | the parent's sector, the sector (dwords) | | as retail |
| `+0xc`..`+0xe` | shut, hinted, forced bytes | | as retail |
| `+0x10`, `+0x14` | the hint's kind and number | | as retail |
| `+0x18` | the point: three floats and the sector word | | as retail |
| `+0x28`..`+0x38` | step, held, spent, along, total (floats) | | as retail |
| `+0x3c` | integer cost: ten times the walk plus ten times the rest to the goal | signed word | `i32` |
| `+0x3e` | the leg the record ends (`270d90`) | word | as retail |
| `+0x40` | its open-list position, none once closed | word | `u32` |

`2715a0` clears the record count, sets the open count to 1, clears the hash, and runs `2713f0` (the first record,
from the start's sector) and `271630` (pop the cheapest, list its edges with the lifted `272020`, make or improve the
record at each edge's sector). A record is found by its sector in the hash: the probe starts at the sector's low bits
times 8 (`(sector & 0x1ff) << 3` at retail's size) and steps one slot, wrapping. `272700` is that probe.

`path::state` decides the storage from the store's limits (`Shape::of`):

| `path_records` | `path_cost` | Storage | Hash slots | Index, position, cost |
|---|---|---|---|---|
| up to `0x400` | up to `0x7fff` | the guest block | `0x1000` | words, as retail |
| past `0x400` (at most `0xffff`) or | past `0x7fff` | `Wide`, one per state address, kept across entries | `max(0x1000, records * 4)`, a power of two | `u32`, `u32`, `i32` |

A Rust-owned state still writes the header (best record, its distances and point) and leaves the record count in
`+0xae`, held to a word. Its open list and hash are not in the block.

## Interfaces

Entries that replace the guest's bodies (`replaces_guest`, `crates/engine/sim-bridge/src/sim_ai_entries.rs`), and
the lifted code that still reaches each:

| Guest | Point | Port | Lifted callers |
|---|---|---|---|
| `2715a0` | `AI_PATH_SEARCH` | `build2::path_state_find` | `1adff0`, `1b3fd0`, `1b99d0`, `1c0b80`, `1c2130`, `1f8a70` |
| `271630` | `AI_PATH_SEARCH_LOOP` | `build2::path_state_traverse` | none (`2715a0` only) |
| `270750` | `AI_PATH_RECORD_COST` | `build2::path_state_estimated_distance` | `1b3fd0`, `1b99d0`, `1c0b80` |
| `270640` | `AI_PATH_RECORD_WALK` | `build::path_state_approach_point` | `1adff0` |
| `272700` | `AI_PATH_RECORD_AT` | `state::path_node_from_hash_table` | `1c19b0` (from `1c2130` through `1c1d50` and `1c1e70`), a test of membership only |
| `271fd0` | `AI_PATH_OPEN_PUSH` | `state::push` | none (`2713f0` only) |
| `271ef0` | `AI_PATH_OPEN_SIFT_DOWN` | `state::sift_down` | none (`271630` only) |

`270930` (`AI_PATH_REQUEST`, [ai-port-plan.md](ai-port-plan.md)) reads the state through `path::state` too. The Rust
callers are `props::second::actor_nearby_firing_positions` and `actor_select_firing_position_internal`. `2713f0` and `271e50` have no entry: their
only callers are ports.

Lifted code that still reads the state, and what it reads:

| Reader | Reached from | Reads |
|---|---|---|
| `272020` (a record's edges) | `271630`'s port | the expanded record through its address (`+8`, `+0xd`, `+0x18`..`+0x24`), the movement words `+0x140b8`..`+0x140c4` |
| `272810` (the extra goal's scale) | `271630`'s port | the record's point through its address, the header's `+0x2c`, `+0x3c`, `+0x40` |
| `26c4e0` (a trace) | `270640`'s port | the walked record's point through its address |
| `210be0` (a difference) | `270750`'s port | the start (`+0x14`) and the stopping record's point |
| `26d100`, `26c590` (through `26f3f0`) | `270d90`'s port | the record's point and the next record's tag, written through their addresses |
| `271300` (reset), `2713c0` (goal) | the lifted callers above | write the header only (`271300` clears `+0xae` and `+0x110b0`) |

A call that takes a record's address gets the guest's own record; for a Rust-owned record, `stage` copies its bytes
into the block's record slot 0 or 1 (unused then) and `unstage` takes back what the callee wrote.

## Rules and limits

- `Limits::RETAIL` and `Limits::GAME` both keep `0x400` records and `0x7fff` cost. A search reaching them drops
  the record (counted in `sim_ai::stats::path_state`, `world.ai`'s `path_state`).
- `0x7fff` is about 3000 world units of walk plus distance to the goal: `2713f0` refuses a goal that far before any
  record, and the search answers no (the retry counter `+0x70` starts).
- A Rust-owned state is found by the block's address. `2715a0` resets it; a reader between a lifted `271300` and the
  next `2715a0` would see the last search's records. No lifted caller reads in that window.
- `path_records` past `0xffff` is held at `0xffff` (a named gap): the header's best word names the record.
- The probe makes at most one pass of the hash; a full table with no match is a named gap answering none, where
  retail would spin. The record bound keeps the table at most a quarter full.
- Record "-1" (index none) is the header's `+0x6c` in either storage, as retail's sign-extended word makes it.

## Evidence

- The register use of each entry, the callers and the readers above: **E**, `h2 disasm` of `0x272700`,
  `0x272020`, `0x272810`, the call sites of `0x2715a0`, `0x270750`, `0x270640` and `0x272700` in the retail XBE, and
  the frame offsets read after each call (stack locals, not the state).
- `272700` follows `272020`'s jump table (`0x2726e4`..`0x272700`): its point shape is declared without a boundary
  (`crates/hooking/guest-layout/src/point_shapes.rs`).

## Not verified

- A play test with raised `path_records` or `path_cost`: whether actors on large levels take the longer routes, and
  what the Rust-owned storage costs a tick.
- The cost of the entries: each lifted call of `2715a0`, `270750`, `270640` and `272700` now imports the AI's stores
  (`run_entry`), where it ran lifted before.
- The differential cases of `271630` with edges: they need a level `272020` can read.

## Related

- [ai-port-plan.md](ai-port-plan.md#fixed-counts): the AI's limits and the guest records that pin them.
- [ai-boundary.md](ai-boundary.md): the path lanes (rows 11 to 13).
