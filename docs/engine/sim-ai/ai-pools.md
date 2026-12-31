# The AI pools: guest arrays sized from the AI limits

Status: Built, not seen running. `WIDE_ROOM` is 0, so every row past retail's count lives outside the block.
Code: `crates/engine/engine/src/ai_pools/mod.rs` (`POOLS`, `plan`, `Pools`), `crates/engine/engine/src/ai_pools/squads.rs` (the reservation), `crates/extensions/game-core/src/ai_pools.rs` (the `ai-pools` feature). Tests: `crates/engine/engine/src/ai_pools/tests.rs`.
Switch: `H2_POOLS=original` runs retail's counts; listed in [switches.md](../../runtime/switches.md).

Retail makes the AI's fourteen datum arrays in the game-state block with two
immediates each: the bytes it asks the allocator for and the count it hands
`data_initialize_contiguous`. The `ai-pools` feature makes them at the counts
of `sim_ai::limits::Limits` instead: `Limits::WIDE`, from
[the table of sizes](../pool-sizes/pool-sizes.md). At retail's counts with no reservation it
installs no hook, so the block's layout and its size CRC (`[0x4e608c]`) are
retail's.

## How it works

1. A game's feature may call `ai_pools::reserve` while it is built (Halo 1's
   `campaign-squad-pools`, below). The `ai-pools` feature is registered after
   the games' `before_script_vm` features (`crates/extensions/game/src/registration.rs`).
2. `Pools::new(limits, reservation, WIDE_ROOM)` plans a `Row` per pool: the
   header's count, the rows of memory, the bytes behind the array per actor slot.
   A reservation's rows are the base. Growth past retail's is spent from
   `WIDE_ROOM` in table order; a row past it is `Outside`. A row under
   retail's count is a `Refusal`.
3. All rows retail's: no hook. Otherwise `Pools::settle` takes each outside
   row's bytes from `pool_sizes::outside::CHARACTERS`; a row it
   cannot hold falls back to its base and is refused. The feature takes a
   12-byte record from the hooks arena and puts two `before` hooks on the callees
   every maker calls, keyed by the return address on the guest stack:
   - `GAME_STATE_ALLOCATE` (`0x124700`): for a row in the block, `[esp+4]`
     becomes the row's bytes, if the maker pushed retail's immediate and the
     block has the bytes free (`0x3fe000 - [0x4e6084] - [0x4e6088]`). An
     outside row's allocation stays retail's, so the block's layout and CRC
     do not change for it.
   - `DATUM_ARRAY_INITIALIZE_CONTIGUOUS` (`0x16b5f0`): for a row in the block
     whose allocation grew, `ebx` becomes the row's count. For an outside row,
     the buffer argument `[esp+4]` and `esi` (the maker's copy of it, which
     `16b5f0` keeps) become the outside memory and `ebx` the count, and the array is noted with the
     allocation it leaves unused. The
     squads' count and rows and the group array's tail go in the record.
4. The maker goes on as retail's: it flags the array and stores it in its
   global. `sim_ai::Ai::import` takes each array's capacity from its header.

| Pool | Allocation returns to | `16b5f0` returns to | Element | Retail | Global |
|---|---|---|---|---|---|
| actors | `1dfaf5` | `1dfb13` | `0x888` | 256 | `0x4f55f0` |
| swarms | `28d944` | `28d963` | `0x34` | 32 | `0x5044c8` |
| props | `25c184` | `25c1a2` | `0xc4` | 256 | `0x50241c` |
| prop refs | `25c1bd` | `25c1db` | `0x3c` | 1024 | `0x502418` |
| tracks | `25c1f6` | `25c214` | `0x124` | 100 | `0x502414` |
| squads | `200960` | `20097e` | `0x98` | 335 | `0x51e9d8` |
| squad groups | `200999` | `2009b7` | `0x38` | 100 | `0x51e9dc` |
| clumps | `1c785b` | `1c7879` | `0x50` | 20 | `0x502420` |
| joints | `1c7894` | `1c78b2` | `0xbc` | 20 | `0x502424` |
| firing sets | `1c78d6` | `1c78f4` | `0x484` | 15 | `0x51eca4` |
| command scripts | `257d14` | `257d32` | `0xd4` | 40 | `0x502408` |
| joint command scripts | `257d4d` | `257d6b` | `0x8c` | 10 | `0x502404` |
| vocalisations | `20b97d` | `20b99c` | `0x54` | 15 | `0x4f9398` |
| flocks | `1c7955` | `1c7973` | `0x28` | 10 | `0x51ecb4` |

An array's bytes are `0x4c + count * element + ceil(count / 32) * 4`.

## The reservation

Halo 1's `campaign-squad-pools` (`crates/games/h1-runtime/src/h1_squad_storage.rs`)
reserves 386 squad rows (`squads::LIMIT`; a50 needs 384 and two maneuver
targets) and `0x1c` bytes behind the group array for each actor slot, the
actor-state table. The actors are made before the squads (`1c7804`, then
`1c7813`), so the tail is sized from the actor array's capacity. The header
starts at the planned count; `squads::prepare`, on `AI_SQUADS_INITIALIZE`,
sets it per map to the scenario's squads, at least the count made, at most the
rows made (both from the record). A scenario with more groups than the group array's
header holds is refused, and the actor-state table starts past the rows that header
counts. `squads::actor_state` answers only when the
record says the tail was made.

## Outside the block

A checkpoint, a join, a film and a hash carry the outside arrays as they do
every larger pool: [pool-sizes.md](../pool-sizes/pool-sizes.md#outside-the-block).
`Limits::WIDE` is the table's `here` column; `world.ai` and `sim.pools` give
each pool's `peak_live` and `peak_high_water` against its capacity.

## Rules and limits

- Retail's counts and no reservation: no hook, no record.
- A refusal is logged once (target `gap`) and leaves that row at its base:
  retail's allocation and count, or the reservation's. It never stops the
  boot.
- A maker that pushes another size, or counts another number, than the table
  is refused for that row.
- The swarm spawners' block (`28d9aa`, five records, bumped inline at `28d968`)
  is not a datum array and stays retail's.
- `1dfae0` also makes an LRU of `0x100` entries over `0x400` slots
  (`13e1a0`). It is not one of the pools and keeps retail's size: past 256
  characters holding a firing position, the oldest entry is given up.
- A retail function that repeats a count as a constant (the port plan's list,
  [ai-port-plan.md](ai-port-plan.md), "Fixed counts") holds only at retail's
  count until its port reads `Limits`.

## Not verified

- No game has booted with the larger counts.
- That no retail function treats an AI array's address as inside the block.
- That every caller of `0x124700` and `0x16b5f0` reaches the hooks in the
  clang tier (direct and indirect calls through the dispatch).

## Related

- [ai-port-plan.md](ai-port-plan.md): the `Ai` store and `Limits`.
- [ai-control.md](../../games/h1-runtime/ai-control.md): Halo 1's squad array and actor-state table.
- [checkpoints.md](../../runtime/checkpoints.md): the game-state block a checkpoint copies.
