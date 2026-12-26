# The engine edit loop

Status: Built. A new game starts its level afresh: ticks, objects moved by play and a Spartan's place are not carried over.
Code: `crates/apps/studio/src/app/rebuild.rs` (the build, `Rebuild`), `src/play/rebuild.rs` (the restart, `Play::drive_rebuild`), `src/api/rebuild.rs` (`game.rebuild`), `src/ui/rebuild.rs` (the button and the wipe). Tests: `src/app/rebuild/tests.rs`, `src/play/rebuild/tests.rs`.
Switch: none.

Edit an engine crate, press **Rebuild game**, and the open World shows the
new engine on the same level, without Studio restarting. An agent does the
same with `game.rebuild`. It sits between cargo and the start every level
open makes. The rule that must hold: **the game that runs is not touched
until the build has worked**.

## How it works

```text
Rebuild game ─> cargo build ─┬─ errors ──> Error List           the old game runs on
                             └─ built ──> picture ─> stop ─> start ─> picture ─> before | after
                                                              │
                                                              └─ exit, no picture ─> the old binary again
```

1. **The build** (`Rebuild::start`). `cargo build -p cli --bin h2` runs in
   the checkout, profile and target directory the running game's `h2` came
   from (`Plan::of`): `H2_BIN`, the one named in the Game panel, or the one
   found. Links are followed. An `h2` that cargo did not put where it is
   (`cargo install`, the lab's copy) is built in the checkout's `target` as
   `release`. `scripts/agent-build` runs cargo where the checkout has it, so
   the build is admitted beside the others on the machine.
2. **The old binary** is copied to `h2-before` beside it first: cargo
   writes over the one the game runs.
3. **Progress** is the footer's line: the crate cargo is on, units done of
   all, and the time. The units are cargo's own count, from its progress
   line and its JSON messages (`Output`).
4. **Errors** are rows of the Error List with their file and line. Opening
   one opens the file there, in the editor a script opens in
   ([editor-guide.md](guide/editor-guide.md)). The next build clears them.
5. **The restart** (`Play::begin_restart`). The World's picture is saved,
   the old game ends and the new one starts the way the old one ran.
6. **The picture after** is taken 1.5 s after the first picture
   (`SETTLE`), so the camera, the placements and the live values are in it.

What is put back, and by what:

| Kept | By |
|---|---|
| The level and its unsaved edits | the play copy that every start writes ([editor-play.md](editor-play.md)) |
| The camera | the editor's own camera, given to the start |
| At rest, playing, a walkthrough, a mission or Forge | the start asked for (`How`) |
| Live `render.param` values, the sun and the lighting set in Studio | `engine::live_pump`, once for every game Studio starts |

A value an agent set on the game's own socket is not Studio's, and is lost.

**A game that does not start** is one that exits, refuses to start or shows
no picture in 300 s (`BOOT_WAIT`). The binary from before the build then
runs the same way, the answer says why the new one did not, and later
starts use `h2-before` until a build's game starts. If that one does not
start either, no game runs and the answer has both reasons.

**Compare** shows the two pictures one over the other: drag to wipe
between them. It opens by itself after a rebuild the button started, never
after an agent's.

## Interfaces

| Method | Does |
|---|---|
| `game.rebuild {profile?, check?}` | starts it and answers its status at once. `profile` is a cargo profile (`dev`, `release`, `play`). `check: true` runs `cargo check` and restarts nothing. Refused while one runs |
| `game.rebuild.status` | `{id, state, build, progress, errors, warnings, log, result}` |
| `game.rebuild.cancel` | stops the build. Refused once the new game is starting: `game.stop` ends that |

`state` is `building`, `cancelling`, `restarting` or `going_back` while it
runs, then `done`, `failed` or `cancelled`. `progress` is
`{crate, step, done, total, elapsed_s}`. `errors` rows are
`{file, line, col, message, crate, code}`; an error of no file (the
linker's, cargo's own) has nulls. `result` is:

| Field | Is |
|---|---|
| `state`, `stage`, `why` | how it ended; for `failed`, `build` or `start`, and the reason |
| `game` | which game runs: `new`, `old` or `none` |
| `build_s` | the build |
| `boot_s`, `first_picture_s` | from the old game's stop to the new one in its level, and to its first picture |
| `crates` | the crates compiled |
| `before`, `after` | the two pictures, PNG files under Studio's output directory (`game/rebuild`); the last five rebuilds' are kept |

```sh
h2 studio game.rebuild '{"check":true}'
h2 studio game.rebuild
h2 studio game.rebuild.status
```

**Rebuild game** is in the global bar while the last game's `h2` is in a
cargo target directory (`ui::rebuild::button`). It is **Stop build** while
it builds.

## Rules and limits

- One rebuild at a time.
- A World on a game Studio did not start, or on a stage, a film or a
  package preview, is left alone: the build ends `done`, `why` says so, and
  the next start runs the new build.
- Another level opened, or the game stopped, while the new game starts
  ends the rebuild as `cancelled`.
- An `h2` named in the Game panel replaces the rebuilt one.
- Studio itself is not rebuilt. A change to a crate that both use shows in
  the game, and in Studio after its own build and restart
  ([update.md](update.md)).

## Not verified

- A real cargo build from the window, and the times on a warm target
  directory.
- The wipe on screen.

## Related

[update.md](update.md) (the restart with no build),
[realtime-edits.md](realtime-edits.md) (edits that need no restart),
[game-view.md](game-view.md) (the World and its game).
