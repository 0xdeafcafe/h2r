# Players before and after: what a Rust body has to cover

2026-11-28, base `2b40b4bbf`. Read from `h2 disasm <disc> 0x14d3a0` and
`0x14d8b0`. Nothing here is measured; the ledger times are the 16-bot
`sim.ledger` figures (players_before 0.16 ms, players_after 0.14 ms), which
include every guest callee.

Why neither phase is a one-lane body: each is a skeleton over the 16-slot
player datum array (`[0x4e8c24]`, stride `0x21c`, used bitmap at `+0x48`)
whose time sits in its callees, not in the loop. A Rust skeleton that calls
the same guest callees (the shape of `effects_phase`) would save the loop
alone. The ledger moves only when the callees go too.

## players_before `0x14d3a0` (stack record, `ret 4`)

The phase and most of its callees are Rust (`engine::players_before`,
`players_before/leaves.rs`, `players_before/calls.rs`), read from
`h2 disasm` and held to the lifted callees by
`players_before_matches_lifted`.

| Part | Callee | Runs as | Notes |
|---|---|---|---|
| machine-in-game pass | `14d2a0` (`686e0`, `6ad40`, `69470`, `b58c0`) | Rust | skipped on a client (`[0x4e6948]+0xc` = 4); the engine virtual `+0x18` stays a call |
| spawn pick | `15dd40` | Rust seat (`sim_seats::respawn`), called | one `[0x4e7408]` LCG draw (`* 0x19660d + 0x3c6ef35f`, `(s >> 16) % n`) per pick with more than one candidate |
| | `14f2e0` | lifted, called | `PLAYER_SPAWN`, hooked by co-op |
| | `15ed60` | lifted | calls `19f240`, `15d770`, `15d920`, `b58c0` |
| | `14f0f0` | lifted | calls `3314b0`, `14f040`, `14ef00`, `11bed0`, `3f500` |
| rules by mode (`[0x4e6948]+8` = 1 or 2) | `138820`, `1388a0`, `14cd80` | Rust | `14cd80`'s `fistp` under the tick's control word (`TICK_CONTROL`, nearest) |
| co-op respawn walk | `14cdd0` (`16bc00`, `6b380`, `badc0`, `e4050`) | Rust | every tick; `cc170`, `1ca670`, `14f2e0`, `14e970` stay calls |
| respawn timer | in the phase | Rust | `cvtsi2ss`, `mulss`, `fistp` into `player+0x164` |
| entry check and copy | `14d0a0`, `14d040`, `14f6f0` | Rust | |
| per-user history | `1e6b00` (`1e8ce0`) | Rust | |
| display test | `163b60` | lifted | `163610`, `213f10` and a jump table |
| record replies | `14f820` | lifted | about 700 instructions over 20 callees |
| seats | `1505f0`, `150790` | Rust seats, called | |
| spectate and marks | `162c50` (`16bae0`), `2259f0`, `2259a0` (`3314b0`) | Rust | |
| | `a9400`, `162d00` | Rust | the message `b5a70`; the `0x26` event built on the frame, posted by `a7c50` and `19eb30`, then `5f6f0`, `5ade0` |

## players_after `0x14d8b0` (no argument, `EBX` unused)

| Part | Callees (guest) | Notes |
|---|---|---|
| per player, dead or spawning | `0x176780`, `0x0cc460`, `0x0b7360`, `0x0b58c0`, `0x0a7c50`, `0x19eb30`, `0x0d6660`, `0x0d66d0`, `0x0d7b80`, `0x153cd0`, `0x153bd0`, `0x1521d0`, `0x1508e0`, `0x1e6bd0` | the respawn timer `+0x16c` against `[0x510c54]+4`; the death event is built on the stack (`0xa7c50`, `0x19eb30`) |
| BSP switch volumes | `0x11c470`, `0x12b850` | `scnr+0x130` volumes of `0xe` bytes against the unit's position |
| tail | none | the switch cooldown at `players_globals+0xa4..0xa8` |

## First slice that moves the ledger

Take the leaves first, each as a kernel arm of the `seats.leaf` pattern, then
the skeleton: `0x15dd40` and `0x1508e0` (called per player), then the
`0x153cd0`, `0x153bd0` and `0x1521d0` timers, then the BSP switch walk
(`0x11c470`, `0x12b850`). The two phase bodies follow once each phase's
guest calls are the few that are left.
