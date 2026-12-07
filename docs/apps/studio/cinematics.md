# Cinematics in Studio

Status: Partly built. Slices 1 and 2 (list, play, stop, scrub, camera point edits, timeline); script, title, flag and recording edits and an in-game seek are slices 3 to 6.
Code: `crates/apps/studio/src/app/cinematics.rs` (`App::sync_cinematics`, `App::run_cinematic`), `crates/formats/hs/src/cinematic.rs` (`timeline`), `crates/extensions/agent/src/cinematic.rs` (`install`). Tests: `crates/apps/studio/src/app/cinematics_tests.rs`.
Switch: none.

| Piece | Where it lives | Studio reads | Studio writes |
|---|---|---|---|
| The cutscene | a script (`hs` tables) | decompiled source, as a timeline | slice 3 |
| Camera points | scenario block | name, position, orientation | position, orientation |
| Cutscene flags | scenario block | name, position, facing | slice 4 |
| Titles | scenario block | name string ID, fade in, up, fade out | slice 4 |
| Recordings | scenario block | the Recordings tool ([rich-editors.md](rich-editors.md), "Recordings") | there |
| Field of view | the script's `camera_set_field_of_view` call | on the timeline | slice 3 |

A cutscene is a script. Studio lists the scripts whose own source takes the
camera, shows each as a timeline, plays one in the paired game and edits the
camera points it flies between. One rule holds: Studio never guesses a time.
A wait it cannot count is shown as open, and every tick after it as a lower
bound.

**Go to → New cinematic** opens a source draft with its timeline before
a scenario is chosen. Drafts are stored in the Studio data directory. Open a
scenario and use **Compile into** to install the script in the open editor
map. Its cues then appear in that scenario's Cinematics view.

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
| `(sleep <expression>)`, `(sleep_until ...)` | an event on the `wait` track; `open` is counted |
| `(begin ...)` | each form after the one before |
| `(if ...)`, `(cond ...)` holding a cutscene call | its calls show at the branch's tick; `open` is counted |
| a known call (`hs::cinematic::CALLS`) | an event on its track; an argument that is a tick count gives its length |
| a call to another script of the map | an event on the `script` track; its body is not walked |

Tracks: `control`, `camera`, `title`, `fade`, `recording`, `script`, `wait`.
A script is a cutscene when it holds one of `hs::cinematic::MARKERS` (the
calls that frame a cinematic or take the camera). The length is the clock's
end, or the end of the longest timed effect past it.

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

### Camera points

| Edit | Path |
|---|---|
| Fields in the panel, `cinematic.point.set` | `App::cinematic_point_set`, one undo step |
| Gizmo drag in the viewport | `ViewportView::camera_point_gizmo`, `CinematicAction::Gesture`, one undo step a drag |
| To the map | `Level::patches` (24 bytes a changed point) to `scenario_edit::Session::set_cinematic_changes` |
| To the paired game | the game's `cinematic.point.set`, at the end of a drag and after each set |

The viewport draws every point with the way it looks, the shown cutscene's
path through them and the playhead's camera
(`crates/apps/studio/src/viewport/cinematics.rs`). The picked point takes
the move and rotate gizmo. In a multiplayer level, Studio opens the viewport
on the first authored point with its default lens ([Opening a level](frame.md#opening-a-level)).

### Scrub and look through

The playhead is Studio's. `app::cinematics::pose_at` gives the camera at a
tick: the last `camera_set`'s point, or the straight line to it from the one
before while its ticks run. With **Look through** on, Studio's own game draws
from that camera through the Game panel's free view
(`play::camera::Sync::choose`), and from the picked point while one is
picked, so a drag shows in the game as it happens.

## Interfaces

Studio's API (`crates/apps/studio/src/api/cinematics.rs`; shapes in
`session.methods`):

| Method | Params | Answers |
|---|---|---|
| `cinematic.list` | none | cutscenes, camera points, flags, titles, the panel's state |
| `cinematic.read` | `{name}` | the timeline's events with ticks, tracks and source spans |
| `cinematic.play` | `{name}` | the game's answer; `REFUSED` without a paired, running game |
| `cinematic.stop` | `{name?}` | `{stopped, note}` |
| `cinematic.scrub` | `{name?, tick, look_through?}` | the playhead and the camera there |
| `cinematic.point.set` | `{index or name, position?, orientation?}` | the point, `edited`, and `live` (how the game's write went) |
| `cinematic.undo` | `{redo?}` | `{changed}` |

The game's API (`crates/extensions/agent/src/cinematic.rs`,
[agent-api-input.md](../../extensions/agent/agent-api-input.md#cinematic-play-a-cutscene)):
`cinematic.list`, `cinematic.play`, `cinematic.stop`, `cinematic.point.set`.

## Rules and limits

| Rule | What happens |
|---|---|
| No executable beside the map | the scripts do not read: no cutscenes, with the reason; camera points still list and edit |
| A point the script names that the map lacks | no camera at that tick; nothing is substituted |
| A co-op session, or one another machine hosts | the game refuses play, stop and point writes (`INVALID_REQUEST`) |
| A paused game | Studio refuses before calling: the call would answer on the next tick |
| Stop | the script's own `cinematic_stop` and `camera_control` do not run: the camera and letterbox stay as it left them |
| Look through | Studio's own game only; no roll; pitch held short of straight up and down |
| Undo | the panel's buttons and `cinematic.undo`; the stack is the camera points' own |

## Slices

| Slice | What | State |
|---|---|---|
| 1 | List the cutscenes with their points, flags and titles; play and stop one in the paired game; scrub | built |
| 2 | Edit camera points in the viewport and the panel, live in the game; the timeline | built |
| 3 | Edit the script from the timeline: move a call in time (rewrite its `sleep`), change a `camera_set`'s point and ticks, field of view, through the Scripts tool's compiler ([rich-editors.md](rich-editors.md), "Scripts") | open |
| 4 | Cutscene flags and titles: gizmo and fields, add and remove (the blocks grow), title text from the string list | open |
| 5 | Seek in the game: play from a tick, pause and step a cutscene, and put the camera and letterbox back after a stop | open |
| 6 | Recordings on the timeline as bars with their own length, and the units they drive; pick a camera point by clicking it in the viewport | open |

## Evidence

| Fact | Label | Source |
|---|---|---|
| Camera point, flag and title element layouts | **Code** | `hs::cinematic::level`; `h1_campaign::scripts::level::h2` writes the same layout |
| A thread whose script is not continuous finishes at its root | **Code** | `hs::vm` ([hs_vm.md](../../formats/hs/hs_vm.md)) |
| A camera point holds no field of view | **Code** | `hs::cinematic::level::CameraPoint` |

## Not verified

- The game eases a timed `camera_set`; the scrubbed camera travels a straight
  line at an even rate, so the two differ between points.
- Camera point orientation is read as yaw, pitch, roll with pitch up, as
  placements are. A cutscene on a disc map has not been compared.
- A played startup or dormant script that the map is also running starts
  again on its own thread; what a level's other scripts make of that is
  theirs to show.
