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
