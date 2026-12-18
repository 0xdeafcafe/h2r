# Rust build measurements

Status: Design.
Code: `Cargo.toml`, `crates/tools/xtask`.
Switches: [Build settings](../runtime/switches.md).

| Scope | Guide |
|---|---|
| Profiles and tests | [Rust build and test speed](build-speed.md) |
| Local build storage | [Worktree caches](build-worktrees.md) |

## What the target directory shows

Read from a 70 GB shared target directory on 2026-11-20 (52 GB in
`debug/deps`, 16 GB in `incremental.kache-auto`):

| Observation | Number |
|---|---:|
| Test executables kept in `deps` | 757 files, 20.6 GiB |
| `.dSYM` bundles in `deps` | 347, 10 GiB; the newest minutes old |
| `d3d` test executables, one build | 50, 1.5 GiB (30 MiB each) |
| `live-server` test executables, one build | 40, 2.5 GiB (63 MiB each) |
| `boot` test executables, one build | 16, 0.6 GiB (largest 215 MiB) |
| Feature sets `boot` was compiled with in 36 hours | 5 |
| Profile settings `boot` was compiled with | 4 |
| Third-party crates compiled with more than one feature set | 79 |

Three things follow.

**Links and executables dominate the test loop.** Each test executable
statically links its whole dependency tree. A one-line change to `d3d`
relinks 50 executables of 30 MiB.

**The same crate is compiled several times with the same code.** `boot`
appears as `["default", "gpu", "local-io", "movie-playback"]` (from
`cargo test -p boot`) and as `["gpu", "local-io", "movie-playback"]` (from
`cargo test -p cli`, which turns the three on one by one). `input`,
`agent`, `bink-hle`, `hooks` and `dsound` show the same pair. Cargo
resolves features over the packages named on the command line, so every
separate `cargo test -p X` can build its own copy of everything `X`
shares with the others. `syn` has 7 copies and `tokio` 4.

**Something still produces `.dSYM` bundles.** Cargo's macOS default is
unpacked debug info, which never runs `dsymutil`, yet the `h2` binary got
a 602 MB bundle on its last link. See "Check first".

The directory holds one path hash for `boot`: cargo does not put the
checkout's path in a workspace crate's artifact name. Two checkouts
building into one target directory therefore overwrite each other's
files, and cargo decides freshness by comparing file times, which is how
a second checkout can be served the first one's build.

## Measurement plan

Run on a quiet machine, in one checkout moved between the two commits
with `git checkout --detach`, into a scratch target directory so old
artifacts do not blur the sizes. "Before" is
`origin/master` at `100f13cef`; "after" is `build-1120`. Each timing is
taken twice: cold (the scratch target deleted; kache as it is) and warm
(the same command again after touching one file). Record `du -sh` of
the target after each step. The exact commands are in
`build-speed-commands.md` in the coordinator's keep directory, and
repeated here in short.

### Check first

1. **Is `dsymutil` still running?** After any test build on
   `build-1120`: `find $T/debug/deps -name '*.dSYM' -newer $STAMP | wc -l`.
   If it is not zero, something overrides the profile (an environment
   variable, or the rustc wrapper rewriting the flag). Find it before
   measuring anything else: on a 400 MB binary `dsymutil` costs more
   than the link.
2. **Does `PATH` still rebuild `boot`?**
   `cargo check -p cli` then `PATH="$PATH:/nonexistent" cargo check -p cli`.
   Before: `movies`, `bink-hle`, `boot` and `cli` compile again. After:
   nothing does.

### Then

| # | What | Command (before and after) | Compare |
|---|---|---|---|
| 3 | Test builds of the merged crates, cold | `cargo build --locked --tests -p live-server -p kernel -p runtime -p emit` | wall time, executables in `deps`, `du -sh` |
| 4 | Relink after an edit | `touch crates/live/live-server/src/lib.rs`, then repeat step 3 | elapsed time and number of links |
| 5 | Same tests, same results | `cargo xtask test --no-ledger -p live-server -p kernel -p runtime -p emit` | passed and ignored counts, plus one guard test per crate |
| 6 | Flakes from sharing a process | `cargo test -p live-server --test it` ten times | every run passes |
| 7 | Dependencies without debug info | `cargo build -p cli`, cold, then `touch crates/apps/cli/src/main.rs` and again | size of `deps/*.rlib`, link time of `h2` |
| 8 | The sweep as one command | a loop of `cargo test --no-run -p X` against one `cargo test --no-run -p X -p Y ...` | wall time, and copies per crate: `ls deps \| sed -E 's/-[0-9a-f]{16}.*//' \| sort \| uniq -c \| sort -rn` |
| 9 | nextest against `cargo test` | `cargo nextest run -p ...` against `cargo test -p ...`, both after `--no-run` | wall time of the run alone |
| 10 | Where a build's time goes | `cargo build -p cli --timings` | the `boot` and `cli` bars and the link, in `target/cargo-timings` |
| 11 | The cache ignores the checkout's path | `cargo test --no-run -p xbe` in two checkouts of one commit, each with an empty target directory | `kache explain xbe` after the second: a hit |
| 12 | A persistent target against a fresh one | `cargo xtask test` on branch A, then branch B, in one worktree moved with `git checkout --detach`; then branch B in its own worktree with an empty target | wall time of B's run both ways, `du -sh` of both targets, and "copied" in `kache stats` |
| 13 | The ledger | `cargo xtask test` twice on one commit; then on a branch rebased over a master that moved in a crate it does not depend on | second run: every package from the ledger; after the rebase: only the packages whose inputs changed run |
| 14 | xtask fails loudly | `cargo xtask test --disc` with no disc and `H2_XBE` unset; a scratch test that sleeps past the `xtask` profile's limit; a branch with a compile error | exit status 1 each time, the step `FAIL` with its reason; the sleeping test killed and named |

## Expected gains

These are estimates from the counts above.

- **Merged test binaries.** A change to `d3d` or anything under it links
  14 executables instead of 50; a test build of `d3d` keeps about
  0.5 GiB of executables instead of 1.5 GiB per build. `h1-objects` and
  `h1-convert` go from 43 links to 2 on every disc run. Link time is
  roughly proportional to executable size, so expect the link part of a
  `d3d` test build to fall by about two thirds.
- **`PATH`.** When two shells differ, this removed a full `boot` and
  `cli` recompile per switch, the most expensive thing in the
  workspace. When they do not differ, nothing.
- **No debug info.** Smaller `deps` (line tables are typically a tenth
  to a fifth of an unoptimised rlib), shorter links, and no kept object
  files or `.dSYM` bundles: about 12 GB less per target directory.
- **One command for a full sweep.** Removes the duplicate compiles of
  `boot`, `hooks`, `input`, `agent`, `dsound` and `bink-hle`, and of
  the 79 third-party crates with several feature sets. Likely the
  largest saving in a cold sweep of everything, and it costs nothing to
  try.
- **Pool slots.** Turn "a new worktree" from a pass over every crate
  (1.2 s each even when the cache has it) into a rebuild of what the
  branch changed, and end the stale-artifact failures. Disk goes from
  an unbounded shared directory to two bounded ones.
- **Affected crates.** A branch that changes `d3d` tests the 15 crates
  that can see the change, instead of a fixed list of 16 that may not
  include them; one that changes only `d3d`'s tests, 1. A change to
  `tags` still tests 45: the graph is wide at the bottom.
- **The ledger.** A branch tested again after a rebase, or two lanes merged
  into an integration branch, rerun only the steps whose inputs
  changed. With the old whole-tree key that was never.

## Follow-ups, ranked

1. **Group more integration tests.** Review `boot`, `xapi` and `hooks` for
   tests that can share a process. Check global state such as installed
   hosts and recovery handlers before grouping files.
2. **Measure link cost.** Compare Cargo timings and executable sizes for
   a test rebuild with warm dependencies.
3. **Split `boot`.** With incremental compilation off, any edit under
   `boot` compiles 155,000 lines, then `cli`. Its modules fall into
   groups that could be crates of their own, cached and compiled in
   parallel: the Halo 1 glue (`h1_ai_control`, `h1_conversation`,
   `h1_hud_text`, `h1_command_atoms`, about 16,000 lines), theater
   (`theater`, `theater_ui`, 11,000), the native renderer glue
   (`native_*_glue`, `d3d_glue`, `layout_glue`, 12,000), and the menu
   screens (`list_class`, `mods_screen`, `map_select`, `skulls*`,
   `campaigns`, `cheats`, 18,000). Start by mapping which modules use
   `crate::` items of which others; the split follows the leaves.
4. **Make `cli` a library with a thin `main.rs`,** and move the Live
   art pipeline (`live_models`, `live_geometry`, `live_art` and their
   tests, 15,000 lines) into its own crate. Today every test build
   compiles the 77,000 line binary crate twice.
5. **Take the commit hash out of `app`.** A small crate that only
   `cli`'s `main.rs` reads would stop every commit and checkout from
   recompiling `app` and `cli`. Worth it only after 4.
6. **Stop hashing `Cargo.lock` into `boot`'s build script** for the
   hashes that do not need it, so adding a dependency elsewhere does
   not recompile `boot`.
7. **Optimise more in dev,** if test run time (not build time) is
   still the cost after the above. Candidates, each to be measured with
   `--config 'profile.dev.package.NAME.opt-level=2'`: `naga`,
   `wgpu-core` and `wgpu-hal` (shader and pipeline work in the `d3d`
   and `gfx` tests), `cranelift-codegen` and `regalloc2` (the fast
   tier), and the data crates the disc tests spend their time in
   (`h1-map`, `h1bitmaps`, `h1models`, `map`, `tags`, `mopp`). That last
   group would let the disc tests run in the dev profile instead of
   needing a second, release, set of artifacts. Also
   `[profile.dev.build-override] opt-level = 3` for the proc macros
   (841 serde derives, sqlx's macros).

## Considered and not done

- **A different linker.** Apple's linker has been the fast one since
  Xcode 15; `ld64.lld` is not reliably faster and is one more thing
  between the build and `libloading`, frameworks and code signing. With
  fewer, larger test binaries the link matters less. If item 10 shows
  links dominating, try
  `--config 'target.aarch64-apple-darwin.rustflags=["-Clink-arg=-fuse-ld=/opt/homebrew/bin/ld64.lld"]'`
  in a scratch target (changing `rustflags` rebuilds everything).
- **`incremental`.** kache owns this setting and overrides the profile;
  `CARGO_INCREMENTAL=0` turns it off, which [agents use](build-worktrees.md#6-agents-and-the-caches).
  What its 16 GB `incremental.kache-auto` directory buys is a question
  for `kache explain boot` after an edit, not for `Cargo.toml`.
- **`codegen-units`.** Left at cargo's default. More units would not
  help a 10 core machine that is already saturated by parallel crates.
- **`resolver = "3"`.** It changes how versions are chosen for a
  minimum Rust version, not how features unify.
- **A workspace-hack crate (cargo-hakari).** It would force one feature
  set for third-party crates, which also pushes the desktop features
  into the host build, the one feature set that must stay separate.
  Running a full sweep as one command gets the same unification with no
  crate to maintain. `resolver.feature-unification = "workspace"` in
  cargo's config would do the same; check whether this cargo has it as
  a stable setting before relying on it, and apply it with `--config`
  to the sweep only.
- **Separate target directories per feature set.** Cargo already keeps
  the host and desktop builds side by side under different hashes; a
  second directory would only duplicate the third-party crates.
- **Duplicate dependency versions.** `Cargo.lock` has 60 names with two
  or more versions (four `windows-sys`, three each of `getrandom`,
  `hashbrown`, `rand`, `rand_core`). Nearly all come from third-party
  crates' own requirements and are small; the ones under our control
  (`thiserror` 1 and 2, `tungstenite` 0.26 and 0.29, `sha2` 0.10 and
  0.11) are worth aligning when those crates are next touched, not as
  a project.
- **The Cranelift codegen backend and `-Zthreads`.** Both need a
  nightly compiler. Measured: an edit-and-rebuild goes from 8 s to 7 s,
  and one test fails under Cranelift
  ([notes/2026-11-20-nightly-rust.md](notes/2026-11-20-nightly-rust.md)).
  The build stays on stable rustc from Homebrew.
