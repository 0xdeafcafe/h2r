# The engine edit loop

Status: Built. The game goes on from the same moment where a machine snapshot can hold it, and says why where it cannot ([The moment](#the-moment)).
Code: `crates/apps/studio/src/app/rebuild.rs` (the build, `Rebuild`), `src/app/rebuild/state_code.rs` (whether the code that saves state changed), `src/play/rebuild.rs` (the restart, `Play::drive_rebuild`), `src/play/rebuild/moment.rs` (the moment), `src/play/rebuild/renderer.rs` (the renderer's restart), `src/api/rebuild.rs` (`game.rebuild`), `src/ui/rebuild.rs` (the button and the wipe). Tests: `src/app/rebuild/tests.rs`, `src/play/rebuild/tests.rs`, `src/play/rebuild/moment_tests.rs`, `src/play/rebuild/renderer_tests.rs`.
Switch: none.

Edit an engine crate, press **Rebuild the game**, and the open World shows the
new engine on the same level, without Studio restarting. An agent does the
same with `game.rebuild`. It sits between cargo and the start every level
open makes. The rule that must hold: **the game that runs is not touched
until the build has worked**.

## How it works

```text
Rebuild the game ─> cargo build ─┬─ errors ──> Error List           the old game runs on
                             └─ built ─> picture ─> save ─> stop ─> start ─> load ─> picture ─> before | after
                                                                      │
                                                                      └─ exit, no picture ─> the old binary again
```

1. **The build** (`Rebuild::start`). `cargo build -p cli --bin h2` runs in
   the checkout and target directory the running game's `h2` came from
   (`Plan::of`): `H2_BIN`, the one named in the Game panel, or the one
   found. Links are followed. An `h2` that cargo did not put where it is
   (`cargo install`, the lab's copy) is built in the checkout's `target`.
   The profile is [`engine-loop`](#the-builds-profile).
   `scripts/agent-build` runs cargo where the checkout has it, so the build
   is admitted beside the others on the machine.
2. **The old binary** is what starts again if the new one does not. Where
   cargo is about to write over it, it is copied to `h2-before` beside it
   first. On Windows cargo cannot write over a program that runs, so there
   the game and the renderer always run from a copy of their build
   (`play/running_copy.rs`).
3. **Progress** is the status bar's line: the crate cargo is on, units done of
   all, and the time. The units are cargo's own count, from its progress
   line and its JSON messages (`Output`).
4. **Errors** are rows of the Error List with their file and line. Opening
   one opens the file there, in the editor a script opens in
   ([external-editors.md](external-editors.md)). The next build clears them.
5. **The restart** (`Play::begin_restart`). The World's picture and the
   game's state are saved, the old game ends, the new one starts the way
   the old one ran and loads that state.
6. **The picture after** is taken 1.5 s after the first picture
   (`SETTLE`), so the camera, the placements and the live values are in it.

What is put back, and by what:

| Kept | By |
|---|---|
| The level and its unsaved edits | the play copy that every start writes ([editor-play.md](editor-play.md)) |
| The camera | the editor's own camera, given to the start |
| At rest, playing, a walkthrough, a mission or Forge | the start asked for (`How`) |
| Live `render.param` values, the sun and the lighting set in Studio | `engine::live_pump`, once for every game Studio starts |
| Ticks, objects moved by play, a Spartan's place | a machine snapshot, where one can be right (below) |

A value an agent set on the game's own socket is not Studio's, and is lost.

**A game that does not start** is one that exits, refuses to start or shows
no picture in 300 s (`BOOT_WAIT`). The binary from before the build then
runs the same way, the answer says why the new one did not, and later
starts use `h2-before` until a build's game starts. If that one does not
start either, no game runs and the answer has both reasons.

### The moment

The old game answers `state.save` before it ends and the new one
`state.load` once its level is up
([snapshots.md](../../runtime/snapshot/snapshots.md)). A snapshot is only
tried where it can be right, and everything else starts the level afresh:

| Starts afresh when | Because |
|---|---|
| The code that saves state is not known to be the same in both builds | a snapshot's key is the game image and its switches, and does not see how the Rust lays a section out |
| `map.reload` loaded another copy in the running game | a snapshot refuses such a copy until that game exits |
| The new game's play copy is not the old one's, byte for byte | the snapshot holds the old level's tags: it would undo every edit since the start |
| The old game refuses the save, or the new one the load | `why` has the game's own words |

**The code that saves state** (`StateCode::read`) is every source of a
crate that depends on `snapshot`, and in any other game crate the files
that declare a section (`SnapshotPolicy::section`), tests left out. An edit
to a renderer or simulation file with no section keeps the moment. An edit
to `game-core`, `agent`, `kernel`, `xapi`, `audio`, `dsound`, `wma`, `game`
or `boot` does not. The sources of the running game are known when Studio
built it, or when none of them is newer than its binary. A saved type
defined in some third file is not seen.

A load that stops half way, a memory hash that differs after it, or a game
that ends once it was asked to load starts the same new binary once more
with no snapshot, so the moment never counts against a build. A refusal
that changed nothing leaves the new game running. A game that goes back to
the old binary goes on from the same snapshot. The snapshot and the link to
the old play copy are deleted when the rebuild ends.

**Compare** shows the two pictures one over the other: drag to wipe
between them. It opens by itself after a rebuild the button started, never
after an agent's.

## The build's profile

A rebuild uses the `engine-loop` profile (`Cargo.toml`), which nothing else
builds in. A game from a `dev` build stays `dev`, a checkout without the
profile uses the game's own, and `profile` names any other.

| Setting | Why |
|---|---|
| `incremental = true` | cargo compiles every crate above the edited one again; with state, each redoes only what changed |
| `codegen-units = 256`, `lto = "off"` | a changed function costs one small unit, and its neighbours are not optimised again |
| `opt-level = 1` | the units that do change compile quickly |
| outside crates: `opt-level = 3`, 16 units | they are built once |

`CARGO_INCREMENTAL=0` in the shell would win over the profile, and kache
keeps no state of a first build unless `KACHE_PRESERVE_INCREMENTAL` is set.
`scripts/agent-build` and `Plan::command` set both for this profile alone,
so time it through `scripts/agent-build`.

**The first build in the profile compiles every crate**, and the Console
says so. The state is in `target/engine-loop/incremental.kache-preserved`
and is pruned after three idle days
([build-worktrees.md](../../dev/build-worktrees.md#the-builds-volume)).

The game image (the guest's own code) is compiled by clang and is the same
in every profile. What runs slower is the Rust: the renderer's CPU side, the
native simulation and the kernel. **Do not judge frame rate in a rebuilt
game**: measure it in a release build.

What a rebuild spends its time on, crate by crate:
[2026-12-26-rebuild-time.md](../../dev/notes/2026-12-26-rebuild-time.md).

## Interfaces

| Method | Does |
|---|---|
| `game.rebuild {target?, profile?, check?}` | starts it and answers its status at once. `target` is `game`, or `renderer` for [the process that draws the level without a game](level-view.md#rebuilding-the-renderer). `profile` is a cargo profile (`dev`, `release`, `play`), or [`engine-loop`](#the-builds-profile) if left out. `check: true` runs `cargo check` and restarts nothing. Refused while one runs |
| `game.rebuild.status` | `{id, target, state, build, progress, errors, warnings, log, result}` |
| `game.rebuild.cancel` | stops the build. Refused once the new game is starting: `game.stop` ends that |

`build` is `{binary, profile, target, root, check, first}`; its `target` is
cargo's target directory, and `first` is true when nothing was built in that profile there before. `state` is `building`, `cancelling`, `restarting` or `going_back` while it
runs, then `done`, `failed` or `cancelled`. `progress` is
`{crate, step, done, total, elapsed_s}`. `errors` rows are
`{file, line, col, message, crate, code}`; an error of no file (the
linker's, cargo's own) has nulls. `result` is:

| Field | Is |
|---|---|
| `state`, `stage`, `why` | how it ended; for `failed`, `build` or `start`, and the reason |
| `running` | which build of the target runs: `new`, `old` or `none` |
| `build_s` | the build |
| `boot_s`, `first_picture_s` | from the old game's stop to the new one in its level (for the renderer, to its first answer), and to its first picture |
| `crates` | the crates compiled |
| `before`, `after` | the two pictures, PNG files under Studio's output directory (`game/rebuild`); the last five rebuilds' are kept |
| `moment` | `{held, tick, why}`: whether the game went on from where the old one was, the tick, and why not; null when no game was started again |

```sh
h2 studio game.rebuild '{"check":true}'
h2 studio game.rebuild
h2 studio game.rebuild '{"target":"renderer"}'
h2 studio game.rebuild.status
h2 studio view.compare_renderers          # after a renderer rebuild
h2 studio view.compare_renderers.status
```

With only the renderer rebuilt, the game still draws with the old code:
[`view.compare_renderers`](level-view.md#the-same-picture-checked) gives how
far the two pictures are apart, as numbers and a picture.

**Rebuild the game** is under **Your build** in the Game pane, and in **Game** (⌘B),
while the last game's `h2` is in a cargo target directory
(`ui::rebuild::offers`). It is **Stop build** while it builds.

## Rules and limits

- One rebuild at a time.
- A World on a game Studio did not start, or on a stage, a film or a
  package preview, is left alone: the build ends `done`, `why` says so, and
  the next start runs the new build.
- Another level opened, or the game stopped, while the new game starts
  ends the rebuild as `cancelled`.
- An `h2` named in the Game panel replaces the rebuilt one.
- The engine edit loop builds the selected game or renderer target.
  A Studio build uses [Studio’s restart](update.md), including the editor
  checkpoint and a fresh game or renderer where the open document needs
  one. The [process ownership requirements](update.md#processes) describe
  what a later supervisor would need to retain those processes.

## Not verified

- A real game's snapshot loaded by another build of `h2`.
- A real cargo build from the window.
- The `engine-loop` profile: no build in it is timed, and its frame rate is
  not measured.
- The wipe on screen.

## Related

[update.md](update.md) (the Studio build and restart),
[realtime-edits.md](realtime-edits.md) (edits that need no restart),
[game-view.md](game-view.md) (the World and its game).
