# Studio proof walks

Status: Built. Geometry has a walk on Coagulation, and World placement, landscape, motion, gameplay and the workspace have theirs. Workspace walks use the retail catalogue, with Lockout where a level needs to open. Game checks run separately.
Code: `crates/apps/studio/src/headless/walks/mod.rs` (`walk`, `Run::open`, `Walk::step`). Tests: `crates/apps/studio/src/headless/walks/geometry.rs` (`coagulation_base_wall`) and the files beside it.
Switch: `H2_DISC` (defaults to `disc/halo2.iso`) and `H2_BIN` (optional), listed in [switches.md](../../runtime/switches.md).

A walk does one editor's main job on the player's disc, from opening a level to
opening the saved change again. Every edit goes through a control a person can
use. Each step checks the editor's state and what it draws.

## How it works

`Run::open` starts native ick headless at 1440 × 900 with a fresh data folder
and opens the disc in the level picker. `Walk::level` searches for a level.
`world.rs` waits for the level, the edits and the camera in the rendered frame
to agree. The renderer's settled `present` must be at least the first frame
from that camera and no later than the displayed frame. The frame must show
the latest edited copy. A wait has a 60 second limit, and the World's
picture 180 seconds: a campaign level's first one reads and uploads all of it.

After each press, key, wait and step a walk draws until nothing the page
asked for is still read on a thread (`Walk::read_out`), so a picture or the
next press never meets a page that says it reads. `app/being_read.rs` counts
those reads: the `Kept` slots, the art screens' reads, the reads beside a
level, the journals and commits of History and the models of Library pieces.
Reads that go on for 180 seconds are a fault of the step. A step about
something being read sets `Walk::mid_read`. While the Sky page's day runs its
pictures are read without end and are not waited for. The small pictures of
the tag lists are not counted either.

The `assets-material-graph` walk in `walks/assets/materials.rs` opens a
Beaver Creek material, edits its graph, checks the catalogue and loose
wires, singles out a preview part, follows the history and reopens the
saved copy. The source tag stays clean. `assets-shader-surface` checks
the pulse rate and surface settings from the same inspector.
`assets-material-repair` opens a saved graph with a missing picture
and tests the picker, nearest match and removal of the broken overlay.
It follows a full white warning back to the surface without changing it.
`assets-weapon-wrap` checks the pick keys, whole-piece double click
and Bumps on the sniper rifle. Picking leaves its UVs alone.
`assets-model-shape` in `walks/assets/shape.rs` picks faces, edges and
points of the grenade by hand, moves, turns and sizes one face by its arms
and by key, does each operation from its key and takes it back with one
Undo, reads why a cut is refused, and makes the plainer copies.

`walks/geometry/ops.rs` keeps Inset, a tapered pull, Cut, Slice, Copy half,
Mirror, Divide and Delete on the pulled wall, and takes each back with one
Undo.

On Coagulation, Tab takes Geometry. The walk checks the bar, all twelve tiles,
the facts chip and the status bar. `geometry/wall.rs` finds a broad vertical
face by a flag stand that can be seen from two angles. The walk checks that
the Face switch took, traces the actual mouse pixel and clicks it. It tries
Pull out on the rail, puts it back, presses E, moves the pointer, types 0.35
and keeps the pull.
It checks both views, Undo, Redo, collision and a different material. Bridge
on one face must explain why it refuses. Save must stay blocked until the
person chooses **Allow unverified geometry writes** under desktop Tools or browser Tools > Settings > General.

Dropping the first `Walk` closes the app. A second one opens the same disc
and data folder. The 3 key selects Face. A ray checks the new surface and material even if the face
numbers change. Both camera angles have picture checks.

The placement walks in `headless/walks/placement.rs` use the World context
menu and Shift+A to place scenery, weapons, vehicles, player starts and CTF
markers on Coagulation. The flag walk also types a return goal in Properties.
`turn_a_library_piece` picks scenery in the Library, types the slope, depth
and size, drags to turn a piece and Shift clicks to keep the second one's
height. It checks the original scenery entries through Undo, Redo and a
fresh launch.
Separate walks drag a trigger volume, place a squad and a firing position on
Delta Approach, and save and reopen a Forge variant. `placement/path.rs` draws a path,
changes its spaces, its pieces and one point, places it, and takes it away again.
`placement/camera.rs` looks through a level camera, frames the level's picture,
then moves and turns the camera from its fields and from the view. The squad walk
also types a facing for the second member and checks that the first
member stays unchanged. Each walk checks the
edited entries, picture, Undo and Redo, and the saved package after a fresh
launch. Its `game/check.json` describes the in-game check.
`resize_and_link_trigger` moves the near face by 0.75 units with the opposite
face fixed and ticks **Kills on entry**. It checks each edit through Undo
and Redo, then checks the saved box and the kill trigger on reopening.

The `set_flock_population` walk chooses a creature from the disc, draws
its area on Coagulation, picks its entry in Level, pauses and restarts the
preview, and changes the maximum population. It checks the box and flock
together through Undo and Redo and compares the reopened flock document.

The `shape_a_building` walk uses a Ground starter. It turns a carried
building, switches the three floor views and requests variations from
a typed seed. It compares the recipe through a handle edit, Undo, Redo
and reopening the saved building file.

The `set_event_delay` walk starts an event script in World on Coagulation,
adds a named event and edits **After**. It compares all event fields before
and after Undo and Redo, then opens the saved script from Game types and
checks the text and parsed events.

`open_sky_pieces` cancels once, opens Coagulation's sky and leaves out
one piece and its light. It sets the haze of a single imported piece
and checks the resulting layers and their order
through Undo, Redo and a fresh launch.

`key_the_sun_in_skybox` switches from Clouds to Sun, presses the evening
light sample, looks at the sun and keys it a quarter of an hour later.
It compares the whole document after Undo, Redo and reopening the level.

The motion walks each have their own test and data root:

| Walk | Input | Checks |
|---|---|---|
| Animation | Coagulation's Warthog graph | Key the front left wheel's suspension with a field drag and a typed turn. Save the clip and its action, then pick the saved clip on reopening the graph |
| Animation overlays | Coagulation's Warthog graph | Filter Also plays and check that the graph and selected clip stay the same |
| Animation transitions | A character graph on Delta Approach | Drag between states, choose the clip, then undo, redo, save and reopen the connection |
| Pose | Lockout's Master Chief | Turn the forearm, apply the reopened shelf preset, then save an animation of it for the game |
| Lip sync | A Miranda line on Delta Approach | Key the opening with the slider and its keyboard control, then reopen the same take |
| Lip sync face | The same Miranda line | Key the brows and blinks, check the portrait, undo and redo, then reopen both tracks with the original mouth curve |
| Lip sync between keys | The same Miranda line | Select Smooth, check the baked aperture, then undo, redo and reopen the curve |
| Cinematic | Delta Control | Follow a disc scene to BSP 3 and author two title cues. Reopen the package cinematic and scrub to its second title |
| Theater | A ten minute stand-in for a Lockout recording, which the walk writes (`app::films::tests::write_film`) | Mark and save two ranges using the transport and keys, then reopen Theater's saved list |

Animation, Pose and Lips draw their own pictures. They load their level
without starting the World renderer. Theater opens the film without
starting playback and checks the timeline. Its game handoff holds a local
copy of the recording and Theater's clip list.

The asset walks in `headless/walks/assets.rs` open Beaver Creek for the
map's tags and use the disc's Arial 13 font for the glyph editor. They open
the tag or tool with the command pane, then use the controls of the editor
under test. Field and asset readers verify the edits, and each save walk
opens a fresh Studio on the same data folder. For Fonts, `font.read` opens
the saved file in the second Studio because the native file chooser has no
headless window.

The walks that go with one drawing each sit in `headless/walks/assets/`, a file
to an area. `pictures.rs` has a level's textures moved together and kept, the
tools over a picture's layers, and a new picture with the format and the smaller
copies it was asked for. `effects.rs` has the effect page, an effect with nothing in it, the
colour picker and Change many.

`film_and_text.rs` has a cinematic of two shots with one change put back from
Changes, a string given words and an icon, and a font given an advance and a
kerning pair. `sounds.rs` has a sound, an empty one, its loops and a voice.

## Interfaces

### Write a walk

Add a module under `headless/walks/` and register it in `mod.rs`. Start an
ignored test like this, with the steps defined in the new module.

```rust
#[test]
#[ignore = "needs a disc and level-view"]
fn my_job() -> anyhow::Result<()> {
    walk("my-job", |run| {
        let mut w = run.open()?;
        w.level("coagulation");
        w.step("edit", edit);
        w.step("save", save);
        drop(w);
        let mut w = run.open()?;
        w.level("coagulation");
        w.step("reopened", verify);
        Ok(())
    })
}
```

- Send `script::Step` with `input`, or use `click`, `key` and `shortcut`.
  Use `reveal` before clicking a control down a pane. Use `look` and `project`
  for a place in World. Read the app to choose targets and check results.
- Use `until` for background work, `words` for fitted captions and `check`
  for independent faults. Return an error from a step if it cannot continue.
  Keep later steps separate so they still run.
- Keep `w.last.clone()` at a reference step. After the action, call `compare`
  in the next step with the same view, the rectangle of the edit and whether
  it should change. Use `hand_over` with the saved package ID and game checks.

### Run a walk

Use a native Unix build with a graphics adapter. Put the matching `level-view`
beside the test executable or beside the `h2` named by `H2_BIN`. From the
repository root, with `H2_DISC` set if the ISO is elsewhere, run

```sh
scripts/agent-build cargo xtask test --lib --disc --no-ledger -p studio -E 'test(=headless::walks::geometry::coagulation_base_wall)'
```

The gameplay walks live under `headless/walks/gameplay/`. Select them with
`-E 'test(headless::walks::gameplay)'`. The three HUD walks and the Sandbox
mixer need an extracted tag store with Lockout and the imported Halo and
Halo 3 sandbox sources. Set `H2_TAGS` to that store. Each walk keeps its
personal HUD design beside an isolated view of the store.

The three HUD walks switch to Before and back to Now after editing a piece and
check the piece's drawn position and its draft offset.

Each walk also clicks Follow and feeds a test player sample to the paired
readout. It checks that shield and health follow the sample and that
the hand-set values return when Follow is turned off.

With a test game socket, each walk clicks Hold in game and Release and
checks the renderer inputs sent on the connection. Game and Difference
share one test capture, and Now returns to the local drawing.

The Halo walk clicks each of the four health samples. The Halo 3 walk
checks the three shield levels and starts Recharge.

Playlists uses the offline Live fixture for admin access. The walk opens
and saves through the editor, then reopens the file from the command pane's
`doc.open` form in a fresh Studio.

The headset cursor walk opens Headset, switches Both eyes, and changes
the cursor style and aiming hand. It checks that Both eyes is a preview
choice, then checks the other two through Undo, Redo, Save and reopen.

Select the motion walks with `-E 'test(headless::walks::motion::)'`.
Each walk writes its own evidence directory. Native ImGui
contexts share a lock within one test process.

The My face walk needs no disc: `walk_made_up` in `mod.rs` starts a walk over
an invented level, and its face is made from numbers. Select it with
`-E 'test(headless::walks::face::)'`.

Use the assets module filter for the Tag form, Picture, Shader, Model,
Wrap, Sound, Effects, Damage and Fonts walks. These use the asset previews.

```sh
scripts/agent-build cargo xtask test --lib --disc --no-ledger -p studio -E 'test(headless::walks::assets::)'
```

The sound editing walk generates tones in its temporary project and uses
the editor to cut, fade, drag an EQ point, choose the best parts of two
takes, declare a door sound, save, undo and reopen. It needs no disc or
microphone.

```sh
scripts/agent-build cargo xtask test --lib --no-ledger -p studio -E 'test(headless::walks::sound::)'
```

## Rules and limits

`picture.rs` measures labels and checks layout, overlaps, overlay text and
duplicate IDs on the frame it saves. In the chosen field a pixel differs
when any RGB channel changes by more than 12. Both regions need 100 pixels.
A change needs at least 32 pixels and 1% inside. At most 1% may change outside,
or inside when checking persistence. The field excludes the editor chrome.

## Evidence

Under `$TMPDIR/studio-walks/`, `walks.txt` appends one verdict per step.
A failure prints the whole run at the end. `geometry/NN-step.png` is the frame
for that verdict. A repeat moves the earlier directory under `previous-*/`.
Keep these pictures and all package files outside the repository.

The workspace walks write to `workspace-*/`. The Package walk keeps its
package and `game/check.json`. Export writes a Lockout file for each target,
with the Xbox checklist beside its file. The walk checks the dialog and
uses `map.export` for the file write. The system destination picker needs an
interactive window.

## Not verified

A walk alone cannot show what the game draws or stops a player walking through.
Use `geometry/game/` as the offline game's data folder with the same disc.
It holds `packages/scratch/` and `check.json` with the viewpoint, expected
result and ordered `h2 agent` calls. Load the patched map by ID. Check that
gameplay is on the basename returned by `maps.load` before capturing the
wall, picking its material and tracing collision. Reset the camera afterwards.

Each gameplay walk writes a `game/check.json` with its launch instructions
and runtime checks. The HUD walks supply the local design file. The other
gameplay walks supply the saved package. Use the same disc. Check physical
controller input, final HUDs and prompts, menu destinations, the rules
script in a match, campaign launches and the playlist on an isolated Live
service in their respective runtime.

## Related

[Geometry](bsp-editing.md), [BSP surgery](bsp-surgery.md),
[UI checks](ui-quality-gate.md), [game agent](../../extensions/agent/agent-api-checks.md).

## Landscape

`headless/walks/landscape.rs` opens the disc and makes a Ground starter in
a temporary data folder. Its tests use the landscape tools' controls, and `landscape/shape.rs`
takes each tool of Ground in turn, new ground, weather and the water level.
`landscape/lights.rs` puts down a point light and a spot, names one and changes its numbers.
`landscape/rows.rs` changes each row of the Water pane and each limit of a paint layer.
The local mist walk edits the edge, falloff, movement and lighting of one
box, then paints, fills and clears it. It compares the whole fog document at
each step of Undo and Redo and after reopening. The sky walk switches the
clock on and off before setting the hour with the pointer and arrow keys.
They check the ground recipe, placed things, water, sky, fog and lightmaps
after reopening the level package. The ground, water, rocks and sky walks
build the edited level through Studio before copying it into their game
folder. The lighting walk copies the Area 1 bundle as well. Fog, cloud
cover, time of day and baked lighting can affect the whole field of view,
so their picture checks use the whole view.

The light bake needs the matching `h2` executable. To select the landscape
walks with the disc options above, use
`-E 'test(headless::walks::landscape::)'`.

## Motion capture

`headless/walks/mocap.rs` draws a figure that stands, waves and stands again,
writes it as a QuickTime movie in the walk's folder, and gives that to the
page. No person and nothing of the disc is in the movie. Both walks need a
Mac whose Vision finds a body in the drawing, and say so when it does not.

| Walk | Needs | What it checks |
|---|---|---|
| `a_video_is_a_take_that_is_trimmed_undone_and_there_again` | no disc (`walk_bare`) | the take, Trim to the action, Undo and Redo, and the same after opening the capture again |
| `a_video_becomes_a_clip_of_his` | the disc | also the blend and its Undo, Save, Put the old one back, Save again, and the package after reopening |

## Drawn controls

`headless/walks/drawn/` presses the drawn controls no page's own walk
presses, a file for each group of drawings: `menus`, `start`, `package`,
`panes`, `devices`, `toolbar`, `boxes` and `window`. They need the disc and
start no game. Select them with `-E 'test(headless::walks::drawn::)'`.
`Run::open_on` starts one in an app that is made ready first, with no disc
opened: `boxes` puts packages of test data in it.

| Walk | Presses |
|---|---|
| `drawn-game-menu` | Game: Take a picture with no game, Bots, Play on with no device and its Link a device, Play set-up |
| `drawn-home-first` | Home with no disc: a file that is none, the disc, Stop while it is read |
| `drawn-level-bar` | The level's bar: Snap, and the lists of Grid, Angle, Axes, Perspective, Show and Retail |
| `drawn-saves-to` | Saves to: its list, a new package, back to Unsorted |
| `drawn-option-letters` | The keys shown while Option is held, and Option+F |
| `drawn-narrow-tabs` | A narrow tab by each end of its name, and its pin |
| `drawn-foot-edge` | Output: its edge, its pin, and its menu to fill the window and put it away |
| `drawn-assistant-place` | Chat at the foot, and the assistant docked at the left |
| `drawn-command-empty` | The command pane with no words, on Home and on a level |
| `drawn-move-boxes` | Move to a package, Move to a new one, a name that is taken |
| `drawn-close-unsaved` | Closing a level with a change: Cancel, Don't save |
| `drawn-package-share` | A package with things in it, Sharing while signed out, then sharing with a stand-in for Live |
| `drawn-object-menu` | The menu on an object: Swap for with undo and redo, Copy, Open its tag |
