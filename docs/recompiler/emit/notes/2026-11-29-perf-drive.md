# Build speed and resource use: the ranked plan

Supports [BUILD-CACHE.md](../build-cache.md), [cranelift-tier.md](../../clif/cranelift-tier.md) and [wasm-tier.md](../../wasmgen/wasm-tier.md). Expected gains below are arithmetic on earlier notes and stay estimates until "Measured" has a row.

## 2026-11-29: the plan

Branch `worktree-agent-a55271eaecb604928`, before its measurements.

| Starting figure | Value | Source |
|---|---|---|
| Cold clang build, host only | 658 s; 1001 objects, per file median 5.1 s, p95 11.3 s, max 55.5 s, ten jobs, `-O1 -gline-tables-only` | [build-perf.md](build-perf.md) |
| Clang time by profile | `-O1` 84% of `-O2`, `-O0` 13%, `-fsyntax-only` 5%; front end 11% | build-perf.md |
| Clang time by function | about lines^1.4; handlers of 2000+ lines are about half of it | build-perf.md |
| Front end on `h2 build` | analysis 8.5-39 s (cached), lift 0.2-0.8 s, plan 0.6 s, emit 1.0 s for 505 MB of C | build-perf.md |
| Fast tier, cold | under a minute, not recorded | [cranelift-tier.md](../../clif/cranelift-tier.md) |
| Wasm lift, host | 8.2 s (analyse 7.0); module 136.4 MB, 18,777 functions | [2026-11-29-wasm-retail-boot.md](../../wasmgen/notes/2026-11-29-wasm-retail-boot.md) |

Not proposed again ([not-adopted.md](../../notes/not-adopted.md)): IR-keyed clang
objects; per-image dead FP exception state.

### What can reach 10x

- Fast-tier rebuilds (the agents' loop): yes, with candidate 1.
- The browser's later visits: yes, the lift is skipped (candidate 3).
- A cold clang build at the same code quality on one machine: no. The
  time is the optimiser and backend inside the largest functions; header,
  layout and process changes are bounded near 10%. 10x needs cold `-O0`
  (about 4x) times more machines.
- A browser's first visit: no; analysis is 85% of the lift and serial.

### Ranked candidates

| # | Candidate | Mechanism | Expected gain | Risk | Measure |
|---|---|---|---|---|---|
| 0 | Stage costs (built) | `emit::usage`: CPU and peak RSS per phase, clang CPU, largest peak, five slowest sources; wasm peaks, rounds, section sizes | makes the rest measurable | none | M0 |
| 1 | Fast-tier shard object cache (built, `H2_CLIF_CACHE`) | key: codegen sources, Cranelift, rustc, ISA flags, stem, every owner field's `Debug`; hard link from `H2_OBJ_CACHE`; objects streamed to disk | new `--out`/worktree: compile to 0, leaving about 5 s (lift, plan, keying, 2.3 s link); k changed shards cost k/1001; peak RSS minus the objects | stale object on a key gap: mitigated by hashing every owner field and every crate lowering links | M1 |
| 2 | Smaller handler parts (switch) | `Split` above 1500, parts of 750 | 1 - 2^-0.4 = 24% of half of clang: about 12%; shorter 55 s critical path | more part crossings at run time | M2 |
| 3 | Browser module cache (built) | OPFS entry named by SHA-256 of XBE and lifter | later visits skip the lift | quota (136 MB) | M3 |
| 4 | Cold `-O0` (exists, `H2_OPT_COLD=0`) | non-hot sources at `-O0` | 0.1 + 0.9 x 0.155 = 0.24: about 4x on compiling | cold code slower; needs fps | M4 |
| 5 | No archive step | link pinned objects directly | archive bytes and seconds | linker command lines | M0 lines |
| 6 | Fewer discovery rounds | restart from the first loser, not from scratch | (R - 1)/R of analysis | boundaries change everything | M0 rounds |
| 7 | Smaller wasm | per-construct byte count, then lazy flags, shared helpers | unknown; C's flags were 34% of its bytes | wasm differential test | M0 sizes |
| 8 | More machines | lab hosts compile keyed shards | wall / hosts | toolchain identity | after M4 |
| 9 | Ship retail discovery | function boundaries keyed by XBE hash | first visit minus 7 s | owner's call | n/a |
| 10 | PCH, unity or smaller shards | | under 5%; none on in-function time | | not proposed |

### How to measure

`H2_OBJ_CACHE=~/Library/Caches/h2recomp/obj` unless noted.

- M0: `H2_CLIF_CACHE=off h2 build <disc> --tier fast --out $TMPDIR/perf-fast`;
  `H2_OBJ_CACHE=$TMPDIR/perf-cold-obj h2 build <disc> --tier clang --out $TMPDIR/perf-clang`
  twice (cold, warm); `H2_ISO=<disc> cargo xtask test -p wasmgen -- --ignored --nocapture image`.
- M1: `h2 build <disc> --tier fast --out $TMPDIR/perf-fast1` twice (second:
  0 compiled), then `--out $TMPDIR/perf-fast2` (all reused);
  `cargo xtask test -p clif -p recomp`; boot the cached module with `h2 agent`.
- M3: `bun test` in `play/`; the site with `?boot=lifted` twice.
- M4: `H2_OPT_COLD=0 H2_OBJ_CACHE=$TMPDIR/perf-o0-obj h2 build <disc> --tier clang --out $TMPDIR/perf-o0`, then fps on lab.

## Measured

- 2026-12-01, candidate 5 (no archive step): built. The archive was 465 MB per image dir and was rewritten whole after any change; sizes in [2026-12-01-build-output.md](2026-12-01-build-output.md). Its seconds are not timed yet.
