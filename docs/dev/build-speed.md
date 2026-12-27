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
- `opt-level = 2` for `forge-shapes`, `sky-edit`, `h1-assets` and
  `building-chunks`, and for `building-kit`, `level-read`, `mesh-edit` and
  `structure-pack`: a New map's ground, its sky, its packed pictures, and
  the structures the Building tool cuts from a level and its tries with
  them, which take minutes of a dev Studio's work on a map at
  `opt-level = 0`.
- `opt-level = 2` for `ui-raster`, the UI preview's canvas and blur
  (`crates/formats/ui-raster`). The tests that render every UI screen
  state (`game::core_whole_game_tests::ui_kit_screens`' `every_state_draws_without_a_disc` and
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
capture. See [the dependency cuts](project-architecture.md).

`scene-extract`, `hot-tags`, `bots` and `h1-campaign` use `engine`
for a few constants and layouts; `engine` is 22,000 lines, so they are
cheap to keep.

### One feature set

`h2` and `h2studio` share one build. `cargo h2 …` builds `cli` alone
(`cargo run` takes one `-p`); `h2 update`, `cargo h2-all` and `just
update` build `-p cli -p studio -p level-view`. Cargo resolves features over the
packages named, so a crate both reach with other features in the two
builds compiles twice, and so does everything above it (`boot`,
`game-render`, `cli` itself). On macOS the two resolve the same features for every
crate in h2's build:

| Where Studio added | Now |
|---|---|
| only `default` (`boot`, `game-render`) | Studio takes `default-features = false` and the features h2 desktop turns on (`crates/apps/studio/Cargo.toml`) |
| more than h2 (`scenario-edit`'s `native-preview`, the AppKit and CoreGraphics features, tiny-skia's `bytemuck/aarch64_simd`, tempfile's `rustix` `default`) | cli's `desktop` turns them on too (`crates/apps/cli/Cargo.toml`; the objc2 crates as macOS-only deps) |

The host build (`--no-default-features --features host`) has no
`desktop`, so none of this reaches it.

`cargo xtask features-match` guards it
(`crates/tools/xtask/src/features_match.rs`): it runs `cargo tree -p cli`
and `cargo tree -p cli -p studio` (normal edges, the host target or
`--target`) and fails, naming each crate and the features Studio adds,
when a crate in h2's build differs. Crates only Studio reaches are not
compared. CI runs it on macOS on every push (`.github/workflows/ci.yml`,
`features-match`). When it fails, fix the edge the same way: Studio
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

What it cannot see: a test that opens a file outside its crate at run
time through a path the scan does not recognise. The scan covers
`include!` forms, `#[path]`, and `../` strings joined to
`CARGO_MANIFEST_DIR` on one line.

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

The key is deliberately coarse in one place: any `Cargo.lock` change
invalidates every package. Narrowing that to each package's own
resolved dependencies needs a full `cargo metadata`, and is a
refinement.

A pass is recorded per package from one run over many packages, where
cargo resolves features once for all of them. A package tested alone
can see a smaller feature set of a shared dependency, and so a
different build. The ledger accepts that: it trades the exactness of a
`cargo test -p X` per package for one parallel run.

The older `tested` ledger outside the repository keys a pass on the
whole checkout's tree, so any commit anywhere, a doc fix included, is a
new key for every crate. xtask does not use it.

### 5. The gate

**Studio checks** (`.github/workflows/studio.yml`) builds one macOS
nextest archive for `studio`, `studio-director`, `incursion-live`, `studio-proto` and `level-view`. Both CI and
`cargo xtask test -p studio` run the library's tests.
The optional macOS Rules web view tests live there too.

The API suite runs every method example against a fresh editor.
`Api::call` in `crates/apps/studio/src/api/mod.rs` looks up built-in
method definitions in a shared index. Each editor keeps its own
handlers and applies any extra registrations on each call.

The archive and Studio-only `cargo xtask test` runs use a fixed test
identity (unknown commit and branch, Unix time zero). Moving HEAD alone
leaves the test build reusable. This applies to the normal test tier
when the selection includes `studio` and only the three packages above.
An explicit build override takes precedence.

The launcher check, playable builds and mixed suites keep their usual
revision. Switching between build identities can trigger a rebuild.

Run `cargo xtask test -p studio-director` for the offline Director suite.
Its observation and planning tests use the game link trait, without
compiling the editor, game shell or map builder. Include `-p studio`
for the live session, socket, UI and API tests.

The launcher has no test harness and the library has no doctests, so a Studio test
run only needs one compilation of the editor. A parallel CI job runs
`cargo check` for the native launcher and the web feature set. It reads
the builder's dependency cache. Only the builder saves it.

Studio tests use Cargo's default number of codegen units
([compiler measurements](notes/not-adopted.md#studio-tests-on-2026-12-17)).
The `studio-build-timings` artifact holds Cargo's HTML report for the
test build for seven days. To collect the same timings locally, use
`H2_BUILD_SHA=unknown H2_BUILD_BRANCH=unknown H2_BUILD_UNIX=0 cargo nextest archive --locked --timings --profile xtask -p studio -p studio-director -p incursion-live -p studio-proto -p level-view --archive-file target/studio.tar.zst`
and open `target/cargo-timings/cargo-timing.html`.

Four runners download the archive and its nextest binary.
They run `api`, `headless`, `director` and the remaining tests (including
the protocol suite) with the `xtask` profile and `H2_GAPS=panic`. The
archive and each group's JUnit report last one day.

Rerun the builder as well if the archive has expired. Map loading and
content tools run on two more macOS runners. Scheduling and timing
run in a separate step on the content tools runner and reuse its
checkout, dependencies and xtask binary.

CI selects master pushes with `scripts/ci/paths.sh`. The active Studio
run finishes while the newest matching push waits. On `checks/studio/`
branches the workflow has its own path filter and a newer run cancels the
older one. Manual dispatch runs the whole set.

These checks need no game
files. Disc checks and first-frame measurements use a machine with the
game installed.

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

kache is local. CI's Linux and Pages jobs (`.github/workflows/linux.yml`
and `.github/workflows/pages.yml`) and the Live deploy's build jobs
(`.github/workflows/live-deploy.yml`) put sccache in front of rustc.
Pages and Live also share the `live-web` Cargo registry cache. A complete
Pages build on master supplies the browser modules for
[Live on the same commit](../live/live-worker/live-worker-deploy.md#deploy-from-ci).

- `mozilla-actions/sccache-action` installs sccache at a pinned release,
  and the job sets `RUSTC_WRAPPER=sccache`, `SCCACHE_GHA_ENABLED=true`
  (the store is the Actions cache) and `CARGO_INCREMENTAL=0`, which
  sccache needs.
- The Linux job lints the workspace without `studio` and `studio-web`,
  which the Clippy job lints: studio's lib alone peaks at 14 to 27 GB in
  clippy, and on the runner's 16 GB the kernel kills the runner mid-step,
  even with swap and `-j 1`. It grows swap to 16 GB for the rest.
- sccache keys each rustc call by its inputs, so the workspace's own
  crates come from the cache when they have not changed. Swatinem's
  rust-cache does not keep those, which is why the release build of the
  Linux h2 (`ship/deploy/host/build.sh --h2`) and the wasm builds
  (`bun run wasm`, `scripts/game-web.sh`, `scripts/studio-web.sh`) built
  the whole workspace on every deploy.
- sccache wraps rustc only. The C compilers (`zig cc` under
  cargo-zigbuild, clang for zstd-sys on wasm32, Emscripten) run uncached.
  Crates that rustc links (binaries, cdylibs, proc-macros) are not
  cacheable and always build.
- rust-cache stays for the registry and git checkouts, with
  `cache-targets: false`, so the two don't both fill the 10 GB Actions
  cache.
- Each of those jobs ends with `sccache --show-stats` (`if: always()`),
  which prints the hits, misses and non-cacheable calls.
- deploy.sh's Worker build sets `RUSTC_WRAPPER=''` itself
  (`crates/live/live-worker/deploy.sh`). Rust jobs without a wrapper can
  still restore compiled dependencies with rust-cache.

The Linux job builds the desktop `h2` once, in its check step (`cargo
build -p cli --bin h2` after Clippy), and its
last step starts that binary (`target/debug/h2 settings list`). No earlier
step leaves those units behind: `cargo check` writes metadata only, and
the test steps build their crates as test harnesses or with other
features. sccache is what keeps the build short.
