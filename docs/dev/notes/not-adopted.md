# Developer tooling experiments not adopted

One row per experiment that lost, with the note that measured it.

| Experiment | Result | Note |
|---|---|---|
| Four codegen units for Studio tests | 467 s against 271 s with Cargo's default | [Studio tests](#studio-tests-on-2026-12-17) |
| 256 codegen units for Studio tests | 470 s against 338 s with Cargo's default | [Studio tests](#studio-tests-on-2026-12-17) |
| Nightly Rust with Cranelift and `-Zthreads=8` for dev builds | Edit-and-rebuild 8 s to 7 s; one test fails under Cranelift | [2026-11-20-nightly-rust.md](2026-11-20-nightly-rust.md) |
| `opt-level = 1` for Studio's tests on GitHub | The build went from 16 to 38 min with the workspace at 1, and lost its runner with `studio` alone at 1; the tests took 44% less | [2026-12-29-ci-speed.md](2026-12-29-ci-speed.md#settings-tried-on-studios-tests) |
| A compiler cache written by the integration branch | 1.46 GB and 163 read errors in its first run; no saving measured | [2026-12-29-ci-speed.md](2026-12-29-ci-speed.md#studio-on-a-machine-of-its-own) |
| A zeroed boxed fast-page table on macOS | Eight sparse guests retained 69.45 MiB. A demand-zero mapping held 7.72 MiB. | [Sparse fixture measurements](2026-12-12-test-planning.md#cpu-and-memory-per-sparse-fixture) |

## Studio tests on 2026-12-17

The [Studio archive](../build-speed.md#5-the-gate) at `ee6d28df07` ran
twice per macOS job on three arm64 CPUs with 7 GiB of RAM and Rust 1.98.1.
Each pair used one checkout, one target directory and four Cargo jobs.
Only the Studio test target rebuilt on the second pass.

| Actions job | First build | Second build | Peak footprint in order |
|---|---|---|---|
| [#39](https://github.com/0xdeafcafe/h2r/actions/runs/50118327572) | 4 units, 466.8 s | default, 270.5 s | 9.54 GB, 8.51 GB |
| [#38](https://github.com/0xdeafcafe/h2r/actions/runs/50112980769) | default, 337.5 s | 256 units, 469.8 s | 8.33 GB, 8.07 GB |

Run the linked archive command with incremental compilation off.
For the numbered pass only, set `codegen-units` under
`[profile.test.package.studio]` in `.cargo/config.toml`. Compare the
`studio` library test row in Cargo's timing report and the peak memory
footprint from `/usr/bin/time -l` around that rustc invocation.

The default won in both orders. The 256-unit build used slightly less
memory but took 132 seconds longer. Each configuration ran once per
pair, so the times cannot predict a local build.
