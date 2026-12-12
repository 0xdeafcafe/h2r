# Test planning time on 2026-12-12

`xtask` at `d77fe70c15` and `4494d34b52`, arm64 macOS, Rust 1.98.1,
Git 2.55.0. The shared machine was busy compiling other crates. Use the
Git command counts to compare work across machines.

| Dry run | Median before | Median after | Git commands before | Git commands after |
|---|---:|---:|---:|---:|
| `-p xtask` | 9.281 s | 0.675 s | 235 | 5 |
| `-p cli` | 13.472 s | 1.832 s | 413 | 5 |
| `-p cli -E 'test(mailbox)'` | 1.750 s | 0.208 s | 2 | 1 |

## Reproduce

Build each revision with `CARGO_INCREMENTAL=0 cargo build --locked -p xtask`
and save the two dev binaries. Run both in the same checkout with the same
working tree and ledger. Time the binaries directly to isolate planning
from building the runner and executing tests.

```sh
GIT_TRACE="$TMPDIR/xtask.trace" target/debug/xtask test --dry-run -p cli
```

Use a fresh trace file per invocation. Repeat each row three times per
binary, alternating which binary runs first. Count Git invocations in
the trace and compare stdout within each pair. The nine pairs produced
identical commands and package selections.

For the CLI, compare the immediate children of each of the 180 package
directories from `git ls-tree HEAD -- <dir>/` with the parent-indexed
entries of `git ls-tree -r -t -z --full-tree HEAD`. All IDs and ordering
matched. The scoped source scan found the same 1,242 lines as filtering
the full scan to those directories.

## Sparse guest setup and test execution

The first run uses the integration groups in `410c435e23`. The second
adds the sparse memory changes in `90548396a0`. Each run uses the same
five packages on the shared Mac, with four build jobs and four test
threads. These are individual observations under concurrent build load.

```sh
CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 NEXTEST_TEST_THREADS=4 cargo xtask test --no-ledger -p live-server -p kernel -p runtime -p emit -p xtask
```

Save `target/nextest/xtask/junit.xml` after each run. Compare the root
elapsed time and each case by suite and name. These times exclude compilation,
test discovery and doctests. The grouped targets were present in both runs.

| Test | Before (s) | After (s) |
|---|---:|---:|
| Entire nextest run | 676.261 | 275.676 |
| `a_preempt_request_at_every_access` | 237.351 | 51.735 |
| `inline_accesses_match_the_helper_path_at_every_width_and_edge` | 177.325 | 53.946 |
| `every_transfer_limit` | 96.895 | 20.236 |
| `tier_matches_the_interpreter_on_random_states` | 78.356 | 84.208 |

All 1,497 original cases passed in both runs. The second run also passed
`window::tests::empty_chunks_retire_both_held_and_outside_pages`.
Each run passed three doctests and skipped 21 tests and one doctest.

A two-second CPU sample of the inline access test showed
`Guest::prepare_fast_pages` rebuilding the window. The initial table
uses the current mappings directly. When a window refresh encounters an
empty chunk, it retires aliases and clears complete bitmap words together.

## CPU and memory per sparse fixture

On the same Mac, compare the runtime at `f7a02d7fe2` and `5bfd1ac1a3`.
Use the latter's `crates/runtime/runtime/examples/sparse_guests.rs` in
both builds. Each invocation creates 128 guests, prepares a small executable
and writable mapping per guest and checks the stored word.

```sh
CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo build --locked -p runtime --example sparse_guests
/usr/bin/time -lp target/debug/examples/sparse_guests 8
```

Repeat with argument `1`. Report medians of three runs at each batch size,
alternating which binary runs first. CPU is user plus system time. RSS is
maximum resident set size divided by 1,048,576.

| Guests held together | Wall before / after | CPU before / after | RSS before / after |
|---|---|---|---|
| 1 | 2.66 / 0.06 s | 1.96 / 0.03 s | 12.92 / 3.41 MiB |
| 8 | 4.53 / 0.10 s | 2.74 / 0.06 s | 72.45 / 7.72 MiB |

The earlier zeroed boxed slice trial left eight guests at 69.45 MiB
against 71.97 MiB. The macOS mapping leaves untouched table pages
uncommitted. These measurements cover sparse runtime fixtures only.
Full game mappings and other platforms need separate measurements.

## Planning footprint

Compare the dev runner at `f7a02d7fe2` with the metadata and Git buffer
changes in `a23668fb24`. The second binary predates the independent
compact command in that commit. Repeat the three paired dry runs above
under `/usr/bin/time -lp` and divide peak memory footprint by 1,048,576.

| Selection | Footprint before / after |
|---|---|
| Filtered CLI | 8.28 / 3.39 MiB |
| xtask | 11.70 / 6.86 MiB |
| CLI | 13.11 / 7.28 MiB |

All nine pairs gave identical output. For CLI, maximum RSS including
children was 36.41 / 36.02 MiB and CPU was 4.19 / 4.24 s. The smaller
parser improves the runner's footprint. The measurements provide no
evidence of another CPU saving in this step.

## Retained build output

At `a23668fb24` measure a single idle worktree target on the Builds
volume. Use `du -sk` on the resolved directory before and after both
passes. Preview the candidate list for each pass before applying it.

```sh
target/debug/xtask prune --dry-run
target/debug/xtask prune
target/debug/xtask prune --compact --dry-run
target/debug/xtask prune --compact
target/debug/xtask prune --compact --dry-run
```

Regular pruning removed 330 units (2,680 MiB). Compacting removed 503
more (7,216 MiB). The next preview listed zero candidates. The target
fell from 43,916,856 to 33,766,152 KiB, a reduction of 9.68 GiB.

APFS clones may share physical blocks. An older feature combination
can require a rebuild. Rerun the touched suites after compaction to
check retained outputs and the rebuild path.
