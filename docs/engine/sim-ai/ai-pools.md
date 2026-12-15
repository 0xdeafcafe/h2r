# The AI pools: guest arrays sized from the AI limits

Status: Partly built. The wide counts are parameters a measuring run sets; until then `WIDE_ROOM` is 0 and every wide row lives outside the block. A co-op join and a restore from a file do not carry the arrays outside it.
Code: `crates/engine/engine/src/ai_pools/mod.rs` (`POOLS`, `plan`, `Pools`), `crates/engine/engine/src/ai_pools/squads.rs` (the reservation), `crates/engine/engine/src/ai_pools/outside.rs` (`Carry`, the join copy), `crates/extensions/game-core/src/ai_pools.rs` (the `ai-pools` feature). Tests: `crates/engine/engine/src/ai_pools/tests.rs`, `crates/engine/engine/src/ai_pools/outside/tests.rs`.
Switch: `H2_AI_POOLS` (unset: the game's counts), listed in [switches.md](../../runtime/switches.md).

Retail makes the AI's fourteen datum arrays in the game-state block with two
immediates each: the bytes it asks the allocator for and the count it hands
`data_initialize_contiguous`. The `ai-pools` feature makes them at the counts
of `sim_ai::limits::Limits` instead. At retail's counts with no reservation it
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
   row's bytes from the hooks arena (`Builder::guest_alloc`); a row the arena
   cannot hold falls back to its base and is refused. The feature takes a
   12-byte record from the arena too and puts two `before` hooks on the callees
   every maker calls, keyed by the return address on the guest stack:
   - `GAME_STATE_ALLOCATE` (`0x124700`): for a row in the block, `[esp+4]`
     becomes the row's bytes, if the maker pushed retail's immediate and the
     block has the bytes free (`0x3fe000 - [0x4e6084] - [0x4e6088]`). An
     outside row's allocation stays retail's, so the block's layout and CRC
     do not change for it.
   - `DATUM_ARRAY_INITIALIZE_CONTIGUOUS` (`0x16b5f0`): for a row in the block
     whose allocation grew, `ebx` becomes the row's count. For an outside row,
     the buffer argument `[esp+4]` and `esi` (the maker's copy of it, which
     `16b5f0` keeps) become the outside memory and `ebx` the count. The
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
rows made (both from the record). `squads::actor_state` answers only when the
record says the tail was made.

## Outside the block

An outside array lives in the hooks arena (`0xa0c81000..0xa0fd0000`, guest
RAM, so a machine snapshot carries it). The block keeps retail's allocation
for it, unused, so the block's layout, its size CRC and every consumer of its
`0x3fe000` bytes are unchanged. What is outside is carried beside the block by
`ai_pools::outside::Carry`:

| Guest event | Point, return address | What `Carry` does |
|---|---|---|
| Checkpoint save `0x123e20` | `GAME_STATE_SAVE`, before | copies the arrays into slot `next_slot([0x4e3b64])`, the slot the save writes |
| Revert `0x123f60` | `GAME_STATE_FINISH_CALLBACKS`, from `0x124099` | copies slot `[0x4e3b64]`'s copy back, before the state callbacks read the AI |
| Full restore `0x124380` | the same point, from `0x12445f`, AL 1 | drops the copies; gap |
| Load of a saved image `0x1240b0` | the same point, from `0x124177` | drops the copies; gap |
| Machine snapshot | the feature's section | both slots' copies |
| Co-op join, host | `SIM_JOIN_SEND_STATE` | gap |
| Co-op join, client | `SIM_STATE_RECEIVED` | gap |

A revert after a death therefore finds every outside array as it was at the
checkpoint, beside the block it was saved with, and every actor handle the
block holds names the same row.

Retail's synchronous join compresses and sends the block alone, and a save
file holds the block alone; neither has room for the outside arrays without a
change to its format. `outside::join_copy` and `join_restore` are the outside
arrays' share of a join (spans checked against the joining machine's own); no
join path sends them, so a join in a game with outside arrays is the named gap
above.

The other readers of the block's `0x3fe000` bytes (`game_shared/netgame.rs`,
`read_census.rs`, the lockstep `SimRegion`, `coop_probe`, the agent's
`memory.state`, `legacy_checkpoint`, `coop::join`'s `MAX_STATE`) read the
block only: an outside array is not in their bytes or hashes.

## Setting the table

`Limits::WIDE` (`crates/engine/sim-ai/src/limits.rs`) and `WIDE_ROOM` are the
whole table. A measuring run reads, on the heaviest maps (05b, 07a, a50,
Firefight):

- `memory.state`: the block's free bytes after the map's initialisation.
  `WIDE_ROOM` is the least of them, less a margin.
- The hooks arena's free bytes (`hooks::arena`), which hold the rows past
  the room.
- `world.ai` and `sim.pools`: each pool's `peak_live` and `peak_high_water`
  against its capacity. A count in `Limits::WIDE` is the peak with headroom.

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
  (`13e1a0`). It is not one of the pools and keeps retail's size.
- A retail function that repeats a count as a constant (the port plan's list,
  [ai-port-plan.md](ai-port-plan.md), "Fixed counts") holds only at retail's
  count until its port reads `Limits`.

## Not verified

- No game run has booted with `H2_AI_POOLS=wide`; with `WIDE_ROOM` at 0 every
  wide row is outside the block, in the hooks arena (`0xa0c8_1000` up).
- That no retail function treats an AI array's address as inside the block.
- That the save callbacks (`0x46e320`, run before the slot index moves) leave
  the AI arrays as the copy `GAME_STATE_SAVE` takes before them.
- That every caller of `0x124700` and `0x16b5f0` reaches the hooks in the
  clang tier (direct and indirect calls through the dispatch).

## Related

- [ai-port-plan.md](ai-port-plan.md): the `Ai` store and `Limits`.
- [ai-control.md](../../games/h1-runtime/ai-control.md): Halo 1's squad array and actor-state table.
- [checkpoints.md](../../runtime/checkpoints.md): the game-state block a checkpoint copies.
