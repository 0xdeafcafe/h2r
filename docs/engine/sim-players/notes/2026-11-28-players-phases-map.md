# Players before and after: what the systems cover

2026-11-28, base `2b40b4bbf`, updated 2026-11-29. Read from `h2 disasm <disc>
0x14d3a0` and `0x14d8b0`. Nothing here is measured; the ledger times are the
16-bot `sim.ledger` figures from the base (players_before 0.16 ms,
players_after 0.14 ms), which include every guest callee.

Each phase is a skeleton over the 16-slot player datum array (`[0x4e8c24]`,
stride `0x21c`, used bitmap at `+0x48`) whose time sits in its callees, not in
the loop. Both are systems in `sim-players` (`system/before.rs`,
`system/after.rs`) over the World's stores; the callees that are still guest
code are seams, listed in [sim-world.md](../../sim-world/sim-world.md), "Systems". The
ledger moves only as seams become Rust.

## players_before `0x14d3a0` (stack record, `ret 4`)

| Part | Callee | Runs as | Notes |
|---|---|---|---|
| machine-in-game pass | `14d2a0` | seam `prologue` | skipped on a client (`[0x4e6948]+0xc` = 4); calls `686e0`, `6ad40`, `69470`, `b58c0` |
| spawn pick | `15dd40` | seam `spawn_ok` | one World `Rng` draw (`* 0x19660d + 0x3c6ef35f`, `(s >> 16) % n`) per pick with more than one candidate; the pick is Rust (`leaves::pick`) |
| | `14f2e0`, `15ed60`, `14f0f0` | seams `spawn_at`, `spawn_done`, `respawn_a` | `14f2e0` is `PLAYER_SPAWN`, hooked by co-op |
| rules by mode (`[0x4e6948]+8` = 1 or 2) | `138820`, `1388a0`, `14cd80` | Rust (`leaves::coop_game`, `coop_respawns`, `coop_start`) | `14cd80`'s `fistp` under the tick's control word (nearest) |
| co-op respawn walk | `14cdd0` | seam `coop_walk` | every tick; calls `16bc00`, `6b380`, `badc0`, `e4050`, `cc170`, `1ca670`, `14f2e0`, `14e970` |
| respawn timer | in the phase | Rust (`leaves::respawn_timer`) | `cvtsi2ss`, `mulss`, `fistp` into `player+0x164` |
| entry check and copy | `14d0a0`, `14d040`, `14f6f0` | Rust (`Entry::applies`, `Entry::neutral`, `entry::apply_flags`) | |
| per-user history | `1e6b00` | seam `user_entry` | calls `1e8ce0` |
| display test | `163b60` | seam `display_test` | `163610`, `213f10` and a jump table |
| record replies | `14f820` | seam `reply_c` | about 700 instructions over 20 callees |
| seats | `1505f0`, `150790` | seams `reply_d`, `no_body` | Rust seat bodies behind the guest entry |
| spectate | `162c50` | Rust (`leaves::spectate`) | |
| marks | `2259f0`, `2259a0`, `a9400`, `162d00` | seams `may_mark`, `mark`, `client_mark`, `local_mark` | `a9400` sends message `0x19`; `162d00` builds the `0x26` event, posts it (`a7c50`, `19eb30`), then `5f6f0`, `5ade0` |
| HUD flags | the bytes `[0x547f70..0x547f73]` | seam `hud_flags` | written by the adapter |

## players_after `0x14d8b0` (no argument, `EBX` unused)

The counters and flags (`+0x3e` hold count, `+0x3f`, `+0x40`, `+0x16c`,
`+0x180`, the pending switch record at `players_globals+0xa4..0xa8`) are
Rust over the stores. Every callee is a seam.

| Part | Callees (guest) | Notes |
|---|---|---|
| per player, dead or spawning | `176780`, `cc460`, `b7360`, `b58c0`, `a7c50`, `19eb30`, `d6660`, `d66d0`, `d7b80`, `153cd0`, `153bd0`, `1521d0`, `1508e0`, `1e6bd0` | the respawn timer `+0x16c` against the tick's seconds-per-tick; the death event is built on the adapter's scratch (`death_reply`) |
| BSP switch volumes | `11c470`, `12b850` | `scnr+0x130` volumes of `0xe` bytes against the unit's position; the records are in the `Env` |
| tail | none | the switch cooldown at `players_globals+0xa4..0xa8` |

## Next slice that moves the ledger

Take a seam to Rust over the stores, one at a time: `15dd40` and `1508e0`
(called per player), then the `153cd0`, `153bd0` and `1521d0` timers, then the
BSP switch walk (`11c470`, `12b850`). A seam that becomes Rust drops its guest
call and, with it, the scatter and read-back around it.
