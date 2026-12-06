# The AI entries' store reads: listed object resync, held players, kept AI pools

Evidence for [sim-rewrite-objects.md](../sim-rewrite-objects.md) ("Reading
the guest again") and [ai-boundary.md](../../sim-ai/ai-boundary.md) ("Two
copies, one state"): what an AI entry (`run_entry`) pays to bring its
stores up to the guest, before and after the reads that visit only what
the guest wrote.

## 2026-12-02: the level-start corpus

Commits: base `bf779cd6d` (the sound lookups run with no store imported),
new `2aa11ed0c` (base plus the listed object resync `c1b253e50`, the held
players `58dd34b05`, the kept AI pools `f9af3798c` and the block scatter
`2aa11ed0c`). Both built by the local lab (`H2_OPT=2 H2_DEBUG=lines`,
`perf` feature), clang tier, on an Apple silicon Mac with other agents'
builds running.

Each campaign level starts headless (`h2 run`, `H2_LEVEL`, stop at
present 3000, measured from the level's load plus 150 presents), with the
frame CSV and a timeline of hook calls (`H2_TIMELINE_CATS=hle,frame`).

### What it shows

At level starts the entries that go through `run_entry` run 0 to 7 times a
frame: the AI's sound lookups (`249c20`, `249d60`), which were 20 to 180
calls a frame, no longer import a store. The reads this note measures
were 80% of `run_entry`'s cost in an Outskirts fight profile taken before
the sound lookups left it (19.5% of the game thread's samples, of which
the object resync was 39%, the AI's crossing in 29%, its scatter 10% and
the players' import 11%).

### Base against new, one run each

| level | median ms | p90 ms | p99 ms | frames over 33 ms |
|---|---|---|---|---|
| 01a_tutorial | 6.4 → 6.4 | 10.0 → 10.0 | 18.1 → 17.4 | 0 → 1 |
| 01b_spacestation | 10.8 → 10.8 | 14.7 → 14.5 | 22.1 → 21.3 | 18 → 15 |
| 03a_oldmombasa | 8.6 → 8.6 | 23.6 → 22.2 | 30.9 → 29.2 | 22 → 18 |
| 03b_newmombasa | 9.3 → 8.7 | 27.9 → 25.3 | 39.1 → 35.6 | 90 → 56 |
| 04b_floodlab | 11.9 → 12.5 | 14.2 → 14.2 | 16.0 → 25.2 | 4 → 17 |
| 05b_deltatowers | 11.8 → 10.8 | 25.8 → 23.5 | 39.0 → 33.0 | 49 → 24 |
| 06a_sentinelwalls | 9.4 → 8.9 | 18.7 → 15.6 | 27.5 → 22.9 | 8 → 9 |
| 06b_floodzone | 14.8 → 14.3 | 39.3 → 38.7 | 50.5 → 48.9 | 552 → 504 |
| 07a_highcharity | 5.2 → 5.1 | 6.0 → 6.0 | 7.4 → 7.4 | 0 → 0 |
| 07b_forerunnership | 8.7 → 8.2 | 32.6 → 29.3 | 42.5 → 38.6 | 232 → 100 |
| 08a_deltacliffs | 7.0 → 6.6 | 10.9 → 10.6 | 14.5 → 13.9 | 4 → 4 |
| 08b_deltacontrol | 9.6 → 9.1 | 11.9 → 11.2 | 15.9 → 14.6 | 5 → 4 |
| all 12 | | | | 984 → 752 |

04b_floodlab's p99 and slow frames in the new run were the machine's: the
slow frames were single frames about 30 ms over their neighbours, and
reruns of both builds (two each, back to back, load average about 3) give

| build | median ms | p90 ms | p99 ms | frames over 33 ms |
|---|---|---|---|---|
| base `bf779cd6d` | 11.9, 11.8 | 14.1, 14.0 | 15.8, 15.8 | 4, 4 |
| new `2aa11ed0c` | 11.5, 11.5 | 13.1, 13.2 | 14.7, 14.8 | 4, 4 |

The gain reaches levels where no AI entry runs (07b_forerunnership: 232 to
100 frames over 33 ms) because the world's callout seam
(`import_object_table_watched`) reads the object table through the same
listed resync after every callout.

### Reproduce

Build each commit with the lab (`h2 lab run --host local --branch <b>
--build-env H2_OPT=2 --perf ...`), then run each level with the variant's
`h2` and image:

```sh
H2_TIER=clang H2_LEVEL=<level> H2_FRAME_STATS=1 H2_FRAME_STATS_CSV=frames.csv \
H2_BOOT_STOP_AT_PRESENT=3000 H2_TIMELINE=trace.json H2_TIMELINE_CATS=hle,frame \
H2_PERF_FROM=level h2 run disc/halo2.iso --out <variant dir>
```

and take the frames from the load's present plus 150.

## 2026-12-02: the callout seam's AI read

Commit `160be29fd`: the seam around the AI row's callouts
(`sim-bridge/src/world.rs`, `import_callout`) reads the AI store back over a
write watch of its own (`import_ai_watched`) instead of whole. A 1000 Hz
profile of the game thread at 06b_floodzone's start (`H2_PROFILE`), base
`2aa11ed0c` against `160be29fd`, share of samples:

| frames | before | after |
|---|---|---|
| `sim_ai::update::ai_update` (the row) | 12.4% | 6.9% |
| `import_callout` | 9.5% | 4.3% |
| the AI read in it (`import_ai`, then `import_ai_watched`) | 8.1% | 2.5% |

The level-start corpus on `160be29fd` (same build settings and machine as
above; the base column is `2aa11ed0c`'s run from the table above, and for
04b_floodlab its reruns):

| level | frames over 33 ms, base | new, run 1 | new, run 2 |
|---|---|---|---|
| 01a_tutorial | 1 | 0 | |
| 01b_spacestation | 15 | 15 | |
| 03a_oldmombasa | 18 | 18 | |
| 03b_newmombasa | 56 | 38 | 49 |
| 04b_floodlab | 4 | 4 | |
| 05b_deltatowers | 24 | 18 | |
| 06a_sentinelwalls | 9 | 7 | |
| 06b_floodzone | 504 | 419 | 431 |
| 07a_highcharity | 0 | 0 | |
| 07b_forerunnership | 100 | 53 | 59 |
| 08a_deltacliffs | 4 | 4 | |
| 08b_deltacontrol | 4 | 5 | |
| all 12 (run 1) | 739 | 581 | |

`2aa11ed0c`'s 06b_floodzone gave 454 frames over 33 ms in a profiled run
the same day, so a single 06b run moves by about 10%. A quarter of the
06b samples are the runner's own dispatch loop (`Runner::run_inner` as
the leaf frame), which no store read explains.
