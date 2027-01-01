# Cinematics in Studio

Status: Partly built. Slices 1 to 3b (list, play, stop, scrub, camera point edits, the set piece, the timeline panel with cut styles and moved calls), possess and record, the main menu's flythrough, and package cinematics (new from a template, camera points, flags, titles and JMA shots, saved as package source), and the seek, pause and step in the game, which have no recorded successful run (slice 5); the map's own title and flag edits (slice 4) are not built.
Code: `crates/apps/studio/src/app/cinematics.rs` (`App::sync_cinematics`, `App::run_cinematic`, `App::cinematic_retime`, `App::cinematic_add_shot`, `Facts`), `crates/apps/studio/src/app/cinematics/bsp.rs` (`inherited`, `own_switch`, `anchor`, `App::cinematic_scene_bsp`, `App::cinematic_view_bsp`), `crates/apps/studio/src/app/cinematics/seek.rs` (`Session::run_from`, `start_failed`, `App::cinematic_say`), `crates/apps/studio/src/app/cinematics/set_piece.rs` (`read`, `retime`, `add_shot`), `crates/apps/studio/src/app/cinematics/set_piece/edit.rs` (`CutStyle`, `insert_at`, `move_call`), `crates/apps/studio/src/app/cinematics/timeline.rs` (`tracks`, `View`), `crates/apps/studio/src/app/cinematics/timeline_edit.rs`, `crates/apps/studio/src/app/cinematics/lanes.rs` (`setups`), `crates/apps/studio/src/app/cinematics/troupe.rs` (`App::cinematic_people`), `crates/apps/studio/src/app/cinematics/told.rs` (`whole`, `before`, `there`, `light`), `crates/apps/studio/src/app/cinematics/disc.rs` (`App::cinematic_tell`), `crates/apps/studio/src/app/cinematics/named.rs` (`objects`, `titles`), `crates/apps/studio/src/app/cinematics/voices.rs`, `crates/apps/studio/src/app/cinematics/markers.rs`, `crates/apps/studio/src/api/cinematic_marks.rs`, `crates/apps/studio/src/app/cinematics/{sheet,acts,line}.rs`, `crates/apps/studio/src/ui/screens/cinematic/`, `crates/apps/studio/src/app/cinematics/words.rs` (`call_words`, `game_problem`), `crates/apps/studio/src/app/cinematics/take.rs`, `crates/apps/studio/src/app/cinematics/history.rs`, `crates/apps/studio/src/app/cinematics/authored.rs` (`Authored`, `Edit`, `Template`, `App::cinematic_new`, `App::cinematic_author`, `App::cinematic_save`, `App::cinematic_shot_import`), `crates/tools/workspace/src/cinematic.rs` (`Cinematic`, `Cinematic::compiled`), `crates/formats/jma/src/camera_track.rs` (`camera_frames`), `crates/apps/studio/src/app/cinematic_drafts.rs`, `crates/apps/studio/src/app/camera_keys.rs`, `crates/apps/studio/src/ui/cinematic_drafts.rs`, `crates/apps/studio/src/viewport/cinematics.rs` (`shown`, `AuthoredKey`), `crates/apps/studio/src/app/cinematics/curves.rs`, `crates/formats/hs/src/cinematic.rs` (`timeline`, `timeline_in`, `Lookup`), `crates/formats/hs/src/recording_capture.rs` (`encode`), `crates/formats/hs/src/recording_curves.rs` (`Curves`), `crates/extensions/agent/src/cinematic.rs` (`install`), `crates/extensions/agent/src/sim/possess.rs` (`install`). Tests: `crates/apps/studio/src/app/cinematics_tests.rs`, `crates/apps/studio/src/headless/cine_shots.rs` (the page on the disc's maps: the timeline at both ends, the inspector, a `camera_set` shot's editable rows, a map with no scenes; `cine-*.png` in `<temp>/studio-frame-shots/`), `crates/apps/studio/src/headless/glyph_shots.rs` (a late event's row under the legend for open-ended items, a possessed actor; `glyph-late-event.png`, `glyph-live.png`), `crates/apps/studio/src/api/tests/{cinematic_authoring_tests,cinematic_people_tests}.rs`, `crates/apps/studio/src/app/cinematics/voices_tests.rs`, `crates/tools/workspace/src/cinematic.rs` (its tests), `crates/apps/studio/src/app/cinematics/{set_piece_tests,told_tests,line_tests,timeline_tests,take_tests,seek_tests,bsp_tests}.rs`, `crates/apps/studio/src/app/cinematics/set_piece/edit_tests.rs`, `crates/formats/hs/src/recording_capture_tests.rs`, `crates/formats/hs/src/recording_curves_tests.rs`, `crates/apps/studio/src/app/cinematics/curves_tests.rs`, `crates/extensions/agent/src/sim/possess_tests.rs`.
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

**New cinematic** asks how it starts and makes a package cinematic
([Package cinematics](#package-cinematics)).

**Cinematic drafts** opens the draft workspace. The tree lists saved
drafts and their timed cues. Pick a cue to inspect its source and edit
it. Drafts are stored in the Studio data directory. Open a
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
  T --> P[Cinematic screen]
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

#### The picture of one

`App::cinematic_tell` (`app/cinematics/disc.rs`) makes a document of the
script that nobody changes, and the picture shows it with the player that
shows a package cinematic. The rows stay the script's own.

A scene leaves much to other scripts: one makes its objects, others wait and
then light it or speak. `told::whole` puts the calls of every script it calls
or wakes at the tick it does so. The lens, the bars and the objects that are
there can come from the scenes before it: `told::before` reads those from the
script that calls it, when exactly one does.

| In the picture | From |
|---|---|
| The camera of an animated shot | the graph's camera bone at each frame, in the frame of the cutscene flag the call names. The bone's own forward is where it looks |
| The lens | `camera_set_field_of_view`, its travel included |
| Somebody, or something, that acts | the objects the level names (`named::objects`, people too), posed by the animation of the last call. A `_relative` one is played in the frame of the object it names |
| Who is there | `object_create`, `_anew` and `_containing`, `object_destroy` and `object_hide`. One that no script has made by then is there, unless this cutscene makes it later |
| An animation that has ended | its last frame, until its actor does something else |
| A title | the level's words and times by its name (`named::titles`), in English |
| Fades | a `fade_out` and the `fade_in` after it, as one cover |
| Black bars | `cinematic_start`, `cinematic_stop` and `cinematic_show_letterbox`, at the tick |
| The light on people | `cinematic_lighting_set_primary_light`, `_secondary_light` and `_ambient_light` ([below](#people-in-the-picture)) |

What it could not read shows over the picture and in `cine.people`.

A level opens on its first cutscene that has a shot, else the first with a
title (`opens_on`).

**Make it mine** (`cine.mine`) copies the script into the package with the
same cameras, lenses, titles, bars and people. A fade with both of its
halves becomes a clip. What a document has no clip for stays a call: the
helper scripts, scenery animations with what makes and places that scenery,
and a lens beside a shot that has no camera here. The calls are on a track over
the actors': of what starts at one tick the build runs the upper rows first, so
a helper that makes the actors runs before their animations. It asks to try
again while a camera is still read from the disc.

The picture has what those calls do as well. `App::cinematic_calls` reads the
script a build makes of the calls alone (`line::calls_of`), with its helpers,
and `line::doing` lays the result over the document: scenery that is animated,
who is there, fades, titles, the mouths of lines and the light. This holds for
every package cinematic with a script call. The page's rows and the files stay
the document's.

| The copy differs from the level's own | Why |
|---|---|
| An actor with a clip is there from tick 0 | the build makes it at the start |
| What scenes before it left on, but for the lens and the bars, is not there | nothing in the copy makes it |
| An actor whose animation has ended goes idle | its clip ends with the animation |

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
ruler, or call `cinematic.scrub {in_game: true, tick}`. The game's own
cutscene camera and letterbox are what it shows, unless `look_through` is on.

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
| A drag: live seeks at most three a second (`LIVE_EVERY`), the latest kept, a release always lands (the app drains the thread every frame while a job runs, with the preview off too) | `seek::Driver` (a thread), `CinematicAction::{Scrub, ScrubEnd}`, `App::cinematic_seek_pump`, the ruler |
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

**Stop** (Esc, or the status bar) loads the start taken before the first seek: the camera, the
letterbox and the objects are as they were. The game's `cinematic.restore
{loaded: true}` ends its scrub state and stops no script, so a script that
played before the first seek goes on. A start that will not load is an
error that keeps the start (the screen says to stop it again; the API answers
`REFUSED`). On the screen Stop runs on the seek thread without holding the
frame: it ends the job running, drops the waiting ones and answers when the
game has been put back.

⌘Return at the start puts a scrub back first, sends
the scene's BSP ([The shot's BSP](#the-shots-bsp)), then plays the scene
from its top and, in a held game, lets the simulation run for the cutscene
until Stop holds it again (`api::cinematics::play_on`). Whether the game is
held is `sim.mount`'s answer; when that read fails, the stance Studio
published decides (`edit` is held), so a held game is never left held. The
release goes through the seek thread when the playhead may drive the game,
else straight to `cinematic.pause {on: false}`; a game that stays held is
an error that says the cutscene does not run.

| Studio's play (Play, Space) | The own game |
|---|---|
| Starts at a tick | lands there, then runs on in real time (`seek::Op::Run`, `Session::run_from`, `App::cinematic_seek_play`) |
| Pauses (Space) or reaches the end | lands on the playhead, held (`App::cinematic_seek_follow`) |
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
| 3 | the structure containing the current shot's camera point, or the cutscene flag its camera animation is put at (`anchor`, `LevelCollision::locate`) | that BSP |

A switch to an expression (`(switch_bsp (structure_bsp_index))`) is not
followed. A level with one BSP has nothing to switch.

| Who | When | What |
|---|---|---|
| The game | the seek that starts a scrub, after the start is saved, before the first burst (`seek::Session::bsp`, `Job::with_bsp`) | `sim.bsp.switch {bsp, queue: true}` with the scene's BSP (2, else 3 of the first shot), when it renders another; the burst's ticks take the switch and Stop's load puts the old one back. A game that will not switch runs nothing and keeps no start |
| The game | playing it from the start, before `cinematic.play` | the same switch; a refusal plays nothing and says why |
| The game | the scene's own switches (1) | it runs them itself |
| Studio's view | the playhead goes into another shot or across a literal BSP switch (`App::cinematic_view_bsp`) | with `cine.set {follow: true}`, a shot whose camera is an animation is framed at the cutscene flag it is put at |

The ruler and `cinematic.scrub {in_game: true, tick}` hold the playhead to
the static length (a lower bound when a wait could not be timed) or the
furthest tick the game has run the cutscene to; the game is asked for the
tick given, so a script that waits past its estimate can be scrubbed to its
real end.

### Camera points

| Edit | Path |
|---|---|
| The fields at the right, `cinematic.point.set` | `App::cinematic_point_set`, one undo step |
| Gizmo drag in the viewport | the shared camera-keys gizmo (`ViewportView::camera_key_gizmo`, `viewport::cinematics::PointKey`), `CinematicAction::Gesture`, one undo step a drag |
| To the map | `Level::patches` (24 bytes a changed point) to `scenario_edit::Session::set_cinematic_changes`. **Save** keeps them in the level's document ([level-document.md](../../tools/scenario-edit/level-document.md#the-camera-points)), and **Export map for this game...** writes them with the map |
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
A Halo 2 `camera_set_animation(_relative)` shot has the frustum at the
playhead and no path ([The picture of one](#the-picture-of-one)).

Who draws them:

| Stage | Drawn by |
|---|---|
| The game's picture shows here | the game, as world marks (`viewport::cinematics::world`); Studio keeps the names |
| No game, or no frame of it yet | Studio, over its own view from the World camera, which flies as over the game's picture (`ui::level_editors` `Stage::Studio`, `viewport::cinematics::overlay`) |

The picked point takes the move and rotate gizmo. In a multiplayer level,
Studio opens the viewport on the first authored point with its default lens
([Opening a level](frame.md#opening-a-level)).

### Scrub and look through

The playhead is Studio's. `CinematicsTool::camera_at_tick` gives the camera
at a tick from the document the picture shows
([The picture of one](#the-picture-of-one)): the last `camera_set`'s point,
or on the way to it from the one before while its ticks run, slow at both
ends, or the frame of a camera animation. Where the picture has none,
`app::cinematics::pose_at` has the `camera_set`s with a straight line
between. `told::lens_at` gives the lens: the last
`camera_set_field_of_view`'s angle, or the straight line
to it while its ticks run. Scrubbing moves the frustum and its lens on the
stage, with or without a game. With `cinematic.scrub {look_through: true}`, Studio's own game
draws from that camera through the Game panel's free view
(`play::camera::Sync::choose`) at the default lens, and from the picked point
while one is picked, so a drag shows in the game as it happens.

## Set pieces

The shown cutscene is also read as a set piece (`set_piece::read`, from its
source as it is now):

| Row | What it is | Read from | Label |
|---|---|---|---|
| Shots | each `camera_set`, `camera_set_relative` or `camera_set_animation(_relative)` to the next | the timeline's clock | Code |
| Actor | the first argument of a recording, custom or scenery animation, `object_create`, `object_teleport`, `object_destroy` or `ai_place` call (`set_piece::ACTOR_CALLS`), one row a name | the calls | Code; the argument order is the decompiled sources', not checked against the executable's parameter table |
| Lines | `sound_impulse_start(_effect)`, `sound_impulse_trigger`, `sound_looping_start`, `ai_play_line*` and the title calls (`set_piece::LINE_CALLS`) | the calls | as Actor |
| Calls | every other statement the script makes | the calls | Code |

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
| `cine.set {add_shot}` (a camera point) | `(camera_set point travel)` and `(sleep ticks)` before the next shot's camera call, or after the last shot's sleep | `set_piece::add_shot`, `CinematicAction::AddShot` |
| Camera key | the point's position and orientation, by the viewport's gizmo or the fields | as [Camera points](#camera-points) |
| **Undo** | the cinematic's newest edit ([Undo](#undo)) | `CinematicAction::Undo` |

A shot edit is a source edit of the script. `App::cinematic_source_edit`
compiles it into the map's script tables as `script.compile` does
(`App::script_compile`, unsaved). Where the compile does not take it (no
executable, growth off, a source the compiler refuses), the edit is kept
as the cutscene's draft (`CinematicsTool::pending`): the screen says why,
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
scripts: `cinematics/<map>/<script>.cine.yaml` in the edit target (Unsorted
without one, for the save and for the level's next opening), an item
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
| New | **New cinematic**: a title and how it starts, over the picture | | `cine.new` |
| Camera point | **Add → A camera point here**; its fields; Delete | a click picks it, the gizmo moves or turns it, a right click removes it or adds one at the view | `cinematic.point.add`, `.set`, `.remove` |
| Cutscene flag | **Add → A mark in the level**; its fields; Delete | as a point (a turn sets its yaw and pitch) | `cinematic.flag.add`, `.set`, `.remove` |
| Title | T, a drag, its words at the right, Delete | | `cinematic.title.set`, `.remove` |
| Shot | C, or a camera point dragged onto the timeline; its ends, its fields and its menu | **Shot from here** | `cine.shot.here`, `cine.edit` |
| A mouth | ⇧L on a line or a Face clip, **Shape the mouth** in its menu, **Shape their mouth** in a line's fields, **From the lines** in a face's ([below](#a-mouth-on-the-timeline)) | | `cine.mouth`; `cine.edit` for its keys |
| JMA shot | **Bring in a camera** (at the picked mark) | | `cine.shot.import` |
| Save | ⌘S, **Save it** in the **Name** row's context menu in Properties, or the unsaved-edits list | | `cine.save` |

| Template | Starts with |
|---|---|
| `empty` | nothing |
| `establishing` (default) | a point at the World view, held 90 ticks |
| `two-shot` | the view, then a cut to a point 6 units to its left looking at what the view looks at, 75 ticks each. A point that would stand inside a hill stands on top of it |
| `orbit` | a flag 6 units ahead of the view and four points round it, a cut then three travelled shots of 60 ticks |

Every edit is one step of the shared camera keys (`KeyHistory`) over the
map's documents and one entry of the cinematic's history ([Undo](#undo));
a World drag is one step however many frames it moves. A point a cut names
and a flag an animation is anchored at are not removed, and a document
that would not check (a title past the end, a repeated name) is refused.
A document that differs from what the package holds is a row of the
unsaved-edits list ("Cinematic · <title> · <map> (package source,
unsaved)"): its Save writes it, Discard puts back the package's (a new one
goes), Review opens the page on it. The documents are read from every
package that is on, and Unsorted, when the map opens, and again when it is
opened anew: changing **Saves to** hides none of them. A script in two
packages shows as the edit target has it, else as the later one in the load
order does. Taking a saved change back (`change.revert`) reads them again too:
one with edits of its own keeps them, any other is shown as the package has it.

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
| A light (`cinematic/lamps.rs`, `cine_edit::lamp`) | a lamp for each look it has: a `ligh` that shines every way without a shadow, a `scen` without a model it is attached to, both at `cinematics\<script>\light`, and a placement by the name `<script>_light`. The script makes the lamp, puts it at its place or ties it to its actor's marker, and takes it away. A place that moves is followed every 5 ticks. A colour, brightness, reach or fade that changes goes in up to 16 steps of brightness, a lamp a step. A map takes 2,048 named objects, and a cinematic whose lamps go past that is refused |
| The script and its end script | nodes, strings and script rows added to the map's own |
| A mix (`<mix>.mix.yaml`) | the stretch each clip plays, as a `snd!` at `cinematics\<script>\<mix>` (`cinematic/mixes.rs`), 44,100 Hz stereo |
| A title with words | a row of the scenario's titles, at the right of the bottom bar as the campaign's chapter titles are (bounds 422, 0, 480, 590: a multiplayer map's HUD has no place of its own for one), and a string `<script>_<title>` in its title list |
| A subtitle | a string `<script>_line_<n>` in the scenario's subtitle list |
| An actor's way along a path | an animation of its own, `walk` in a `jmad` at `cinematics\<script>\<actor>_walk` ([below](#an-actor-on-its-way)) |
| The mouth of a Face clip | the same kind of animation, with the shapes in its poses, for as long as the Body track plays under it ([below](#a-mouth-on-the-timeline)) |
| A line under a Face clip that moves the mouth | a copy of its `snd!` that moves none, at `cinematics\<script>\<line>` ([below](#a-mouth-on-the-timeline)) |
| Sounds, effects and graphs the script names | references from the scenario, so the map loads them |

| `start` | What runs it |
|---|---|
| left out | a rules event, or any script, by the name in `script` |
| `{on: level}` | a startup script the build adds, `<script>_start` |
| `{on: script, script: NAME}` | the level's script `NAME`, once it has done everything else |

A cinematic goes in whole or not at all. These stop it, and the error names
every one of them at once:

- a sound, effect, animation graph, weapon or actor's tag the map hasn't got. An item
  that adds it goes in the same package, or in one before it: a package's
  cinematics go in after the rest of it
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
| A mouth | the clip has been read back by our own reader, not played in the game. [Studio's picture](#people-in-the-picture) moves it by the same rules |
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
| The feet move as fast as the Body track's animation does | match the way's speed to the animation's, or the feet slide. Use an animation that walks in place: the travel of one that moves its first bone adds to the way. One the game itself moves him by (its frame info) is as good as one in place: the way has the say |
| With nothing on the Body track | the actor is put at the start and then at the end, and the build's report says so |

#### A mouth on the timeline

A Face clip holds [mouth keys](../../tools/cine-edit/mouth-keys.md): how much
there is of each of five shapes. `App::cinematic_mouth`
(`app/cinematics/mouth.rs`) makes them from what is said.

| Asked on | It shapes |
|---|---|
| a line | the face of whoever says it: a Face clip as long as the line, one over it whose mouth nobody has set, or else a new one |
| a Face clip | its own mouth, by every line of that actor's under it |

| A line's words are | The shapes follow |
|---|---|
| its subtitle, or else what the level's strings say for its sound | the words, where they are said |
| not known | the sound alone, and Studio says so |

It is one step of Undo, and every shape can then be keyed by hand: a row
each under the Face track, and a field each at the right (**Shaped here**
turns them on without a line).

No script call moves a mouth by shapes. The build lays them over the
animation the Body track plays and bakes the two into one clip, as it does
for [an actor on its way](#an-actor-on-its-way).

| Rule | What follows |
|---|---|
| A shape is the character's own overlay clip, `mouth_open` and the others, and `talk` for `open` ([animation-documents.md](../../tools/anim-edit/animation-documents.md#the-characters-shapes)) | the same keys play on any character. One with neither `mouth_open` nor `talk` stops the build, by name |
| Where the actor stands, all the Body track plays in one go is baked | nothing starts over when the mouth does |
| Two actors who do the same share a clip only with the same face | each has its own shapes |
| With no animation under it, or one longer than an animation can be | the mouth stays shut there, and the build's report says so |
| Over a line, the Face clip has the say (`Player::says`) | the script plays the line from a copy at `cinematics\<script>\<line>`, the same audio with no extra info (`+0xe` is `ffff`, as in every sound without a mouth), so the jaw opens once. The line's fields and the clip's say so. The sound itself is left as it is |
| It has the say for the whole line, however little of it the clip covers | the mouth is shut for the rest, and a limit of the line says so |
| Where the clip moves nothing, as no animation is under it | the line's own mouth has the say |
| A body animation that moves the actor itself | the baked clip moves him as far, a step a frame, turned and blended as the poses are (`tags::anim_move`). One that carries him with its first bone does too, and the next animation starts where that bone got to |

## The screen

The Cinematic screen (`ui/screens/cinematic/`,
[design/cinematic.md](design/cinematic.md)) is Studio's one cutscene editor.
It shows a level's own cutscene and a package cinematic on the same tracks.

| Opened from | What shows |
|---|---|
| **Cinematics** in the workspace strip | the screen, over any Halo 2 level |
| A level dock's **Cinematics** tab (`Studio::cinematics_tool`) | a button that opens it. A Halo 1 level's camera tracks show there as rows to read |
| A `cine:<map>/<name>` bench address | a card whose **Open Cinematics** picks that cutscene and opens it |
| **Go to → New cinematic** | the screen, asking how the cinematic starts |
| **Go to → Cinematic drafts** | the screen, with the last script draft in a pane at the right |

| File | Holds |
|---|---|
| `mod.rs` | the `Screen`: its panes, keys, status bar, and what the game could not do, over the picture |
| `stage.rs` | the picture: the shot, the level or both, and what a drag in it changes |
| `tracks.rs` | the kit's timeline over `app::cinematics::sheet::Sheet`, and its buttons |
| `tree.rs` | what is in the cinematic, by kind, and the level's others |
| `side.rs` | the fields of what is picked |
| `menus.rs`, `tools.rs`, `drops.rs`, `start.rs` | the menus and what **Add** adds; the bar over the picture; what the Library drops; how a new one starts |

`Sheet` (`app/cinematics/sheet.rs`) turns either kind into rows, bars, keys
and what is wrong with them, with no UI. `acts.rs` turns a gesture into the
`cine_edit::Change`s it means. `line.rs` sends them, a step of
[Undo](#undo) each.

### People in the picture

`App::cinematic_people` (`app/cinematics/troupe.rs`) puts the cast of the
shown cinematic in Studio's own picture at the tick shown, and
`viewport::ghost` draws them. It reads the document each frame, so a key that
is dragged shows at once. A click on a posed actor selects its track. The
outline follows the posed model and uses the thicker selection line for the
actor of the selected track or clip.

| Part | From |
|---|---|
| The model | the actor's tag, or the object he is in the level, read in the background |
| The pose | the Body track's animations, blended by their fades. With none, or one that only comes in, the `idle` of his own animations is under it. While an animation is read he stands as he was drawn last ([loading.md](loading.md#what-a-click-may-cost)) |
| The light | Studio's own, or what the disc's script, or a call of the cinematic, has on at the tick (`ghost::lit`): the primary light with its direction, white and as bright as its colour is, and from all round the ambient light with a quarter of the secondary |
| The mouth | `Player::mouths`: the Face clip, or else the mouth the line's sound has, as [the build](#a-mouth-on-the-timeline) has it. A Face clip lays its five shapes. A sound lays `talk` alone, as the game does |

A line's sound moves the mouth as it is drawn in
[Lips](design/animation.md#lips), saved or not. What the picture hasn't got of somebody, and why, is under the
**Shape their mouth** button and in `cine.people`.

| Limit | Why |
|---|---|
| People are drawn over the level | a wall between them and the camera doesn't hide them |
| Somebody the level itself places is also drawn where it places him | the level's own picture has him |
| Each animation starts at the actor's own place, or at the object it is played from | it doesn't go on from where the last one's first bone got to, as [the build](#an-actor-on-its-way) does, nor does the movement in the animation carry him |
| Recordings, weapons and expressions don't show | the game has them |
| In a level's own, what is tied to somebody (`objects_attach`), an object's size and camera shakes don't show, and everybody has the light | the document has nothing for them |
| While Studio's own game shows the cutscene | the game draws its own people |

### Playing here

Play (Space) moves the playhead in real time, in Studio alone unless its own
game is running. The lines of a package cinematic, and the sounds of the map
on its tracks, are heard as the timeline has them, with their trim, speed,
fades and volume (`app/cinematics/voices.rs`). The playhead goes by what is
heard, so the mouths stay with the voices. With nothing to hear it goes by
the clock.

| | |
|---|---|
| A key of a mouth moved while it plays | shows at once, and the sound goes on |
| A line or a sound changed while it plays | it starts again from the playhead |
| A sound that can't be decoded, or that the level hasn't got | is left out, and the status bar says so |
| Another sound played meanwhile | takes over, and the playhead goes by the clock |
| Another page in front | the sound stops, and goes on from the playhead when the screen is back |

A mix, and a sound that goes round (`lsnd`), aren't heard here. Neither is
anything while Studio's own game shows the cutscene: the game is heard.

### Rows of a level's own

| Row | Calls | A bar moves |
|---|---|---|
| Camera | the shots | its right end: the shot's length |
| Somebody | the cues of one actor | a cue on the script's own sequence |
| Titles, Sound | lines, titles and sounds | the call |
| Lighting | any call with a whole word of its name for lighting, lightmap, light, sun, fog, sky, atmosphere or ambient (`lighting_call`: `sun_set_azimuth` is, `sunset_cleanup` is not) | the call |
| Helper scripts | calls to other scripts, classified before the name is read | the call |
| Events | every other call | unless it is after a wait |

A time after an untimed wait, in a branch, or after a branch that holds a
call or a sleep is a lower bound. Its bar has slanted lines and "about"
beside its time.

A script is a helper when it takes no camera, is a stub or a command, or its
name holds `end_segment` (`is_helper`). Helpers have a list of their own.

### Skim

`cinematic.skim {tick}` shows a tick in the picture while the playhead stays
(`CinematicsTool::shown_tick`). The running game is left alone unless `game`
is set (`CinematicsTool::skim_game`). Then it seeks to that tick through the
scrub's path, about three seeks a second (`App::cinematic_skim`,
`cinematic_seek_to`, `seek::LIVE_EVERY`), and lands back on the playhead when
the skim ends. The screen has no gesture for it.

### Markers

A marker is a named tick on a level's own cutscene, for finding a beat again
(`app::cinematics::markers`). They are kept per cutscene for the session, with
the map, and never written to the script. A package cinematic has marks of its
own in its document ([Changes](../../tools/cine-edit/cinematic-timeline.md#changes)).

| Do | How |
|---|---|
| Add | ⇧M, **Mark this moment**, or `cinematic.marker.add`; named `Marker N`, the first N free |
| Go to | click its row under **Moments**, or J and L |
| Name, move, delete | right click its row, or `cinematic.marker.set` and `.remove` |

### Live in a frame

**The shot** draws the level through the shot's camera at the shown tick, with
the script's lens, so Studio's picture and the game's are the cutscene as it
plays. The camera stays with the shot unless the lock is on. **The level** has
a camera of its own, kept while the shot is looked through and put back when
the screen is left (`stage::rest`).

In **The level** every camera setup is a frustum at its point and lens
(`lanes::setups`; in Studio's lines, or as the game's world marks): the shot at
the playhead in green, the rest in the accent, the one under the pointer in
white. A click on one goes to that shot
(`viewport::cinematics::setup_pick`).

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
| Document: expand, pick, draft, commit | `crates/apps/studio/src/app/cinematics/curves.rs` (`App::cinematic_curves`, `cinematic_recording_set`) |
| API | `crates/apps/studio/src/api/cinematic_curves.rs` |

On the screen a recording is a bar as long as it is. Its keys are changed with
`cine.set {recording: {name, channel, keys}}` and read with `cine.read`. A cue
is its recording and the scene tick it starts at (`curves::CueRef`), and keys
are in the recording's own ticks. A recording that more than one cue plays is
one stream, so an edit shows in each.

The open lanes, channel and picked keys belong to one map and one scene (a
change of either drops them: `cinematic_curves_reset`), and a re-read keeps
only the picked keys the channel still has (`cinematic_curves_prune`). Each
write is one step of the Recordings tool's undo. A stream longer than its slot
needs **Allow growing full blocks**, as a take does.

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

A drag's frames write nothing (`App::cinematic_curve_draft`), and its end is one
write. The write leaves the dragged keys picked, and undo and redo bring the
pick back with the edit (`SelStep`, checked against the Recordings undo depth,
dropped if another tool wrote between).

| Flag bit | Meaning | Read in |
|---|---|---|
| 1 | jump | `unit_update::detach`, `biped::post` |
| 2 | flashlight | `unit_update::light` |
| 21 | action | `unit_update::detach` (`ACTION`) |
| others | not read in this repository: shown as `flag_N` | |

## The main menu

`cine.set {menu: true}` opens `mainmenu.map`
(`Action::SelectMap`) and shows `mainmenu_flythrough`, the continuous script
whose `camera_set` calls fly `ui_path_01` to `ui_path_12`. Its Camera track
holds a cut, then travel shots (travel 500 over 250-tick shots, 400 over
200): each edits as any shot. Play loops it as the game does.

`cine.read`'s `studio.props` lists the scenery the menu scene places from
`scenarios\ui\mainmenu\...` (`App::cinematic_menu_props`), the small blue
`ui_polygons\progress_symbol` (drawn with `polygon_blue`) first. The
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
| `cinematic.skim` | `{tick?, game?}` | `{skim, game, playhead, camera}`: the viewport and the stage show `tick` while the playhead stays; no `tick` ends it; `game` lets a skim seek the own game (off by default; `game` alone leaves the skim) ([Skim](#skim)) |
| `cinematic.markers` | none | `{name, markers: [{index, tick, name}]}` ([Markers](#markers)) |
| `cinematic.marker.add` | `{tick?, name?}` | `{index, marker, markers}`; at the playhead by default, named `Marker N` |
| `cinematic.marker.set` | `{index, tick?, name?}` | `{index, markers}`; the list stays in tick order |
| `cinematic.marker.remove` | `{index}` | `{removed, markers}` |
| `cinematic.stage` | `{see?: shot\|level\|both, steer?, time?: timecode\|frames\|seconds}` | `{see, steer, time, tick, shown_time, setups: [{index, tick, end, point, lens}], active}` ([Live in a frame](#live-in-a-frame)) |
| `cinematic.view` | `{from?, to?, all?, range?: [from, to] or null, snap?, speed?, curves?, guides?}` | the same names back, and `ticks`: the first and last tick in sight (`all` is all of it), the part that repeats, whether a drag catches on the ends of the others, how fast it plays here (0.1 to 4), every curve tall enough to work on, and the thirds and safe areas over the shot |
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
it under `authored`, with the package that holds it, as well as with the cutscenes, `cine.read` adds its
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

**Undo** and **Redo** in the Edit menu (Cmd-Z, Shift-Cmd-Z, `doc.undo`)
while the Cinematic screen is in front run one
call, `App::cinematic_history_step`: the newest edit, from whichever
stack holds it. The World's [Camera tool](design/world.md#camera) runs it too
while the next step is a camera point's (`App::cameras_take_undo`).
The Edit menu names the step, "Undo Move a camera point"
(`Kind::does`; `EditOwner::Cinematic`, [studio-flow.md](studio-flow.md)). With no step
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
| 7 | A recording as keyframed curves: `cine.read` and `cine.set {recording}` ([Recording curves](#recording-curves)) | built; not yet played in the game |
| 8 | A package cinematic's timeline: every kind of track, keys on any value, takes, nested sequences and the picture at any time ([cinematic-timeline.md](../../tools/cine-edit/cinematic-timeline.md)) | built; not yet played in the game |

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
