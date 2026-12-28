# Camera tracks

Status: Partly built. Not seen in a window yet; the JMA layout and
the live preview are unconfirmed (see [Not verified](#not-verified)).
Code: `crates/formats/jma/src/` (`parse`, `camera_track::{check, import}`),
`crates/apps/studio/src/app/assets/camera_track.rs` (`App::camera_track_*`),
`crates/apps/studio/src/ui/screens/camera_track/` (the editor),
`crates/apps/studio/src/viewport/camera_track.rs` (World),
`crates/apps/studio/src/app/camera_keys.rs` and `crates/apps/studio/src/viewport/camera_keys.rs` (the shared camera keys),
`crates/apps/studio/src/api/camera_track.rs` (`camera_track.*`).
Tests: `crates/formats/jma/src/tests.rs`,
`crates/apps/studio/src/api/tests/camera_track_tests.rs`.
Switch: none.

A camera track (`trak`) is the third-person camera's offset from a unit's
camera marker, one control point per look pitch. Studio reads one from a
package, the open map or the tag repository; edits a package track in a
list, a side view and World handles that share one selection and one undo;
seeds a new one from the default unit track; imports a JMA camera; checks
it; assigns it to a unit or a vehicle seat; and previews it on the paired
game. The one rule: the points' pitch rises from straight down to straight
up, or the engine's search returns the wrong point.

## The tag

| Field | Offset | Meaning |
|---|---|---|
| `flags` | root `+0x0` | kept as read |
| `control_points` | root `+0x4`, `0x1c` each | the points, in pitch order |
| `position` | `+0x0`, f32 x3 | forward, left, up from the camera marker, world units |
| `orientation` | `+0xc`, f32 x4 | i, j, k, w: a turn about the left axis only |

The engine finds the point pair whose pitch brackets the look's
(`0x0023c980`, a bisection on `atan2(z, |xy|)` of each orientation's
forward axis) and samples a spline through them (`0x0023c300`); the follow
camera reads the track every frame it places itself (`0x0023cbb0`,
`applies=frame` in `defs/trak.txt`).

```
 pitch   -90    -60  -45  -30 -20 -10  0  10  20  30   45   60    90
 point    0      1    2    3   4   5   6   7   8   9   10   11    12
          |------ rises point to point: the bisection assumes it ------|
 q = (0, sin(p/2), 0, -cos(p/2))   retail form, w negative
```

## How it works

1. **Find.** `App::camera_track_find` (`app/assets/camera_track.rs`) takes
   `item:<package>:<n>`, else a `trak:` path: a turned-on package's item of
   that key, else the open map's tag (`tag_api`), else the repository's
   (`defs::decode`). Only a package track is editable.
2. **Source.** A package track is the `tag` builder's YAML: one
   `block: {path: control_points, op: add}` a point, then each point's
   `position` and `orientation` (`source_text`, `parse_source`, `build`).
3. **Edit.** `App::camera_track_edit` applies a `PointEdit` (all, one,
   insert, remove, swap, flip), pushes the points before it on the undo
   stack, writes the source, refreshes the open tab and, when it is the
   open track and live preview is on, follows on the paired game
   (`camera_track_follow`). An edit of a track that is not open previews
   nothing.
4. **Drag.** `camera_track_gesture` moves one point's offset each frame
   and keeps the points from before the drag; `camera_track_end_gesture`
   writes once and pushes one undo step. The picture and the World gizmo
   both drag this way. A press in the picture picks the point under the
   pointer and holds it with the fit of that moment; only past 4 points of
   travel does it follow, in that fit until release (`kit::sweep`). A
   press alone writes nothing. A value that is dragged or typed goes the
   same way, through `camera_track_hold`.
5. **Undo.** The toolbar's **Undo** and **Redo** and the Edit
   menu's (Cmd+Z, Shift+Cmd+Z, `doc.undo`) while the track's tab is in
   front take the same step (`Action::UndoDoc` on the tab, which runs
   `App::camera_track_step`; the tab's
   `doc_can` is the open track's history), and the menu names the step
   ("Undo Move point 3"). Each is off when the track's history has no
   step. Undo and Redo look at the step without taking it
   (`KeyHistory::peek`) and move it between the stacks only once its write
   lands (`KeyHistory::stepped`), so a refused write can be tried again. Each
   track keeps its own history of at most 64 steps (`HISTORY`): opening
   another keeps the first's for when it opens again (`Edit::switch`,
   `Edit::kept`). A track whose file changed elsewhere in the meantime
   opens with no history, and the editor says it was cleared.
6. **New.** `camera_track_new` copies `globals\default_unit_camera_track`
   (or `from`) and conjugates every orientation when its pitch falls
   (`jma::camera_track::falls`, `flip`). New tag seeds a `trak` the same
   way (`creation.rs`, `new_tag_text`) and says so when no default is
   found.
7. **Check.** `jma::camera_track::check`: errors for non-finite values,
   non-unit quaternions and a pitch that does not rise; warnings outside
   9 to 13 points, a quaternion with more than pitch in it, ends short of
   -90 or +90, and a first point that does not look down from above.
8. **Assign.** `camera_track_assign` refuses a track with check errors,
   then writes an edit line (`mods::fork`'s `edits/<map>.yaml`) setting
   `unit.camera_tracks[slot].track` (bipd, vehi) or
   `seats[seat].camera_tracks[slot].track` (a vehicle seat). With the map
   open, a missing slot is refused.
9. **Preview.** `api::camera_track::preview_track` checks the paired
   game's loaded track has as many points (`tune.plan` probes `n-1` and
   `n`), then writes every point in one `tune.apply` (`edit.batch`).

## JMA import

`jma::parse` reads versions 16390 to 16395: frame count, rate, actors,
nodes (child and sibling before 16394, parent from 16394, the checksum
first from 16394), then each frame's node translation, rotation and
scale. `camera_track::import` takes one point a frame:

| Step | What it does |
|---|---|
| node | `node`, else the one node named `*camera*`, else the only node |
| frame | the node's model transform; in `marker`'s frame when one is named |
| units | JMA units over 100 (`WORLD_PER_UNIT`) |
| rotation | conjugated before 16394 by default (`conjugate` overrides) |
| pitch | the forward axis's elevation; yaw and roll dropped and listed |
| order | frames whose pitch falls are turned round (`reversed`) |

## The editor

A package `trak` source tab is a screen (`ui/screens/camera_track/`):
where the camera stands for every way it can look, seen from the side.

```text
+-----------------------------------------------------------------------------------+
| [+ after][before][remove] | [flip] | [show in the level][follow on the game]      |
+----------------------------------------------------------+------------------------+
| Forward is right, up is up                               | Point | Track          |
|     0 .                                                  | Point   6 of 13        |
|           1 .                                            | Pitch   [   0.0 ° up]  |
|               2 .                                        | Forward [-2.100 units] |
|   + camera      3 . 4 . 5 . 6--o 7                       | Left    [ 0.000 units] |
|     marker                         8 . 9                 | Up      [ 0.650 units] |
|                                          10 . 11 . 12    | v The camera now       |
| [========= Camera's pitch 12.0 ° up ===                ] |   Pitch  12.0 ° up     |
+----------------------------------------------------------+------------------------+
| Points 13 | Check | Source                                                        |
| Point          Pitch    Forward     Left       Up                                 |
| 0             -90.0°      0.556    0.000    2.052                                 |
+-----------------------------------------------------------------------------------+
| Press a point to pick it...            12° up | Written to Unsorted               |
+-----------------------------------------------------------------------------------+
```

| Part | What it does |
|---|---|
| Picture | Each point with the way it looks, in world units from the camera marker. White is picked, red has an error, green is the camera at the pitch under it ([the sweep](component-kit.md#the-sweep)) |
| Camera's pitch | Turns the camera, here and in World (`camera_track.scrub`) |
| Point | The values of the point that is picked, and where the camera is now |
| Track | Its path and package, what the last edit or preview said, where it shows in World, and the game's track it is followed on, which can be another path |
| Points | Every point in a table. A column sorts it |
| Check | What is wrong. **Flip every point** puts a track that falls right, **Keep its pitch alone** a point that turns about more than the left axis |
| Source | The YAML the track is written as |

| Gesture | Where | Does |
|---|---|---|
| press a point | picture, Points, World | picks it everywhere |
| drag a point past 4 points | picture | its forward and up offset, one undo step (a press only picks) |
| Left, Right, Home, End | picture | goes from point to point |
| Shift and an arrow | picture | moves the point a tenth of the step between two lines |
| wheel, Up, Down | picture; the wheel on a World handle and the inset too | turns the camera 5 degrees |
| drag or type a value | Point | seen at once, one undo step when it is let go (`App::camera_track_hold`) |
| right click, or the menu key | a point, a row | add after, add before, remove, trade places with a neighbour, flip |
| Delete | picture, Points | removes the point |

Every edit is written to the package as it is made. Add and remove keep 9
to 13 points (off past them, with why) and keep the pitch rising: a new
point's pitch is halfway between its neighbours', and none goes past
straight up or down. Trading places keeps each place's pitch. A typed
pitch can break the order: the point turns red, Check lists it, and World
says so under the marker.

## In World

**Show it in the level** anchors the track at the picked placement's
origin and yaw (`App::camera_track_anchor_from_selection`);
World then draws it (`viewport/camera_track.rs`): the marks go to the game
with the other overlays (`world_marks::collect`), the handles, labels and
inset stay Studio's.

```
                       11 . 12          +-- third person at 12°, schematic --+
                  9 . 10                |        .     .     .     .        |
              7 .8      the swept path  |   .     .     .     .     .       |
        <6]==o---- selected: move gizmo |  -----------  |  -----------      |
            5 .                         |  ----------- -+- -----------      |
          4 .     o scrubbed camera     |      (ground grid, unit post)     |
         3 .                            +-----------------------------------+
        2 .        <> camera marker
       1 .            check: pitch falls at point 7   (when broken)
      0 .
```

| Part | Drawn |
|---|---|
| camera marker | amber diamond at the anchor, labelled |
| swept path | the offset sampled every 3 degrees from -90 to +90 |
| points | a frustum looking at the point's pitch, a handle, its index (and pitch when selected) |
| scrubbed camera | green frustum at the editor's pitch |
| selected point | the move gizmo in the unit's forward, left, up axes, with the placements' snapping |
| inset | bottom right: the ground grid, the unit as a post and the path, from the scrubbed camera at 70 degrees |

A handle under the pointer takes the left click (no placement pick), the
right click (no fly) and the wheel (no dolly). With a point selected the
track's gizmo takes precedence over the placement gizmo, as a picked
cinematic camera point's does. **Show it in the level** pressed again drops
the anchor. With **Follow it on the game** on, each committed edit (a drag's end, a typed value, a menu
edit, undo and redo) is written onto the paired game's loaded track, so
its third-person camera follows. Live preview, the anchor and the undo
history belong to the open track: opening another (another tab,
`camera_track.select {track}`) keeps them for the first and starts the
other with its own (none until set for it), and drops what the editor
last said
(`App::camera_track_open`, `Edit::kept`). Previewing onto a game track
other than the open track's own path takes its path in **Game's track** on
the Track pane, or `camera_track.select {live}`.

## In the browser

The editor and the World are the same files; `App::camera_track_*` keeps the
packages in the page's storage.

| Part | In the browser |
|---|---|
| A new track | **Animate > New camera track** asks for a path and starts as the track in front, or as `globals\default_unit_camera_track` (`App::ask_camera_track` in `crates/apps/studio/src/app/browser/new_tag.rs`) |
| A track of a package | its row on the Packages page opens it, with or without a level |
| Where a track is read from | a package that is on, else the open map. There is no tag repository |
| **Show it in the level** | the same marks, handles and inset, over the page's picture |
| **Follow it on the game** | off, with why: the browser starts no game |
| Import and assign | the agent API's, which `h2studio` alone has |

## Camera keys

The trak editor and the Cinematics panel's camera points share one
camera-keys piece; each keeps its own document. A trak's points are keyed
by look pitch and never sit on the cutscene timeline.

| Part | Shared | trak | Cinematics |
|---|---|---|---|
| History | `app/camera_keys.rs` `KeyHistory`: the keys before each edit, a drag one step, a step moved only once written | `Edit::keys`, at most 64 steps | `Level::keys`, one entry of the cinematic's history a step ([cinematics.md](cinematics.md#undo)) |
| World gizmo | `viewport/camera_keys.rs` `ViewportView::camera_key_gizmo` on a `CameraKeys` | `viewport::camera_track::TrackKey`: moves in the unit's offset frame, never turns | `viewport::cinematics::PointKey`: moves, or turns with Rotate |
| Write and live write | `CameraKeys::end` | the source, then `tune.apply` (`camera_track_follow`) | the session's patches, then the game's `cinematic.point.set` |

## Interfaces

| Method | Does |
|---|---|
| `camera_track.read {track?}` | the points, pitch, check, origin, and the editor's state |
| `camera_track.set {track?, points \| point \| insert \| remove \| swap \| flip \| undo \| redo}` | one edit, one undo step |
| `camera_track.new {path, package?, from?}` | a seeded track, its tab opened |
| `camera_track.import {file, track? \| path, node?, marker?, frames?, conjugate?}` | a JMA camera as points |
| `camera_track.check {track?}` | the findings |
| `camera_track.assign {track, unit, seat?, slot?, map, package?}` | the edit line |
| `camera_track.select {track?, point?, deselect?, anchor?, live?, live_off?, close?}` | the editor: open, select, ride, live, close |
| `camera_track.scrub {pitch}` | the pitch; the blended offset and, anchored, the camera in World |
| `camera_track.preview {track?, onto?}` | the points onto the paired game's track |

The window and the methods call the same `App::camera_track_*` and share
the editor's state (a thread-local in `app/assets/camera_track.rs`, `with`).
`camera_track.preview` is `REFUSED` without a paired game that takes edits.

## Rules and limits

- Only a package track is edited; a map's or the repository's is read only.
- A live preview cannot add or remove points: the loaded track must hold as
  many (the block cannot grow live). Save, build and reload for a count change.
- The World anchor is the placement's origin, not its camera marker: the
  marker's offset in the model is not read yet.
- The inset is a schematic (grid, post, path), not the game's picture.
- `sample` blends straight between points; the engine's spline differs
  between them.

## Evidence

- Retail form: `camera\warthog_d_camera` and `camera\biped_follow_camera`
  in the tag repository hold 13 points at -90, -60, -45, -30, -20, -10, 0,
  10, 20, 30, 45, 60, 90 degrees, `q = (0, sin(p/2), 0, -cos(p/2))`, the
  first point above and looking down (warthog `0.556, 0, 2.052`).
- `globals\default_unit_camera_track` holds 9 points whose pitch falls
  from 90 to -90 (w positive, Halo 1's track value for value,
  `h1-objects` `tests/vehicle_camera_disc.rs`); conjugating every
  orientation gives a rising track (`jma` test
  `the_default_track_falls_and_its_flip_rises_from_above_looking_down`).
- The track layout: `defs/trak.txt` (every coagulation `trak` is
  `0xc + n * 0x1c` bytes).

## Not verified

- No retail JMA was at hand: the per-version layout, the rotation
  convention (conjugated before 16394) and the units are from the format's
  public description, tested only on invented files.
- Nothing here has been seen in a window: the editor, the
  World handles, the inset and the right-click menus.
- The live preview on a running game, and whether the camera follows
  within the frame (`applies=frame` reads so).
- Assigning on a built map: the edit line's path through `unit` and
  `seats` was not built into a map and played.

## Related

[cinematics.md](cinematics.md) (the camera points on the same camera keys) ·
[rich-editors.md](rich-editors.md) ·
[rebuild-vehicles.md](../../games/h1/objects/rebuild-vehicles.md) (Halo 1
tracks converted) · [agent-api-live.md](agent-api/agent-api-live.md) (`tune.*`)
