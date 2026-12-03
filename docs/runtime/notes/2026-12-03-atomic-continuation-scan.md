# The atomic-continuation walk: 06b's AI and Havok spikes

Evidence for [snapshots-quiescence.md](../snapshot/snapshots-quiescence.md),
"Atomic continuations".

## 2026-12-03: what the spikes were, and the count

Branch commits `bba0e65b8` (the counters below, no fix) and `7a3618095` (the
count), on master `5dcd908fb`. Apple silicon Mac, lab host `local`, clang
tier, `H2_OPT=2`, `--feature perf`, muted (`-- --no-audio`).

### Where the time went

On `06b_floodzone`, the encounter from game tick about 800 has sim-tick
spikes on ticks 4 mod 16. A served game's `profile.capture` (1100 ticks,
budget 60 ms, 50 spikes) names them through each callout's slowest call and
the `sim_ai_<addr>` counters
([agent-api-render.md](../../extensions/agent/agent-api-render.md), "The
slowest callout", "The AI's Rust entries"):

| Tick | tick_ms | cpu_ms | `ai_1f3190` (one call) | `sim_ai_270930` | `sim_ai_callout_26ccb0` | store moves |
|---|---|---|---|---|---|---|
| 868 | 290.6 | 282.0 | 261.5 ms, actor `0xe3670006` | 260.9 ms, 1 call | 252.7 ms, 40 calls | 1.7 ms |
| 820 | 111.1 | 107.9 | 87.4 ms | 87.3 ms | 76.1 ms, 23 calls | 1.3 ms |
| 932 | 84.3 | 80.0 | 59.5 ms | 59.4 ms | 50.1 ms, 10 calls | 1.1 ms |

The time is on the CPU (`cpu_ms` near `tick_ms`, few faults). It is one
actor's path request (`270930`, the Rust port), and in it the guest calls of
`26ccb0`, the sweep of a ray over a disc set. The lifted path search
(`2715a0`, `271630`, `272020`) runs a few hundred times a tick and is not
the cost (`profile.entries` over `0xf0000..0x2a0000` in 8-tick windows).

A sampled capture of the same window (`sample: true`) puts 30% of the game
thread's running samples in one loop of `Runner::run_inner`: a walk over
64-byte elements that reads a byte at `+0x3c` and a pointer at `+0`. That is
`Continuations::atomic_live` over the pool's `Slot`s (`atomic`, `continuation`).
The tick body is an async entry, so every guest call the tick makes runs
under an atomic continuation. Once the slice expires inside it,
`preempt_decide` asks `atomic_live` at every transfer of every guest call
until the body returns, and the pool fills all 1024 slots before it reuses
one. A call with many transfers (`26ccb0`'s indirect calls; Havok's
`havok_agent_collide` list agent `0x2eda30`) then pays a 1024-slot walk per
transfer.

### The count

The pool keeps the number of live atomic continuations
(`crates/runtime/runtime/src/continuation.rs`); `atomic_live` answers from
it. The answer is the same, so the guest runs the same.

```sh
cargo xtask test -p runtime -E 'test(asking_for_a_live_atomic)'
```

200,000 questions on a full pool: 580 ms with the walk, 23 ms with the
count (debug test profile).

### 06b, served

```sh
python3 capture_run.py <job> <out.json> 1100    # $RUSH_KEEP/ai-spikes/scripts
```

| | busy p50 | busy p99 | busy max | busy > 33 ms | busy > 50 ms | frames > 60 ms | worst `ai` row | worst `havok_step` row | worst `havok_agent_collide` call |
|---|---|---|---|---|---|---|---|---|---|
| `bba0e65b8` (job 0012) | 21.2 | 65.0 | 303.4 | 398 | 109 | 87 | 271.0 ms | 16.8 ms | 15.3 ms |
| `7a3618095` (job 0013) | 19.1 | 57.2 | 108.7 | 325 | 23 | 38 | 54.8 ms | 5.5 ms | about 1 ms |

The remaining spikes are not the AI row. Their sim time is mostly off the
CPU (tick 605: `cpu_ms` 10.8 of `tick_ms` 61.3), or they are frames whose
busy time is outside the tick.

### The corpus

Twelve level starts, headless `h2 run` (3000 presents, the 150 after the
load skipped), base `5dcd908fb` against `7a3618095`, each level on both
builds back to back. The tool is `$RUSH_KEEP/tools/corpus.py`, driven by
`$RUSH_KEEP/ai-spikes/scripts/pair.sh <level>...`.

| Level | p99 base | p99 fix | max base | max fix | > 33 ms base | > 33 ms fix |
|---|---|---|---|---|---|---|
| 06b_floodzone | 47.3 | 33.5 | 150.3 | 78.3 | 450 | 29 |
| 07b_forerunnership | 37.3 | 30.0 | 69.4 | 47.3 | 70 | 8 |
| 03b_newmombasa | 34.9 | 28.9 | 114.5 | 92.3 | 47 | 7 |
| 03a_oldmombasa | 29.9 | 23.3 | 258.3 | 122.0 | 19 | 4 |
| 05b_deltatowers | 33.1 | 32.6 | 78.0 | 76.8 | 24 | 25 |
| 01b_spacestation | 23.8 | 16.8 | 181.2 | 95.7 | 16 | 4 |
| 01a_tutorial | 18.4 | 15.4 | 23.8 | 22.7 | 0 | 0 |
| 04b_floodlab | 15.4 | 13.3 | 135.5 | 54.9 | 4 | 2 |
| 06a_sentinelwalls | 22.0 | 18.3 | 63.9 | 41.8 | 9 | 4 |
| 07a_highcharity | 8.5 | 7.2 | 21.3 | 16.8 | 0 | 0 |
| 08a_deltacliffs | 14.6 | 14.3 | 57.4 | 34.8 | 4 | 1 |
| 08b_deltacontrol | 15.6 | 14.2 | 79.2 | 54.2 | 5 | 3 |
| **Total > 33 ms** | | | | | **648** | **87** |

The fix ran second each time, so 06b and 05b were run again with the fix
first: 06b 436 to 34, 05b 39 to 7 frames over 33 ms. 05b's first pair
(24 against 25) is the machine's noise. The fix also loads each level in
fewer presents (about 2780 measured frames against about 2590 of the
3000), and its runs take about 30% less wall time.
