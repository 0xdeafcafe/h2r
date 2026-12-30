# VR

Status: Built, in the desktop window, but for what [its list](#not-in-it-yet)
names. The open level through a headset that is not there, how each weapon is
held, the buttons, comfort, and whether the stream to a headset is smooth.
Code: `crates/apps/studio/src/ui/screens/vr/` (`Vr`), `crates/apps/studio/src/app/vr_desk.rs` and `app/vr_desk/`, `crates/apps/studio/src/play/vr_desk.rs`, `crates/apps/studio/src/api/vr_desk.rs`, `crates/apps/studio/src/api/vr_look.rs`, `crates/apps/studio/src/ui/kit/pads.rs`, `crates/platform/vr-tuning/src/controls.rs`, `crates/extensions/game-vr/src/vr_fit.rs`, `crates/extensions/game-vr/src/stand_in.rs`, `crates/extensions/agent-proto-vr/src/frames.rs`.
Tests: `ui::screens::vr`, `app::vr_desk`, `api::vr_desk`, `api::vr_look`, `play::grip_tests`, `ui::kit::pads`, `headless::frame_shots::the_vr_page_shots`, `game_vr::vr_fit`, `agent_proto_vr::frames`, `vr_tuning::controls`.
Switch: none.

```text
                 [Look|Weapons|Controls|Speed] | start stream | view tools
+---------------+--------------------------------------+-------------------+
| Headset       |      left eye     |     right eye    | Comfort           |
|  Tracking     |                   |                  |  Start from       |
|  Link         |   .-- menu --.    |   .-- menu --.   |  Movement         |
|  Scene        |   '----------'    |   '----------'   |  Height           |
|  Quest apps   |     (L)   (R)==   |    (L)   (R)==   |                   |
+---------------+--------------------------------------+-------------------+
| Drag to look. Up and Down walk ...                         Not saved: .. |
+--------------------------------------------------------------------------+
```

It is Game > Inspect > VR. **Look**, **Weapons** and **Controls** work with no
game and no headset: Studio's own renderer has the level, and the files have
the rest. A game is started by **Start VR test**, and by nothing else here. The
open document stays as it is.

| View | Panes that come with it |
|---|---|
| Look | **Headset**, **Comfort** |
| Weapons | **Weapons** with headset status, **Grip**, **Hold** |
| Controls | **Headset**, **Controls** |
| Speed | **Measurements** with headset status, **Comfort**, **Late pictures** |

**Menu and HUD**, **Motion**, **Picture** and **Stream** stand behind them as
tabs. The view switch comes first on the toolbar, then starting or stopping the game
and streaming, in the same place in every view. The view's own tools follow.
The toolbar's arrow opens controls that do not fit. In Weapons,
**Give to player**, **Fit in headset** and the framing tool stay at the right.
In Speed, **More** holds measurement editing and comparison with saved settings.

## Look

The open level at a player's height, drawn through two lenses of the size the
tuning's `bench` has (`level.eyes`, [level-view.md](../level-view.md)). The
width of an eye's view there is a guess and not a headset's own number.
With no level open, **Choose a level** opens Home.

| Do | Does |
|---|---|
| Drag | Turns the head. The body follows it past the angle the game has |
| Up, Down, Left, Right | Walks and turns, as the left and right sticks do |
| Shift with Left, Right | Steps aside |
| A controller | Its sticks, as in the game |
| Drag a hand | Moves it across the picture. Scroll reaches out with it, Shift turns it |
| Drag the menu | Lifts and lowers its panel. Its lower right corner sets the width, scrolling the distance |
| Drag the HUD's corner | Sets how wide it hangs. Scrolling sets how far |

The right hand holds the weapon in front, the magnum until one is picked. Bring the left one to it and the gun
turns by both, as far as the reach allows. Walls and floors of the level stop a
walk; its objects do not.

**In play**, **Menu** and **Cutscene** choose what the game would have on the
headset. The menu stands where it was opened, a cutscene in front, and the HUD
goes with the head.

With a game on the stream, **E** goes on to its own pictures: the left eye, both
eyes, the player from outside, and the wide shot taken last. They cost the game
a little, and stop when the page is away.

### Comfort

Every row changes the picture at once and is a step of Undo.

| Part | Sets |
|---|---|
| Start from | As shipped, Gentle, Seated or Quick: several rows as one step |
| Turning | The speed, and how far the stick goes first. The stick turns for as long as it is held, and there is no turn by steps |
| Walking | Follows the head. The arms start at the shoulders |
| Height | How far the eyes are raised, and how far a head may go up and down |
| Menu, HUD | Distance, width and drop of the panel, distance and width of the HUD |
| Lens of the stand-in | What each eye takes in, and how far apart they are |

As shipped, walking goes where the head looks. A seated player needs no mode of
their own: Menu held down makes the head's place the standing one, which **Sit** and then **Centre** show.

**Follow and cutscenes** groups the menu's follow angle, delay and cutscene
screen size and distance. **Menu and HUD → Menu → Pointing** groups the trigger's press and
release thresholds. Release stays below press. **Size** (Z) opens
**Controls → Headset** to edit the package's cursor size. Smoothing,
direct tracking speed, hold during a squeeze, the stick threshold and
the hand movement that resumes pointing stay in the tuning file.

The rows are `content/vr/tuning.vr.yaml`. A solo game takes each one while it
runs (`vr.tuning.set`), and Save writes the file. Beneath them are the running
game's own VR and Video settings, which the game keeps. In Speed they open
under **Game settings**.

## Weapons

Opening a VR pose item from a package shows its own stage and Hand, Support,
Barrel and Arms panes. Its toolbar has Undo, Redo, Save, Draft, Game, Diff and
Preview contact. The pose saves to a package. Game and Diff need a paired game
and use the capture of the weapon named in the pose.


The left eye of the paired game sits beside a stand-in. The eye shows
what the player holds. Selecting a weapon changes the stand-in and Grip.
**Give it to the player** is a separate action. Without a stream, the desk
and grip editor stay available. The status shows the connection and the
pose reported by the game. A test pose counts too. Eye reads requested by this document stop when
it leaves the screen. A stream requested independently through the API
keeps its own lifetime.

Search the grouped list by weapon name. The Grip pane carries the selected
weapon's name and marks unsaved grip or sight edits. It draws the first-person
model from the open level, with its own camera. A weapon has a grip in
`content/vr/grips`, and may have a scope in `content/vr/sights`. Away from a
checkout the page edits a copy of `content/vr` in the data folder's `vr`, which
the game reads over its own.

| Seen from | Is |
|---|---|
| Outside | Side and Top shade the skinned mesh to scale on a centimetre grid. Orbit uses a textured view |
| Eye | From the headset's left eye, with the hands as they are held |
| Original | The headset's eye beside the game's own first person, at its own field of view |

| Do | Does |
|---|---|
| Drag a point | Moves it across the picture. With Shift, along the barrel |
| Drag the ring | Turns the gun about its barrel |
| Arrows, Page Up, Page Down | Moves the picked point 0.5 cm, with Shift 0.1 cm |
| Reload, Melee, Throw | Plays the game's own movement of hands and gun |
| One hand, Two hands, Shoulder | Changes the way it is held |
| Copy to like weapons | Lists the weapons held the same way. **All** or the one picked gets the right hand, the turn and the settling. The ends of each gun stay its own |

**Weapons** lists those of the open level with no hold yet. One press gives a
weapon a grip file of its own, begun from the one in front.

| Part | When the running game shows a change |
|---|---|
| Right hand | The label appears after the solo game accepts this contact for the equipped weapon |
| Left hand, stock, muzzle, the turn, the settling | When a level loads |
| The scope | From the next build. The renderer has the sights built in |
| Reach and steadying | At once |

**Seat** in Hold and the stand-in use the same head height. Centre returns
it to standing. Hold also has the menu, HUD and lens dials from Look.

### Fitting with the headset on

**Fit in headset** gives the job to the player's left hand (`vr.fit`):

| Button | Does |
|---|---|
| Left trigger, held | The gun follows the left hand, and the right one stays where it is |
| X | The left hand's place on the gun is where that hand is |
| Y | Takes the last step back |

Each is a step here, with the page hidden too, and Y undoes a setting changed in
the game's menu as well. The three buttons do nothing else meanwhile. It ends
with the game, and three seconds after Studio goes away. The left hand's new
place is felt after a level load.

The turn about the barrel is not fitted this way. For a gun at the shoulder the
stock stays on the shoulder as it was when the level loaded.

## Controls

Both controllers with what each button does. Drag an action onto a button and
the two change places. With Option it is put beside what is there, and the
button shows both with a warning. **Press it on the controller** waits for the
press itself.

**On foot**, **In a vehicle** and **Two weapons** each have their own set, begun
from the one on foot. The game knows no more places than these: a set for one
vehicle or one weapon cannot be made.

The buttons are `controls` of `content/vr/tuning.vr.yaml`, so a solo game takes
them at once and they are saved with the package. The sticks and Menu are the
headset app's and stay.

## Speed

One line says whether it is smooth and, if it is not, whose fault it is and what
to change (`Told::verdict`). It takes twenty pictures to say. It calls a stream
smooth when at most one refresh in a hundred showed an old picture. That line is
ick's own: nobody measured it, and no maker of a headset gives it.

Beneath it, the chart labels the game's frame numbers and marks the refresh
and late thresholds with dashed lines. A bar has the time from each picture to
the next, red when a refresh went by with the old one. Press a bar for the
frame's own time by who had it:

| Who | Parts |
|---|---|
| Game | Wait to draw, Draw both eyes, GPU, Read back, Hand over |
| Encoder | Wait for the encoder, Encode |
| Network | Send, On the way |
| Headset | Wait for the decoder, Decode, Wait for the panel |

The game stamps each frame as things are done to it (`vr.stream.frames`). They
are read four times a second while this view shows, a measurement runs or a call
asks. A picture is late over one and a half refreshes, and the reason is the
first of these that holds (`agent_proto_vr::judged`):

1. A frame that would have filled the gap was let go: replaced, too old,
   refused, or passed over by the headset.
2. The gap opened in one part, which held the frame longer than it does as a
   rule.
3. The game began no frame.

A client that reports nothing is judged where its frames left the Mac, and the
page says so. So it does when 72 Hz is only taken for the panel's rate.

### Measuring

When there are no live frames, **Open latest measurement** opens the most
recent saved run. **Measure without a headset** shows head motion and length.
**Simulation settings** has the display, network, decoder and turn settings.

**Measure** runs the game's stand-in for a headset (`vr.stream.measure`). The
drawing, the encoder and the socket are real. The way, the decoder and the panel
are pretended, with the numbers given.

**Head moves as** picks a recording in place of a head that turns by itself, so
two measurements see the same thing. **Compare with what is saved** makes both:
first with the pacing and the tuning as they are saved, then as they are set,
one held against the other. Measurements are kept as files (`studio/vr-frames`
in the app's folder).

Pick a late picture in the foot of Speed to see where its time went.
**Against** picks a saved measurement to see the usual time in each stage
beside it. **Compare saved** toggles the newest other measurement.
Right-click a measurement to use it for comparison, rename it or delete it.

**Comfort** holds the stick speed and dead zone, seat, **Stream** and **Pacing**.
Movement follows the head, turning is smooth and arms start at the shoulders.
**Stream** holds edge detail and the highest rate. The stream can change
edge detail while preserving the centre. Studio shows
the inset density at the game's resolution, or at the package reference scale
before the game answers. A warped view has no separate inset. Studio leaves
the game's overall VR resolution alone, including when applying a preset.

## Headset

**Headset** begins with the headset itself: its picture, its name, its model and
whether it is here, from [Devices](devices.md) (`Hub::headset`), and a button to
its page there. The picture is a photograph where there is one of that model, and
the maker's mark where there is not or where none is found.

Then it says how far it has come: found on USB, the stream on, a headset
taking it, and its head and hands coming in. **Look on USB** changes nothing on
the headset. **Scene** is what a test opens. **Quest apps** has what is
installed ([Quest apps on USB](../vr-editor.md#quest-apps-on-usb)). **Motion**
keeps the last minutes and replays a recording. Weapons and Speed keep
tracking and link readings above their lists. **Use network** starts a
network stream. **Stop stream** ends an active stream.

## Not in it yet

| Missing | What stands in its way |
|---|---|
| A vignette, darker edges while moving | The renderer has no such pass, so there is no row for it |
| A left-handed player's gun | Only the pointer in a menu can be the left hand's |
| A set of buttons for one vehicle or one weapon | The game tells on foot, a vehicle and two weapons apart |
| Parts of the HUD that stay behind the head | The whole HUD goes with it |
| Moving the left hand, stock, muzzle or turn in the running game | Only the right hand's contact has a live call |
| A scope tried in the running game, or a weapon's first scope | The renderer has the sights built in |
| Hands that let go of the gun in Look | They stay on it as the original holds it, wherever the stand-in's own hands are |
| Frames skipped in the renderer, its passes for the eyes, the tick beside an eye frame | The renderer does not say them |

The browser has no such page: what draws the level for it and the files it
writes are the desktop's. On Windows it is the same page, and has not been tried
there.

In Look the gun and the hands on it are the first person's models, posed as the
original holds them. **K** takes the hands away and leaves the gun.

## What the engine must give

Neither `crates/engine` nor `crates/apps/boot` is changed for this page. What it
needs of them:

| Where | Request |
|---|---|
| `native_render::immersive` | `set_vignette(strength: f32, inner_deg: f32)`: the edges of both eyes darkened by that much from that angle out |
| `native_render::hand_pose` | `set_grip` to take a whole `Grip`: the left palm, the stock, the muzzle, the turn and the settling |
| `native_render::sight::spec_for` | A sight set while it runs and put back, read as `vr_grip::sight::VrSightDoc` |
| `native_render`'s HUD draw | Which parts go with the head and which follow it slowly |
| `native_render::eye_flight` | Beside `take_skipped`, each skipped eye frame: its pose's id, when, and why |
| `native_render`'s eye frame | The GPU's time for each of its passes, and the number of the game's frame it was drawn in |

## States

| State | Shows |
|---|---|
| No level open | Look says to open one. Weapons, Controls and every row still work |
| The renderer has no picture yet, or failed | The words, with the hands and panels still there to drag |
| No game | Speed shows the measurements that were kept. What needs a game says so where it is pressed |
| Hands the level lacks | The gun by itself, and why |
| The game refuses a change | Its own words, over the view |
| A file changed on the disk | Save says so, and writes nothing over it |

## Keyboard

| Key | Where | Does |
|---|---|---|
| 1, 2, 3, 4 | Everywhere | Look, Weapons, Controls, Speed |
| S, V, M, F12 | Everywhere | Start the test, the stream, measure, a wide shot |
| L | Everywhere | Waits for a press on the controller for the picked action |
| Esc | Everywhere | Stops waiting, then lets go of what is picked |
| E | Look | The next picture |
| N, O, H | Look | Nothing, menu, cutscene; both eyes; the HUD |
| J, C, R, U | Look | Sit, centre, hands back, stand where the World looks |
| W, P, T | Weapons | The next weapon, point, way it is held |
| O, R | Weapons | The next place to look from, the next movement |
| C, G, H | Weapons | Copy to all like weapons, give it to the player, fit in the headset |
| K, J, N | Weapons | Show hands, sit or stand, change what the stand-in sees |
| Y, X | Grip | Cycle Side, Top and Orbit, switch between moving and rotating |
| I, Q | Weapons | Show the HUD, reset the hands |
| U, C | Stand-in | Stand at the World camera, centre |
| D | All | Open the headset in Devices |
| B, F | Weapons | The other set of the reach, fit the gun in the view |
| X | Controls | On foot, in a vehicle, two weapons |
| T | Speed | Compare with what is saved |
| H, K, A | Speed | Hold the frames, keep them, against another |
| Y | Speed | Undo the last keep, rename or delete |
| F2, Delete | Speed | Rename or delete the selected measurement |
| Comma, full stop | Speed | The late one before, the late one after |
| Left, Right, Home, End | Speed | Along the frames |

Undo, Redo and Save are the window's own, and undo what was done on this page.

## Calls

| Call | Has |
|---|---|
| `vr.status`, `vr.show` | What is shown, and setting it |
| `vr.look` | The headset that is not there: its place, head and hands |
| `vr.comfort`, `vr.controls` | The rows and the starting sets; the buttons and the clashes |
| `vr.hold` | A weapon's hold, its copies, a new one, and fitting in the headset |
| `vr.trial`, `vr.measure`, `vr.pacing` | The two measurements, one, and the pacing |
| `vr.watch`, `vr.frames`, `vr.frame` | The live frames |
| `vr.keep`, `vr.runs`, `vr.rename`, `vr.delete`, `vr.compare` | The measurements kept |
| `vr.setting`, `vr.undo`, `vr.save`, `vr.discard` | The game's settings, the steps and the files |

```sh
h2 studio vr.look '{"stand":"world","shows":"menu"}'
h2 studio vr.comfort '{"start":"seated"}'
h2 studio vr.controls '{"place":"vehicle","set":{"jump":"x"}}'
h2 studio vr.trial
```

The stream, the sets A and B, the body's camera and the recordings keep the
calls they have: `game.vr`, `vr.bench.*` and `vr.editor.*`
([agent-api-pairing.md](../agent-api/agent-api-pairing.md)).
