# Developer tooling experiments not adopted

One row per experiment that lost, with the note that measured it.

| Experiment | Result | Note |
|---|---|---|
| Nightly Rust with Cranelift and `-Zthreads=8` for dev builds | Edit-and-rebuild 8 s to 7 s; one test fails under Cranelift | [2026-11-20-nightly-rust.md](2026-11-20-nightly-rust.md) |
| A zeroed boxed fast-page table on macOS | Eight sparse guests retained 69.45 MiB. A demand-zero mapping held 7.72 MiB. | [Sparse fixture measurements](2026-12-12-test-planning.md#cpu-and-memory-per-sparse-fixture) |
