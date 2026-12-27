# VR

Status: Built, in the desktop window, but for what [its list](#not-in-it-yet)
names. The headset and its link, what it shows, how a weapon is held in it, its
buttons and comfort, and every eye frame with the late ones and why.
Code: `crates/apps/studio/src/ui/screens/vr/` (`Vr`), `crates/apps/studio/src/app/vr_desk.rs`, `crates/apps/studio/src/play/vr_desk.rs`, `crates/apps/studio/src/api/vr_desk.rs`, `crates/apps/studio/src/ui/kit/pads.rs`, `crates/extensions/agent-proto-vr/src/frames.rs`, `crates/platform/vr-tuning/src/pacing.rs`, `crates/extensions/game-vr/src/stand_in.rs`.
Tests: `ui::screens::vr`, `app::vr_desk`, `api::vr_desk`, `ui::kit::pads`, `headless::frame_shots::the_vr_page_shots`, `agent_proto_vr::frames`, `vr_tuning::pacing`.
Switch: none.

```text
 [Picture|Hold|Frames] | start stream | the view's own tools      [Against ...]
+--------------+-------------------------------------------+------------------+
| Headset      | 71.8 pictures a second   panel 72 Hz ...   | Controls         |
|  Found       | . . . . . . . . . . . . . . . . . . . late |   /--\    /--\   |
|  Streaming   | |||||||||||#||||||||||||||||||||#||| refresh|   |oo|    |oo|   |
|  Paired      | Refreshes with no new picture: Encoder 2  |  Fire  [R trig]  |
| Link         |-------------------------------------------|  Jump  [A]      |
|  On the way  | Frame 110. Late by 2 refreshes. Encoder ...| Comfort          |
|  Head to ... | Game     [draw][ GPU ]                     | Picture          |
| Scene        | Encoder              [   encode   ]        | Hold             |
| Quest apps   | Network                            [way]   | Stream           |
|--------------| Headset                                [dec| Late pictures    |
| Motion       |-------------------------------------------|                  |
| Measurements | Part        Whose    Middle   Was   Change |                  |
+--------------+-------------------------------------------+------------------+
```

It is Game > Inspect > VR. The open document stays as it is: a VR test has a
scene of its own, on the one game session. Opening the page starts nothing and
turns nothing on.

| Size | Points |
|---|---|
| The pictures' strip | 112 high |
| A picked frame | Four tracks, one for each that has it |
| A controller | 150 high, its words beside it, at least 104 |

## Headset

**Headset** says how far it has come: found on USB, the stream on, a headset
taking it, and its head and hands coming in. **Look on USB** changes nothing on
the headset. **Stream over the network** waits for one on the same network.

**Link** has the panel's rate, the picture sent, the rate used of what the
pacing allows, and the middle and the 95th of 100 of the time on the way, in the
decoder and from the head to the panel. A value nobody reported is said to be
missing. The two clocks are matched by an exchange, so a time across the link is
out by half its round trip at most. The lines stand with no headset too, so one
that comes moves no button.

**Scene** is what a test opens: the content stage or a level of the disc.
**Quest apps** has what is installed and the next command
([Quest apps on USB](../vr-editor.md#quest-apps-on-usb)). **The game** has its
own rates and what it uses.

**Motion** picks what moves the head and the hands: the headset, a recording, or
nothing. It keeps the last minutes, replays a recording at a speed and says how
far the aim was off. **Test pose** sends a head and hands with no headset on.

## Picture

| E | Shows | From |
|---|---|---|
| Eye | The left eye | `vr.capture` |
| Both | Both eyes, side by side | `vr.capture` |
| Body | The player from outside. A drag walks round, scrolling comes closer | `render.view` |
| Wide | The wide shot taken last | `vr.capture` |

The **Picture** pane sets the body's camera and the wide shot, saves the eyes,
and says how many pictures a second Studio asks for. Asking costs the game a
little, and it stops when the page is away.

## Hold

The gun from the open level in the player's hands, still, with the points it is
held by. A weapon has a grip in `content/vr/grips`, and may have a scope in
`content/vr/sights`.

| Do | Does |
|---|---|
| Drag a point | Moves it across the picture. One drag is one step of Undo |
| Drag a point with Shift | Moves it along the barrel only |
| Drag beside it | Turns the gun |
| Scroll | Goes nearer |
| Arrows, Page Up, Page Down | Moves the picked point 0.5 cm: along the barrel, up and down, to the side. With Shift 0.1 cm |

The **Hold** pane has the same points as numbers, in centimetres from the gun's
root: ahead, to the left, up. A point shows what its file has while it differs.

| Part | When the game shows a change |
|---|---|
| Right hand | At once, in a solo game that Studio may edit |
| Left hand, stock, muzzle, the turn about the barrel, how soon it follows | When a level loads |
| The scope: its lens, zoom, and how near an eye opens and shuts it | From the next build. The renderer has the sights built in |
| Reach and steadying | At once |

**Two hands** gives the gun a left hand where the game's own left hand rests on
it. A gun with no scope file cannot get one here.

**Reach** is for the kind of weapon in the player's hands: one hand, two hands
or the shoulder. Each kind has two sets, **A** and **B**, one in force.
**Better**, **The same** and **Worse** write a line for whoever tunes them next
([VR bench](../game-view.md#vr-bench)).

## Controls

Both controllers, each button with what it does. Press a button and then
another, and the two actions change places. **Press it on the controller** waits
for the press itself. A changed button has a white edge.

The map is `content/vr/bindings.yaml`. The running game does not take a map
live, and the pane says so. Walking, turning and the menu are fixed: walking goes
where the head looks, turning is smooth, and holding Menu centres the screen.

**Comfort** has the game's own VR and Video settings as it lists them, comfort
first. The game keeps them, and a row says when its change shows.

## Frames

Each eye frame has a row in the game with a stamp for each thing done to it, in
milliseconds after the head's position arrived (`vr.stream.frames`). The page
reads them four times a second while the **Frames** view shows, while a
measurement runs and while a call asks, and at no other time.

The strip has the time from each picture to the next. A bar is a refresh long
when all is well, and red when a refresh went by with the old picture. Press one
for the frame's own time by who had it:

| Who | Parts |
|---|---|
| Game | Wait to draw, Draw both eyes, GPU, Read back, Hand over |
| Encoder | Wait for the encoder, Encode |
| Network | Send, On the way |
| Headset | Wait for the decoder, Decode, Wait for the panel |

A picture is late over one and a half refreshes, as a panel's own times jitter.
The reason is the first of these that holds (`agent_proto_vr::judged`):

1. A frame that would have filled the gap was let go: replaced, too old,
   refused, or passed over by the headset.
2. The gap opened in one part, which held the frame longer than it does as a
   rule.
3. The game began no frame.

A client that reports nothing is judged where its frames left the Mac, and the
page says so over the strip. The rate is taken for 72 Hz when the client did not
say, and the page says that too.

**Late pictures** lists them, the newest first, with how many refreshes each
missed and whose fault it was. **Measurements** has the live frames and those
kept, a file each (`studio/vr-frames` in the app's folder). Held against
another, every time has the other's beside it.

## Stream

**Pacing** is how the stream keeps to what the way and the decoder carry: how
many frames are on the way at once, when they count as late, how far and how
soon the rate steps down and up, its ends, and when a frame is too old to send.
A solo game takes a change at once. **Save** writes it to
`content/vr/tuning.vr.yaml`.

**Measure without a headset** runs the game's stand-in
(`vr.stream.measure`): it sends head positions at a panel's rate and takes the
stream, so the game draws and encodes as it does for a headset, and the frames
are kept when it ends.

| Measured | Pretended, with the numbers given |
|---|---|
| Drawing both eyes, the GPU, handing over, the encoder, the pacing's waits, the socket | The time on the way and what it carries, the decoder, the panel |

A change to the pacing is tried by a measurement before and one after with the
same numbers, one held against the other.

## Not in it yet

These numbers do not exist. The page leaves them out and never guesses one.

| Number | What stands in its way |
|---|---|
| A frame the renderer skipped, at its two eye frames under way | The renderer counts them and names none, so they show as "no frame was begun" |
| What the GPU did in an eye frame, pass by pass | Its passes are timed for the game's picture, not for the eyes |
| What the game's tick did in a late eye frame | An eye frame does not carry the number of the frame it was drawn in, so the [Profiler](profiler.md)'s frames cannot be put beside it |
| Refreshes with no picture between two that were both on time | Only the headset's own runtime knows |
| Frames between two reads the game let go | The status bar counts them. No picture is judged across them |

And these cannot be done from here:

| Action | What stands in its way |
|---|---|
| Move the left hand, the stock or the muzzle in the running game | Only the right hand's contact has a live call |
| Try a scope in the running game | The renderer has the sights built in |
| Try a button map in the running game | It reads a fixed table |
| Give a weapon its first scope | The renderer's list of sights is fixed |

## What the engine must give

Neither `crates/engine` nor `crates/apps/boot` is changed for this page. What it
needs of them:

| Where | Request |
|---|---|
| `native_render::eye_flight` | Beside `take_skipped`, each skipped eye frame: its pose's id, when, and why |
| `native_render`'s eye frame | The GPU's time for each of its passes, on the frame it belongs to |
| `native_render`'s eye frame | The number of the game's frame it was drawn in |
| `native_render::sight::spec_for` | A sight set while it runs and put back, checked and read as `vr_grip::sight::VrSightDoc`, and the sights read from the package and not built in |
| `native_render::hand_pose` | The left palm, the stock, the muzzle, the turn and the settling time set while it runs, as the right hand's contact is |

The live button map needs none of them: `input_hands::headset::BINDINGS` and the
`vr.*` methods in `crates/extensions/game-vr` are where it goes.

## States

| State | Shows |
|---|---|
| No game | What a test does, and **Start VR test**. Holds, buttons and pacing can still be edited |
| VR is off | "VR is off", with the way to turn it on |
| No level open | Hold says to open one that has the weapon. Its numbers work |
| Hands the level lacks | The gun by itself, and why |
| No eye frames | Where they come from |
| The game does not say | Its own words |
| A file changed on the disk | Save says so, and writes nothing over it |

## Keyboard

| Key | Does |
|---|---|
| 1, 2, 3 | Picture, Hold, Frames |
| S | Starts the VR test |
| V | The stream, on and off |
| L | Waits for a press on the controller for the picked action |
| M | Measures without a headset, and stops |
| F12 | A wide shot |
| E | The next picture |
| W | The next weapon |
| P | The next point |
| T | Two hands, one hand |
| G | Gives the weapon to the player |
| B | The other of the sets A and B |
| F | Fits the gun |
| H | Holds the frames, lets them go on |
| K | Keeps these frames |
| A | Against another measurement, or nothing |
| Comma, full stop | The late one before, the late one after |
| Left, Right, Home, End | Along the frames |
| Esc | Stops waiting, then lets the action, the frame and the measurement go |
| F2, Delete | Rename and delete, in **Measurements** |

Undo, Redo and Save are the window's own, and undo what was done on this page.

## Calls

`vr.status`, `vr.show`, `vr.watch`, `vr.frames`, `vr.frame`, `vr.measure`,
`vr.keep`, `vr.runs`, `vr.rename`, `vr.delete`, `vr.compare`, `vr.pacing`,
`vr.hold`, `vr.setting`, `vr.undo`, `vr.save`, `vr.discard`.

`vr.show` sets all the page can be set to. A pacing is tried like this:

```sh
h2 studio vr.measure '{"seconds":20,"link_ms":5,"decode_ms":10}'
h2 studio vr.pacing '{"set":{"window":3}}'
h2 studio vr.measure '{"seconds":20,"link_ms":5,"decode_ms":10}'
h2 studio vr.runs
h2 studio vr.compare '{"run":"2","against":"1"}'
```

The stream, the sets A and B, the body's camera, the recordings and the button
map keep the calls they have: `game.vr`, `vr.bench.*` and `vr.editor.*`
([agent-api-pairing.md](../agent-api/agent-api-pairing.md)).
