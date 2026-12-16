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

Two sweeps run the same build over many levels, one game at a time, and write a `summary.tsv` beside one log per level:

| Script | What it plays | What it reports |
|---|---|---|
| `scripts/bot-sweep [out] [map ...]` | one headless 8-bot Slayer match per multiplayer map (`h2 sim run`, unpaced, 5,400 ticks) | exit, ticks played, gap count, first panic; `gaps.txt` lists every distinct gap line over all maps by count |
| `scripts/symptom-sweep [out] [level ...]` | the drawn game per level: 5 s walking forward and firing | crash, mean fps, the mixer's peak and loudness over 3 s (`audio.meter`), gap and particle refusal counts |
| `scripts/campaign-sweep [out] [level ...]` | each campaign level (Halo 2's, or `CAMPAIGN_SET=halo1`/`all`) rendered without audio and unpaced on the clang module (`CAMPAIGN_TIER=fast` for a quick check), god mode and infinite ammo, a Clanker brain on the player's seat walking the level's route (`campaign.route` into `player.bot`) for `CAMPAIGN_SECONDS` (240) | crash, map ticks reached and their rate, the map at the end, waypoints reached of the total, skips, replans, deaths, gap count, first panic; `<level>.progress.tsv` samples the route every `CAMPAIGN_SAMPLE` s (10); `gaps.txt` as `bot-sweep` |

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
- `opt-level = 2` for `ui-raster`, the UI preview's canvas and blur
  (`crates/formats/ui-raster`). The tests that render every UI screen
  state (`game::core_whole_game_tests::ui_kit_screens`' `every_state_draws_without_a_disc` and
  `preview_and_check_against_the_disc`) spend their time in its fills,
  blends and blur, which took minutes at `opt-level = 0` in `game`. The
  crate has no dependency on `game` and compiles in seconds, so the tests
  run with the ordinary ones.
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
- `crates/apps/app/build.rs` bakes the commit and build time and reruns when
  `HEAD` moves. That is correct, and costs a rebuild of `app` and `cli`
  on every commit or checkout (see follow-up 5).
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
update` build `-p cli -p studio`. Cargo resolves features over the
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

The sections above shorten one build. These five are about the flow this
repo is actually built in: many agents, each in a worktree of its own,
and one coordinator that builds and tests their branches. What the cache
reports (kache, 24 hours to 2026-11-20):

| Observation | Number |
|---|---:|
| Compiles asked for | 85,809 |
| Served from the cache | 40.9% |
| Time spent compiling on misses | about 57 hours |
| Compiles passed straight to rustc as "edit rebuilds", not cached | 6,888 |
| Entries in the cache | 271 (4 GiB of a 15 GiB limit) |
| Cost of one hit | 1.2 s on average |
| One `boot` compile | 51 s for the rlib (451 MiB), 9 s for a check |

### 1. Cache hits across worktrees

**Setting kache up.** kache is
[kunobi-ninja/kache](https://github.com/kunobi-ninja/kache): download the
release for the machine, put `kache` on `PATH` (`~/.cargo/bin`), then run
`kache init --yes`. That writes `rustc-wrapper = "kache"` into
`~/.cargo/config.toml` and installs its daemon as a login service. The
store's cap is `kache config set cache.local_max_size 30GiB`. `kache doctor`
checks the setup and `kache stats` shows the hit rate. Without it, every
worktree compiles everything into its own target directory and keeps
rustc's incremental state, about 10 GB a worktree.

**The checkout's path is not what misses.** Cargo's artifact names do
not carry it: the shared target directory has one path hash for `boot`
across every checkout built into it. The cache does serve one worktree
from another (35,060 hits that day; an earlier measurement had a second
worktree's test build of `hs`, `tags` and `map` at 3 s against 15 s).
So `--remap-path-prefix`, `CARGO_ENCODED_RUSTFLAGS` per worktree and a
stable path prefix are not needed, and the first two would hurt: any
change to the rustc flags changes every crate's fingerprint, and
remapping breaks the paths in panics and line tables.

What does miss:

- **The cache is nearly empty.** 271 entries. The disk is 96% full, the
  cache backs off to keep 10 GiB free, and it is cleared by hand when
  space runs out. Most lookups miss because the entry is gone. Disk
  headroom is the largest single lever on the hit rate, which is why
  the test-binary and target-directory changes here matter beyond their
  own time.
- **"Edit rebuilds" are not cached.** When a crate changes twice in one
  build tree, the cache decides it is being edited, lets rustc build it
  incrementally and stores nothing. That is right for a person editing
  one crate. In a target directory that many branches are built into in
  turn, every switch looks like an edit: 6,888 uncached compiles in a
  day, plus a 16 GB incremental directory.
- **Feature sets and profile settings.** Each distinct set is a
  distinct key, correctly. See "What the target directory shows".
- **`app` and `cli`.** `crates/apps/app/build.rs` bakes the commit hash and
  the wall-clock build time, so no two builds of `app`, or of `cli`
  above it, are ever the same input (follow-up 5).
- **`PATH`**, fixed above.

A hit is not free either: 1.2 s each, so a new target directory filled
entirely from the cache still costs about 750 crates times that, spread
over the build jobs. A crate that cargo itself finds fresh costs
nothing. That is the argument for target directories that persist
(next section) over fresh ones filled from the cache.

To confirm the path claim directly, build one small crate in two
checkouts of the same commit with two empty target directories, and
read `kache explain <crate>`: the second must be a hit. The commands
are in the plan below.

**Through the `target` links.** On the build machine the post-checkout
hook calls `target-on-builds.sh`. It links each new worktree's `target` to
`/Volumes/Builds/targets/h2recomp/<worktree name>`. Cargo still passes
`<worktree>/target/...` to rustc, so the cache must handle different
worktree prefixes.

An APFS clone requires both paths to be on the same volume. Check
`kache stats` for restores that copy data. Keep the cache store on the
build volume to allow clones.

### 2. Target directories

The layout on the build machine, as of 2026-11-20:

- Every worktree's `target` is a link to
  `/Volumes/Builds/targets/h2recomp/<worktree name>`, made by the
  post-checkout hook when the worktree is created. The hook then seeds
  it (`seed-target`, below) and removes the targets of worktrees that
  no longer exist, when nothing has files open in them.
- The coordinator's sweeps do not use those: they export
  `CARGO_TARGET_DIR` to one shared directory (`coord-target`, 70 GB,
  still on the system volume), which every branch is built into in
  turn.
- `/Volumes/Builds` is a volume in the same APFS container as the
  system volume. It keeps Spotlight and file-event logging away from
  build output, but it shares the container's free space: about 28 GB
  for both. Moving a directory there frees nothing.

Three ways to give many worktrees somewhere to build:

| | Each worktree's own target (the hook's default) | One shared target, a lock (`coord-target`) | A pool of leased slots |
|---|---|---|---|
| A stale artifact from another tree | cannot happen | **happens**: same file names, freshness by file time | cannot happen |
| First build of a new branch | only what differs from the closest worktree's sources: the hook seeds the target (below) | whatever has a newer file time, plus what the last tree left wrong | only what differs from the slot's last commit |
| Builds at once | as many as there are worktrees | one | one per slot |
| Disk | one target per worktree that ever built; the hook removes it with the worktree | one directory that never shrinks | bounded: slots times one target |
| Edit rebuilds uncached | no | yes, constantly | yes, but the incremental state is reused, because successive commits in a slot are near each other |

The shared target is the worst of the three: it is the only one that
can hand a test another tree's code, which is where the bogus
missing-symbol errors and one false benchmark result came from. The
"never build two trees at once" rule does not fix it; building them one
after the other is enough to go wrong.

Each worktree's own target is safe, and the default for anything that
does not set `CARGO_TARGET_DIR`.

**Seeding a new worktree's target.** A new target starts with the registry
dependencies of the main checkout's target. `scripts/agent-hook seed-target`
(`scripts/agenthooks/seed.go`) reads the worktree's `Cargo.lock`, takes the
units of packages that come from a registry (a name shared with a workspace
crate is left out), and clones their fingerprints, build outputs and
`.rlib`/`.rmeta`/`.dylib`/`.d` files from the main target's `debug` profile
into the worktree's, with `cp -c` (APFS clones, refused across volumes): no disk until a file changes.
Workspace crates are never copied, so they build from their own sources.
Nothing is seeded unless the worktree's `target` is a link to a sibling of
the main target's directory (the layout above) and its profile directory
does not exist yet. The agent cargo guard runs it before the first cargo
in a worktree (section 6).

A cold existing worktree is seeded by hand:
`scripts/agent-hook seed-target <worktree> [<seed worktree> [<profile>]]`;
it only fills an empty profile directory. Lane worktrees (`agent-*`) are not seeded: lanes never
run cargo, the coordinator checks their branches in its own target, and
a seeded clone keeps the seed's old blocks on disk once the seed
rebuilds. A finished lane's worktree and target go with
`scripts/clean-build-dir --worktree <worktree>`.

**Recommendation: a pool of two slots for the coordinator, on top of
the hook.** A slot is a lock and a worktree that exists only to be
built (`gate-N`, moved with `git checkout --detach`). Its target is its
own `target`: the pool worktree is created with `git worktree add`, so
the hook fires and links it to `/Volumes/Builds/targets/h2recomp/gate-N`
like any other. Git rewrites only the files that differ between two
commits, so cargo's file times are right and it rebuilds exactly what
changed.

`cargo xtask test` builds in the checkout it runs in. A pool that runs
it must not pass `CARGO_TARGET_DIR` on, since that would route a slot
back into a shared directory.

Two things about the hook to work with:

- It names a target by the worktree directory's last component. Two
  worktrees with the same name in different places would share a
  target. The pool's `gate-1` and `gate-2` must not be reused as
  worktree names.
- It prunes only when a worktree is created, and only targets whose
  worktree is gone. A pool slot's worktree never goes, so its target
  is never pruned by the hook; see the policy below.

Disk, with 28 GB free in the container: one target for the whole test
sweep is roughly 12 to 20 GB (the 52 GB of `deps` in `coord-target`
holds at least four profile variants of everything). Two slots do not
fit beside `coord-target`. They replace it: once nothing uses it,
deleting it returns 70 GB, and the pool costs less than half of that.
Lane worktrees whose agents do not compile keep empty targets and cost
nothing.

#### Stale test executables

Cargo names a test executable `deps/<stem>-<hash>`; the hash changes
with features, dependencies and profile, so each merge of master or flag
change links a new one beside the old. After its nextest run,
`cargo xtask test` deletes them (`crates/tools/xtask/src/prune.rs`):
nextest's list names the current executables, and every other
`<stem>-<hash>` executable of the same stem in the same `deps`, with its
`.d` and `.dSYM`, goes when it is over an hour old.

`drop_ran` deletes the executables the run used and their `.d` files.
The ledger records passes. A later run can relink from the libraries.
With `--disc` the normal tier keeps them for the disc tier, which drops
them after.

Dev builds carry no debug info, so every object file (`*.o`) and `.dSYM` bundle in those
`deps` over an hour old is a leftover and goes too. Libraries are never
touched here; superseded workspace-crate libraries go by the rule in
"Older copies of workspace units" below, and kache's unit clean-up drops the rest of the
unused ones after a day (`auto_clean_unused_units_days` in
`~/.config/kache/config.toml`). The run's summary prints a `prune` line
when anything went.

#### Older copies of workspace units

A merge, a feature change or a dependency bump gives a crate a new hash.
Cargo leaves the old `deps/lib<crate>-<hash>.rlib`, `.rmeta`, `.d`,
objects and test executables, and the unit's `.fingerprint/<package>-<hash>/`
and `build/<package>-<hash>/`, in place. A lane target that has built for
a few days holds a dozen copies of the big crates (`game`, `engine`,
`render-bridge`), most of its `deps`.

`cargo xtask test` (after its nextest run) and `cargo xtask prune
[--dry-run] [--compact] [--target DIR | DIR]` delete the superseded workspace-crate units
(`crates/tools/xtask/src/superseded.rs`). `TARGET` defaults to the
workspace's target directory; every `debug`/`release` directory in it,
and under a target triple, is a pass. `--dry-run` reads and prints, takes
no lock and writes nothing: it reports the bytes that deleting would
free (files hard-linked into kache's store free nothing and are left
out of that figure).

The rule is Cargo's own record of what is current. A unit is one
`.fingerprint/<package>-<hash>/` directory; its fingerprint file
(`lib-engine`, `test-integration-test-it`,
`run-build-script-build-script-build`) and `.json` give the kind, the
crate's features, profile, compile kind and rustflags, the fingerprints
of the units it was built against (`deps`) and the build-script outputs it
reads (`local`); `invoked.timestamp` is touched whenever cargo runs rustc
for it.

1. Units group by (package, kind and target, features, profile, compile
   kind, rustflags, code or metadata only). The groups are the variants
   that coexist: the game's lib built for its tests and for its bin are
   two groups, so is each profile, and a `cargo check` unit is not a
   variant of a build.
2. The newest unit of each group is current. A test whose executable
   and check metadata are both gone cannot keep its dependencies alive
   by its fingerprint alone. Even an empty `.rmeta` counts as a check
   output. The last hour of builds, hashes named by nextest and the
   running xtask stay protected.
3. What a current unit links is current: the closure over its `deps` and
   its `local` build-script outputs. This keeps the older dependency
   variant a current test executable was built against, whichever
   feature unification produced it.
4. Every other unit of a workspace package is superseded. Its fingerprint
   directory, its `build` directory and each `deps` file named
   `<stem>-<hash>[.ext]` go; cargo rebuilds one it later needs, usually
   as a kache hit.

For a large target, preview `cargo xtask prune --compact --dry-run`.
Remove `--dry-run` to apply it to that target. Compact mode groups
workspace libraries across feature sets while keeping profiles, targets,
rustflags and check outputs separate. It retains the newest library in
each group, all libraries built in the last 48 hours and the dependency
graphs of retained units.

The age is time since compilation. A reused
variant can be old, so switching back may require a rebuild. Automatic
passes use the normal policy. Compact mode refuses `--builds`.

The byte count excludes hard-linked files on Unix. Filesystem clones
can share blocks even with a link count of one, so the volume's free
space can grow by less than the reported size.

Registry crates are never touched. The pass runs only while holding
cargo's build lock on the directory (`.cargo-lock`, and the target
directory's when it exists): a held lock skips that directory and the
command says so. It runs inside the xtask run after the build and tests
finish, never by file age alone. A unit that was fresh in the last build
keeps its old `invoked.timestamp`, so an old variant that no current
test links can be dropped while it was in use; the next build recompiles
it.

**Prune policy.** Beyond that, what a cleanup of the pool should do:

1. Lane targets: leave them to the hook. A lane target over a gigabyte
   means a lane compiled, which the rules say it should not.
2. Pool slots, one at a time: take the slot's lock (`gate-N.lock` in
   the pool directory, `flock`, non-blocking). If it is held, leave the
   slot alone. Holding it makes the rest safe: nothing can be linking
   against a file while it is deleted.
3. In the slot's target, delete test executables (files in
   `debug/deps` whose name ends in a 16-digit hash with no extension)
   and `.dSYM` bundles older than a day. Cargo relinks any it needs.
4. Delete `debug/incremental*` entries older than three days.
5. If the target is still over 25 GB, delete its `debug/` whole. The
   next build is cold for cargo but mostly cache hits.
6. Delete ledger files (section 4) older than 14 days.

Never prune by file age without the lock: an rlib nothing has rebuilt
keeps its old time while a running build still links against it. The
hook's own check, that nothing has a file open, covers a removed
worktree; it does not cover a slot between two cargo commands of one
test run. The lock does.

#### The Builds volume

`/Volumes/Builds` has a 100 GB quota, and kache does not track the
worktree targets on it, so its idle and orphan clean-up never reaches
them. A target is 17 to 24 GB; its `<profile>/incremental.kache-auto`
(kache's adaptive incremental state) reaches 9 GB; superseded units add
0.4 to 4 GB.

`cargo xtask prune --builds [--dry-run] [ROOT]`
(`crates/tools/xtask/src/builds.rs`) sweeps every directory in `ROOT`
(default `/Volumes/Builds/targets/h2recomp`):

1. A directory no worktree owns is an orphan and is removed with
   `scripts/clean-build-dir`, which skips one a process has open. A
   worktree owns the directory its `target` link names, or, with no link,
   the one named for its last path component; `main` is the main
   checkout's and is never an orphan.
2. A worktree's directory with nothing in it modified in the last
   twelve hours and nothing open in it is removed whole the same way;
   its next build starts from the kache store. `main` never is.
3. Any other directory loses its superseded workspace units (the rule in
   "Older copies of workspace units").
4. In it, each `<profile>/incremental.kache-auto` and
   `<profile>/incremental` is removed when nothing in it was modified in
   the last six hours and `lsof +D` shows nothing open in it.

The command prints what it freed (or, with `--dry-run`, would free) per
directory and in total. A dry run deletes nothing and takes no lock.

`scripts/prune-builds-auto` starts the sweep in the background, logging to
`/Volumes/Builds/prune-builds.log`, when the volume has under 25 GB free
and the stamp `/Volumes/Builds/.prune-builds.stamp` is over 30 minutes
old. The machine-local `post-merge` and `post-checkout` hooks call it:

```sh
"$(git rev-parse --show-toplevel)/scripts/prune-builds-auto" >/dev/null 2>&1 &
```

#### After every build

`cargo xtask prune --target <dir>` (`crates/tools/xtask/src/sweep.rs`) is
the fast sweep of one target. Per `debug`/`release` directory (under a
target triple too) it takes cargo's build lock without waiting, and
deletes:

| What | Rule |
|---|---|
| Superseded workspace units | "Older copies of workspace units" |
| Test executables a newer build replaced | a `deps/<stem>-<hash>` executable (not a `lib` file) whose hash has no `.fingerprint/<package>-<hash>`, with its `.d` and `.dSYM` |
| `.dSYM` bundles with no executable | in `deps` and in the profile directory |
| Idle incremental directories | `incremental.kache-auto` and `incremental` untouched for six hours with nothing open (`lsof +D`) |

A profile whose lock is held, because a build is running in it, is
skipped and reported. The newest build's executables each have a
fingerprint, so they stay; the running xtask's hash is kept by name.
`--dry-run` takes no lock and writes nothing.

`scripts/prune-target-after [WORKTREE]` starts that sweep in the
background (one at a time per target, through a `.prune-after.lock`
directory; output in `<target>/prune-after.log`) and returns at once.
It runs the target's own `debug/xtask` when it exists.

- **Agent builds.** `scripts/agent-build` routes `cargo build`, `check`,
  `clippy`, `xtask check` and `xtask test` through
  `scripts/cargo-after --prebuilt-only`. On success or failure the wrapper
  schedules cleanup of its own worktree's target and returns Cargo's exit
  status. It skips help, version and dry-run queries, target directory
  overrides and explicit manifest or config paths. A target triple still
  builds under the same target directory.
  `scripts/prune-target-after --prebuilt-only` can borrow the main
  checkout's `target/debug/xtask` when the worktree has none. It runs
  from the worktree with its resolved target as the explicit `--target`.
  The sweep reads offline Cargo metadata. If neither binary exists it
  skips cleanup to avoid starting another build.
- **Claude sessions.** The PostToolUse hook in `.claude/settings.json`
  runs `scripts/agent-hook prune-after-build` for other Cargo builds and
  `h2 build`/`h2 emit`. It skips `cargo xtask prune` and Cargo commands
  handled by the wrappers.
- **Plain `cargo build` in the main checkout:** `scripts/cargo-after
  <cargo args>` runs cargo, then the same background sweep, and exits with
  cargo's status. Alias it (`alias cb="$PWD/scripts/cargo-after"`).
  Aliasing `cargo` itself covers every build but also starts a sweep check
  after `cargo metadata` and the like; a shell function, a cargo wrapper
  on `PATH` or a build-script hook were heavier and see only part of the
  runs, so the explicit command is the lightest.
- **Image dirs:** `h2 build`'s image directory is swept by the build.
  Shard sources not regenerated and pins of earlier objects go as before
  (`emit::write_module_with_hot`, `compile::build_tiered`); with no
  `H2_OBJ_CACHE`, the output's own `obj/` keeps only the objects this
  build links (`prune_obj_cache` with a cap of 0 and the build's objects
  as `keep`); the fast tier's `obj/` drops every `*.o` its link did not
  read (`clif::drop_unlinked_objects`). A shared `H2_OBJ_CACHE` keeps its
  LRU cap (`H2_OBJ_CACHE_MAX`), because other outputs and worktrees read
  it; that is why a build never empties it.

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

**Studio checks** (`.github/workflows/studio.yml`) runs Studio, map
loading, scheduling and timing, and content tools on separate macOS
runners, with Studio split by module (`api`, `headless`, `director`,
the rest) because one Studio job runs past the 90-minute limit. It runs
on every master push that touches one of the crates those jobs test (or
the workflow or `Cargo.lock`), on a push to a branch under
`checks/studio/` touching the same paths, and by dispatch in GitHub
Actions. These jobs need no
game files. Disc checks and first-frame measurements run on a machine
with the game installed.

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

#### Concurrent agent builds

The coordinator batches checks for the affected packages and finishes
each command before starting another build or test in the same worktree.
Other worktrees can start immediately. Only commands prefixed with
`scripts/agent-build` use the launcher, so the owner's direct builds and
play commands keep their usual settings.

```sh
scripts/agent-build --status
scripts/agent-build cargo check -p game -p cli --tests
scripts/agent-build cargo xtask test -p game -E 'test(mailbox)'
scripts/agent-build cargo build -p cli --bin h2
```

`--status` reports the CPU count, active Cargo and nextest processes,
compiler and linker counts, and the estimated job budget. The launcher
takes a fresh snapshot at each invocation. It reserves
two CPUs where possible, shares up to eight jobs across builds, and
allows at least one job even when busy. Simultaneous starts can see the
same snapshot, so this is an estimate.

The launcher supports `cargo check`, `build`, `clippy`, `xtask` and
`h2 build` or `h2 emit`. It caps Cargo jobs and test threads, keeps
smaller limits, and supplies a job count for the image tools. It leaves
arguments after `--` and nextest filters alone. The shell script caches a
standalone Rust helper outside the worktree's Cargo target so a status
query can run while that target is busy.

An idle lab host can check the CLI and game image for a committed local
branch. Supply the host and branch names, then compare the reported
commit with the local branch tip. Uncommitted edits stay in the worktree.

```sh
h2 lab build --host NAME --branch NAME --build-env H2_OPT=2 --wait
```

#### Agent hooks

Coding agents can't skip the caches. `.claude/settings.json` runs
`scripts/agent-hook cargo-guard` before every shell command an agent
runs in any worktree, and it refuses:

- `cargo test` and `cargo nextest`: tests go through `cargo xtask test`
  (with `-p` for named packages, or none for what the branch changed), so
  they use the affected set and the shared ledger above;
- `cargo install`: it builds in a throwaway target. `cargo h2 <command>`
  (and `cargo h2-tools <tool>` for the map, tag and script tools) builds
  incrementally in the worktree's own target instead;
- setting `RUSTC_WRAPPER`, `CARGO_BUILD_RUSTC_WRAPPER`, `SCCACHE_DIR` or
  `CARGO_TARGET_DIR` on a command: kache is the machine-wide wrapper
  (`~/.cargo/config.toml`) and each worktree keeps its own target.

The same settings file sets `CARGO_INCREMENTAL=0` for every agent
command. kache's adaptive incremental directory
(`<profile>/incremental.kache-auto`) is 10 to 26 GB a target, and with
several agent targets on the 140 GB Builds volume it filled the volume;
with incremental off it stays empty. An agent's edit recompiles the
changed crate whole, and unchanged crates are still kache hits.

`cargo check`, `cargo clippy`, `cargo h2` and `cargo h2-tools` pass. Before one runs in a
worktree with no `target` yet, the guard links it with the hooks directory's `target-on-builds.sh` and
seeds it with `seed-target` (section 2):
an agent harness that makes its worktrees without the post-checkout hook
would otherwise build cold onto the source volume. People at a shell are
not affected.

The hooks, the seam-ledger merge driver and the two agent tools
(`record`, `live-mirror`) are one Go program, `scripts/agenthooks`.
`scripts/agent-hook <subcommand>` builds it to
`~/Library/Caches/h2recomp/bin/h2-agenthooks` when the binary is missing or
older than its sources, then runs it. A hook subcommand passes when Go is
missing or the build fails. Tests: `cd scripts/agenthooks && go test ./...`.

Scripted drives of a running game (the Halo 3 sandbox and campaign route checks,
the Halo 1 landing and turret checks, the theater, Forge and matchmaking walks)
are a second Go program, `scripts/agentdrive`, run through
`scripts/agent-drive <subcommand>` (`h3-mp-check`, `h3-showcase`,
`h1-opening-contacts`, `h1-turret-crate-check`, `theater-e2e`,
`forge-screenshots`, `repro-mm-hopper`, `readme-art` (the README header and
gameplay WebPs, behind `scripts/readme-art.sh`), plus `h1-boot-landing` and `wait-socket`
for `scripts/h1-boot-sweep.sh`). Each calls `h2 agent`, so it finds a game the
way `h2 agent` does, and `$H2_BIN` names the `h2` binary. A failed call or
check prints one line and exits 1; the checks' pure logic is tested with
`cd scripts/agentdrive && go test ./...`, no game needed.

Lanes never wait. `scripts/agent-hook lane-no-wait` runs before every Bash,
Monitor, ScheduleWakeup and TaskOutput call. In a subagent (the hook's
input names `agent_id` or `agent_type`; a main session never counts,
whatever worktree it runs in), it refuses these calls:

| Refused | Why |
|---|---|
| Bash with `run_in_background` | the lane idles until it's notified, then reloads its whole context |
| `sleep`, `wait`, `while`/`until` loops, `rush watch` | polling |
| Monitor, ScheduleWakeup, TaskOutput | waiting |
| cargo, rustc, clang, make, buck, `h2 build/emit/run/sim/serve/lab`, except the form below | builds, boots and full runs are the coordinator's |
| `cargo xtask test` | a lane's test binaries grew its target past 30 GB; the coordinator runs the tests the lane names |

One cargo form passes, alone in its command (`laneAllowed` in `scripts/agenthooks/lanewait.go`):

| Allowed | Flags |
|---|---|
| `cargo check -p <crate>...` | `--tests`, `--all-features`, `--no-default-features`, `--features <list>` |

A `cd <dir> &&` before and a `| tail`/`head`/`grep` after are allowed.
Run them with the Bash tool's 600000 ms timeout: at the 120 s default the
shell moves a cold check to the background and the lane reports unchecked
work. Heredoc bodies and quoted text are not read as commands, so a file
or commit message that says "wait" passes.
The coordinator builds, boots and runs the full tests over the merged
branches.

#### The job pool

Environments with the job pool hook installed also share a compile
budget across processes. `h2-jobpool` (`scripts/jobpool`, Go) is a
launchd daemon that holds two GNU make jobserver FIFOs in
`~/Library/Caches/h2recomp/jobpool/`. Its PreToolUse hook puts
`CARGO_MAKEFLAGS=--jobserver-auth=fifo:<pool>` before each cargo or `h2` in a
Bash command. cargo and rustc take a token per job from that pool, and so do
the image build's workers: lifting, C output and its clang shards, and the
Cranelift shards (`emit::budget`, used by `emit::par`, `emit::compile`,
`clif`). In a pool of workers the first runs on the process's own token
and each other takes one per item.

The hook also starts each compile under `nice -n 10`: cargo (but not
`cargo h2` or `cargo run`, which start the game) and `h2 build` or
`h2 emit`. A compile can fill every token while the machine is idle, and
the user's apps and a running game still get their cores first.

| Pool | Who | Tokens (10 cores) |
|---|---|---|
| `lane` | subagents and lane worktrees | 6, fixed |
| `batch` | the coordinator (main checkout, `COORDINATOR_WORKTREES`) | 9 while no lane compiles, 2 while one does |

Each cargo also runs one job on its own implicit token. A lane's check
never queues behind the coordinator's batch, so it ends inside the
lane's prompt-cache window. The daemon rebalances every 2 s and resets
both pools while no cargo or rustc runs, which returns tokens a killed
cargo held. With the daemon down the hook changes nothing and cargo uses
its own `-j`.

Two hooks that both rewrite one command race, and only one rewrite
runs. rtk's global hook (`rtk hook claude`, which turns `cargo build`
into `rtk cargo build`) would otherwise drop the pool. So rtk leaves
cargo alone, and this hook makes the whole rewrite:

| Step | Where |
|---|---|
| rtk skips cargo | `~/Library/Application Support/rtk/config.toml`: `[hooks]` `exclude_commands = ["^cargo"]` |
| `rtk` before `cargo build/check/test/clippy/fmt` | `rtkFilters` |
| rtk's rewrite of the command's other parts (`git`, `ls`) | `rtkRewrite` (`rtk rewrite`) |

```sh
go run ./scripts/jobpool install   # build, copy to the cache's bin, start under launchd
~/Library/Caches/h2recomp/bin/h2-jobpool status
(cd scripts/jobpool && go test ./...)
```

## CI

kache is the local wrapper only; CI never needs it. The Linux workflow
(`.github/workflows/linux.yml`) and the Live deploy's build jobs
(`.github/workflows/live-deploy.yml`: `linux-h2` and the three `web`
jobs) put sccache in front of rustc as a measured trial:

- `mozilla-actions/sccache-action` installs sccache at a pinned release,
  and the job sets `RUSTC_WRAPPER=sccache`, `SCCACHE_GHA_ENABLED=true`
  (the store is the Actions cache) and `CARGO_INCREMENTAL=0`, which
  sccache needs.
- The Linux job lints the workspace without `studio` and `studio-web`,
  which the macOS job lints: studio's lib alone peaks at 14 to 27 GB in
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
  (`crates/live/live-worker/deploy.sh`), and the other workflows set
  `RUSTC_WRAPPER: ""`; both build uncached.

The Linux job builds the desktop `h2` once, in its check step (`cargo
build -p cli --bin h2` after `cargo check --workspace --tests`), and its
last step starts that binary (`target/debug/h2 settings list`). No earlier
step leaves those units behind: `cargo check` writes metadata only, and
the test steps build their crates as test harnesses or with other
features. sccache is what keeps the build short.

To end the trial in a workflow, drop the sccache step, set
`RUSTC_WRAPPER: ""` and remove `cache-targets: false`.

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
  `CARGO_INCREMENTAL=0` turns it off, which agents run with (section 6).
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
