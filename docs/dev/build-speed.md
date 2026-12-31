# Rust build and test speed

The Rust build and test loop uses a compiler cache, one target directory
per worktree and one nextest run for the affected packages. Cargo links
each integration test target separately. Grouping test files under one
target reduces both link work and the size of the test build.

The game image has its own clang pipeline.
See [build cache](../recompiler/emit/build-cache.md) and
[build measurements](../recompiler/emit/notes/build-perf.md).

## Playing a fix quickly

`cargo run --profile play -p cli -- play <iso>` builds an optimised `h2` that is incremental and split into 256 codegen units (`[profile.play]` in `Cargo.toml`). A one-line change in a large crate such as `game` recompiles only the units it touches. Frame-time numbers still come from release builds on the lab.

`CARGO_INCREMENTAL=0`, which `scripts/agent-build` sets, wins over the profile: a `play` build under it is not incremental. The one exception is `engine-loop`, the profile Studio's **Rebuild the game** uses ([its page](../apps/studio/engine-loop.md#the-builds-profile)): `scripts/agent-build` turns incremental state back on for that profile, so agents keep it too.

`cargo build --profile dock -p studio --bin h2studio` builds the Studio you
keep open to work in: optimised, with no debug checks. A dev build draws the
same pages much more slowly. Build `level-view` and `h2` in the same
profile and put them beside it, since Studio starts both.

Use `just mac-play profile=dev` for quick behaviour checks. To keep rebuilding
in the same Cargo profile as you edit, run the matching binary with
[`h2 play --watch --profile dev`](../apps/app/app-follow.md#watching-the-checkout-h2-play---watch).
Reuse the same clang image directory across both commands.

The [build iteration plan](build-iteration-plan.md) covers matched edit timings,
crate dependency changes and live reload.

### Boot check

`scripts/boot-check [seconds] [level]` boots the windowed game (at the main menu, or straight into `level`, e.g. `05b_deltatowers`) on the fast tier and reports the first crash:

| Step | What runs |
|---|---|
| Build | the play-profile `h2`, then `h2 build --tier fast` into `/Volumes/Builds/h2recomp/image` |
| Run | `h2 play` until the guest thread exits or the time runs out (120 s by default) |
| Report | the panic line and `CRASH`, or `still running`, with the log at `$RUSH_KEEP/boot-check.log` |

It refuses to start while another `h2 play` runs. Headless `h2 run` and `h2 serve` have no native renderer, so they do not reproduce render crashes.

`scripts/xbox-boot-check.sh MAP...` plays map files written for the original Xbox with what this build adds off ([xbox-export.md](../apps/studio/xbox-export.md#tried-on-the-originals-loader)).

Two sweeps run the same build over many levels, one game at a time, and write a `summary.tsv` beside one log per level:

| Script | What it plays | What it reports |
|---|---|---|
| `scripts/bot-sweep [out] [map ...]` | one headless 8-bot Slayer match per multiplayer map (`h2 sim run`, unpaced, 5,400 ticks) | exit, ticks played, gap count, first panic; `gaps.txt` lists every distinct gap line over all maps by count |
| `scripts/symptom-sweep [out] [level ...]` | the drawn game per level: 5 s walking forward and firing | crash, mean fps, the mixer's peak and loudness over 3 s (`audio.meter`), gap and particle refusal counts |
| `scripts/campaign-sweep [out] [level ...]` | each campaign level (Halo 2's, or `CAMPAIGN_SET=halo1`/`all`) rendered without audio and unpaced on the clang module (`CAMPAIGN_TIER=fast` for a quick check), god mode and infinite ammo, a Clanker brain on the player's seat walking the level's route (`campaign.route` into `player.bot`) for `CAMPAIGN_SECONDS` (240) | crash, map ticks reached and their rate, the map at the end, waypoints reached of the total, skips, replans, deaths, gap count, first panic; `<level>.progress.tsv` samples the route every `CAMPAIGN_SAMPLE` s (10); `gaps.txt` as `bot-sweep` |

See [Rust build measurements](build-measurements.md) for target sizes,
the measurement plan and follow-up work.

## What changed

### Dev profile (`Cargo.toml`)

- `[profile.dev] debug = false`: no crate carries debug info in a dev
  build, workspace crates included. Every rlib is smaller and every link
  reads less. A panic still prints its file and line (that comes from the
  panic location, not debug info); a backtrace names functions but not
  their lines.
- With line tables, macOS keeps debug info unpacked: each codegen unit's
  object file stays in `deps` beside the rlib, and test executables got
  `.dSYM` bundles. In the `main` target that was 6.9 GB of objects (4,208
  of them `game`'s) and 5.4 GB of bundles, none of it shared through
  kache. With no debug info there are neither.
- `opt-level = 3` for `miniz_oxide`, `zlib-rs`, `flate2`, `fdeflate`,
  `png`, `zune-jpeg`, `ruzstd`, `crc32fast`, `adler2`, `simd-adler32`,
  `sha2` and `xma`: small codec and checksum crates that tests and dev
  builds push whole images, maps and a Halo 3 import's sounds
  through. They compile in seconds either way and are the classic 10 to
  50 times slowdown at `opt-level = 0`.
- `opt-level = 3` for the crates every frame of Studio's interface runs
  through: `dear-imgui-*`, `dear-imguizmo*`, `wgpu`, `wgpu-core`,
  `wgpu-hal`, `resvg`, `usvg`, `tiny-skia*` and `ttf-parser`. They are
  third-party, so they compile once.
- `opt-level = 2` for `forge-shapes`, `sky-edit`, `h1-assets` and
  `building-chunks`, and for `building-kit`, `level-read`, `mesh-edit` and
  `structure-pack`: a New map's ground, its sky, its packed pictures, and
  the structures the Building tool cuts from a level and its tries with
  them, which take minutes of a dev Studio's work on a map at
  `opt-level = 0`.
- `opt-level = 2` for `ui-raster`, the UI preview's canvas and blur
  (`crates/formats/ui-raster`). The tests that render every UI screen
  state (`game::core_whole_game_tests::ui_kit_screens`' `every_state_draws` and
  `preview_and_check_against_the_disc`) spend their time in its fills,
  blends and blur, which took minutes at `opt-level = 0` in `game`. The
  crate has no dependency on `game` and compiles in seconds, so the tests
  run with the ordinary ones.
- `opt-level = 2` for `scenario-core`: every level Studio and `level-view`
  open goes through it, and it tests each collision surface against the
  drawn triangles and traces the opening camera's sight lines.
- To find what a run spends its time on, read the slowest tests from
  `<target>/nextest/xtask/junit.xml` (each `testcase`'s `time`), then
  `sample <pid>` a long one to see which functions are hot.

The profile settings change every crate's fingerprint once, so the first build
after this lands is a full rebuild.

### Loose content

A native `dev` or `play` cargo build reads the checkout's `content/` folder at start, so a content edit rebuilds no Rust. Every other build bakes `content/<id>/` into `h2`: `release`, a cross build for a device or the Linux host, and a Buck build (`crates/apps/boot/build.rs`; [studio-redesign.md](../apps/studio/studio-redesign.md), "How the game consumes packages").

### Build scripts

`crates/formats/movies/build.rs` and `crates/platform/bink-hle/build.rs`
find `ffmpeg` on `PATH` and track the executable. Changing shells leaves
`boot` and `cli` fresh. After installing ffmpeg, touch the build script.

- `crates/runtime/recomp/build.rs` names every file it hashes. It includes
  the lockfile entries reachable from each build stamp's inputs.
- `crates/tools/workspace/build.rs` hashes the campaign card compiler, the
  map and tag encoders, the multiplayer slot layout and `Cargo.lock` for
  the rewritten main menu cache. Only the package builder needs this key.
  `crates/extensions/game-core/build.rs` packages the announcer clips and
  retail screen samples.
- `boot` bakes `content/` except in native `dev` and `play` builds.
- `crates/apps/app/build.rs` bakes the commit and build time for the
  application. When both revision fields are supplied, it skips Git
  and watches only the source and build inputs.
- `crates/formats/tags/build.rs` follows `schema.rs` and itself.

### Grouped integration tests (`tests/it.rs`)

Each participating crate sets `autotests = false` and declares a shared
`[[test]]` named `it`. Cargo compiles the harness in `tests/common/mod.rs`
once for the group. Each test file imports its helpers from `crate::common`.
Feature gates such as `#![cfg(feature = "conformance")]` apply to the module.

| Crate | Files in `it` | Separate targets | Reason for separate targets |
|---|---:|---:|---|
| `live-server` | 47 | 0 | Each router harness owns its state and temporary directory |
| `emit` | 18 | 10 | OS probes, flat RAM, shared fixtures, timing and compiler settings |
| `kernel` | 16 | 6 | Global allocator, hooks, timing, shared fixtures and disc runs |
| `runtime` | 12 | 6 | ABI and symbol probes, timing and process-wide fault handling |

The same pattern applies to `engine`, `native-render`, `tags`, `tag-repo-build`,
`h1-objects`, `h1-convert` and `forge-build`.

Register each new file in `tests/it.rs` with `#[path = "name.rs"] mod name;`.
For tests that require a separate process or a specific binary name, add a
`[[test]]` with an explicit path in the package manifest instead.
The guard in `scripts/it_guard.rs` checks for omissions.

Under libtest, tests in a group share a process. Nextest starts a process
per test and keeps the fixture and timing groups in `.config/nextest.toml`.
Filter by module to run one file's tests.

```sh
cargo xtask test -p live-server -E 'test(/^relay::/)'
cargo xtask test -p kernel -E 'test(/^scheduler::/)'
```

For a test in a library module, `--lib` keeps nextest from linking examples
and integration binaries. The selection applies to both tiers and the
cleanup list. It skips doctests, separate package disc steps and the test
ledger. Use the full package run for integration coverage.

```sh
cargo xtask test --lib --disc -p boot -E 'test(boot_hooks_wrap_the_native_callbacks_in_every_profile)'
```

### Dependency edges

`live-telemetry` names `engine` only for `engine::objectives`, which
does not need `engine`'s `runtime-glue` feature, so it no longer turns it
on (a `-p live-telemetry` build leaves out `runtime`, `mopp` and the
guest-boundary glue).

`campaign-cards` builds the main menu pictures and multiplayer slots without
the game. Boot supplies the high-resolution picture callback. The package
builder in `tools/workspace` still uses `game-core` for UI compilation,
font transforms, preview overrides, the campaign size check and font
capture, all under its feature `game` (on by default). The importers take it
without ([import-check.md](../tools/import-check/import-check.md)). See [the dependency cuts](project-architecture.md).

`scene-extract`, `hot-tags`, `bots` and `h1-campaign` use `engine`
for a few constants and layouts; `engine` is 22,000 lines, so they are
cheap to keep.

### One feature set

`h2` and `h2studio` share one build. `cargo h2 …` builds `cli` alone
(`cargo run` takes one `-p`); `h2 update`, `cargo h2-all` and `just
update` build `-p cli -p studio -p level-view` together. Cargo resolves features over the
packages named, so a crate both reach with other features in the two
builds compiles twice, and so does everything above it (`boot`,
`game-render`, `cli` itself). On macOS the two resolve the same features for every
crate in h2's build:

| Dependency edge | Feature selection |
|---|---|
| only `default` (`boot`, `game-render`) | Studio takes `default-features = false` and the features h2 desktop turns on (`crates/apps/studio/Cargo.toml`) |
| more than h2 (`scenario-edit`'s `native-preview`, the AppKit and CoreGraphics features, tiny-skia's `bytemuck/aarch64_simd`, tempfile's `rustix` `default`, code-edit's `regex` `default`, toml_datetime's `serde`) | cli's `desktop` turns them on too (`crates/apps/cli/Cargo.toml`; the objc2 crates as macOS-only deps) |

Studio runs texture model inference through `texture-upscale-run` over
private pipes. `h2 update` and the installers build the helper in a
separate Cargo invocation. This keeps Burn and its backend features out
of both desktop graphs. When building with `cargo h2-all --release`,
build the helper beside the desktop programs with
`cargo build --locked --release -p texture-upscale-run`.

The host build (`--no-default-features --features host`) has no
`desktop`, so none of this reaches it.

`cargo xtask features-match` guards it
(`crates/tools/xtask/src/features_match.rs`): it runs `cargo tree -p cli`
and `cargo tree -p cli -p studio -p level-view` (normal edges, the host target or
`--target`) and fails, naming each crate and the features Studio adds,
when a crate in h2's build differs. Crates only Studio reaches are not
compared. CI runs it on macOS on every push (`.github/workflows/ci.yml`,
`Types (features)`). When it fails, fix the edge the same way: Studio
takes named features, or h2's `desktop` turns the extra ones on.

### The offline tools in their own binary (`h2-tools`)

The map, tag and script tools (`firefight kit`, `forge build`, `rules`,
`variants`, `tags`, `hud`, `shader` and the rest) are a second binary,
`crates/apps/h2-tools`, which depends on format and tool crates only: no
runtime, renderer, audio or agent server
([cli-tools.md](../apps/h2-tools/cli-tools.md)). `h2 <tool>` runs it with the
same words. A change to a tool, or to a crate only the tools use
(`firefight-kit`, `forge-build`, `hud-kit`, `superbounce`, `lsp-server`),
relinks `h2-tools` and leaves `h2` alone.

`cargo h2-tools <tool>` builds and runs that binary only. `cargo h2 <tool>`
builds `h2` first, then runs `cargo run -p h2-tools`: cheap when nothing
`h2` links changed, the whole `h2` link when something did. `firefight-kit`
and `scenario-edit` are still under `h2` through `boot`'s `test-maps`
feature (the agent's `maps.test.*`), so after a change to either, `cargo
h2-tools firefight kit <map>` is the command that skips the game's link.
The saving is not measured.

### nextest (`.config/nextest.toml`)

`cargo nextest run` runs each test in its own process and spreads the
tests of all binaries over the cores at once; `cargo test` runs one
binary at a time, so a binary with two tests uses two cores. The config
reports every failure instead of stopping at the first, keeps tests
that read discs to four at a time, and runs timed tests one at a time.
Doctests still need `cargo test --doc`.

`cargo xtask test` runs the tests through nextest (section 5). nextest
is not a pure win here. A file whose tests share an expensive fixture
through a `OnceLock` (the C library `emit/tests/native_x87.rs` compiles,
the oracles in `engine`'s `sim_*_differential`) builds it once per test
instead of once per file. The disc tier's differential steps run under
`cargo test` for that reason.

## Many worktrees, many agents

[How worktrees share a compiler cache](build-worktrees.md#many-worktrees-many-agents)

### 1. Cache hits across worktrees

[Configure kache and diagnose misses](build-worktrees.md#1-cache-hits-across-worktrees)

### 2. Target directories

[Seed a target from a warm build](build-worktrees.md#2-target-directories)

#### Stale test executables

[Clean up test executables after a local run](build-worktrees.md#stale-test-executables)

#### Older copies of workspace units

[Preview which compiled units Cargo can discard](build-worktrees.md#older-copies-of-workspace-units)

#### The Builds volume

[Manage space on the Builds volume](build-worktrees.md#the-builds-volume)

#### After every build

[Run the automatic cleanup sweep](build-worktrees.md#after-every-build)

### 3. Test only what changed

`cargo xtask affected` prints the packages a branch can have changed,
one per line (`crates/tools/xtask/src/workspace.rs`):

    cargo xtask affected                    # against origin/master
    cargo xtask affected --base master --why

It takes the files that differ between the merge base with `--base` and
the working tree (committed, staged, unstaged and untracked), maps each
to its package by the manifest directories `cargo metadata --no-deps`
reports, and adds every workspace package that builds against one of
those. The runner deserializes only package paths, names, local
dependencies, target details and workspace directories. To find the
owner of a file it walks up its parent directories to the first package.
The rules:

- A change under a package's `tests/`, `benches/` or `examples/`
  affects that package only.
- A package that only dev-depends on a changed package is added, but
  its own dependents are not.
- A file outside the packages counts for the packages whose sources
  name it: `include_str!("../../../docs/graphics/d3d.md")` in a `d3d`
  test, `#[path]` into another crate's `tests/common`, the runtime's
  ABI header. A change to `docs/graphics/d3d.md` tests `d3d`.
- The root `Cargo.toml`, `Cargo.lock`, anything under `.cargo/`,
  `.config/nextest.toml` and `rust-toolchain*` affect every package.
- A changed file that belongs to no package and is named by none is
  listed (`--why` prints them on stderr). It is not tested by cargo,
  and xtask says so.

`Workspace::outside_inputs` follows relative build script inputs, wrapped
includes and manifest joins. `TEST_READS` lists directory walks and
paths assembled at run time, including the CLI source and docs scan,
Studio content, lighting and sky fixtures, source checks and Xbox portal
scripts. Add dynamic reads there. `runtime_programs` adds tests of other
executables as development edges, including CLI forwarding to
`h2-tools` and `h2-lab`. A program in its own package already shares
the package tree.

After a fix, rerun only what failed rather than the whole package:

    cargo xtask test --failed               # the last run's failed tests
    cargo xtask test -p game -E 'test(mailbox)'

`--failed` reads the last run's JUnit report
(`target/nextest/xtask/junit.xml`) and runs each failed test in its own
package; `-E` passes a nextest filterset. A filtered run skips doctests
and records nothing in the ledger, since it proves only some tests.

### 4. The test ledger

The ledger reads file and directory IDs together with one
`git ls-tree -r -t -z` at HEAD. It hashes each dependency's immediate
children in Git order, excluding test-only entries and nested packages.

With `-p`, xtask scans Rust sources for outside inputs only in the selected
packages and their test dependencies. An explicit selection without the
ledger skips the scan. Automatic selection scans the whole workspace so
a change to a shared file reaches every reader. See the
[test planning measurements](notes/2026-12-12-test-planning.md).

xtask records passes in `xtask-ledger` in the cache directory
([storage.md](../runtime/vfs/storage.md#host-directories);
`~/Library/Caches/h2recomp/xtask-ledger` on a Mac), one file per key
(`crates/tools/xtask/src/ledger.rs`). A package's key covers what its
test run can depend on:

- the package's own git tree;
- the trees of every workspace package its tests build against,
  without their `tests/`, `benches/` and `examples/`;
- the outside files those packages name;
- the root `Cargo.toml`, `Cargo.lock`, `.cargo/`, `.config/nextest.toml`
  and the toolchain file;
- the command, `rustc -vV`, the machine, and the environment that
  changes builds or tests (`RUSTFLAGS`, `RUSTDOCFLAGS`,
  `CARGO_ENCODED_RUSTFLAGS`, `CARGO_PROFILE_*`, `CARGO_BUILD_*`,
  `H2_*`, `H1_*`).

Two checkouts with the same key build and test the same thing, so a
pass in one is a pass in the other: a lane rebased onto a master that
moved only in packages it does not depend on keeps its passes, and so
does an integration branch for the lanes it merged. Only passes are
recorded, and only when every failure of the run is a test the summary
names: after a build error nothing is recorded. A package with
uncommitted changes anywhere in its inputs has no key and always runs.
`--no-ledger` runs everything and records nothing. The disc tier never
uses the ledger.

The local ledger keys the whole lock file. The CI planner
(`crates/tools/xtask/src/ci.rs`) uses the same workspace graph, outside
inputs and ledger keys. It reads Cargo's test unit graph for the exact
package selection (`ledger/resolved.rs`). Each root includes the
features, profile, dependency edges and resolved external sources and
checksums that it uses. Doctests resolve with just the library packages.
Tools launched separately have their own build graph. Files read as data still count, including `Cargo.lock` for the
workspace builder. Removing a proven package can change features, so
the planner resolves the smaller build again before recording it.

The checkout must materialise every LFS file. Git tree and blob IDs
include the pointer with the object's digest. A changed unowned path
without a known reader invalidates the whole selection and appears in
the log. Missing proof or an unsupported unit graph means a full build.
The caller's package list bounds a branch check. Scheduled suites
together cover the workspace.

Each suite restores the latest master snapshot of its passes. Entries
hold a package key and a run ID. A new snapshot replaces the previous
configuration of a package after all parts report. A named failure removes
that package's pass, including a failed doctest. Missing reports cannot
earn passes. A full run compares failures against the stored keys and
flags a contradiction by test name and previous run ID.

Only master writes snapshots. The owner's master dispatch can check
a trusted commit in this cache scope. Branch and pull request caches
cannot update master. Archives and JUnit reports are one-day artifacts
within the run. The Actions cache shares the ledger without giving the
repository token permission to fetch artifacts across runs. Eviction or
concurrent snapshot replacement can cost another build.

CI computes keys and runs the whole selection until the repository
variable `CI_LEDGER_VERIFIED` is `true`. Before enabling reuse, compare
two full runs and replay past failures from a checkout with the commits
and read access to their logs.

```sh
cargo xtask backtest 400 --runs 5
```

The replay uses the current graph and a green preceding commit for
the cost estimate. It counts Rust test attributes unless `--inventory`
names JSON from `cargo nextest list --message-format json`. It treats
lock changes as full runs and cannot reconstruct historical feature
resolution. The failure audit compares successive scheduled revisions
and carries failures forward. Repeat `--run ID` oldest first to select
runs. Missing evidence, an unverified failed test job or any missed
failure prevents a clean audit. `--runs 0` estimates cost offline.

### 5. The gate

[Package tests](../../.github/workflows/tests.yml) plans each suite on
its target system. A builder compiles the chosen packages once and runs
their doctests in the same target directory. The test jobs restore LFS
and extract the archive over the workspace so `CARGO_BIN_EXE_*` paths
still point at the executables. They use the pinned nextest, the
`xtask` profile, `H2_GAPS=panic` and a fixed test watermark. Each part
writes a JUnit report. Rerun the builder if its archive expires.

| Suite | Runner | Parts | Coverage |
|---|---|---:|---|
| Workspace | Linux | 10 | Packages outside the other suites |
| Studio | Linux | 4 | Portable Studio, Director, protocol, Incursion and content tools |
| Mac | macOS | 2 | Drawing, sound, level-view, map loading, background and timing |
| Studio on a Mac (`apple`) | macOS on Intel, 14 GB | 3 | Studio's drawn tests and its Apple modules |
| Windows | Windows | 3 | Studio, protocol and level-view with the disc and slow drawing exclusions |
| Upscale (`upscale-linux`, `upscale-apple`, `upscale-windows`) | Linux, macOS, Windows | 1 each | Standalone model runner and pipe protocol |

Studio's crate takes more memory than GitHub's ARM Mac runner has (7 GB),
so its Mac tests have the larger Intel one to themselves. The tables of what
each control does (`headless::hits`) are kept as Linux writes them, and are
read on Linux alone.

`scripts/ci/test-packages.sh` shares the drawing filter in
`scripts/ci/studio-gpu.filter`. Linux and Mac Studio selections are
complements, but for those tables. The test archives use hash partitions. The Linux Studio
and branch builds keep their `build-timings` for seven days. The native launcher
and web features compile independently with the actual revision.

CI selects Studio on matching master pushes. A newer push to a
`checks/studio/` branch cancels its predecessor. Run
`cargo xtask test -p studio-director` for the offline Director suite.
Include `-p studio` for the session, socket, UI and API tests.

`cargo xtask test` is the one command a branch passes before it merges
(`crates/tools/xtask/src/main.rs`; the crate's README has every flag):

    cargo xtask test --dry-run         # the packages and the commands, nothing run
    cargo xtask test                   # the affected packages
    cargo xtask test --all --web       # everything
    cargo xtask test --disc            # and the disc tier

1. `cargo check --locked -p cli`, then again with
   `--no-default-features --features host`, when `cli` is affected.
   Both build into the checkout's one target directory, so they run one
   after the other.
2. One `cargo nextest run --locked --profile xtask --no-fail-fast`
   with a `-p` for every affected package (`--workspace` when that is
   all of them). nextest spreads the tests of every binary of every
   package over the cores at once; a loop of `cargo test -p X` runs one
   binary at a time.
3. One `cargo test --locked --doc` for the same packages that have a
   library with doctests, which nextest cannot run.
4. With `--disc`, the disc tier: see
   [crate-structure.md](crate-structure.md), "Gates".
5. With `--web`, or when anything under `web/` changed:
   `bun install --frozen-lockfile` when `web/node_modules` is missing,
   then `bun test` and `bun run typecheck` in `web/`. They run beside
   the Rust steps, and their output is printed when they finish.

The `xtask` profile in `.config/nextest.toml` sets the time limits: a
test still running after five minutes is killed and reported as failed,
a disc test after thirty. It also writes a JUnit report
(`target/nextest/xtask/junit.xml` under the workspace root; nextest keeps its store there whatever `CARGO_TARGET_DIR` says). xtask reads it, and
`cargo nextest list --message-format json` for the tests the run left
out, and prints one line per package: passed, failed, skipped and the
slowest test. Each failed test follows with the first lines of its
output, from the panic when there is one. Doctest results join their
package's line.

On GitHub Actions the runner is disposable. xtask skips
the second Cargo invocation for listing and cleanup, which can recompile
the binaries. Nextest reports the total skipped and xtask prints a dash
for unknown counts.

Every step ends as `PASS`, `FAIL`, `LEDGER` or `NOT NEEDED`, and the
exit status is 0 only when nothing is `FAIL`. A step that cannot run
is `FAIL`: nextest missing, a build error, no disc for the disc tier.

`--dry-run` prints the affected packages and the exact commands; no
cargo runs. `cargo xtask check` runs the two `cli` checks,
`cargo xtask crate-graph layers --check`, `cargo xtask crate-table
--check` and `cargo xtask docs-check` on the docs the branch changed.

What is left to the machine: a pool of build slots (section 2) is not
part of xtask, which builds in the checkout it runs in, into that
checkout's target directory.

### 6. Agents and the caches

[How agents share the build budget](build-worktrees.md#6-agents-and-the-caches)

#### Concurrent agent builds

[Check the job budget with `scripts/agent-build --status`](build-worktrees.md#concurrent-agent-builds)

#### Agent hooks

[How the hooks select commands and targets](build-worktrees.md#agent-hooks)

#### The job pool

[How `h2-jobpool` assigns build slots](build-worktrees.md#the-job-pool)

## CI

kache is local. Jobs check out the source before
[setup](../../.github/actions/setup/action.yml) installs the Rust version
from `rust-toolchain.toml`, platform libraries, nextest and Go as needed.
[Preflight](ci.md) supplies its xtask binary to Linux planners. Test
suites start alongside type checks and device builds.
`scripts/ci/install-rust.sh` sets `RUSTUP_TOOLCHAIN` and prints the versions.

Only master saves shared caches. Git LFS uses the same object set across
systems. Rust jobs share one entry per system with the crates Cargo
downloads, keyed on `Cargo.lock` alone. Only Windows packaging
keeps a compiled dependency cache. The browser SDK, Worker home and
[Live deployment markers](../live/live-worker/live-worker-deploy.md#deploy-from-ci)
have separate keys. Archives and reports do not occupy cache space.

Linux jobs use sccache for Rust with incremental compilation off. It
keeps one entry per compiled crate, which master writes and every branch
reads. GitHub drops the entries used longest ago once the repository is
over 10 GB, so a job whose entries nothing reads costs every other job
its own. Windows, Mac, iOS and XBE jobs compile without sccache for that
reason ([measurements](notes/2026-12-29-ci-speed.md)).

In the package tests and the branch check, `scripts/ci/studio-threads.sh`
gives rustc four threads for the `studio` crate (three on the Mac runner). That switch is unstable,
so the script turns it on for that one crate and leaves the pinned stable
compiler as it is for the others. The crate and its tests are two builds of
it, and the script runs them one after the other, each cut in 256 units and
not rustc's 16: together, or with a few large units held at once, they fill
the runner's memory. The Mac run builds the libraries' tests and the
integration tests alone, so it compiles the crate once; Linux runs the two
tests of Studio's program. On Linux "Cache statistics" prints what each took.

The C toolchain and final links still run on the runner. Pages supplies
a complete browser bundle to Live on the same master push.

Linux runs Clippy across the workspace except Studio and Studio web.
Their Clippy run needs more memory than the Linux runner provides and
runs on macOS. Linux links `h2` once and starts that executable with
`target/debug/h2 settings list`. The Live host uses a different release
target and toolchain.
