# Cinematics in Studio

Status: Partly built. Slices 1 to 3b (list, play, stop, scrub, camera point edits, the set piece, the timeline panel with cut styles and moved calls), possess and record, the main menu's flythrough, and package cinematics (new from a template, camera points, flags, titles and JMA shots, saved as package source), and the seek, pause and step in the game, which have no recorded successful run (slice 5); the map's own title and flag edits (slice 4) are not built.
Code: `crates/apps/studio/src/app/cinematics.rs` (`App::sync_cinematics`, `App::run_cinematic`, `App::cinematic_retime`, `App::cinematic_add_shot`, `Facts`), `crates/apps/studio/src/app/cinematics/bsp.rs` (`inherited`, `own_switch`, `anchor`, `App::cinematic_scene_bsp`, `App::cinematic_view_bsp`), `crates/apps/studio/src/app/cinematics/seek.rs` (`Session::run_from`, `start_failed`, `App::cinematic_say`), `crates/apps/studio/src/app/cinematics/set_piece.rs` (`read`, `retime`, `add_shot`), `crates/apps/studio/src/app/cinematics/set_piece/edit.rs` (`CutStyle`, `insert_at`, `move_call`), `crates/apps/studio/src/app/cinematics/timeline.rs` (`tracks`, `View`), `crates/apps/studio/src/app/cinematics/timeline_edit.rs`, `crates/apps/studio/src/app/cinematics/lanes.rs` (`setups`, `keys`, `fade_at`), `crates/apps/studio/src/app/cinematics/markers.rs`, `crates/apps/studio/src/api/cinematic_marks.rs`, `crates/apps/studio/src/ui/cinematic_marks.rs` (`overview`, `skim`), `crates/apps/studio/src/ui/cinematic_lanes.rs`, `crates/apps/studio/src/ui/cinematic_frame.rs` (`aim`, `frame`), `crates/apps/studio/src/app/cinematics/words.rs` (`call_words`, `game_problem`), `crates/apps/studio/src/app/cinematics/take.rs`, `crates/apps/studio/src/app/cinematics/history.rs`, `crates/apps/studio/src/app/cinematics/authored.rs` (`Authored`, `Edit`, `Template`, `App::cinematic_new`, `App::cinematic_author`, `App::cinematic_save`, `App::cinematic_shot_import`), `crates/tools/workspace/src/cinematic.rs` (`Cinematic`, `Cinematic::compiled`), `crates/formats/jma/src/camera_track.rs` (`camera_frames`), `crates/apps/studio/src/app/cinematic_drafts.rs`, `crates/apps/studio/src/app/camera_keys.rs`, `crates/apps/studio/src/ui/cinematic_timeline.rs`, `crates/apps/studio/src/ui/cinematics.rs` (`document`, `regions`), `crates/apps/studio/src/ui/cinematic_authored.rs`, `crates/apps/studio/src/ui/cinematic_drafts.rs`, `crates/apps/studio/src/viewport/cinematics.rs` (`shown`, `AuthoredKey`), `crates/apps/studio/src/app/cinematics/curves.rs`, `crates/apps/studio/src/app/cinematics/curves_edit.rs`, `crates/apps/studio/src/ui/cinematic_curves.rs`, `crates/formats/hs/src/cinematic.rs` (`timeline`, `timeline_in`, `Lookup`), `crates/formats/hs/src/recording_capture.rs` (`encode`), `crates/formats/hs/src/recording_curves.rs` (`Curves`), `crates/extensions/agent/src/cinematic.rs` (`install`), `crates/extensions/agent/src/sim/possess.rs` (`install`). Tests: `crates/apps/studio/src/app/cinematics_tests.rs`, `crates/apps/studio/src/headless/cine_shots.rs` (the page on the disc's maps: the timeline at both ends, the inspector, a `camera_set` shot's editable rows, a map with no scenes; `cine-*.png` in `<temp>/studio-frame-shots/`), `crates/apps/studio/src/headless/glyph_shots.rs` (a late event's row under the legend for open-ended items, a possessed actor; `glyph-late-event.png`, `glyph-live.png`), `crates/apps/studio/src/api/tests/cinematic_authoring_tests.rs`, `crates/tools/workspace/src/cinematic.rs` (its tests), `crates/apps/studio/src/app/cinematics/{set_piece_tests,timeline_tests,take_tests,seek_tests,bsp_tests}.rs`, `crates/apps/studio/src/app/cinematics/set_piece/edit_tests.rs`, `crates/formats/hs/src/recording_capture_tests.rs`, `crates/formats/hs/src/recording_curves_tests.rs`, `crates/apps/studio/src/app/cinematics/{curves_tests,curves_edit_tests}.rs`, `crates/extensions/agent/src/sim/possess_tests.rs`.
Switch: none.

| Piece | Where it lives | Studio reads | Studio writes |
|---|---|---|---|
| The cutscene | a script (`hs` tables) | decompiled source, as a timeline and a set piece | a shot's length, travel and cut style, an added shot, a call's tick, a take's cue |
| Camera points | scenario block | name, position, orientation | position, orientation |
| Cutscene flags | scenario block | name, position, facing | a package cinematic's own ([Package cinematics](#package-cinematics)); the map's, slice 4 |
| Titles | scenario block | name string ID, fade in, up, fade out | a package cinematic's own; the map's, slice 4 |
| A package cinematic | a `cinematics/<map>/<script>.cine.yaml` item of the edit target | its document | everything: [Package cinematics](#package-cinematics) |
| Recordings | scenario block | the Recordings tool ([rich-editors.md](rich-editors.md), "Recordings") | a take ([Possess and record](#possess-and-record)) |
| Field of view | the script's `camera_set_field_of_view` call | on the timeline | slice 3 |

A cutscene is a script. Studio lists the scripts whose own source takes the
camera, shows each as a timeline, plays one in the paired game and edits the
camera points it flies between. One rule holds: Studio never guesses a time.
A wait it cannot count is shown as open, and every tick after it as a lower
bound.

The page's **New cinematic** (at the top of the outline, or on an empty
timeline while the outline is hidden) makes a package cinematic from a
template ([Package cinematics](#package-cinematics)).

**Go to → New cinematic** opens a source draft with its timeline in the
Cinematics page's drafts. Drafts are stored in the Studio data directory. Open a
scenario and use **Compile into** to install the script in the open editor
map. Its cues then appear in that scenario's Cinematics view. The cue being
typed is written into the draft before **Compile into**, another cue or
another draft (`App::cinematic_cue_apply`); where its span no longer holds
what it was picked from, the text stays and the panel says why. **Compile
into** is offered once a dry compile shows the open map takes the draft
(`App::cinematic_draft_fit`); else the map's reason shows in its place.

## How it works

```mermaid
flowchart LR
  M[open map] --> S[Scripts tool: decompiled sources]
  M --> L[level blocks: points, flags, titles]
  S --> T[hs::cinematic::timeline]
  T --> P[Cinematics panel]
  L --> P
  P -- cinematic.play / stop --> G[paired game: hs VM thread]
  P -- point edit --> D[session: unsaved 24 bytes]
  P -- cinematic.point.set --> G
  P -- scrub, look through --> V[Game panel free view]
```

### The timeline

`hs::cinematic::timeline` reads one script's decompiled source as forms and
walks them in order with a clock of ticks (30 a second).

| Form | Effect on the walk |
|---|---|
| `(sleep N)`, `N` a literal | the clock moves `N` ticks |
| `(sleep <expression>)` the walk can count (`cinematic::sleep_ticks`) | the clock moves that many ticks; under 0 is 0 |
| any other `(sleep <expression>)`, `(sleep_until ...)` | an event on the `wait` track; `open` is counted |
| `(begin ...)` | each form after the one before |
| `(if ...)`, `(cond ...)` holding a cutscene call | its calls show at the branch's tick; `open` is counted |
| a known call (`hs::cinematic::CALLS`) | an event on its track; an argument that is a tick count gives its length, else its animation's frames (`cinematic::animation_ticks`) |
| a call to another script of the map | an event on the `script` track; its body is not walked |

Tracks: `control`, `camera`, `title`, `fade`, `recording`, `script`, `wait`.
A script is a cutscene when it holds one of `hs::cinematic::MARKERS` (the
calls that frame a cinematic or take the camera). The length is the clock's
end, or the end of the longest timed effect past it.

`timeline` walks with no map facts; `timeline_in(source, name, lookup)`
takes a `cinematic::Lookup`: animation frame counts by graph and name,
and the number globals no script sets. Studio builds it from the open map
(`app::cinematics::Facts`, read once a map in `App::sync_cinematics`).

### Halo 2's own cutscenes

A Halo 2 scene does not `camera_set` and `sleep`. It starts a camera
animation at a cutscene flag and waits on what is left of it:

```
(camera_set_animation_relative "...\\01_outro\\01_outro" 01_outro_06 none anchor_flag_outro1)
(custom_animation_relative chief "...\\masterchief\\01_outro\\01_outro" chief_06 false anchor_outro1)
(sleep (- (camera_time) sound_offset))
(sound_impulse_predict "...c01_outro_07_fol")
(sleep (camera_time))
(fade_out 0.0 0.0 0.0 0)
(sleep 69)
```

| Piece | Read from | Gives |
|---|---|---|
| Camera or actor animation length | the `jmad` tag the call names, its animation's `frame_count` (`tags::anim::AnimationGraph`) | the event's `ticks`: one frame a tick |
| Which argument names the animation | `cinematic::ANIMATIONS`: the graph and the animation, and a start frame for the `_at_frame` calls (the length is the frames left) | |
| `(camera_time)` | the last camera move's end, less the ticks since it started (`camera_set` travel, or a camera animation's frames) | ticks, 0 past the end |
| `sound_offset`, `prediction_offset` and other globals | the map's number globals that no script `set`s (`cinematic::constants`) | their value |
| Arithmetic | `+`, `-`, `*`, `min`, `max` over the above (`cinematic::value`) | a count, else the sleep stays open |

So `c01_outro_scene_06` (01b) reads with `open` 0: its camera event lasts
`01_outro_06`'s frames, the two sleeps end on that frame, and the scene is
those frames and the 69-tick fade after them. An animation the map lacks,
or a global some script sets, leaves the sleep open as before.

### Play and stop

| Step | Code |
|---|---|
| Studio sends the script's name to the paired game | `api::cinematics::play_on` |
| The game checks the session may be written | `agent::sim::SimHandle::writable_session` |
| The VM gives the script a thread, or starts its own again | `hs::vm::Vm::play_script` |
| The scheduler runs it from the next update; sleeps hold it as they hold a startup script | `hs::vm` |
| Stop ends the thread where it stands | `hs::vm::Vm::stop_script` |

The cutscene plays as the game plays it: units, sounds, effects and the
script's own camera. A static script the map never schedules gets a thread
that finishes with its body.

### Seek in the game

The playhead can move the cutscene in Studio's own game, which is held
(`sim.mount`, [game-view.md](game-view.md#the-game-at-rest)): drag the
ruler or the slider, or call `cinematic.scrub {in_game: true, tick}`. With
**Look through** off the game's own cutscene camera and letterbox are what
the Game panel shows.

One predicate decides whether the game can follow
(`play::mode_switch::stance`, published as `game.status`' `stance`). The game
is Studio's own child on the paired socket, its methods and status are read,
no load is under way, its map is not another than the open one and the
session takes writes. It is unmounted (Edit: a held start, P from Play, or
Stop) with no pause of the game's own session.

Playing and a session pause refuse with their reason, as does anything that
is not Studio's own.

```
 first seek   state.save start -> cinematic.seek {tick} -> poll -> land, held
 forward      cinematic.seek {tick, from: here}                (no load)
 backward     state.load nearest checkpoint <= tick -> cinematic.seek {tick, from}
 on the way   state.save every 150 ticks, 6 kept (the start besides)
 Stop         state.load start -> cinematic.restore {loaded: true} -> state.drop each
```

| Part | Where |
|---|---|
| Which origin, how many ticks to run, where checkpoints go, which to drop | `app::cinematics::seek::{plan, stops, evict, rewind_cost}` (pure) |
| The calls, over a fake-able game | `seek::Session` |
| A drag: live seeks at most three a second (`LIVE_EVERY`), the latest kept, a release always lands (the app drains the thread every frame while a job runs, with the preview off too) | `seek::Driver` (a thread), `CinematicAction::{Scrub, ScrubEnd}`, `App::cinematic_seek_pump`, the ruler, the slider |
| The game's ticks in bursts: up to 60 a frame, unpaced, then held | `agent::cinematic::scrub`, `game_core::sim_mount` (`Transport`, `BURST_PER_FRAME`) |
| Pause, step | `cinematic.pause {on}`, `cinematic.step {ticks}`: a held game runs ticks and holds |

**Ticks.** The game's transport counts a burst's ticks three ways: reserved
(`left`), taken by a frame and running (`pending`), and finished (`ran`).
A tick is finished at the gate of the frame after the one that ran it, so
`cinematic.seek {}` reports `running` until the simulation has run them and
`tick` counts only finished ones. The burst's elapsed seconds are written
before any tick is spent, and a burst's ticks simulate even with the
agent's calls queued. `cinematic.step` while a burst runs is refused, not
a replacement. Mounting the game (Play, `pause {on: false}`,
`sim.mount {mounted: true}`) cancels what is left of a burst and ends the
scrub's position; a seek that goes on from a checkpoint (`from > 0`) on a
running game is refused, and a seek whose script will not play leaves a
running game running.

**Checkpoints.** The start is the scrub's baseline: nothing is active until
it is saved, and Stop with none ends the scrub without claiming a put
back. A checkpoint on the way is optional: a busy boundary skips it
(`skipped` in the answer).

Every job names the game it was asked of and
the map's content revision (`seek::Binding`); checkpoints taken under
another game, or before a reload, an edit, an undo or a redo, are dropped
and never loaded, and Stop after such a change ends the scrub without
loading the old start over the new document. A seek of another cutscene
first puts the old one's start back on the same connection. Play, a
reload and an edit make what was asked stale (`Driver::invalidate`): the
job running ends between its segments with the burst held.

A seek that goes back loads the nearest checkpoint at or before the tick
and runs on from it. The newest end keeps the 150-tick spacing, so a
scrub back near the playhead costs at most 150 ticks of running besides
the load; the oldest end thins out as the six checkpoints are spread over
a longer cutscene (a drop is the one whose loss leaves the smallest gap
for its age), so a rewind from far back costs the gap it falls in
(`rewind_cost`). A game left running in real time (`pause {on: false}`)
has no known place: the next seek holds it and loads. Snapshots are the
game's ([snapshots.md](../../runtime/snapshot/snapshots.md)); each is a
whole machine, so only six are kept.

**Stop scene** loads the start taken before the first seek: the camera, the
letterbox and the objects are as they were. The game's `cinematic.restore
{loaded: true}` ends its scrub state and stops no script, so a script that
played before the first seek goes on. A start that will not load is an
error that keeps the start (the panel says to Stop again; the API answers
`REFUSED`). In the panel Stop runs on the seek thread without holding the
frame: it ends the job running, drops the waiting ones and answers when the
game has been put back.

**Play in game** puts a scrub back first, sends
the scene's BSP ([The shot's BSP](#the-shots-bsp)), then plays the scene
from its top and, in a held game, lets the simulation run for the cutscene
until Stop holds it again (`api::cinematics::play_on`). Whether the game is
held is `sim.mount`'s answer; when that read fails, the stance Studio
published decides (`edit` is held), so a held game is never left held. The
release goes through the seek thread when the playhead may drive the game,
else straight to `cinematic.pause {on: false}`; a game that stays held is
an error that says the cutscene does not run.

| Studio's play (transport Play, Space, L) | The own game |
|---|---|
| Starts at a tick | lands there, then runs on in real time (`seek::Op::Run`, `Session::run_from`, `App::cinematic_seek_play`) |
| Pauses (Space, K) or reaches the end | lands on the playhead, held (`App::cinematic_seek_follow`) |
| Goes round (Loop, a continuous script) | starts over from the new tick |

What the game said goes on the page and, when it fails, to the status bar
and the Log, once a cause (`App::cinematic_say`): a drag or a held
refusal that says the same thing every frame is said once, until something
else is. A playhead with no game paired is Studio's alone and says so once
in the status bar. A start the game cannot save (a game held by its frame
gate that never reaches a safe point) says what failed, that nothing
changed and to seek again (`seek::start_failed`).

### The shot's BSP

A Halo 2 scene script seldom switches the structure BSP itself: the script
that calls its scenes does, first (`c08_intra3` runs `(switch_bsp_by_name
deltacontrolroom_bsp3)`, then `c08_intra3_scene_01` to `_06`). Shown or
played alone a scene would stay in the BSP the level started in, so Studio
reads the switch as the map plays it (`app::cinematics::bsp`):

| Order | Where | Gives |
|---|---|---|
| 1 | the scene's own literal `switch_bsp` / `switch_bsp_by_name` before the shot (`own_switch`) | that BSP |
| 2 | the last literal switch before the call to the scene in a script that calls it, else in that one's callers, three levels up (`inherited`) | that BSP |
| 3 | the BSP whose bounds hold the shot's camera point, or the cutscene flag its camera animation is put at (`anchor`, `holding`) | that BSP |

A switch to an expression (`(switch_bsp (structure_bsp_index))`) is not
followed. A level with one BSP has nothing to switch.

| Who | When | What |
|---|---|---|
| The game | the seek that starts a scrub, after the start is saved, before the first burst (`seek::Session::bsp`, `Job::with_bsp`) | `sim.bsp.switch {bsp, queue: true}` with the scene's BSP (2, else 3 of the first shot), when it renders another; the burst's ticks take the switch and Stop's load puts the old one back. A game that will not switch runs nothing and keeps no start |
| The game | **Play in game**, before `cinematic.play` | the same switch; a refusal plays nothing and says why |
| The game | the scene's own switches (1) | it runs them itself |
| Studio's view | the playhead goes into another shot (`App::cinematic_view_bsp`), once a shot | the inspector's **BSP** row for that shot; with Follow camera on, a shot whose camera is an animation is framed at the cutscene flag it is put at |

The ruler and `cinematic.scrub {in_game: true, tick}` hold the playhead to
the static length (a lower bound when a wait could not be timed) or the
furthest tick the game has run the cutscene to; the game is asked for the
tick given, so a script that waits past its estimate can be scrubbed to its
real end.

### Camera points

| Edit | Path |
|---|---|
| Fields in the panel, `cinematic.point.set` | `App::cinematic_point_set`, one undo step |
| Gizmo drag in the viewport | the shared camera-keys gizmo (`ViewportView::camera_key_gizmo`, `viewport::cinematics::PointKey`), `CinematicAction::Gesture`, one undo step a drag |
| To the map | `Level::patches` (24 bytes a changed point) to `scenario_edit::Session::set_cinematic_changes` |
| To the paired game | the game's `cinematic.point.set`, at the end of a drag and after each set |

The viewport draws every point with the way it looks, the shown cutscene's
camera path and the playhead's camera
(`crates/apps/studio/src/viewport/cinematics.rs`):

| Mark | What it is | From |
|---|---|---|
| Camera path | a polyline through the points the `camera_set`s visit, in order; a repeat adds nothing, a point the map lacks is left out | `viewport::cinematics::polyline` over `app::cinematics::path` |
| Playhead camera | a frustum at the playhead's camera: the eye, a near face at 0.15 and a far face at 1.2 world units, at 16:9, and a tick on top for up | `viewport::cinematics::Frustum`, `shot` |
| Its lens | the script's `camera_set_field_of_view` at the playhead, else the game's default (`play::camera::DEFAULT_FOV`, horizontal degrees across 4:3) | `app::cinematics::lens_at` |

A package cinematic's animation shot is drawn the same way: it compiles to
sampled points and a `camera_set` each (`app::cinematics::authored::camera_points`).
A Halo 2 `camera_set_animation(_relative)` shot has no path and no frustum:
Studio does not sample the camera clip of its jmad.

Who draws them:

| Stage | Drawn by |
|---|---|
| The game's picture shows here | the game, as world marks (`viewport::cinematics::world`); Studio keeps the names |
| No game, or no frame of it yet | Studio, over its own view from the World camera, which flies as over the game's picture (`ui::level_editors` `Stage::Studio`, `viewport::cinematics::overlay`) |

The picked point takes the move and rotate gizmo. In a multiplayer level,
Studio opens the viewport on the first authored point with its default lens
([Opening a level](frame.md#opening-a-level)).

### Scrub and look through

The playhead is Studio's. `app::cinematics::pose_at` gives the camera at a
tick: the last `camera_set`'s point, or the straight line to it from the one
before while its ticks run. `app::cinematics::lens_at` gives the lens the
same way: the last `camera_set_field_of_view`'s angle, or the straight line
to it while its ticks run. Scrubbing moves the frustum and its lens on the
stage, with or without a game. With **Look through** on, Studio's own game
draws from that camera through the Game panel's free view
(`play::camera::Sync::choose`) at the default lens, and from the picked point
while one is picked, so a drag shows in the game as it happens.

## Set pieces

The shown cutscene is also read as a set piece (`set_piece::read`, from its
source as it is now), drawn under the timeline as rows:

| Row | What it is | Read from | Label |
|---|---|---|---|
| Shots | each `camera_set`, `camera_set_relative` or `camera_set_animation(_relative)` to the next | the timeline's clock | Code |
| Actor | the first argument of a recording, custom or scenery animation, `object_create`, `object_teleport`, `object_destroy` or `ai_place` call (`set_piece::ACTOR_CALLS`), one row a name | the calls | Code; the argument order is the decompiled sources', not checked against the executable's parameter table |
| Lines | `sound_impulse_start(_effect)`, `sound_impulse_trigger`, `sound_looping_start`, `ai_play_line*` and the title calls (`set_piece::LINE_CALLS`) | the calls | as Actor |
| Calls | every other statement the script makes | the calls | Code |

The inspector's **Set piece** section lists them (`ui::cinematics::set_piece`):

| Row (`piece_row`, one `DENSE` row) | Shows | Tooltip |
|---|---|---|
| Actor | its name, a chip for its kind (`tracks_ui::badge`) and `placed` when the scenario places it, then what it plays by short name, faint, cut with `…` | the kind, where it comes from, and every source path whole |
| Line | its time, then the call in words (`words::call_words`) | the words and the sound or text whole |
| Cutscene flags (`chip_flow`) | a chip a flag, wrapping to the next line | what a flag is for |

A short name is a tag path's last part, and an animation's graph and
animation (`objects\characters\miranda\08_intra3\08_intra3 miranda_03`
reads `08_intra3 miranda_03`; `words::short_source`, `tag_leaf`); timeline
clips use the same. Script strings show one backslash between a path's
parts, as the map holds them: the decompiled source writes `\\` and `\"`
(`hs::source`), and `words::unescape` reads them back for the set piece's
arguments, the clip labels and the script events' tooltips.

The walk is the timeline's and keeps what the timeline drops: where each
literal `(sleep N)` is, and whether it sits on the script's own sequence
(not in a branch or an argument). A shot is open when an untimed wait or
a branch makes its start or length a lower bound. A camera animation's
shot ends at its last frame, or at the next shot when that comes first; an
animation cue carries its frames as its length (`Cue::ticks`). An
expression sleep the walk counts is a call on the `sleep` track
(`set_piece::COUNTED`) with its ticks, and the clock moves past it as for
a literal one.

### Editing shots

| Edit | What changes | Code |
|---|---|---|
| Drag a shot's right edge | the shot's last literal sleep on the script's own sequence, by the difference | `set_piece::retime`, `CinematicAction::Retime` when the drag ends |
| **Add shot** (a camera point) | `(camera_set point travel)` and `(sleep ticks)` before the next shot's camera call, or after the last shot's sleep | `set_piece::add_shot`, `CinematicAction::AddShot` |
| Camera key | the point's position and orientation, by the viewport's gizmo or the fields | as [Camera points](#camera-points) |
| **Undo** | the cinematic's newest edit ([Undo](#undo)) | `CinematicAction::Undo` |

A shot edit is a source edit of the script. `App::cinematic_source_edit`
compiles it into the map's script tables as `script.compile` does
(`App::script_compile`, unsaved). Where the compile does not take it (no
executable, growth off, a source the compiler refuses), the edit is kept
as the cutscene's draft (`CinematicsTool::pending`): the panel says why,
the timeline and the playhead's camera follow the draft, and the map keeps
its own source until a compile goes through. A draft is never dropped
quietly: it is a row of the unsaved-edits list (`App::cinematic_draft_rows`,
"Cinematic draft · <name> · <map> (did not compile: <why>)") that Quit,
another map and Close scenario ask about, with Review opening the
Cinematics page on it ([studio-flow.md](studio-flow.md)). The list cannot
save it; Discard drops it. A shot no literal sleep times (a camera
animation's shot among them: its length is the animation's), and a length
its sleep cannot reach, are refused. A call placed inside a counted
expression sleep is refused: the sleep has no number to split. A shot cuts only to a camera point the
map has: a new point grows the scenario's camera point block, which Studio
does not write.

### Actors in the viewport

At the playhead each actor stands at the cutscene flag of its last
`object_teleport` by then, else at its object name's placement
(`set_piece::Actor::stand_at`, `App::object_named`). The viewport draws it
as a diamond with its name and which of the two it is
(`viewport::cinematics::actors_at`); actors on one spot share a label
(`miranda +7 (placement)`, `spot_label`). The pose is schematic: a recording
holds unit control input (throttle, aim), not positions, and an
animation's root movement is not read, so nothing moves an actor between
those. A recording cue's bar runs for the recording's own length from the
Recordings tool.

A stage label that would land on another, or on the card the stage shows
over the marks (Live World is off, `controls::empty_card`,
`card_keep_out`), is left out; its mark stays.

## Package cinematics

A cinematic made in Studio is a package item, not an edit of the map's
scripts: `cinematics/<map>/<script>.cine.yaml` in the edit target, an item
of kind `cinematic` scoped to its map (`cine_edit::doc`, built by the
`Cinematic` builder, [In a built map](#in-a-built-map)). Its document holds a title, the
script name, the map, camera points, cutscene flags, titles and shots.
A `timeline` of tracks can take the place of the titles and shots
([cinematic-timeline.md](../../tools/cine-edit/cinematic-timeline.md)).

```yaml
format: 1
title: The arrival
script: the_arrival
map: example
points: [{name: a, position: [0, 0, 2], orientation: [0, 0, 0]}]
flags: [{name: mark, position: [4, 0, 0], facing: [0, 0]}]
titles: [{name: title_0, text: Chapter one, tick: 30, seconds: [0.5, 2, 0.5]}]
shots:
- {kind: cut, point: a, ticks: 75, travel: 0}
- {kind: animation, source: dolly.jma, anchor: mark, keys: [...]}
```

`Cinematic::compiled` turns it into the script the page times and plays:
`cinematic_start`, the camera taken, each shot's `camera_set` at its tick,
each title's `cinematic_set_title`, sleeps between, then the camera given
back and `cinematic_stop`. An animation shot's keys (one a tick) are
sampled every 5 ticks and at its last, as points named
`<script>_<shot>_<n>` the camera travels between. The row is listed with
the map's cutscenes, timed from that script, and plays, scrubs and looks
through as they do.

| Action | Page | World | API |
|---|---|---|---|
| New from a template | **New cinematic** (outline; empty timeline when the outline is hidden): a form over the game view, a title and a template | | `cine.new` |
| Camera point | **+ Point at view**, pick, **Remove** | a click picks it, the gizmo moves or turns it, a right click removes it or adds one at the view | `cinematic.point.add`, `.set`, `.remove` |
| Cutscene flag | **+ Flag at view**, pick, **Remove** | as a point (a turn sets its yaw and pitch) | `cinematic.flag.add`, `.set`, `.remove` |
| Title | **+ Title at playhead**, its text, **Move to playhead**, **Remove** | | `cinematic.title.set`, `.remove` |
| Shot | **+ Cut**, length nudges; the timeline's drag, travel and cut style | | `cine.set {shot, add_shot, travel, style}` |
| JMA shot | a path and **Import JMA** (at the picked flag) | | `cine.shot.import` |
| Save | **Save**, or the unsaved-edits list | | `cine.save` |

| Template | Starts with |
|---|---|
| `empty` | nothing |
| `establishing` (default) | a point at the World view, held 90 ticks |
| `two-shot` | the view, then a cut to a point 6 units to its left looking at what the view looks at, 75 ticks each |
| `orbit` | a flag 6 units ahead of the view and four points round it, a cut then three travelled shots of 60 ticks |

Every edit is one step of the shared camera keys (`KeyHistory`) over the
map's documents and one entry of the cinematic's history ([Undo](#undo));
a World drag is one step however many frames it moves. A point a cut names
and a flag an animation is anchored at are not removed, and a document
that would not check (a title past the end, a repeated name) is refused.
A document that differs from what the package holds is a row of the
unsaved-edits list ("Cinematic · <title> · <map> (package source,
unsaved)"): its Save writes it, Discard puts back the package's (a new one
goes), Review opens the page on it. The documents are read from the edit
target when the map opens, and again when it is opened anew.

A JMA shot reads the file with the camera track import's reader
(`jma::camera_track::camera_frames`): the camera node (`node`, else the one
named for the camera, else the only node), in `marker`'s frame when named,
one key a tick at 30 a second from the nearest frame, each key's yaw,
pitch and roll from the node's rotation (`yaw_pitch_roll`). With `anchor`
the keys are in that flag's frame: the flag's position, turned by its yaw.

### In a built map

A build puts the cinematic in the map its document names
(`workspace::cinematic::apply`, `cinematic/install.rs`). It needs no game
executable: `hs::Catalog::of_map` has the calls a cinematic uses, and the
map's own scripts teach it the rest.

| Goes in | As |
|---|---|
| Camera points and cutscene flags | rows of the scenario's blocks. One the map has already, in the same place, is shared |
| An actor with a `tag` | a palette entry, a placement that isn't made until the script makes it, and an object name |
| A weapon an actor holds | a placement of the `weap`, as an actor's is, by the name `<script>_held`. The script makes it, ties it to the hand (`objects_attach`) and takes it away. The hand is the marker the actor's tag names (`+0x158`): `right_hand` for most, `right_hand_elite` for an elite |
| The script and its end script | nodes, strings and script rows added to the map's own |
| A mix (`<mix>.mix.yaml`) | the stretch each clip plays, as a `snd!` at `cinematics\<script>\<mix>` (`cinematic/mixes.rs`), 44,100 Hz stereo |
| A title with words | a row of the scenario's titles, set as the game's own chapter titles are, and a string `<script>_<title>` in its title list |
| A subtitle | a string `<script>_line_<n>` in the scenario's subtitle list |
| An actor's way along a path | an animation of its own, `walk` in a `jmad` at `cinematics\<script>\<actor>_walk` ([below](#an-actor-on-its-way)) |
| Sounds, effects and graphs the script names | references from the scenario, so the map loads them |

| `start` | What runs it |
|---|---|
| left out | a rules event, or any script, by the name in `script` |
| `{on: level}` | a startup script the build adds, `<script>_start` |
| `{on: script, script: NAME}` | the level's script `NAME`, once it has done everything else |

A cinematic goes in whole or not at all. These stop it, and the error names
every one of them at once:

- a sound, effect, animation graph, weapon or actor's tag the map hasn't got. An item
  that adds it goes before the cinematic in the package
- an object, camera point, flag or recording the script names and the map
  hasn't got
- a mix the package hasn't got, a sound file the mix plays, or a clip that starts
  after its mix is over
- an animation an actor's way is made of, which its graph hasn't got, or which
  only goes over another
- a script, or an actor's object, by a name the map has already
- a camera point or flag by a name the map has in another place
- a call the game doesn't have, or one with the wrong values

These are in the build's report as notes, and the cinematic goes in without
them: samples of a mix that were too loud, a title with no words that the map hasn't got either, an animation its graph hasn't got, and each
clip the game doesn't play (`Compiled::limits`).

`h2 package check` compiles the script with no map, so it finds bad calls and
values, and opens each mix with its sound files. What a map lacks is found
when it is built.

A mix and its sound files are `data` items of the same package. The mix names
each file by its path in the package, or from its own folder: a 16-bit WAV or a
FLAC. Its sound class is `scripted_cinematic_foley`, unless
`<mix>.mix.sound.yaml` names another (`class: cinematic_music`). Nothing else
in that file is used.

`workspace::cinematic::list(packages, target)` gives the cinematics of a map:
title, script, end script, length, whether it changes the world, and whether
the level starts it. To stop one, end its script and run its end script.

| Limit | Why |
|---|---|
| Not yet played in the game | only the tables have been checked, by tests on made-up maps |
| An actor's way | the clip has been read back by our own reader, not played in the game. The ground isn't looked at: the actor is at the height of the path |
| A weapon in a hand | not seen in the game. Its own scenes tie scenery that looks like a weapon to the hand, and not the weapon itself, so whether a real one falls, or can be picked up, is not known |
| A long mix | how the game plays one sound of more than 65 seconds that doesn't loop is not known: one of the sound's length fields stops there |
| A mix's class | how loud the game plays each class in a cinematic has not been listened to |
| A multiplayer map's scripts | whether the game runs a script added to one is not known |
| The player can still move | `cinematic_start` alone may not stop input. The game's own cinematics also call `player_enable_input` and `cinematic_show_letterbox`: add them as script clips |
| Titles and subtitles have one language | the words are the same in every language the map has text in |
| Who sees a subtitle | the game's own rule: each player's subtitle setting decides, and left alone it shows them only to a player whose console isn't in the game's own language |

#### An actor on its way

No script call walks somebody along a path. The game's own scenes move
everybody by the first bone of their animations, and when one ends its actor
stands where that bone got to (`0x112dc0`, `0x11b710`). The build does the
same: `cine_edit::walk` lists, for each tick of the way, the place, the turn
and the poses the Body track has there, and `cinematic/walks.rs` bakes them
into one clip (`animation/alone.rs` puts it in a graph with the skeleton of
the first animation's graph and nothing else).

| Rule | What follows |
|---|---|
| The script puts the actor at the start, plays the clip, stops it at the end and puts the actor there | the place is exact at both ends |
| The clip starts at no distance and faces along x | the same way elsewhere is the same clip |
| Poses are mixed as the timeline mixes them, a later Body clip over an earlier one by its fade | a stop or a turn can blend in on the way |
| The feet move as fast as the Body track's animation does | match the way's speed to the animation's, or the feet slide. Use an animation that walks in place: the travel of one that moves adds to the way |
| With nothing on the Body track | the actor is put at the start and then at the end, and the build's report says so |

## The document

`ui::cinematics::document(ui, app, rect, actions, stage)` draws the shown
cutscene as one page in a pinned window at `rect` (screen points). It is
Studio's one cutscene editor:

| Opened from | What shows |
|---|---|
| **Cinematics** in the workspace strip | the page; `ui/level_editors.rs` passes the 16:9 stage to the same game view as World, without the World toolbar, the status line or the time-of-day bar (`Viewport::no_daylight`: the script lights the scene), looking through the shot camera in a frame ([Live in a frame](#live-in-a-frame)) |
| A level dock's **Cinematics** tab (`Studio::cinematics_tool`) | the page, its stage a note: the game view is the World panel's, not drawn twice |
| A `cine:<map>/<name>` bench address | a card whose **Open Cinematics** picks that cutscene and opens the page |
| **Go to → New cinematic** | the page's drafts (`App::open_cinematic_drafts`); with no map open, a note to open one |

Raw Halo 1 camera tracks show as read-only rows on the dock's tab.

```
+--------------+------------------------------------+----------------+
| New cinematic| Shot 2 · cam_b        [Step out]   | (game's band)  |
| [search    ] | :  ...........................  :  | Selected: rows |
| > Scenes   9 | :  : game view through the  :  :  | and its verbs  |
|   Shot 0     | :  : shot camera (16:9)     :  :  | > Shots and    |
| > Helpers  9 | :  :........................:  :  |   dialogue     |
| > Camera pts | intro         50°  00:01.19/02.15  | > Script       |
| > Actors   2 |   (safe guides, burn-in, stage)    |   events 12    |
+--------------+------------------------------------+----------------+
| |< <> > <>| >| | (loop)  00:01.19 / 00:02.15  In..Out x   (snap)(step out)[Zoom == 2.5s](fit) | Play in game  Stop scene | View v |
+-------------------------------------------------------------------------------------------------------------+
|                    | [##|== window ==|######'####]           <- overview: the whole cutscene, drag the window|
| ~ =                | 0s    0.5s    1s  ¦  1.5s    2s          <- ruler: labels, skim ghost ¦, playhead     |
|                    |   |> door opens     |> beat               <- markers' strip                            |
|                    | [============ work area ============]     <- work area bar (in and out)                |
| v [] Camera  > s m l | [| cam_a  cut      ][> cam_b  ease 60 //hatched//]                                    |
|    Position        | ~~~~~~~~~~~~~/~~~~~~~~~~~~~  x y z curves, keys: [] hold <> line () ease               |
|    Rotation  0° 3° | ______________/¯¯¯¯¯¯¯¯¯¯¯                                                             |
|    Lens       50.0°| ------------------------------                                                          |
|    Fade         0% | __________________________/                                                             |
| v R  grunt   > s m l | [rec walk ======== teal underline]                                                   |
|   (+) Dialogue     | [|intro_line ] [|title_one]                                                            |
| v >_ Calls     s m l | | | ||  chips, one opens under the pointer: [| print hello ]                          |
|                    |  (grid, marker lines and the skim ghost down to the drawer's foot)                     |
+-------------------------------------------------------------------------------------------------------------+
```

| Region | Size at `[x, y, w, h]` (`regions`) | Holds |
|---|---|---|
| Outline | 17% of `w`, 150 to 240 points; none under 520 | **New cinematic**, drafts, a search, then the sections ([The outline](#the-outline)) |
| Game view | the room between the columns, fitted 16:9 (`fit_16_9`) | the caller's picture through the shot camera, its guides and burn-in, and **Step out** |
| Inspector | 22% of `w`, 220 to 320 points; none under 760 | what the game said, a package cinematic's lists and **Save**, then the picked thing's rows and verbs, the set piece and the script events |
| Transport | full `w`, 36 points | [The transport](#the-transport) |
| Timeline | full `w`, 44% of `h` (200 to 460), flush | the pinned overview bar and ruler, and the tracks in a pane of their own that fills it ([The timeline panel](#the-timeline-panel)) |

Rows are 22 points in the outline and the inspector. A region with no room
(`has_room`) is not drawn, so a zero-size child never covers the panes below
it. A level with no cutscenes says so once, in the outline, with **Open another
level…**; the timeline and inspector stay empty rather than ask for a selection
(`ui/cinematics.rs`, `no_scenes`).

### The outline

A search field narrows every section by name (`matches`). Each section folds
and shows its count (`theme::fold_count`).

| Section | Rows | Click |
|---|---|---|
| Scenes | scripts that take the camera (`Track::Camera` has a call), their length (`~` when part of it is approximate); the shown one's shots under it | shows the scene; a shot picks it |
| Helpers | scripts that take no camera, are a stub or a command, or whose name holds `end_segment` (`is_helper`) | shows it |
| Camera points | the map's points (`edited` once moved); open while a search narrows it | picks the point for the inspector and the gizmo; again lets it go |
| Actors | the shown scene's actors (kind letter, or `● live` while possessed), with **Record**, **Release** or **Stop take** under the possessed one (`cinematic_timeline::actors`) | picks the actor: **Possess** and **Record** are its verbs |

Scripts that do not read are listed after the sections, in amber, with why.
The main menu's flythrough and its props are in the transport's **View** menu
(`cinematic_timeline::menu_items`).

### The transport

```
[|<][<>][>][<>][>|] | [loop]   00:01.19 / 00:02.15   In 00:00.10 – Out 00:01.00 [x]     [snap][step out][Zoom ▓▓░ 2.5s][fit] | [Play in game][Stop scene] | [View ▾]
```

| Part | Does |
|---|---|
| Keys (`controls::icon_toolbar`) | to the start (Home), to the previous key (Up), play or pause Studio's play (Space; the own game plays and holds with it, [Play and stop](#play-and-stop)), to the next key (Down), to the end (End). A key is an item edge of a track that is not left out (muted, or not soloed while another track is) or a marker (`cinematic_timeline::transport_marks`, `timeline::prev_mark`, `next_mark`) |
| Loop | Studio's play goes round at the end, or at the range's out (`CinematicAction::Loop`; a continuous script always loops) |
| Time | the playhead and the length as the timeline writes times (`View::time`, `timeline::time_in`): the timecode `mm:ss.ff` (30 frames a second), frames (`45f`) or seconds (`1.50s`); a click goes to the next. While the pointer skims, the skim's time in the accent. The in and out range after it with its clear button |
| Snap | drags land on another item's edge within 6 points, else the ruler's minor step (`View::snapped`) |
| Step out | the stage leaves the shot camera for a free one over every camera setup, and back ([Live in a frame](#live-in-a-frame)) |
| Zoom | a bar from all the way out to all the way in on a log scale (`timeline::zoom_share`, `zoom_of_share`, `View::zoom_to`); its number is how long the timeline shows |
| Fit (F) | the whole cutscene across the panel |
| **Play in game** / **Start game** | plays the scene in the running game from its start (`CinematicAction::Play`); with no game, **Start game** starts one |
| **Stop scene** | stops it and puts the game back (`CinematicAction::Stop`) |
| **View** | what the strip had no room for, the range's verbs, Undo and Redo, Look through, Follow camera, camera points in the viewport, Step out, Skim the game, a marker at the playhead, how times are written, the main menu's flythrough and its props |

The strip gives up parts to **View** as it narrows (`transport_tier`):

| Strip width | On the strip | In **View** |
|---|---|---|
| 900 or more | everything | the look, follow, points, range, Undo and Redo, main menu |
| 700 to 900 | all but snap, step out, zoom and fit | those |
| 520 to 700 | also not the timecode and the game's verbs | those too |
| under 520 | to the start and play | the key steps, end and loop too |

`document` returns the game request (**Start game**) from the one transport
pane a frame.

| Key (pointer over the document) | Does |
|---|---|
| Space | play or pause Studio's own play (a press, not a repeat) |
| `,` and `.` | step one tick back or on, pause, land the game |
| J, K, L | J back half a second; K pause; L play |
| Home, End | to the start, to the end |
| Up, Down | to the previous key, to the next key |
| I, O, X | in at the playhead, out at the playhead, clear the range |
| F | fit the cutscene |
| M | a marker at the playhead ([Markers](#markers)) |
| Delete, Backspace | removes the picked channel keys, once, when the curve editor is on screen with keys picked (`delete_pressed`) |

The keys act only when the pointer is over the document window and no text
field, popup, game capture, drag in progress or modifier has the keyboard
(`cinematic_curves::keyboard_is_ours`).

### The inspector

What the game said last is a band across the top of the game view
(`said_band`, `game_said`), at every width, the inspector's column shown or
not: a line in green, or a failure in red that wraps, names what went wrong
and offers the step that answers it (`words::game_problem`): **Seek again**
lands the playhead again, **Stop again** retries the put back, **Dismiss**
clears it (`CinematicAction::Dismiss`).

The picked thing shows as one grid of rows (`shot_facts`, `item_facts`,
`actor_facts`, `key_facts`; `facts_grid`). A row that edits draws its control
in place of its value: a shot's **Cut style** (Cut, Ease, Travel) and
**Travel** with its nudges (`cinematic_timeline::shot_editable`, `shot_edit`).
A value with nothing to say is a faint dash.

Then the verbs: a shot's **Edit its point**, a call's tick nudges, a channel key's tick (-15, -1, +1, +15), value (a step for the
channel: 0.1 for a throttle, 1 for an angle, a slot or a flag,
`curves_edit::value_step`), interpolation (curves only; a slot or a flag holds
its value) and delete (`CurveSet`, one undo step each). A tick nudge is one
`CurveNudge`: it writes the keys and then picks the ticks the keys moved to
(`curves_edit::moved_ticks`), the group cut together at the ends, so a refused
write or a clamp never picks keys that did not move. The inspector shows a key
only while its lanes are on screen. Nudge rows wrap to the next line when a
button does not fit.

**Script events** lists every call of the script as a row in words: its time
(`mm:ss.ff`; `≥` in amber when it is a lower bound) and what it does, verb
first (`app::cinematics::words::call_words`: `Take the camera`, `Fade out to
black over 0.50 s`, `Wait until player_action_test_reset`). The raw call is its
tooltip; a click puts the playhead on it. A call the table does not know reads
as its name in words with its arguments.

| Not in the document | Why |
|---|---|
| Deleting a call | no verb removes a call from the script |
| Reverse shuttle | the preview only plays forward |
| Shot thumbnails | no picture of a camera point is kept to draw from; a shot clip shows its point, cut style and length |
| Dialogue waveforms | the timeline reads the script, not the sound tags; a line clip shows its name |

## The timeline panel

The panel draws the shown set piece as tracks (`timeline::tracks`, regrouped
by `document_tracks`, drawn by `ui::cinematic_timeline`) under a pinned
overview bar and ruler. The tracks scroll in a pane of their own
(`##tl-tracks`); open tracks grow to fill the drawer, each by one factor and
at most 1.75 times its own height (`fill_rows`), and what is left stays as
grid down to the drawer's foot.

While more tracks are below, the pane's foot fades out over 16 points, so
the top of a row it cuts is not a stray sliver. A shot newly picked (on the
timeline, in the outline or by an agent) pans the view so the shot's start
and the playhead show, and its end when there is room (`View::reveal`).

The pane scrolls up and down only: the
timeline's pan moves it sideways, so the headers stay in their column. The
ruler and the tracks are one width: the pane keeps its scrollbar's lane
whether the bar shows or not and the ruler leaves the same lane at its
right, so a tick sits at one x in both (`canvas`). The pane moves the
cursor only when an item follows it: an empty pane (no scenes, the outline
shown) draws nothing, so Dear ImGui's check that a cursor move does not
extend a window holds.

| Overview bar (`cinematic_marks::overview`) | What it does |
|---|---|
| The bar | the whole cutscene across the canvas: its shots, the work area, the markers and the playhead |
| The window | the ticks the tracks show (`timeline::overview_window`); drag it to pan |
| The window's ends | drag to show more or less of the cutscene (`timeline::view_of_window`) |
| A click elsewhere | centres the window there |

| Track | Calls (`document_tracks`) | Clips | Click | Drag |
|---|---|---|---|---|
| Camera | the shots | a camera clip a shot: its point, cut style glyph and travel; its length under its name when the row has room; a camera animation's shot is one clip its frames long. The arrow opens its lanes ([Camera lanes](#camera-lanes)) | the shot and its point | the right edge: the shot's length |
| Actor (one each) | its cues | its recordings (their own length), animations, teleports, creates | the call; the header picks the actor (Possess, Record) | a cue on the script's own sequence |
| Dialogue | lines and titles | a line clip by name | the call | the call |
| Sound | sound starts | a clip by file | the call | the call |
| Lighting | any call with a whole word of its name for lighting, lightmap, light, sun, fog, sky, atmosphere or ambient (`lighting_call`: `sun_set_azimuth` is, `sunset_cleanup` is not) | named clips; a slim row saying `none` when the script has none | the call | the call |
| Points | camera points at each shot, cutscene flags at each call naming one | named marks | the point, or the viewport looks at the flag | no |
| Calls | every other call | chips that open under the pointer to their name | the call | unless after a wait |
| Helpers | calls to other scripts, classified before the name is read | chips | the call | as Calls |
| Props | pinned placements (the main menu's scenery) | one clip the whole cutscene long | its placement selected | no |

| Layout (`ui/cinematic_timeline.rs`) | Rule |
|---|---|
| Header (`header_parts`) | 196 points: collapse chevron, the track's icon (`track_mark`; an actor's kind badge, R recording, A animation, O object, AI squad, ringed while possessed), its name, the fold-out arrow (an actor's curves, the camera's lanes), solo, mute and lock. The arrow and the switches show only while on or while the header is under the pointer. The name, icon and chevron sit on the track's first row once it stacks taller than 1.75 rows, so a track cut by the pane's foot still says what it holds |
| Clip (`clip`) | an item with a length spans it, a solid 3-point edge at its start; a mark's bar is as long as its name and stops 2 points short of the next item on its row (`next_on_row`); a call is an 8-point chip (`CHIP`) that opens to its name over its neighbours (`opened`). A timed clip's label keeps to the part of it on screen: one whose start is panned off the left reads from the canvas's edge |
| Hover | a clip's tooltip says what it is and its name, its start, end and length, a shot's camera point (where it stands and the lens there), the script line, whether its timing is approximate and whether it drags (`tip_rows`); a clip that drags shows grips on its edges, a shot's retimable edge its own |
| Stack (`levels`, `level_row`) | items that start on one tick stack in 18-point sub-rows, the first on the track's own row |
| Empty or collapsed (`height`) | a 16-point slim row; a collapsed track keeps a tick a item |
| Muted | dimmed, out of snapping and of the transport's key steps |
| Soloed | while any track is soloed, every track that is not is as if muted (`Switches::quiet`) |
| Locked | no drag, no shot-edge retime |

The switches are the panel's own, per track, for the session.

| Timing | Drawn | Label |
|---|---|---|
| Scripted | solid clip | `scripted` |
| After an untimed wait, in a branch, or after a branch that holds a call or a sleep | hatched clip (only the visible lines are drawn, `hatch_within`); an outlined mark; `~` on the outline; `≥` in the script events | `inferred`, a lower bound (`timing`) |
| A recording cue whose stream reads | teal underline on that clip alone (`cinematic_curves::item_readable`), channel lanes under the actor | `readable`; the inspector's **In-game seek** row says whether the game can follow now, and why not |

The ruler's corner over the headers is the legend: a hatched swatch and a teal
one, each shown only when the cutscene has such a clip, each explaining itself
on hover.

A branch (`if`, `cond`, `begin_random`) makes what it holds and everything
after it a lower bound when it holds a cutscene call or moves the clock (a
sleep in an arm): the arm's time is not counted after the join. Both timeline
readers (`hs::cinematic` and `set_piece`) do the same.

| Ruler | What it does |
|---|---|
| Labels (`timeline::ruler_step`, `ruler_label_in`) | at least 70 points apart, at round times: whole seconds (`12s`, `1:05` past a minute), tenths between them (`1.5s`), frames at the closest zoom (`15f`); in frames (`45`) or seconds (`1.5s`) when the transport writes times so |
| Markers' strip | under the labels, only while the cutscene has markers (`ruler_h`): with none the tracks start under the times ([Markers](#markers)) |
| Work area bar | along the foot: the in and out range in the accent, else the whole cutscene, faint |
| Skim | the pointer over the ruler or the tracks draws a ghost playhead with its time ([Skim](#skim)) |
| Playhead | the accent handle on the ruler and a line through the tracks; red while a take records |
| Script end | an amber tick where the script's own length ends, when the set piece runs longer (a camera animation past the last sleep; `CinematicsTool::script_end`); its tooltip says both. The cutscene's length everywhere (transport, keys, Studio's play, the ruler) is the longer (`CinematicsTool::length`) |
| Click or drag | scrubs; the game follows ([Seek in the game](#seek-in-the-game)) |
| Shift and drag | sets the in and out range, snapped as a drag is |
| The range's ends | drag to move them |
| Right click | a marker there; in at the playhead, out at the playhead, clear (`range_items`) |

The range is `View::range`. Studio's play starts inside it and stops at its
out, or with Loop goes round to its in (`timeline::play_from`, `play_at`);
outside it the tracks are shaded. Showing another cutscene clears it.

| Control | What it does |
|---|---|
| Trackpad pinch, Ctrl/Cmd + wheel | zoom about the pointer (`View::zoom_at`; a pinch by its magnification, `timeline::pinch_factor`, from the window's `PinchGesture`, `ui::interact::pinch_take`) |
| Two-finger sideways scroll, Shift + wheel, side wheel, middle drag | pan, never before 0 s nor past the end (`View::clamp_pan`; a cutscene shorter than the canvas sits at the left edge). A view kept from another cutscene or a canvas that grew is held to the same edges each frame (`View::clamped`) |
| Drag a clip | it keeps the point it was grabbed by under the pointer |
| Empty canvas | a click scrubs and clears the pick |
| **Follow camera** (**View**) | the Scene viewport looks through the playhead's camera (`App::cinematic_show`, `camera_at`) |
| Inspector, shot | cut style (Cut, Ease, Travel), travel ±1 and ±15 ticks, its point's fields |
| Inspector, call | its source, ±1 and ±15 ticks, **To playhead** |
| Inspector, prop | position and scale, as scenario field edits |

### Skim

The pointer over the ruler or the tracks, with no button held, skims: a ghost
playhead follows it (`cinematic_marks::skim`, `ghost`) and the tick under it is
what the viewport, the stage's shot camera and Follow camera show
(`CinematicAction::Skim`, `CinematicsTool::shown_tick`). The playhead stays,
and the running game is left alone: a skim is Studio's only.

**Skim the game** (**View**, `doc-skim-game`; `CinematicsTool::skim_game`,
`CinematicAction::SkimGame`) lets the skim reach Studio's own game too. It is
off by default and kept for the session. With it on, the game seeks to the
skimmed tick through the scrub's path at the drag's rate, about three seeks a
second (`App::cinematic_skim`, `cinematic_seek_to`, `seek::LIVE_EVERY`), with
the scrub's snapshot and **Stop**; look-through follows the skim
(`App::cinematic_view`); leaving the timeline lands the game back on the
playhead. Either way, a click commits the tick as a scrub, and that seeks the
game. `cinematic.skim` does the same for agents, and its `game` sets the
switch.

### Markers

A marker is a named tick of Studio's own on a cutscene's ruler, for finding a
beat again (`app::cinematics::markers`). They are kept per cutscene for the
session, with the map, and never written to the script.

| Do | How |
|---|---|
| Add | M at the playhead, a right click on the ruler at the pointer, **View → Add a marker**, or `cinematic.marker.add`; named `Marker N`, the first N free |
| Move | drag its pennant (it snaps as a clip does), or `cinematic.marker.set {index, tick}` |
| Rename | double-click it, its right-click menu's **Rename…**, or `cinematic.marker.set {index, name}` |
| Go to | click it, or its menu's **Go to it** |
| Remove | its menu's **Remove**, or `cinematic.marker.remove` |

A marker draws as a pennant with its name on the ruler's strip, a line down the
tracks and a tick on the overview bar, and counts as a key for the transport's
previous and next key and for snapping.

### Camera lanes

The Camera track's arrow opens a lane each for what the camera does, with the
value drawn as a curve along the cutscene and the script's keys as glyphs
(`app::cinematics::lanes`, `ui::cinematic_lanes`):

| Lane | Curve | Keys | Header |
|---|---|---|---|
| Position | x, y, z in red, green and blue, each to its own range (`pose_at`) | each `camera_set` | the values at the shown tick |
| Rotation | yaw, pitch, roll, degrees | each `camera_set` | the values |
| Lens | the field of view (`lens_at`) | each `camera_set_field_of_view` | degrees |
| Fade | 0 clear to 1 black (`fade_at`: `fade_out` to 1, `fade_in` to 0 over their ticks) | each `fade_out` and `fade_in` | per cent |

A key's glyph says how the value leaves it (`key_glyph`): a square holds (a cut,
no ticks), a diamond moves along a line, a circle eases (a `camera_set` with
travel: the game eases the move). The same glyphs mark a recording's keys by
their interpolation (step, linear, smooth). A key under the pointer grows,
shows its move as a handle to where it lands (a smooth key in the curve editor
its two flat handles), says what it is, and a click puts the playhead on it.
The lanes read the script: a shot's travel and length edit in the inspector.

### Live in a frame

The Cinematics stage looks through the shot camera at the shown tick (the
skim's, else the playhead's): the World camera is the shot's, at the script's
lens (`cinematic_frame::aim`, `shot_camera`), so Studio's view and the game's
picture are the cutscene as it plays. Over it go the action-safe (90%) and
title-safe (80%) guides, a centre cross and the burn-in: the shot's number and
point at the top left, the time and the length at the bottom right (in the
accent, with **Skimming**, while the pointer skims), the scene and the lens
(`frame`, `safe_areas`, `burn_in`). The camera does not fly while it looks
through the shot, and the viewport leaves the path and the setups out of the
picture (`CinematicsTool::in_shot`).

**Step out** (the stage's top right, the transport's toggle, **View**, or
`cinematic.stage {step_out: true}`) gives the stage back the free World camera
it had before. Every camera setup then draws as a frustum at its point and lens
(`lanes::setups`; in Studio's lines, or as the game's world marks): the shot at
the shown tick in green, the rest in the accent, the one under the pointer in
white with its shot, time and lens. A click on a frustum puts the playhead on
that shot (`viewport::cinematics::setup_pick`). **Shot camera** steps back in.
The frustums show in World too, with the path.

### Cut styles

The game moves the camera to a timed `camera_set`'s point over its travel
ticks; the style reads that against the shot's length
(`set_piece::edit::CutStyle::of`):

| Style | Travel | Set to |
|---|---|---|
| cut | 0 | 0 |
| ease | under the shot's length | half the shot (or the travel when shorter) |
| travel | the shot's length or more | the shot's length (or the travel when longer) |
| other | a camera animation, or travel that is not a number | not set |

### Moved calls

`set_piece::edit::move_call` takes the call out of the script's own
sequence and puts it in at the new tick (`insert_at`): a sleep that covers
the tick splits in two, the gap left behind merges into the sleep around
it, so every other call keeps its tick. A call in a branch or an argument,
and a place after an untimed wait, are refused. A move is a source edit
compiled as a retime is.

## Possess and record

| Step | Studio | Game (`agent::sim::possess`) |
|---|---|---|
| **Possess** an actor | `App::cinematic_possess` | `unit.possess {name}`: the object name's unit (biped or vehicle), through the engine's name table, given to the player (`player_set_unit_index`); the player camera follows it |
| Esc, **Release** | `App::cinematic_release` (stops a take first) | `unit.release`: the player's own unit back |
| **Record** | `App::cinematic_record_start`: the take's tick is the playhead | `unit.capture.start`: a ticker samples the unit's control each tick |
| **Stop take** | `App::cinematic_record_stop` | `unit.capture.stop`: the samples |
| Save | `hs::recording_capture::encode` (version 4 stream), `App::recording_take` | |
| Cue | `(recording_play actor take)` at the take's tick (`edit::insert_at`), compiled as a retime | |

The take is saved as the recording the cutscene plays on the actor at that
tick (a retake: its stream is replaced and the script is left as it is),
else as `<actor>_take` (`_2`, ...). The recordings block does not grow: a
new take reuses a recording no script plays, renamed. A stream longer than
the slot needs **Allow growing full blocks**
([rich-editors.md](rich-editors.md), "Recordings").

| Sample | Unit field | Stream event |
|---|---|---|
| throttle | `0x1b0` | 6 |
| control flags | `0x148` | 4 |
| facing, aiming, looking | `0x150`, `0x15c`, `0x180` | 7 to 22 (byte or short deltas, the mask in the type) |
| weapon, second weapon | `0x212`, `0x213` | 5, 23 |

Angles are yaw and pitch in units of π/1000 radians, as the executable's
replay reads them (`hs::recording_capture`, its evidence table).

## Recording curves

An actor's recording is its unit's control, tick by tick. Studio shows it as
keyframed channels and writes edits back as the recording's stream: the
stream stays the truth, there is no other file.

```mermaid
flowchart LR
  R[recording stream] -- hs::recording_curves::Curves::decode --> C[channels of keys]
  C -- drag, add, delete, interpolation --> K[new keys]
  K -- recording_curves::rewrite --> S[the stream, patched]
  S -- App::recording_take --> R
```

| Channel | Value | Shown as |
|---|---|---|
| `throttle_x`, `throttle_y` | forward and left, -1 to 1 | curve |
| `facing_*`, `aiming_*`, `looking_*` with `yaw` or `pitch` | degrees, yaw within 180, pitch within 90 (the executable's unit is 0.18 degrees) | curve |
| `flag_0` to `flag_31` | one bit of the control flags word, 0 or 1; only bits the stream sets exist until one is added | blocks |
| `weapon`, `second_weapon` | a slot, -1 for none | steps |

| Piece | Code |
|---|---|
| Decode to a sample a tick, reduce to keys within a tolerance (0.01 throttle, 0.5 degrees an angle, exact flags and slots) | `hs::recording_curves::decode_samples`, `curves_of` |
| A key: tick, value, `step`, `linear` or `smooth` (smoothstep) up to the next key | `hs::recording_curves::Key`, `Channel::value_at` |
| Keys to a new take's stream | `Curves::samples`, `Curves::encode` (`hs::recording_capture::encode`); a write into an existing recording is `recording_curves::rewrite` |
| Key and block edits | `crates/apps/studio/src/app/cinematics/curves_edit.rs` |
| Document: expand, pick, draft, commit | `crates/apps/studio/src/app/cinematics/curves.rs` (`App::cinematic_curves`, `cinematic_recording_set`) |
| Lanes and the curve editor | `crates/apps/studio/src/ui/cinematic_curves.rs` |
| API | `crates/apps/studio/src/api/cinematic_curves.rs` |

| Gesture | Result |
|---|---|
| Arrow in an actor's header | folds the recording it plays out into a lane a channel. The header's pick rectangles leave the arrow out (`header_zones`), so a press on it opens the lanes and picks nothing |
| Click a lane's name or curve | opens the channel in the curve editor under the timeline |
| Drag a key, or the picked keys | time and value, snapped to the ruler (Ctrl: time only; Alt: value only) |
| Drag in empty space | box select (Shift adds) |
| Double-click empty space | adds a key at the pointer |
| Delete, or the Delete button | removes the picked keys (the first stays when all would go) |
| Step, Linear, Smooth | the picked keys' interpolation |
| Drag a flag block, or its edge | moves or resizes it (an edge before the body, both before the empty lane); double-click an empty lane adds one; right-click deletes |
| `+ Flag` | a lane for a flag the recording does not set |

Each lane belongs to one cue of the actor: its recording and the scene tick the
cue starts at (`curves::CueRef`). The lanes, the curve editor, the playhead and
snapping run in the clip's own ticks (`cinematic_curves::local_view`,
`local_marks`: clip tick 0 is the cue's start, so a flag added at scene tick
310 of a take cued at 300 is at clip tick 10).

With several cues of recordings the row under the lanes offers **Cue n of m**;
a recording that more than one cue plays says so before an edit, which writes
the one stream they all play. Item ids carry the actor, recording and cue.

The lanes, the channel and the picked keys belong to one map and one scene (a scene or map
change drops them: `cinematic_curves_reset`) and one cue (`CurveCue` drops the
channel and keys), and a re-read keeps only the picked keys the channel still
has (`cinematic_curves_prune`).

A drag is `CurveDraft` frames that write nothing and one `CurveCommit`; every
other edit is one `CurveSet`. Each write is one step of the Recordings tool's
undo (the Undo and Redo buttons, `recording.*` undo). A stream longer than
its slot needs **Allow growing full blocks**, as a take does.

A write is `recording_curves::rewrite`: it patches the original stream and
rebakes only what the edit changed.

| What a write keeps | How |
|---|---|
| Every tick the edit leaves alone | compared with the keys the stream reads as; a tick whose value is the same keeps its exact sample, not the reduced line (so a small variation between two keys survives an edit elsewhere in the channel). No tick changed: the original bytes, unchanged |
| Every event, in order | the original events stay at their absolute ticks, ties in their order, with their delay forms, payloads, the end event and any bytes after it; a zero-length take stays zero ticks |
| The initial state and trailer | copied raw (distinct initial vectors, accumulators, throttle, slots, animation state, weapon set, grenade, zoom, trigger), except the edited channel's own field when the edit reaches tick 0 with no event to patch |
| A throttle, flag or slot edit | patches the event that last set it in a tick (the other axis or bits as the stream has them, raw); a tick with none gets an event after the tick's others |
| An angle edit | adds delta events at the end of the tick where the stream's own events leave the accumulators off target (one a vector, vectors with one target share an event); the stream's events are not changed |
| An edit that cannot be written this way | refused: an angle of a take of no ticks, a stream of another game, a delta the handler's yaw wrap cannot reach |
| A stream past `MAX_TICKS` (32767) | refused before any per-tick work, on read and on write; Studio decodes a recording once per stream change and reuses it for each frame |

A drag is `CurveDraft` frames that write nothing and one `CurveCommit`; a
release back at the press is `CurveCancel`, and a `CurveSet` drops a draft
that is still open rather than writing it first. The write leaves the
dragged keys selected (the draft carries their ticks), and undo and redo
bring the selection back with the edit (`SelStep`, checked against the
Recordings undo depth, dropped if another tool wrote between).

| Flag bit | Meaning | Read in |
|---|---|---|
| 1 | jump | `unit_update::detach`, `biped::post` |
| 2 | flashlight | `unit_update::light` |
| 21 | action | `unit_update::detach` (`ACTION`) |
| others | not read in this repository: shown as `flag_N` | |

## The main menu

**Main menu** (`cine.set {menu: true}`) opens `mainmenu.map`
(`Action::SelectMap`) and shows `mainmenu_flythrough`, the continuous script
whose `camera_set` calls fly `ui_path_01` to `ui_path_12`. Its Camera track
holds a cut, then travel shots (travel 500 over 250-tick shots, 400 over
200): each edits as any shot. **Preview** loops it as the game does;
**Follow camera** puts the Scene viewport on its camera.

**Props** lists the scenery the menu scene places from
`scenarios\ui\mainmenu\...` (`App::cinematic_menu_props`), the small blue
`ui_polygons\progress_symbol` (drawn with `polygon_blue`) first. A pinned
prop is a track whose inspector edits its position and scale. The
progress symbol's own animation is its tag's (`jmad`), not the script's: the
timeline shows no animation for it.

The live view starts on `mainmenu` as on any level, through the same
launch (`play::launch::prepare_map`): the play copy, edits included, is
the override's `mainmenu.map`, and the game is asked for `halo2/mainmenu`,
which its level boot reads as the menu's own start
([level-boot.md](../app/level-boot.md#the-main-menu-as-a-level)). The
menu is that game's level ([Follow the open
map](game-view.md#follow-the-open-map)), so the flythrough plays in it
with no player placed (`the_main_menu_launches_as_a_level_for_its_flythrough`).

The disc image is needed: `mainmenu.map` and its executable come from it
(`disc_main_menu_flythrough_on_the_timeline`, ignored without it).

## Interfaces

Studio's API (`crates/apps/studio/src/api/cinematics.rs`; shapes in
`session.methods`):

| Method | Params | Answers |
|---|---|---|
| `cinematic.list` | none | cutscenes, camera points, flags, titles, the panel's state |
| `cinematic.read` | `{name}` | the timeline's events with ticks, tracks and source spans, timed with the map's animation frames and constants |
| `cinematic.play` | `{name}` | the game's answer; `REFUSED` without a paired, running game |
| `cinematic.stop` | `{name?}` | `{stopped, note}`; after a seek `{stopped, note, restored: true}` |
| `cinematic.scrub` | `{name?, tick, look_through?}` | the playhead and the camera there |
| `cinematic.scrub` | `{in_game: true}` and one of `{tick}`, `{pause: bool}`, `{step: 1..600}`, `{restore: true}`; with `tick`, `game_camera?: true` | the above, and `game: {name, tick, held, loaded?, ran, saved, skipped, checkpoints, restored, ended}` ([Seek in the game](#seek-in-the-game)); with `game_camera`, `game_camera: {eye, yaw, pitch, fov, off}`: the game's drawn camera (`render.view.current`) and `off` (`distance`, `yaw`, `pitch` in degrees) from the timeline's camera at the playhead, null where it has none (`api::cinematics::camera_off`) |
| `recording.check` | `{name, unit?}`, then `{name, stop: true}` | start: `started: {capture, played}`, the game capturing the player's unit and playing the recording on it; stop: `{matches, captured, lead, compared, channels: [{channel, max, first_off}], stopped?}`, the capture against the open map's stream (`app::recording_check::compare`; throttle 0.01, directions 0.5 degrees, flags and weapons exact) |
| `cinematic.point.set` | `{index or name, position?, orientation?}` | the point, `edited`, and `live` (how the game's write went) |
| `cinematic.undo` | `{redo?}` | `{changed}` |
| `cinematic.skim` | `{tick?, game?}` | `{skim, game, playhead, camera}`: the viewport and the stage show `tick` while the playhead stays; no `tick` ends it; `game` sets **Skim the game**, which lets a skim seek the own game (off by default; `game` alone leaves the skim) ([Skim](#skim)) |
| `cinematic.markers` | none | `{name, markers: [{index, tick, name}]}` ([Markers](#markers)) |
| `cinematic.marker.add` | `{tick?, name?}` | `{index, marker, markers}`; at the playhead by default, named `Marker N` |
| `cinematic.marker.set` | `{index, tick?, name?}` | `{index, markers}`; the list stays in tick order |
| `cinematic.marker.remove` | `{index}` | `{removed, markers}` |
| `cinematic.stage` | `{step_out?, time?: timecode\|frames\|seconds}` | `{step_out, time, tick, shown_time, setups: [{index, tick, end, point, lens}], active}` ([Live in a frame](#live-in-a-frame)) |
| `cinematic.view` | `{zoom?, pan?: tick\|start\|end}` | `{zoom, pan, ticks}`: the timeline's zoom (points a tick, at most 40) and pan (the tick at the left edge), set first when given; the panel holds the pan to the cutscene on its next frame, so `end` lands the last tick at the right edge. A pan before the panel first fits the view needs `zoom` (`REFUSED`) |
| `cine.read` | `{name?, tick?}` | the set piece: shots (with `style`), actors (with where they stand at `tick`, `pose: schematic`), lines, calls, `tracks`, `studio` (possessed, take, playing, follow, props, picked, view), `pending?` |
| `cine.set` | `{name?}` with one of `{recording: {name, channel, keys: [{tick, value, interp?}]}}` (one channel's keys replaced, no cutscene needed; answers the recording's channels; `cine.read`'s actors carry `recording` with every channel's keys), or one of `{shot, ticks}`, `{add_shot: {after, point, ticks, travel?}}`, `{point: {name, position?, orientation?}}`, `{undo: true}`, `{travel: {shot, ticks}}`, `{style: {shot, style}}`, `{move: {span, tick}}`, `{possess: actor}`, `{release: true}`, `{record: start or stop}`, `{preview: bool}`, `{follow: bool}`, `{menu: true}`, `{prop: {block, index, on?}}` | `{landed, why?, changed?, game?, take?, piece}` |
| `cinematic.point.add` | `{cinematic?, name?, position?, orientation?}` | `{index, cinematic}`; at the World view by default |
| `cinematic.point.remove` | `{cinematic?, index or name}` | `{index, cinematic}` |
| `cinematic.flag.add` | `{cinematic?, name?, position?, facing?}` | `{index, cinematic}`; at the World view by default |
| `cinematic.flag.set` | `{cinematic?, index or name, position?, facing?}` | `{index, cinematic}` |
| `cinematic.flag.remove` | `{cinematic?, index or name}` | `{index, cinematic}` |
| `cinematic.title.set` | `{cinematic?, index?, name?, text?, tick?, seconds?}` | `{index, cinematic}`; no `index` adds one |
| `cinematic.title.remove` | `{cinematic?, index}` | `{index, cinematic}` |
| `cine.new` | `{title, template?, map?}` | `{name, cinematic}` |
| `cine.save` | `{name?}` | `{name, package, source, saved, cinematic}`; with no edit target, Unsorted (`scratch`) |
| `cine.shot.import` | `{name?, file, node?, marker?, anchor?, after?}` | `{shot, ticks, source, anchor, frames, frame_rate, node, marker, conjugated, cinematic}` |

On a package cinematic (`cinematic` names it for the point, flag and title
methods, `name` for `cine.*`; else the shown one): `cinematic.list` lists
it under `authored` as well as with the cutscenes, `cine.read` adds its
document as `authored`, `cinematic.point.set` and `cinematic.undo` edit
and step its document, and `cine.set`'s `shot`, `add_shot`, `travel` and
`style` land `document` (`move` is refused). `cinematic` in an answer is
the document: `{name, title, map, source, package, saved, ticks, points,
flags, titles, shots}`.

The game's API (`crates/extensions/agent/src/cinematic.rs`,
[agent-api-input.md](../../extensions/agent/agent-api-input.md#cinematic-play-a-cutscene)):
`cinematic.list`, `cinematic.play`, `cinematic.stop`, `cinematic.point.set`,
`cinematic.seek`, `cinematic.pause`, `cinematic.step`, `cinematic.restore`;
and `unit.possess`, `unit.release`, `unit.capture.start`, `unit.capture.stop`,
`unit.capture.status` (`crates/extensions/agent/src/sim/possess.rs`,
[agent-api-input.md](../../extensions/agent/agent-api-input.md#unit-possess-and-capture)).

## Checks against the game

The owner runs these against Studio's own game. Each step is one call whose
answer says what happened. Studio is `h2 studio <method> '<json>'`. The game
is `h2 agent <method> '<json>'` on the socket `game.status` names, for reads
only. Start Studio on the disc (`h2studio --disc <iso> --pick <map>`), open
the Cinematics page, and start the live view with `game.start {}`. Leave
`game.status` until it says `connected`.

| Check | Map, cutscene |
|---|---|
| [Play](#play-check) | `01b_spacestation`, `c01_outro_scene_06` |
| [Seek](#seek-check) | the same, then `mainmenu`, `mainmenu_flythrough` for the camera |
| [Take playback](#take-playback-check) | a cutscene with an actor that `cine.read` gives `named: true` |
| [Recording curves](#recording-curves-check) | any recording `recording.list` lists |
| [The main menu](#main-menu-check) | `mainmenu` |

### Play check

| Step | Call | Answer to read |
|---|---|---|
| 1 | `h2 studio cinematic.read '{"name":"c01_outro_scene_06"}'` | `ticks` (T) and `open` 0 |
| 2 | `h2 studio cinematic.play '{"name":"c01_outro_scene_06"}'` | `{name, script, kind, slot, tick}`: the thread slot and the game tick it started at. `REFUSED` says why (no game, paused, co-op) |
| 3 | `h2 agent cinematic.list` | the cutscene's `state` is `running` or `sleeping`. `h2 agent session.status` gives `phase` `cinematic` |
| 4 | after T/30 seconds, `h2 agent cinematic.list` | `state` `idle` |
| 5 | `h2 studio cinematic.stop '{}'` | `{stopped, note}` |

Pass: the cutscene starts, runs and is idle about T ticks later.

### Seek check

| Step | Call | Answer to read |
|---|---|---|
| 1 | `h2 studio cinematic.scrub '{"name":"c01_outro_scene_06","in_game":true,"tick":300,"game_camera":true}'` | `game.tick` 300, `game.held` true, `game.saved` (the start). `game_camera` is the game's drawn camera. `off` is null here: a camera animation's shot has no camera on Studio's timeline yet |
| 2 | the same with `"tick":100` | `game.loaded` true (a checkpoint loaded), `game.tick` 100 |
| 3 | the same with `"tick":600` | `game.checkpoints` grows, `game.skipped` lists any that a busy boundary skipped |
| 4 | `h2 studio shell.capture '{"out":"/tmp/seek-600.png"}'` | the page with the game's picture at tick 600 |
| 5 | `h2 studio cinematic.stop '{}'` | `restored: true` |
| 6 | on `mainmenu` ([The main menu](#main-menu-check)): `h2 studio cinematic.scrub '{"name":"mainmenu_flythrough","in_game":true,"tick":400,"game_camera":true}'` | `game_camera.off`: `distance`, `yaw`, `pitch` between the game's camera and the timeline's |

Pass: each `game.tick` is the tick asked for. On the flythrough, `off` is
small while a shot holds (a `camera_set` that has arrived). The game eases a
move and Studio's line does not, so a tick inside a travel differs.

### Take playback check

| Step | Call | Answer to read |
|---|---|---|
| 1 | `h2 studio cine.set '{"possess":"<actor>"}'` | `game`: the unit the player now drives |
| 2 | `h2 studio cine.set '{"record":"start"}'` | `take: {actor, tick, recording}` |
| 3 | drive the unit in the game for a few seconds | |
| 4 | `h2 studio cine.set '{"record":"stop"}'` | `take: {recording, index, ticks, samples, cue}` |
| 5 | `h2 studio cine.set '{"release":true}'` | the player's own unit back |
| 6 | `h2 studio game.start '{}'` | the game starts again on the edited copy, which holds the take's stream and its cue |
| 7 | `h2 studio recording.check '{"name":"<recording>"}'` | `started.capture` and `started.played`: the game captures player 0's unit and plays the take on it |
| 8 | after `ticks`/30 seconds, `h2 studio recording.check '{"name":"<recording>","stop":true}'` | `matches`, `lead`, `compared` and each channel's `max` and `first_off` |
| 9 | `h2 studio recording.path '{}'` | the positions the unit went through (`count`, `points`) |

Pass: `matches` true. Otherwise `first_off` names the first tick where a
channel's playback leaves the take.

### Recording curves check

| Step | Call | Answer to read |
|---|---|---|
| 1 | `h2 studio cine.set '{"recording":{"name":"<recording>","channel":"throttle_x","keys":[{"tick":0,"value":0},{"tick":30,"value":1,"interp":"linear"},{"tick":90,"value":1},{"tick":120,"value":0,"interp":"smooth"}]}}'` | the recording's channels, `throttle_x` as given |
| 2 | `h2 studio game.start '{}'` | the game on the edited copy |
| 3 | `h2 studio recording.check '{"name":"<recording>"}'`, wait its `ticks`/30 seconds, then the same with `"stop":true` | `matches`, and `throttle`'s `max` and `first_off` |
| 4 | `h2 studio recording.path '{}'` | the unit moves forward from tick 30 to 120 and stands still outside that range |

Pass: `matches` true.

### Main menu check

| Step | Call | Answer to read |
|---|---|---|
| 1 | `h2studio --disc <iso> --pick mainmenu`, Cinematics page, `h2 studio game.start '{}'` | `game.status` `connected`, with no `did not open in the live view` |
| 2 | `h2 agent session.status` | `map` `mainmenu`, `mode` `main_menu` |
| 3 | `h2 studio cine.set '{"menu":true}'` | the flythrough on the timeline |
| 4 | the seek check's step 6 | as there |

Pass: the live view shows the menu, and the flythrough plays and seeks.

## Undo

A cinematic has one history (`app/cinematics/history.rs`): the order of
its edits across the four stacks that hold them.

| Edit | Its stack | Undo puts back |
|---|---|---|
| A camera point set or dragged | the shared camera keys (`app/camera_keys.rs`, `KeyHistory`) | the points before it, written to the session and the paired game |
| A shot edit | `CinematicsTool::shot_undo`, a `ShotStep` each | the cutscene's source in the map and its draft, both as before |
| A recording's keys | the Recordings tool's undo | the stream before it |
| A package cinematic's edit | the shared camera keys over the map's documents (`Authored::keys`) | the documents before it |

The page's **Undo** and **Redo**, and the Edit menu's (Cmd-Z,
Shift-Cmd-Z, `doc.undo`) while the Cinematics page is in front, run the
same call, `App::cinematic_history_step`: the newest edit, from whichever
stack holds it. The Edit menu names it "Undo in <cutscene>"
(`EditOwner::Cinematic`, [studio-flow.md](studio-flow.md)). With no step
left, Undo falls to the stacks the map's unsaved mark counts, and brings
that editor forward and names it, as on any page. `shell.tabs` gives the
Cinematics strip page `can_undo` and `can_redo`.

A shot's undo takes back its own compile. Each Scripts compile carries a
stamp (`script_edit::Doc::top`); while the shot's compile is on top of the
Scripts stack it is popped, else the cutscene's source from before is
compiled anew, so a later compile made in the Scripts tool stays. Redo is
the same the other way.

## Rules and limits

| Rule | What happens |
|---|---|
| No executable beside the map | the scripts do not read: no cutscenes, with the reason; camera points still list and edit |
| A point the script names that the map lacks | no camera at that tick; nothing is substituted |
| A co-op session, or one another machine hosts | the game refuses play, stop and point writes (`INVALID_REQUEST`) |
| A paused game | Studio refuses before calling: the call would answer on the next tick |
| Stop | the script's own `cinematic_stop` and `camera_control` do not run: the camera and letterbox stay as it left them, unless a seek took a snapshot first: Stop then loads it |
| Look through | Studio's own game only; no roll; pitch held short of straight up and down |
| Undo | one history for the points, shots, curves and package cinematics ([Undo](#undo)); `cinematic.undo` steps the camera points alone, `cine.set {undo}` the shots alone |
| Possess | a named biped or vehicle the scenario's object names place, alive in the game; not the player's own unit; one at a time |
| Take | at most 18000 ticks (10 minutes); stops when the unit dies or the map changes |
| Preview | Studio's playhead only: the game is not played; `cine.set {preview}` from an agent moves only while the panel draws |
| A package cinematic | for the open map only; saved to the edit target (Unsorted, `scratch`, without one); its shots cut to its own points, so the map's camera point block never grows; not yet played in the game |

## Slices

| Slice | What | State |
|---|---|---|
| 1 | List the cutscenes with their points, flags and titles; play and stop one in the paired game; scrub | built |
| 2 | Edit camera points in the viewport and the panel, live in the game; the timeline | built |
| 3 | Edit the script from the timeline: retime a shot (rewrite its `sleep`) and add a shot through the Scripts tool's compiler ([rich-editors.md](rich-editors.md), "Scripts"); the set piece's actors, lines and calls | built |
| 3b | Move any call in time, a `camera_set`'s travel and cut style; the timeline panel | built; a shot's point and field of view open |
| 4 | Cutscene flags and titles: gizmo and fields, add and remove (the blocks grow), title text from the string list | open |
| 4a | Package cinematics: new from a template on the page, points, flags and titles added, moved and removed on the page and in World, JMA shots, saved as package source ([Package cinematics](#package-cinematics)), and put in the built map ([In a built map](#in-a-built-map)) | built; not yet played in the game |
| 5 | Seek in the game: play from a tick, pause and step a cutscene, and put the camera and letterbox back after a stop | built; not yet run against the game |
| 6 | Recordings on the timeline as bars with their own length; possess an actor and record a take; the main menu's flythrough | built; picking a camera point in the viewport open |
| 7 | A recording as keyframed curves: lanes under an actor, a curve editor, flag blocks, and `cine.read` and `cine.set {recording}` ([Recording curves](#recording-curves)) | built; not yet played in the game |
| 8 | A package cinematic's timeline: every kind of track, keys on any value, takes, nested sequences and the picture at any time ([cinematic-timeline.md](../../tools/cine-edit/cinematic-timeline.md)) | the document is built; its panels are open |

## Evidence

| Fact | Label | Source |
|---|---|---|
| Camera point, flag and title element layouts | **Code** | `hs::cinematic::level`; `h1_campaign::scripts::level::h2` writes the same layout |
| A thread whose script is not continuous finishes at its root | **Code** | `hs::vm` ([hs_vm.md](../../formats/hs/hs_vm.md)) |
| A camera point holds no field of view | **Code** | `hs::cinematic::level::CameraPoint` |
| Recording event types, delta masks and angle unit | **Code** | the executable's replay (`hs::recording_capture`) |
| The menu's flythrough and its scenery tags | **Data** | `h2-tools hs mainmenu`, `h2-tools tags mainmenu` on the disc |

## Not verified

- Seek in the game has unit tests over a fake game and fake gate, and has
  not been run against the game: that `state.save` and `state.load` work in
  a held game with a live cutscene thread (the VM is in the snapshot by
  `hs_runtime::on_state`), that 60 ticks a frame with the elapsed time
  written at `ebx` runs as the loop's own catch-up does, and that the
  picture is right after a load (frames are drawn between bursts, not
  held).

- An actor call's argument order (the unit first, then the recording or
  the graph and animation) is the decompiled sources' order, not checked
  against the executable's parameter table.
- A shot edit compiled from a disc map's decompiled source has not been
  played in the game.
- `(camera_time)` as the ticks left of the last camera move, and one
  animation frame a tick, are read from how the scenes use them, not from
  the executable; no scene's counted length has been timed against the
  game yet.

- The game eases a timed `camera_set`; the scrubbed camera travels a straight
  line at an even rate, so the two differ between points.
- Camera point orientation is read as yaw, pitch, roll with pitch up, as
  placements are. A cutscene on a disc map has not been compared.
- A played startup or dormant script that the map is also running starts
  again on its own thread; what a level's other scripts make of that is
  theirs to show.
- Possession keeps the unit's AI actor: the AI may steer it between the
  player's inputs. The control fields' offsets are read from the
  executable, not checked on a running game.
- A recorded take, and a recording written from curves, have not been
  played back in the game: `recording.check` is that check ([Checks
  against the game](#checks-against-the-game)) and has run only against a
  fake game.
- The live view on `mainmenu` has not been started: whether the menu's
  session takes `cinematic.seek` and `sim.mount` as a level's does is the
  [main menu check](#main-menu-check).
- Whether the menu scene places `progress_symbol` (the blue hologram the
  owner calls "the blue tiny"), and where, is not read from the disc yet.
