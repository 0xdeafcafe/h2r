# Motion capture: act it out, and a character does it

Status: Built, natively only. What it does not do is in [Limits](#limits).
Code: `crates/apps/studio/src/ui/screens/mocap/` (the page), `crates/apps/studio/src/app/mocap.rs` and `app/mocap/` (what it shows and does), `crates/apps/studio/src/api/mocap.rs` (`mocap.view`, `mocap.do`), `crates/apps/studio/src/ui/kit/two_up.rs` (the two pictures), `crates/tools/mocap-desk` (when a take starts and ends, Undo, the fit over the person). The body is found by `body-camera` and put on the bones by `mocap`. Tests: `app/mocap/tests.rs`, `cargo xtask test -p mocap-desk`, in the files, and two walks in `headless/walks/mocap.rs`.
Switch: none.

**Animate > New motion capture**, or **Act it out** over a character on the
Rig screen, opens the page. A person moves in front of the Mac's camera, or
in a video, and the character moves with them. The take becomes a clip of his.

```mermaid
flowchart LR
  C[camera] --> S["body_camera::Session<br/>Frame and Picture"]
  F[MP4 or MOV] --> S
  S --> R["mocap_desk::Recorder<br/>count, stop, throw away"]
  R --> T[Take]
  T -->|"Clean, one a take"| M["mocap::solve"]
  M --> A["anim_edit::to_clip"]
  A -->|Save| P[the package that is saved to]
  S -->|live| L["mocap::Live"] --> V[the character on the page]
```

## The four parts

| Part | Left | Middle | Right | Foot |
|---|---|---|---|---|
| **Set up** | cameras, a video, what is kept | the camera's picture | the character copying, what the camera sees of you, the recording's name and your height | **Who you become** |
| **Record** | takes, **This take**, **Keep the pictures** | both pictures | | **Recording**: Stop, the time, how much each part moves |
| **Clean up** | takes with the one picked in blue, **Camera guessed** with how many, **Add to this take** | both pictures, **Show** | **This take**: Smooth, the foot picked, Trim and loop, Hands, Limits | **Timeline**: a curve for each part of the body, the feet |
| **Put it in the game** | his clips, in folders under his name | the character, **Yours** or **The game's**, **Holding** | Replace a clip or Add a new one, Blend, the weapon, Check. Save, Try it in the game and Put the old one back stay at the foot | **How it joins up** |

The character is the Pose page's (`App::pose_character`): both pages show the
same one.

## How the two pictures stand

| Key | View | |
|---|---|---|
| 1 | Side by side | the line between them drags |
| 2 | Overlaid | he stands where the person is in the picture, as large. A slider goes from one to the other |
| 3 | You big | he is small in a corner |
| 4 | Character big | the person is small in a corner |

The small picture drags to another corner, its inner corner makes it larger,
and a click swaps it with the large one. `kit::two_up::TwoUp` does all of it,
for any page with two pictures of one thing.

Overlaid, he is drawn from the front on a clear picture. `mocap_desk::Fit`
moves and scales that picture so that his joints lie nearest to the person's.
He is never tilted or stretched to fit.

Bones over the person are where the camera saw them. A joint it was unsure of,
or did not see, is a gold ring with dashed bones on both pictures, at the
place the clip has it. A take keeps the width and height of its picture, so its bones
stand in the same shape when there is no picture.

## Recording

| | A camera | A video |
|---|---|---|
| Starts | a press, then a count of five | at once |
| Ends | Space, Stop, a second with nobody in view, or 30 s | with the video, or after five minutes |
| Thrown away by | Escape | Escape |

Every recording that has a frame of somebody is a take. **Take it off the
list** is one step of Undo, as every change of Clean up is.

## The camera and what is kept

- The camera is turned on by a press on the page and by nothing else. A call
  to `mocap.do` that would turn it on is `REFUSED`.
- It is let go when another page comes in front, in Clean up and in Put it in
  the game.
- Pictures stay in memory, for as long as ick is open. **Keep the pictures**
  under Record writes them beside the takes, on this Mac. It is off until a
  person ticks it, and turned off it takes the files away. A call that would
  turn it on is `REFUSED`. They are never sent anywhere.
- `studio/mocap/<name>/` in the data root has `capture.json` (what was
  decided) and a file for each take, with where the joints were. A capture
  that is opened again shows bones alone where no picture was kept.

## Clean up

Each take has its own `mocap::Clean`. Nothing in the take is changed by it.
The bars of **Left foot** and **Right foot** are found in the movement until
one is moved, added (a double click on the lane) or taken away. From then on
they are the person's, and **Find the feet again** goes back. Shift and a drag
on the ruler marks a part that repeats, and **Trim to the action** (T) keeps it.
With nothing marked it keeps what is between standing still and standing still.
The lines at the ends of the kept part drag too.

| Control | What it does | Key |
|---|---|---|
| **Show** | **Before and after** draws both lines of each curve. **After** draws the clip alone. **Before** draws what the camera saw, on the curves and on him | |
| the curves | the body, the head, each arm, the legs: a thin line as the camera saw it and a thick one as it is in the clip, on one scale | |
| **Looks right** | the guess stays as it is and is off the list | L |
| **Fix by hand** | the joint is put where it is dragged to, at the playhead, on either picture | F, then the arrows, Page Up and Page Down for nearer and further, N for the next joint, Escape |
| the next guess | the playhead goes there | G |

A joint that is fixed goes through that place, and what the camera saw of it
within 0.15 s is left out (`mocap::Fix::NEAR`). One drag is one step of Undo.

A setting is a field filled as far as its value, with its name at the left, and
one that is on or off has its tick in the same column. **Film the face** and
**Film the hands** are off and say why.

A change is worked out on a thread (`App::mocap_solved`), and the last clip is
shown until it is done. Save works out what is not done yet
(`App::mocap_solved_now`), so every change is in what is written.

## Put it in the game

The clips are in folders under his name, by how he stands and what he holds.
Seats and cover are said in words (`app::mocap::names`): **Warthog driver**,
**Warthog gunner**, **Boarding**. The game's own code for each is in its tooltip
and is found by the search too. A kind of weapon has that weapon's picture. The
tools over the list go to the clip yours replaces, find one, show the game's own
clip and add a new one. One that is pressed is what yours replaces.

**How it joins up** has a clip of his before, yours, and one after. They are how
he stands until another of the same place is chosen. White lines at the ends
drag for a longer blend. `mocap::into_game` makes the one clip that is played
here and written: it goes over from the clip before and on to the one after,
goes round as often as it is told, and takes the legs, the body or the hands
from how he stands where that is chosen.

| Control | What it does |
|---|---|
| **Yours** or **The game's** (O) | plays the clip, or the one on the disc it replaces |
| **Holding** | a weapon of this level in his right hand, and how he stands with it |
| **Right hand stays on the grip**, **Left hand stays on the barrel** | the hand is where it is while he stands with the weapon |
| **Also for** | a list with a tick for each other kind of weapon: Save makes a clip for each that is ticked, with its own stance |
| **Check** | frames beside those of the old one, how far a foot slides while it is down, the size as the game keeps it, the bones. A green tick is good, and a foot that slides or a bone that does not fit is a warning |
| **Save** | writes the clip into the package that is saved to |
| **Try it in the game** | saves, then plays the level that is open. It is off for a new clip, and when he is from another level |
| **Put the old one back** | takes what was written from here out of its package. The take stays, so Save puts it in again |

A clip in place of one of his goes the way of an edit to that clip
(`App::anim_save`). A new one is kept as a drawn clip is (`App::clip_keep`),
under the capture's name. The clip on the disc is left as it is. Save writes to
a package, so Put the old one back undoes it, not Undo.

## Agent API

`mocap.view` answers what the page shows, and `mocap.do` does what a press
does (`app::mocap::Act`). Shapes are in
[agent-api-methods-assets.md](agent-api/agent-api-methods-assets.md).
A video is read on between calls where there is no window
(`App::pages_tick`): `mocap.view` says how far it is.
`tour.mocap` puts an invented take on the page of an isolated serve. It is
kept as any take is, so its recording opens again.

## In the browser

The page is the same one ([web-editor.md](../studio-web/web-editor.md#a-person-in-front-of-the-camera)). The browser gives it the camera, and MediaPipe's model finds the person in place of Apple Vision.

| | On the Mac | In the browser |
|---|---|---|
| Counts in | at once | when the camera has shown a picture |
| Height | measured | set by hand |
| **Keep the pictures** | writes them beside the takes | off |
| **Try** | starts the level | off |
| `mocap.view`, `mocap.do` | there | not there |

## Limits

| Drawn or asked for | What there is |
|---|---|
| Fingers | how each hand is held all through: open, relaxed or closed. **Film the hands** is off, and says why |
| The face | **Film the face** is off, and says why |
| A phone or a headset as the camera | cameras the Mac has, and video files |
| Two people at once | one |
| How the light and the room are | what the camera sees of the body, the arms and the legs |
| Any clip before or after, on the page | how he stands and moves in the same place. `join {before}` takes any clip by its name |
| How exact the browser is beside the Mac | not measured |

## Related

- [pose-studio.md](pose-studio.md): the character, and poses made by hand.
- [animation-editor.md](animation-editor.md): the clips he has.
- [lips.md](lips.md): his mouth.
