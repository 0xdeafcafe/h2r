# The live-in check over the crates' tests

Date: 2026-12-01, measured again 2026-12-02 on P2 (`cd37ef3c2`, values across functions) and on P4 (`555c96181`, calls). Commit: the branch `worktree-agent-a54eedc0e1cadecff` on `555c96181`.
Reproduce:

```sh
H2_XBE=/path/default.xbe cargo xtask test -p boot --disc -E 'binary(guest_call_live_in)'
H2_GUEST_LIVE_IN=log:/tmp/live-in.log cargo xtask test -p sim-bridge -p engine -p sim-objects -p hooks -E 'all()'
H2_GUEST_LIVE_IN=log:/tmp/live-in.log cargo xtask test -p game -p render-bridge -p agent -p sim-ai -E 'all()'
```

Each line of the log is one flagged (port, callee) with its unset registers, each marked `reads`, `passes it to a callee that reads it` or `may read` ([Live-in check](../locate.md#live-in-check)).

## The table

1,425 of the declared guest callees list a register a `GuestCall` sets; 1,139 have one in `own`, 1,381 in `deep` (on `07ca79049`, before P2: 1,430, 1,142 and 1,368).

## The own tier

Before the allow-list, the own tier flagged 152 (callee, register, port) lines on 62 callees. Each was read in the callee's instructions (`LOCATE_DUMP`); all were over-reports:

| Pattern | Example |
|---|---|
| a register pushed, then written before its first read | the rasterizer callee `0x158f0`: `push esi`, then `mov esi, [..]` at `0x15909` |
| a partial write read back only in part | the host lobby callee `0x5a220`: `push ebx`, then only `bl` |
| a register handed to a callee that only saves it | the rasterizer callee `0x14850`'s ESI |
| a `push ecx` slot an x87 store fills | the damage report special `0x119280` (`fistp` at `0x119342`) |
| a continuation whose callees write the register first | the lobby continuation `0x19a0af`'s EBX and EDI (read two calls deep) |

The analysis fixes in the same branch (constants from `or r, -1` and `and r, 0`, the low byte and word of a partial write, exit-value uses kept out of `own_uses`) removed some; the allow-list carries the rest, each with its reason (64 entries). With the allow-list, the own tier flags nothing over the eight crates' tests.

On P2 the table moved: `own` gained 9 registers on 8 callees and lost 29 on 14, `deep` gained 104 on 51 and lost 48 on 25, `all` gained 14 on 10 and lost 43 on 23. The entry for the pool refresh `0x226ce0` went stale (P2's aligned frame proves its saves) and was removed.

Five own pairs appeared over the tests: the damage area apply `0xd6c80` (a local read through an ESP range that covers the saved slots), `0x137f70`, `0x14cdd0`, `0x19a0af` and `0x19a76d` (a callee's stack-argument dependency, with no bounded argument span, mapped onto the caller's saved-register slots). Each was read in the instructions: written before any read, or (`0x14cdd0`'s EDI) handed only to `0xbaeb0` through `0xcc170`, which writes DI and uses nothing above it. The allow-list carries them.

## The deep and all tiers

With the allow-list: `deep` adds 353 (callee, register) pairs on 138 callees; `all` adds 130 on 66 (before P2: 323 on 127 and 163 on 75; on P4, 303 on 120 and 119 on 68, below). `LOCATE_ORIGINS` puts most of the `deep` pairs on a few library functions whose own tier lists EDI or ESI they push and pop: the per-thread data getter `0x326079` (a TLS slot allocated on first use; 67 flagged callees for EDI, 44 for ESI) and its neighbours. The mover apply `0x1cfb90`'s EDI is one. The squad mode set `0x5b2c0`, walked through its aligned frame on P2, hands EBX and EDI on to `0x75e80`, which only saves them, so `0x63fb0`'s `deep` lists them too. They are not triaged.

## The bug it found

The matchmaking commit `0x63fb0` tail-jumps to the squad mode set `0x5b2c0` with ESI as it came; the mode set stores ESI as the session's squad mode. The lobby tab switch called it with ESI unset; retail's playlist press passes 2. The `deep` tier lists it; `own` does not. The port sets ESI to the matchmaking mode (`lobby_tabs::switch`).

## The fixtures

Each of the four fixes reverted (the mover apply `0x1cfb90` without ESI, the gather row prepare `0x1d0b20` without ESI, the barrel fire markers `0xb8d30` without ECX, the damage report special `0x119280` without EBX) panics at the call in the own tier (`live_in::tests`).

## Effect on the residue

The walk's precision fixes, against P2 alone (`H2_XBE=/path/default.xbe LOCATE_BASELINE=<P2's locate-resolved.tsv> cargo xtask test -p locate --disc -E 'all()'`): 0 sites wrong, 2 unreachable, 28 resolved sites now residue, all in the string copy `0x3d6b8c` and its caller `0x3d6e80`. The low-bits rule lets `0x3d6b8c`'s nested loops reach the 16-visit limit, so its EBP and return ESP are widened and the caller loses EBP across the call; without the rule the function settles as on P2. Whole image: resolved loads 189,793 to 189,786 (P2 to this branch), stores 224,984 to 224,986; 6,514 functions walked with a binding (P2: 6,420).

## On P4

P4 (`555c96181`: pass fixpoint, A6 stack pins, A7) with the walk changes below, against the table on P2: 1,412 callees list a register (P2: 1,425); `own` 1,118 (1,139), gained 22 registers on 17 callees and lost 121 on 72; `deep` 1,344 (1,381), gained 18 on 12 and lost 261 on 132; `all` gained 10 on 5 and lost 258 on 140.

Over the eight crates' tests: `own` flags nothing; `deep` adds 303 pairs on 120 callees; `all` adds 119 on 68.

The allow-list went from 64 to 64 entries. Stale, now that the walk proves them: `0x69110` (ESI, EDI), `0x14ef00` (EBX: the pin on its `_chkstk` call gives the real frame), `0x24c447` (ESI), `0x14850` (ESI, through `0x158f0`'s entry), `0x226190` (EBX, a low byte), and single registers of `0x111650` (EAX), `0x213e30` and `0x213e90` (EDI). Added after reading each in `LOCATE_DUMP`:

| Entry | Why the walk lists it |
|---|---|
| `0x1a47b1` ECX | a `push ecx` out slot that `0x18e2b0` fills, returned in EAX; its callers `0x22fa30` and `0x22f9bf` test the result |
| `0x13d370` EBX ESI EDI | saved and written first; listed as maybe through its `call eax` |
| `0x123550`, `0x1237e0`, `0x14f2e0`, `0x1e35f0` (ECX ESI EDI added) | the stack-argument dependency of a callee whose frame index has no bound (`0x13d370`'s `lea eax,[esp+eax+64h]`), mapped onto the caller's saved slots; `0x1e35f0`'s ECX is a `push ecx` slot written before its read |

These appeared with P4: the pin on `0x13d370`'s `_chkstk` call proves its ESP change, so its exit values reach its callers in their terms. One of them is a real register argument: `0x1234a0` pushes its entry EBX as `0x13d370`'s third argument, so its `own` row lists EBX.

Two analysis changes go with it. The allow-list also clears the listed registers from the function's exit-value dependencies, so a caller that reads the result (the `push ecx` out slot of `0x1a47b1`) does not read the register either. The low-byte rule now gives only the dependencies of what was written; the value read is the one the whole register gives, as without the rule.

Residue against P4's resolved sites (`H2_XBE=/path/default.xbe LOCATE_BASELINE=<P4's locate-resolved.tsv> cargo xtask test -p locate --disc -E 'all()'`, P4's file regenerated on `555c96181`: 462,169 sites): 0 wrong, 0 unreachable, 28 now residue, the same 28 as on P2 (`0x3d6b8c` 3, its caller `0x3d6e80` 25). Giving a low-byte read only the written value's dependencies, not that value, removes the 2 unreachable sites P2 also showed; the 28 remain: the narrower dependencies of a low byte grow one round at a time around `0x3d6b8c`'s nested loops, and the inner loop's head reaches the 16-visit limit (`walk::GIVE_UP_AFTER`). Counting only visits whose values changed against that limit keeps `0x3d6b8c`, but loses 305 sites in `0x31c940`, so it was not adopted. Whole image against P4: load residue 180,854 to 180,870, stores 86,298 to 86,295, returns 2,405 to 2,407; 6,991 functions walked with a binding (P4: 6,894).
