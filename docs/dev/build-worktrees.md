# Local build caches and worktrees

Status: Built.
Code: `scripts/agent-build`, `scripts/agenthooks`, `crates/tools/xtask/src/prune.rs`.
Switches: [Build settings](../runtime/switches.md).

| Task | Guide |
|---|---|
| Run checks | [The test gate](build-speed.md#5-the-gate) |
| Measure build time | [Rust build measurements](build-measurements.md) |

## Many worktrees, many agents

Each worktree has a target directory. Worktrees share a compiler cache.
The following figures cover 24 hours of kache activity to 2026-11-20.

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
  distinct key, correctly. See [the target directory](build-measurements.md#what-the-target-directory-shows).
- **`app` and `cli`.** `crates/apps/app/build.rs` bakes the revision and
  build time. Commits invalidate these builds unless both revision fields
  are supplied, as in the [Studio test suite](build-speed.md#5-the-gate).
- **`PATH`** affects [build scripts](build-speed.md#build-scripts).

A hit is not free either: 1.2 s each, so a new target directory filled
entirely from the cache still costs about 750 crates times that, spread
over the build jobs. A crate that cargo itself finds fresh costs
nothing. That is the argument for target directories that persist
(next section) over fresh ones filled from the cache.

To confirm the path claim directly, build one small crate in two
checkouts of the same commit with two empty target directories, and
read `kache explain <crate>`: the second must be a hit. The commands
are in the [measurement plan](build-measurements.md#measurement-plan).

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
change links a new one beside the old. After a local nextest run,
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
6. Delete [ledger files](build-speed.md#4-the-test-ledger) older than 14 days.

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
   `incremental.kache-preserved`, the state of Studio's
   [rebuild profile](../apps/studio/engine-loop.md#the-builds-profile), is
   kept for three days.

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
| Idle incremental directories | `incremental.kache-auto` and `incremental` untouched for six hours, `incremental.kache-preserved` for three days, with nothing open (`lsof +D`) |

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

### 6. Agents and the caches

#### Concurrent agent builds

The coordinator batches checks for the affected packages and finishes
each command before starting another build or test in the same worktree.
Worktrees share the [job pool](#the-job-pool) through `scripts/agent-build`.
The owner's direct builds and play commands keep their usual settings.

```sh
scripts/agent-build --status
scripts/agent-build cargo check -p game -p cli --tests
scripts/agent-build cargo xtask test -p game -E 'test(mailbox)'
scripts/agent-build cargo build -p cli --bin h2
scripts/agent-build --worker ./replay "$image"
```

`--status` shows worker reservations, the current budget, running and
waiting commands, game detection and outside workers. With no installation,
the Rust launcher estimates the next command's budget from a process
snapshot. A sandbox that denies process listing, or a list that takes over two seconds, gets one local worker.

Use the launcher for `cargo check`, `build`, `clippy`, `xtask`, `h2 build`,
`h2 emit` and `scripts/game-web.sh`. Use `--worker` for one standalone
compiler, replay or sequential script. Launch parallel helpers separately
so each gets a slot.

The launcher preserves arguments after `--` and
nextest filters. It caches the Rust helper outside the worktree target.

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
  they use the affected set and the [shared ledger](build-speed.md#4-the-test-ledger);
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

The per-user macOS service `h2-jobpool` in `scripts/jobpool` assigns a
single budget across worktrees. It reserves two CPUs where possible,
with a ceiling of eight workers. During `h2 play`, `run`, `sim`, `serve`
or a bundled game it caps the budget at three.

Compilers, linkers and replays outside the pool reduce that allowance to half,
or to one worker during play.
These are job counts. A compiler may use multiple threads.

Each command registers its PID and a private GNU make jobserver FIFO under
`h2-jobpool/` in the installation checkout's common Git directory.
Worktrees can reach this directory even with a private temporary directory
and no access to process listings.

The service publishes status in
`~/Library/Caches/h2recomp/jobpool/adaptive.json`. A stale service leaves
the launcher in single-worker mode. A command already in the queue waits a
minute for the service to come back before it gives up. The agent Bash hook wraps direct
compile commands. The launcher works independently of the hook.

The scheduler counts each command's implicit worker, interleaves requests
by session, then divides the remaining capacity among commands up to their
job limits. Cargo, rustc and image workers borrow extras through
`CARGO_MAKEFLAGS`. Nested builds inherit the FIFO. Test runners and
standalone helpers use one worker each.

On macOS the launcher requests nice 10 and utility QoS for agent work.
`H2_BUILD_PRIORITY=normal` keeps the queue and skips both, for a build the
owner is waiting on. The shell's own commands keep their normal priority.

Every 250 ms the service reclaims exited commands and removes excess
tokens when they return. It checks for gameplay each second during builds; a game started by a queued
command (a boot check) does not count as play.
Existing workers finish their items. If the running commands alone exceed
the new budget, new commands wait for an exit.

Image workers share their
implicit permit in `crates/recompiler/emit/src/budget.rs` so they can
finish even with zero extra tokens.

Two hooks that both rewrite one command race, and only one rewrite
runs. rtk's global hook (`rtk hook claude`, which turns `cargo build`
into `rtk cargo build`) would otherwise drop the pool. So rtk leaves
cargo alone, and this hook makes the whole rewrite:

| Step | Where |
|---|---|
| rtk skips cargo | `~/Library/Application Support/rtk/config.toml`: `[hooks]` `exclude_commands = ["^cargo"]` |
| `rtk` before `cargo build/check/test/clippy` | `rtkFilters` |
| rtk's rewrite of the command's other parts (`git`, `ls`) | `rtkRewrite` (`rtk rewrite`) |

```sh
go -C scripts/jobpool run . install
~/Library/Caches/h2recomp/bin/h2-jobpool status
(cd scripts/jobpool && go test ./...)
```
