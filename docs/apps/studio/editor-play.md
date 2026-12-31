# The editor for developers: play and playlists

Status: Built.
Switch: none.

Play and pair, embedded play, start mode and playlists. The index is [editor.md](editor.md).

## Launching Studio

Run `h2 studio` to open the editor. With a disc, the desktop CLI checks the
same cached game module as [Play](editor-play.md), building it if stale
before starting the separate `h2studio` next to `h2`. Studio uses that
same `h2` and image directory when you start a game. The launcher does
not start a game session or import maps.

```sh
h2 studio --disc /path/to/halo2.iso --pick zanzibar
h2 studio launch --no-disc
h2 studio extract MAP --kind sound   # tags as files, no window (extract.md)
cargo h2 studio
cargo h2-all --release
cargo build --locked --release -p texture-upscale-run
```

Use `h2 studio launch` to pass any editor flags, including a leading
`--socket`. A loose map, a folder, a screenshot, or a headless server
without an explicit disc skips game preparation. The standalone
`h2studio` also runs directly.

| Started as | Editor it runs |
|---|---|
| installed `h2 studio` | the `h2studio` beside `h2` (or beside the file `h2` links to) |
| `cargo h2 studio` | builds `h2studio` and `level-view` in h2's profile, then builds `texture-upscale-run` separately and launches Studio (`tools::studio::editor_build`) |
| `cargo h2-all --release` | builds release versions of `h2`, `h2studio` and `level-view`; build `texture-upscale-run` separately and install all four in one directory |

Cargo unifies features over the packages one invocation selects. The
checkout launcher and the `h2-all` alias (`.cargo/config.toml`) select the
same shared feature set as `cli` alone. The local texture model runner
builds with its own feature set.

## Play and pair

The **Game** panel (a tab beside the log, scenario tool) starts the game
on the map being edited, or connects to a game already running, through
the game's agent socket ([agent-api.md](../../extensions/agent/agent-api.md)). The
code is `studio::play` (`play.rs`, `play/{launch,link,sync}.rs`) and
`ui/play.rs`; nothing of it runs the game in the editor's process.

**Play** (F5) takes the open document into the game, through the one session
(`play::session::Resolver::play_route`, [game-view.md](game-view.md), "The one session").
With a connected session it focuses or resumes it; while the session is
starting or reconnecting a repeated F5 is absorbed; with none it uses the one
running game when you choose it or starts this document's game. With a matching map
it sends pending pokes, resumes a paused game and raises its window if
the game lists `editor.focus`. Structural edits require a freshly written
play copy. The editor calls `map.reload {file}` when available, relaunches
its own game otherwise, or leaves the edits pending for a manual load in
a foreign game. F5 leaves the Edit switch as set. A game someone else started asks before receiving edits or switching
maps, and Studio never ends it or loads another map into it. The other choice in the map prompt opens the game's map here.
`play::playtest::decide` supplies the bar, Game menu and socket API.

ick draws the open map in the World itself. The game starts at rest when
something needs it, unless **Start the game** says otherwise, and the World
shows its picture only while somebody plays
([level-view.md](level-view.md#what-needs-the-game)). Play mounts the
simulation in place ([game-view.md](game-view.md#the-game-at-rest)).

The link gives a due status poll a turn between queued calls. Even when
the poll is slow, a queued command gets a turn before the next poll.
For its held start Studio reads the editable tag index only after the
first in-level status, when the map identity has settled. It also asks
the game to fill placements after that status,
so the fill cannot delay that status. Some multiplayer placements may
appear after the first picture.

`game.start` ([agent-api.md](agent-api/agent-api.md)) and a launching F5 are the same
start (`Play::start_own`): the game runs with `--editor`, no window of its
own, and is shown in the Game panel ([game-view.md](game-view.md), "Own
mode").

### Edit and Play

One key and one button switch between **Edit** and **Play**
(`play/mode_switch.rs`, over `play/sim_pause.rs`):

| Mode | What it is |
|---|---|
| **Edit** | the free editor camera moves; the Spartan stays frozen where he stands, the simulation unmounted, the game still drawing |
| **Play** | you are the Spartan; the simulation is mounted |

| Ask | Does |
|---|---|
| Play, no Spartan yet | Walk here: the Spartan at the camera's position (below) |
| Play, Spartan frozen | resume: same tick, same Spartan |
| Edit, playing | pause in place: the Spartan is read (`sim.objects`: transform, animation channels, held weapon), then `sim.mount {mounted: false}` stops the ticks; the World's camera leaves his head for the free editor camera (`play::fly_out`) |
| Shift+F6 | **Spartan to camera**: Walk here again, replacing him |

The toolbar's Play is **Pause** while he plays and **Resume** while he is
frozen. **F6** with no text field focused is the key (Shift+F6 is Spartan to
camera; at rest it walks). F6, F5 and Shift+F5 do
nothing while a menu or a dialog is open (`ui::play::play_key`).

At tick zero a held level can still be waiting for its first local player.
Walk here mounts the simulation and keeps the game drawing from the editor
camera through the opening ticks. Studio sends the Player camera reset
when the game answers the placement request or the spawn wait ends
(`play/camera.rs`, `drive_camera`). F5 releases the same held game after
any pending edits finish.

F6, the Game window's **Pause**, **Resume** or **Play**, and Pause and Resume
in the menus make one request (`ui::play::pause_ask`): the switch above for
Studio's own game, `session.pause` and `session.resume` for a connected one. At
rest the Game window's button is **Play**.

Tab is not used: the model, mesh and block-out editors take it for their own
Edit mode. The toolbar's **Stop**, **Shift+F5** and the session menu's
**End** stop the game, `game.stop` ends it.

`game.mode` is the same switch for agents
([agent-api-pairing.md](agent-api/agent-api-pairing.md)); `game.pause` and
`game.resume` stay. The switch uses the pause and resume path, never a
relaunch.

A game whose own session is paused (mounted, `session.pause`) is a
third state: Play resumes it through the game's resume and moves no Spartan,
and the cinematic seek refuses it (`play::mode_switch`, `Rest` and `Stance`).
After Stop, Play (a Walk from the kept game) finishes in the same state as
any start, so F6 pauses and resumes him again. Without `sim.mount` the game's own `session.pause` is used and the
camera stays.

**The Spartan stays.** Stop and Edit keep the Spartan you controlled as a
`Figure` (`play/figure.rs`, `play.state`'s `figure`): he stays in the game's own
world at rest, where he stood, in the pose of the animation channels read, with
his weapon, drawn by the game. The next Play (Walk here, Launch, F5) replaces him.
A Play pressed while Stop is still reading him wins: the mount goes
out and the read's answer keeps no figure and sends no unmount
(`Play::overtake_figure_read`).

If Play arrives while the held level is checking its initial edit journal,
Studio keeps the requested position for that map and retries a timed-out
journal read for the same epoch. Once the journal answers,
Studio checks the move again before mounting. A changed map, Stop or a
newer play command cancels the pending walk. A nonempty journal still
requires the owner's decision in Patches (`Play::take_requests`).

**Stop** (Shift+F5) unmounts the simulation of the game the editor
started (`sim.mount {mounted: false}`): the game stays booted, following the
editor camera and showing live edits. The next Play mounts it in place
([game-view.md](game-view.md#the-game-at-rest)). A game with no
`sim.mount` is paused instead. With `keep_game_loaded` off, Stop closes the
game either way.

While the [status screen](game-view.md#the-worlds-loading-and-recovery-screen)
is up, Shift+F5 and its **Stop** are the same request. A game that is not up
yet, is lost, did not load its level or is about to start again after a crash
is ended and stays off (`Play::stop_ends`). A game being played whose level
only loads again is unmounted and kept, unless that takes over 8 seconds.

Stop is refused for a connected game, which `game.disconnect` releases. With no game,
Play launches the document in editor mode, with no window of its own.
A launch that needs a play copy uses this command.

```
H2_AGENT=<cache>/h2recomp/editor-<pid>-<n>.sock H2_MAP_DIR=$TMPDIR/h2studio-play-<pid>/maps \
  h2 play <disc> --data <data root> --level <map> --title 'Halo 2 - <map> (h2studio)' --editor
```

- `h2` is the path in Game > Advanced, else `$H2_BIN`, else the `h2` beside the
  editor's executable (`h2.exe` beside `h2studio.exe` on Windows), first beside the
  file a symlinked editor points to (`~/.cargo/bin/h2studio` into
  `target/release`) and then beside the link itself, else
  `~/.cargo/bin/h2`, else `h2` on the `PATH`, else the lab host's copy
  (`launch::find_h2`). A dangling `h2` link on the way is skipped and named
  once on stderr, in the job's first log lines and in `game.status.h2.skipped`
  (`launch::locate_h2_from`). The editor never builds it.
- For an unchanged native store level with the default setup, Studio writes
  only `studio-store.json` in a fresh launch directory. The game opens the
  named store file and checks its recorded SHA-256 against the document.
  [Map overrides](../../runtime/vfs/storage.md#map-overrides) covers the
  two store sources and the refusal when they change.
- The game plays a copy as written. The package set's rewrite runs over every
  map the game serves, the override's files included, and would give a retail
  map the set's items and a new header checksum, so `launch::write_launch_copy`
  marks the copy's map as the directory's exact map
  (`workspace::serve::mark_preview_map`, the `studio-package-map` file the
  game's rewrite reads at boot: `PackageRewrite::with_preview_map`). The game's
  `edit.map` checksum is then the copy's header checksum, which `game.status`
  `edits_blocked` compares (`edits::map_refusal`). For a store level,
  `sandbox::StoreLevel::open_scenario` preserves the source game in the
  basename. Both `--level halo3_guardian` and the play copy
  (`halo3_guardian.map`, `launch::served_stem`) use that name. The VFS's level backend serves the store's own
  image for a name the override dir does not hold.
- A copy is a whole map with little changed. On APFS it is written over a
  clone of the copy before it, or of the map file it is made from, and only
  the blocks that differ take room (`PreviewSnapshot::write_like`,
  `crates/tools/scenario-core/src/save/over.rs`). Its bytes are the same
  either way. The first copy of a level from a disc image has nothing to
  share and is written whole.
- `$TMPDIR/h2studio-play-<pid>` goes when Studio ends
  (`launch::ScratchGuard`). What a killed one left goes at the next Studio's
  start (`host_dirs::tidy::studio_temp`).
- The disc is the open image or the extracted disc containing the open
  `maps` folder or file. Otherwise Play uses `H2_DISC` or the repository's
  `disc/halo2.iso` (`launch::source_disc`, `editor_core::default_disc`).
  For a play copy, the editor resolves the launch level with
  `level_boot::resolve_from` over one scan of disc headers. For a Map Pack map
  this is still the Halo 2 disc: `h2 play` installs the map pack itself from
  `mappack.iso` beside that disc (the `map-pack` package's `convert` item,
  `package_prepare::before_boot`) and the
  editor's copy plays through the override. When the open pack is
  elsewhere, the editor logs that `h2 play` will not install it (it does
  not run `h2 import-mappack` itself).
- A package opens under its manifest's `base.map`. If the document name
  does not resolve, `launch::write_launch_copy` tries the internal cache
  name and scenario path. It writes the edited bytes under the resolved
  level's file name for `H2_MAP_DIR`. The document stays unsaved. When
  the cache name and scenario resolve to different levels, or none of the
  names resolves, Play keeps the running game and explains how to load
  the map from the game's map list.
  [Map packages](../../formats/content/maps.md#8-saving-packages-from-the-editor)
- `--level` boots the level with one default player
  ([level-boot.md](../app/level-boot.md)).
- **Spawn** offers the level's own spawn, the editor camera, the selected
  placement and **Where I was**. The last becomes the default once the
  stream supplies a local player on this map. After a reload the editor
  checks the copy's checksum and the requested activation (a new epoch on
  hosts without the activation counter), then waits for gameplay and
  at least 30 ticks before restoring position, yaw and pitch with `sim.state.set`.
- **Game > Pause the game while I edit** pauses on editor window focus.
  It defaults to off. F5 resumes a paused game.
- The game's output goes to `play-<n>.log` in the scratch directory.
  Game > Advanced shows the path. The editor waits up to 20 minutes for
  the socket because `h2 play` may build its image first.

**Connecting** to a running game is for agents: `game.list` finds games and
`game.connect {socket?}` takes one (`api/game_link.rs`). Studio's UI has no
game list, Connect, Disconnect or socket box, and only launches its own
game. `play::pair::Finder` looks every second on its own thread: the agents
directory (`agent_proto::discover`, where `h2 play` opens `<pid>.sock`
unless `H2_AGENT` is set; leftover sockets nothing answers on are removed)
and the sockets `launch::discover` lists. Each is asked `session.status`.
Nothing connects on its own, and nothing replaces a live session (Studio
holds one, [game-view.md](game-view.md), "The one session"). A batch
playtest worker is never listed. The game is taken to hold the map as the editor shows it at that moment.

`Play::link_view` supplies the session state in the global bar’s menu and the Game panel, and
the `link` in `game.status`. The status bar has shorter words for it
([shell.md](design/shell.md#status-bar)).

| Session state | Meaning |
|---|---|
| No game | Play is available when a map is open. |
| Game running | The game matches the open map (solid dot) or its map is unknown (hollow dot). Click to pair. |
| `Game on <map>` | A found game on another map. Click to pair. |
| `<n> games running` | Several games found. |
| Connecting… | Click for **Cancel**. |
| Reconnecting… | The editor retries the discovered or explicitly named socket for up to 30 seconds. Click for **Cancel**. A matching epoch and checksum preserve acknowledged edits. An interrupted write requires a fresh journal check. |
| `Viewing <map> · <phase>` | The editor reads the running game in View mode. |
| `Editing <map> live` | The Edit switch is on and tag and placement edits can reach the game. The viewport frame and the inspector’s Live label indicate the edit state. |
| Starting the game | The Edit switch is on and the link has not finished asking the game what it takes (`in_short::passes`). |
| Edits stay here | The Edit switch is on and the game is blocking writes. Hover for the reason. The viewport frame is amber. |
| `Game on <map>` | The game is on another map. Click for `Open <map>`. |
| Game lost | Hover for the reason or click for **Connect again**. |

Connecting to an already-running game starts in View. Play starts its own
game in Edit, and keeps Edit through the loads the game reports while it
settles on the level (`edits.rs`, the `own_start` lease); only a play copy
whose checksum differs puts it in View. Use the **Edit** switch in the bar or Game panel to change
mode. The Game panel's Session section shows the map, phase, tick,
session kind, stream rate, delay and counters. Player holds the camera,
teleport and spawn controls.

While paired, `play::Play` keeps a control connection for commands and
status, and a second connection for the binary live mirror.

- **Live objects** use their definition's model in the bind pose.
  Player labels show the name and team, and an aim line follows the
  unit's targeting vector. The viewport interpolates streamed transforms
  between game ticks ([live-mirror.md](../live-mirror/live-mirror.md)).
- **Edits sent live.** The editor compares changed tag and placement fields
  with the bytes it expects in the loaded map. Edit sends these fields in
  one conditional `edit.batch`. Undo and redo use the same path. A conflict
  leaves the entire batch unapplied. The inspector and tree mark refused
  fields in red and conflicts in amber. The bar and the game's editor
  plate show the largest issue count. Clicking the bar's count opens
  **Pending**. On a conflicted field, choose **Take the game's value**
  to put the game's value in the document or **Overwrite** to send the
  document's value. In a narrow column the first link reads **Use game**.
  Rest the pointer on **Changed in game** or **Refused** for the game's reason.
  The field badge shows when the game reads it.
  Moving or turning a placement also moves its linked live object. Deleting
  a placement deletes that object. **Respawn now** applies creation-time
  edits using the loaded placement. Pending shows when a changed block or
  an appended placement needs **Reload**.
- **Go to player** puts the camera's focus on player one, looking the way
  they face. **Teleport player here** moves them to the ground under the
  camera's focus; **T** over the viewport moves them to the point under
  the cursor (`sim.state.set`).
- **Pause**, **Step** (1 to 600 ticks, set in Game > Advanced) and **Resume** (`session.claim`,
  `pause` with the 10-minute limit, `step`, `resume`, then `release`, so
  other clients may act again). In `h2 play` a pause also stops the
  window's event loop (agent-api.md).
- **Co-op.** In a synchronous session (co-op host or guest), as a
  multiplayer client, or when the session can't be read, the editor
  sends no edits, no teleport and no spawn (`SessionKind::writes`, the
  rule `sim.state.set` already enforces in the game): a write on one
  machine desyncs the others.

Tests (`play::tests`, against the agent crate's server and executor with
an invented game behind them, no game data): pairing and streamed
objects, Go to player, tag and placement edits in one `edit.batch`,
both choices when the game's copy differed, undo, an added
entry as a reload, teleport and the spawn, no writes in co-op or with
another map loaded, pause/step/resume and control given back, a lost game,
nothing listening, and the play copy of the map (an edit in it, the map
still unsaved). `play::sync::tests` and `play::launch::tests` cover the
diff and the command line.

Not yet:

- **Checking the game's copy.** Pairing trusts that the game runs the map
  as the editor shows it; a field whose `old` differs is reported once.
  Reading the game's placements back (`edit.get` per block) would show
  the difference before the first edit.

### Embedded play

The game's picture inside Studio is in [game-view.md](game-view.md): the
World in Play and the Game panel, fed by a shared-memory ring of
the game's frames, one game session, launched in editor mode or
connected, with the game always a separate process.

## Step

Open **Game > Inspect > Physics** for [the physics pane](physics-lab.md).
Pause there and press **One tick** to inspect a moving body or a contact. The Game and Session menus step the number of ticks set
in Inspect. The editor camera stays live when the simulation is held.

Studio uses `cinematic.step` for its own held game and `session.step`
for a session pause. A game without the held-step method must use a session
pause. See `play/step.rs` and [Stepping a game at rest](../../extensions/agent/agent-api-session.md#stepping-a-game-at-rest).

## Sandbox

[Play setup](playtest.md#play-setup) selects the sandbox and, on multiplayer
maps, the starting loadout for this level. **Map native** is the default.
Applying changes ends this level's editor game. The next one starts with
them. Another person's game stays connected and
cannot take these choices.

| Selection | Map and edits |
|---|---|
| Map native | The normal editable launch includes document edits. |
| Explicit map's own sandbox | A clean original with a store image uses the fitted HUD. A modified map keeps its play copy. |
| Another game’s sandbox on a clean original level | The game builds from the imported tag store. It uses the level spawn and owns the tag index, HUD and movement. Live map edits and reload with edits are off. |
| Another sandbox with changes the store cannot see | Studio explains which changes would be missing. Use Map native to keep editing. |
| No matching store or level | Studio reports the missing import. Map native needs no sandbox conversion. |

`play/setup/preview.rs` checks how the game will serve the map before
`play/launch.rs` writes a copy. A store build starts without a map
override.

For a level on the disc or its Map Pack, Studio compares the
open file’s header checksum with the original. A modified copy still
needs Map native after saving and reopening it. The [loadout](playtest.md#play-setup) applies to a scratch
variant and the saved source stays unchanged.

## With the package

Play takes along what a package has for the open level, so a sound, picture,
model or tag that was saved is in the game at the next Play
(`app/play_package.rs`, `play/with_package.rs`).

| Part | What it is |
|---|---|
| The package in front | the one last saved to, while saves go where they went then; else the one [saves go to](frame.md#saves-to). It is on, and something in it is for this level. When nothing in it is, the one the open level is saved in |
| What goes in | what the level as it is open has not: the package's sounds, pictures, models, new tags, plants and cinematics, those of its `edits` lines the document does not say, and the same of the packages it requires. Its placements, its flocks, its fog and the fields read into the document are in the play copy already |
| What wins | an unsaved change of the same field. A tag with unsaved changes to a list keeps the document's version of it, and the Log says so |
| The build | on a thread, over a copy of its own (`build_over_copy`), a few seconds. The finished copy is kept until the document, the packages or the game type change: every start and reload takes it as it is |
| Without it | **Leave my package out**, a tick in Play's list, kept for the level until it is chosen again (`App::set_play_with`) |
| Meanwhile | the status bar says `Building <package> into <level>, <n> s`, and that the game starts by itself where Play was pressed; so does the World with no game yet ([game-view.md](game-view.md#the-worlds-loading-and-recovery-screen)). Stop calls it off. Play pressed while the game at rest loads the level again waits until it is up (`Play::play_after_reload`) |
| It does not build | Play says `<package> can't be built into <level>: <why>`. The game at rest starts without it |

```text
no game yet      Play ─> build ─> start            (nothing changed: start)
game at rest     a save ─> build ─> it loads the level again ─> Play at once
while you play   a save ─> build ─> Pending lists the package; the next Play
                                    or Reload map brings it
```

**Simulate** does not wait for it. The other
[sandboxes](playtest.md#play-setup) are built by the game out of the
packages that are on, so Play takes nothing along there.

**Game audio.** The game Studio starts plays no sound until **Game audio** is
on. When a sound was saved from the open level and it is off, `Game audio is
off` and **Turn on** stand beside Play (`App::saved_sound_is_silent`).

`game.play` and `game.start` do the same, and take `package: false` for a
start without it ([agent-api-pairing.md](agent-api/agent-api-pairing.md)).

## As the original Xbox has it

**Show > Preview as** in the World's bar and the box beside Play pick between
this game and the original Xbox. The second choice plays the file File > Export writes for the
console, with everything that is ours off
([xbox-export.md](xbox-export.md#play-it-as-the-original-has-it)).

## Get in or take over

In Studio's own game, while the level plays, the player can drive any vehicle
and be any character that is alive in it (`play/possession.rs`).

```text
 in the window                          on a controller
   Game pane, Try things >                Menu (Options, Start):
     You are  ▾                           what you look at
   a vehicle's row, right click > Get in
   Squads, right click > Take over
        │                                      │
        └────────────► you are it, with the keys ◄┘
                               │
   Escape, or Menu ────────────┘ gives it back; Escape again frees the mouse
```

| | A vehicle | A character |
|---|---|---|
| What happens | your own body sits at the wheel, wherever the vehicle stands | the player becomes them; your own body waits where it stood |
| The call | `sim.unit.enter` | `unit.possess` |
| Giving it back | everybody in it gets out (`sim.vehicle.unload`) | `unit.release`: you go on in your own body and they go on by themselves |
| Refused when | somebody drives it, or this body has no way to sit in it | it is dead, or it is a player's |

- **Which one.** The toolbar's list has the eight nearest vehicles and the
  eight nearest characters, with what is picked first. **Game > Get in or
  take over** takes what is picked in the World, else what the player looks
  at. A squad's **Take over** takes the first of it that is alive; under
  **In the game** it takes that one.
- **With no game yet.** **Get in** in the level's list starts the game, puts
  you beside the vehicle and then at its wheel. It waits 20 seconds for the
  vehicle to be there.
- **The keys come with it.** Taking one from the window or a controller puts
  the player's view in the World and gives the game the keyboard, the mouse
  and the controller. The camera is what it was once they are let go. A take
  through the agent API gives only the view.
- **Abilities.** `F7`, `F8` and `F9` do what the character can, in the
  list's order: no character has more than three. The line under the picture
  names them.
- **Escape** gives back what was taken and keeps the keys. With nothing
  taken, while the game has not answered, or after it refused to take one
  back, it frees the mouse.
- **When it is off.** The level must play: at rest or paused each way in says
  which key starts it. A recording in Cinematics keeps the actor to itself.
- **The AI may still steer.** A character taken over keeps its AI actor.

A vehicle entered with the game's own key is the game's: Escape frees the
mouse and the game's key gets out. Agents use
[`game.possession`](agent-api/agent-api-pairing.md).

## Walk here and Launch

The arrow of the toolbar's Play lists the ways into an open level, and the
one that is picked is what Play and F5 do on it from then on
([frame.md](frame.md#the-play-button), `app/play_way.rs`).

| Action | What it does | Code |
|---|---|---|
| **Walk here**, Cmd+F5, or **Play from here** in the Game menu | The Spartan stands at the camera's position, facing the camera's heading, in the game at rest; its simulation mounts and the World shows his view. **Shift+T** over the World walks at the point under the cursor (`PlayUi::walk_key`) | `Request::WalkHere`, `PlayUi::walk_here`, `PlayUi::play_shortcut` |
| **Launch** | **Play the mission** on a campaign level, **Play a round** on any other. A fresh start of the level as a normal game on the Spartan's camera. A campaign mission starts from its start. Any other level is played as the box beside Play says: a game type (found by its name in the list), or a variant saved in the `game-variants` folder (`App::variants_files_typed`), with **Bots** (None, 1 to 15) and **How well they play**. **Watch the bots** starts the same round on the free camera, with four bots where none are chosen. **Forge** names the open Forge document when it is a map variant of this map, and starts the level in Forge with it | `Request::Launch`, `Request::StartOwnForge`, `Play::start_own_variant`, `Modes::launch_mode`, `PlayUi::launch_chosen`, `PlayUi::launch_watched` |
| **Simulate** (`game.mode`) | Run the held level with the free camera. The full simulation runs, including machinery, riders, AI and mission scripts. **Pause** freezes it again and **Resume** goes on at that tick. | `Play::simulate_here` mounts the game and retains the editor camera without moving the player. |
| **Superbounces** | A tick in Play's list (`Pairing::superbounce`, off by default). With it on, Walk here forces the game's Superbounce mode on, so the assist, the readout and the guide run at the spot you walk to, on any map and game type | `Play::apply_superbounce`, `superbounce.set` |

While a game is paired the Game pane has two more groups (`ui/play.rs`):

| Group | What it has | Code |
|---|---|---|
| **You** | Health, shield, the weapon held, position and the vehicle ridden, from the sample the picture has. The second weapon is not in the sample, so it is not shown | `play::live_object::yours` |
| **Try things** | **Can't be hurt**, **Endless ammo** and **Speed**: the game's own `god`, `infinite_ammo` and `game_speed` cheats, for a game ick started. Each switch shows what the game last answered, and is off with the game's reason where it refuses | `play::inspect::Ask::Try`, `Ask::Speed` |

Stop on a walk unmounts the simulation and keeps the game at rest; the
editor camera flies out of his head to behind him
([game-view.md](game-view.md), "Out of his head"). Walk here needs the game
at rest on this level. While the renderer shows the level and that game is
on its way, a walk is kept and made when it is ready
([level-view.md](level-view.md#starting-the-game)); otherwise it is off.

`game.play {mode: "walk", at?, superbounce?}` and `game.play {mode:
"launch", variant?}` are the same two actions
([agent-api-pairing.md](agent-api/agent-api-pairing.md)).

**Superbounce playtesting.** Launch with `variant: "superbounce"` (the
Superbounce group under **Played as**) starts the map on the Superbounce game type:
its script requires `hud.superbounce`, so the game's mode runs with its
HUD, readout, guide and assist. Studio's game is `h2 play --editor`, which
registers the mode as any `h2 play` does (`boot::superbounce_mode::register`).
Walk here with Superbounce has no game type to turn the mode on, so
Studio sends `superbounce.set {on: true}`, which the game accepts only
for an editor's game; Stop unmounts the simulation and sends `{on: null}`,
giving the mode back to the game type.

The **Bot superbounce spots** layer
stays drawn while playing: over the editor camera's picture and over the
Spartan's own view (`viewport::spots_overlay`, within 70 units of the
eye). The level check of the World's Playtest pane has a Superbounce row beside the
game types, with the spots the bots know and the spots proven
([playtest.md](playtest.md), "Level readiness"); the Superbounce view of [Bots and training](design/training.md) runs the spots
with many Spartans ([playtest.md](playtest.md), "The superbounce simulation"); its Run turns the mode on in Studio's game itself.

## Start mode

**Played as** in the toolbar and the Game pane's **Next start** open the
same searchable game-type picker (`ui/play/launch_options.rs`). Choose a
built-in game type, a saved variant, Siege or Firefight. **Use a file…**
takes the path of a `.h2variant` or `.rules` file. For Firefight,
`game.start` accepts `script: "firefight"` or `mode: "firefight"`. A level of
the disc has no squads for its waves to spawn into, and the start is refused
with the way there: the Firefight pane's **Test my waves**
([game-setup.md](game-setup.md)).

The Game pane holds the live session, bots, player and advanced controls.
**Changes** at the foot says where each change stands in the running game
([game-view.md](game-view.md#changes-while-the-game-runs)). **Pending edits**
opens the edit queue on Running game.

The choice is kept per open map
(`play::mode::Modes`) and is what **Start**, F5 and a `game.start` with no
params start. A mode is a variant text (`Mode::variant_text`): a script's is
the record **Save game variant** writes (`rules_edit::game_variant_of`),
Firefight's is the first built-in wave set's record
(`hopper_edit::choices::default_firefight_record`), a file's is the file.
`Play::start_own_variant` writes it to the scratch directory
(`launch::write_variant`) and `Launch::command` adds `--game-variant`; the
default adds none. `game.start {variant?, script?, mode?}` names a mode
for one start and the document keeps it ([agent-api-pairing.md](agent-api/agent-api-pairing.md)).
Bots and Forge are not modes (`play/start.rs`): `game.start {bots,
bot_difficulty}` seats bots in whatever mode starts, and `game.start
{forge: true}` starts a Forge session, which takes no mode
([game-view.md](game-view.md#bots)).

## Playlists

[Playlists](design/playlists.md) is the page: the 16 playlists of a
`multiplayer_hopper.dat`, their maps, game types and sizes, and serving them
on Live. The web admin's builder
([live-admin.md](../../live/live-server/admin/live-admin.md),
`web/src/admin/HopperBuilder.tsx`) edits the server's copy in the same terms.

**The file.** Either form opens: the raw 0x162cc0-byte image the console
caches, or the download envelope (header, size, zlib) the server publishes.
Save writes that form as a `playlist` item in the edit target: the open file's
own item when it is one there, else a new `playlists/multiplayer_hopper.dat`
or its first free `-<n>` (`App::playlist_save_place`,
`package_doc::document_place`). An envelope larger than the game's 128 KiB
download buffer is refused: the game would keep its built-in playlists. With
no file open the tab says **Playlists** and Save is off with the reason
(`shell::NO_PLAYLIST_FILE`).

**Undo.** Each change is one step, a run of typing or a drag is one, and undo
walks back past a save. A receipt names the playlist and the change
(`PlaylistEdit::receipt`), and Undo and Redo say what they took back and where
("Undid Description change in Rumble Pit", `commands::playlist_change`) and
bring that playlist forward.

**Game variants.** An entry's game type is decoded from the 0x130 bytes its
slot will carry. The list offers the default lineup's matchmaking variants
(the records of scripts, `live_proto::hopper::defaults`), the built-in
Firefight sets, the variants of the runtime's save storage and `.h2variant`
files loaded this session, each only when it runs a rules script (mode 2) or
names a built-in set: a hopper plays no others, so the disc's built-in
variants are not offered and `model::set_variant` refuses a record with no
script. Picking one copies its `GameVariant::to_bytes()` over the slot's
`+0x24c..+0x37c`; the map id, weight and every byte before the variant stay
as they were. A variant the game's clean-up would change
(`variants::record::check`) is off with the reasons, and is refused if picked
another way. `playlist.entry_variant {playlist, entry, script}` gives an entry
the record of the script open in the script editor (`script: "open"`) or of a
starter by name (`rules_edit::find_starter`,
`variants::portable::record_for_named`); a script made elsewhere is written as
a `.h2variant` with `h2 variants from-script` (a preset with `--preset NAME`)
and loaded as a file.

**Map variants.** The Forge maps an entry can have are the `map-variant` items
of the packages that are on, and the variants saved in the game or fetched
from Live (`app/playlist_variants.rs`), of the entry's own map. The `.dat` has
no room for them, so Save and Export keep them in
`<file>.map-variants.json` beside it (`live_proto::hopper::map_variants`),
which names the file by hash: opened beside another version of the file, it
is left out and the log says so. A save or an export that would replace such
a file asks first, names it, and saves on **Replace and save**
(`app/playlist_table.rs`); `doc.save` and `doc.save_as` refuse until they
are given `replace_map_variants`. Two entries of a playlist with the same map
and game variant must have the same map variant; the page names the pair and
Save waits
([live-admin-api.md](../../live/live-server/admin/live-admin-api.md#map-variants-on-entries)).

**Old playlists.** The web builder's historical lineups, resolved against the
disc's maps and the entries already in the file (each new entry copies a whole
published entry of the same game type, preferring the named variant, then the
same team play).

The editing logic (`crates/tools/hopper-edit/src/model.rs`, driven through
`hopper_edit::HopperSession`) mirrors the server's `apply_patch`: every
entry remembers the slot its bytes come from, and writing back copies
that whole 0x37c-byte slot (game variant and unknown blobs) before
setting the edited fields, so reorders and copies lose nothing. It is
stricter about untouched bytes than the server: an unchanged playlist is
not rewritten at all, and in a changed one the title and description
(written to all nine language slots) are rewritten only if they changed.
An unedited file saves to the identical image. Only changed playlists are
validated, with the server's rules.

A picked game variant is kept as the whole 0x130-byte record beside the
entry's source slot; `model::slot_bytes` builds the slot (source bytes,
then the picked variant over the tail, then the editable fields) both
for the save and for what the page shows. The record's string, flags and
second dword lie inside the variant (at its `+0x00`, `+0x48` and `+0x58`),
so picking re-reads them from the new record. Variants that came with the
file are written back as they are, never judged.

Level names are the ones every client has
(`live_proto::hopper::defaults::RETAIL_MAPS`, `MAP_PACK_MAPS`); the old
playlists look theirs up in the disc's main menu map (the globals'
multiplayer level list, as `h2 live assets extract` reads it for
`catalog.json`).
The presets' playlist texts are the preset's own; the disc's
`matchmaking_hopper_descriptions` strings are not read yet.

**Publish** in the page's Live pane serves the open playlists
([Live](design/playlists.md#live)). `h2 live hopper import <file>` does it on
the server's own machine from a saved file
(docs/live/live-server/admin/live-admin.md): the file, then the map variants
beside it.
