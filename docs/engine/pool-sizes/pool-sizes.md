# What a running game can hold

Status: Built, not seen running. No game has booted with the larger pools.
Code: `crates/engine/pool-sizes/src/lib.rs` (`TABLE`, `Sizes`, `fingerprint`), `crates/engine/pool-sizes/src/outside.rs` (the memory, `pack`, `unpack`, `as_seen`), `crates/extensions/game-core/src/larger_pools.rs` (the `larger-pools` feature).
Tests: `crates/engine/pool-sizes/src/outside/tests.rs`, `crates/extensions/game-core/src/larger_pools.rs`, `crates/engine/engine/src/ai_pools/tests.rs`, `crates/engine/sim-bridge/src/sim_pool_setup/tests.rs`.
Switch: `H2_POOLS` ([switches.md](../../runtime/switches.md)).

The original keeps each kind of thing a game fills in a pool of fixed size.
`pool_sizes::TABLE` is the one list of them: the original's size, this
build's, and why a pool is held at the original's. The stores take their
numbers from it, [`sim.pools`](../../extensions/agent/agent-api-world.md#simpools)
reports it as `sizes`, and the editor reads it there.

| Pool | Original | Here | Notes |
|---|---|---|---|
| Characters thinking (`actors`) | 256 | 512 | |
| Things characters know of (`props`) | 256 | 512 | |
| What each character knows (`prop_refs`) | 1,024 | 2,048 | |
| Things characters follow (`tracks`) | 100 | 200 | |
| Squads | 335 | 670 | |
| Squad groups | 100 | 200 | Halo 3's Sierra 117 has 123 |
| Command scripts running | 40 | 80 | |
| Effects | 256 | 4,096 | |
| Places effects play at | 512 | 8,192 | |
| Particles | 1,024 | 32,768 | |
| Particle emitters | 256 | 4,096 | |
| Particle systems | 128 | 4,096 | |
| Places particles come from | 256 | 4,096 | |
| Lights | 350 | 5,600 | at most 128 are drawn from one list; the clusters' lists hold 2,048 entries |
| Named objects | 640 | 2,048 | in the block. Halo 3's `120_halo` has 1,352 ([object-update.md](../sim-objects/object-update.md#object-names)) |
| Objects | 2,048 | 2,048 | held |
| Object memory | 1 MiB | 1 MiB | held |
| Physics parts | 512 | 512 | held |
| Physics memory | 118 pages | 472 pages | a page is 8 KiB. The Covenant's first tick needs more than 118: at the original's size the clean-up deletes the player ([havok-step.md](../sim-havok/havok-step.md#page-limit)). The game commits them all at boot, so guest RAM is larger by `map::arena::HEAP_ROOM` for the extra ones |

A handle's slot is 16 bits, so no pool may pass 65,535. A pool that is full
answers as the original's does, and slots go out in the original's order:
below the original's size a larger pool gives the same handles.

## One setting

`H2_POOLS=original` runs every pool at the original's size. No pool is then
outside the block, no hook of `ai-pools` or `larger-pools` changes anything,
and the initialisers write the original's bytes. The differential tests ask
for `Limits::RETAIL` themselves and do not read the setting.

## Outside the block

A checkpoint, a revert, a co-op join and a film's start point all copy one
block of `0x3fe000` bytes, the game state. A larger pool is not in it:

```text
game-state block   ... | idle: the original's bytes for the pool | ...
                                  ^ unused; holds the packed pools in a copy
pool_sizes::outside::REGION (8 MiB past the tag arena)
  +0        the list: pool, address, bytes, idle address, idle bytes
  +0x1000   EFFECTS      effects, particles, lights
  +0x661000 CHARACTERS   the AI's pools
```

The region is `map::arena::POOLS`, the top of the reserved arena
([map-format.md](../../formats/map/map-format.md#the-tag-arena)). The game's
arena cursors stop below it, so levels keep all their tag memory. It is guest
RAM, so a machine snapshot carries the pools and the list.

The block keeps the original's allocation for each of these pools. Before the block is copied, `pack` writes
the pools into those idle bytes, each as its header and its elements in use,
compressed. After a block is put in place, `unpack` reads them back:

| The block is | Hook or call |
|---|---|
| saved to a checkpoint slot | before `GAME_STATE_WRITE_SLOT` from `0x123e81`, first |
| sent to a joining machine | before `SIM_JOIN_SEND_STATE` |
| reverted, restored, loaded or joined | before `GAME_STATE_FINISH_CALLBACKS`, from `0x124099`, `0x12445f`, `0x124177` or `0x6aab8` |
| taken as a film's start point, or put back | `pack_copy`, `check` and `unpack` in `start_point_state.rs` |

Only what is in use is read, packed and written, so a level that uses little
pays little.

The idle bytes are about 1.1 MiB. Pools too full to fit are kept in this
process for the last two checkpoints: a revert works, a file or another
machine is refused. A start point that does not fit is refused when it is
taken.

The original's join packs the whole block into 256 KiB (`0x862e0`), and the
packed pools hardly shrink again. A join into a very full fight may not fit;
it then fails as the original's does.

## Inside the block

The table of named objects is the one larger size in the block: 2,048 handles,
`0x1600` bytes more than the original's, taken where the original takes its
own. What the block holds is made at boot and is the same on every level, and
[about 760,000 bytes stay free](notes/2027-01-01-game-state-block-room.md).
Should the block ever have no room, the log says so and the table and all its
readers keep to 640.

It moves what follows it in the block and changes the block's size checksum
(`[0x4e608c]`), which the original keeps in a save's header and compares
(`0x124520`) before it reads the block. So a save made with another table is
refused: one made at 640 does not load at 2,048, nor the other way round. No
save is converted.

## Two machines, films and saves agree

`fingerprint()` is one number for all the sizes. Each place compares it and
refuses in words:

| Where | What is compared | Refusal |
|---|---|---|
| Co-op session | `Campaign::pools`, before the join | the lobby line and the log |
| Co-op join in progress | the packed pools | the join fails, as for a state cut short; the log says why |
| Save, checkpoint file | the block's size checksum, by the original; then the packed pools | the restore fails; for the packed pools the log says why |
| Film | `simulation_abi()` holds the number | the film's reason in Theater |
| Start point | the packed pools | the load's error; nothing is written |

A revert and the load of a saved image (`0x1240b0`) have no way to answer that
they failed: the log has the error and the game goes on with the pools it had.

An ordinary multiplayer game sends its own ids for what it shares, and handles
stay local, so its machines may differ.

## Hashes

`lockstep` hashes the block. `as_seen` puts each outside pool in the copy
before it is hashed: the header where the original keeps it, and a digest of
the elements in use. A desync log therefore still names the array that
differs. The idle bytes themselves, which depend on whether a machine has
saved, are never hashed. `data-salts` seeds the outside pools' salts at a game
start as it does the block's.

## The original's own disc

Nothing that builds or checks a level for an original Xbox reads `here`: an
export is held to `Row::original`.

## What is held, and by what

| Pool | What holds it |
|---|---|
| Objects, object memory | Both are in the block, and no larger size is fitted to [its free room](notes/2027-01-01-game-state-block-room.md); `0x124700` hands out bytes past its end without a check. Outside, they need about 2.5 MiB more than the region has, the object memory's own state carried as well (it is not a datum array), and `data-salts`' and `lockstep`'s object pool readers, which expect it in the block |
| Physics parts | No run has read how full it gets (`sim.pools`, `components`) |
| Swarms, flocks, lines said, decals | No larger size is chosen |

`sim.pools` on a heavy level answers for the physics parts: the marks of
`components`.

## Not verified

- No game has run with a pool outside the block: not the lifted readers, not a
  checkpoint, a join or a film.
- That no lifted function treats one of these arrays' addresses as inside the
  block. The seven effect, particle and light globals' 112 functions name no
  other count; readers that reach an array through another pointer were not
  scanned.
- Whether a join fits its 256 KiB with the pools well past the original's sizes.
- The time a checkpoint takes to pack full pools.

## Related

- [ai-pools.md](../sim-ai/ai-pools.md): how the AI's arrays are made at these counts.
- [effects-parts.md](../sim-effects/effects-parts.md#pool-limits): the same for effects, particles and lights.
- [object-update.md](../sim-objects/object-update.md#object-limits): the object pool's limits.
- [checkpoints.md](../../runtime/checkpoints.md): the block a checkpoint copies.
