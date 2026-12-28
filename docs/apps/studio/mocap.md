# Motion capture: act it out, and a character does it

Status: Built, natively only. What it does not do is in [Limits](#limits).
Code: `crates/apps/studio/src/ui/screens/mocap/` (the page), `crates/apps/studio/src/app/mocap.rs` and `app/mocap/` (what it shows and does), `crates/apps/studio/src/api/mocap.rs` (`mocap.view`, `mocap.do`), `crates/apps/studio/src/ui/kit/two_up.rs` (the two pictures), `crates/tools/mocap-desk` (when a take starts and ends, Undo, the fit over the person). The body is found by `body-camera` and put on the bones by `mocap`. Tests: `app/mocap/tests.rs`, `cargo xtask test -p mocap-desk`, and in the files.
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
| **Record** | takes | both pictures | what the camera sees of you | **Recording**: Stop, the time, when each part was seen |
| **Clean up** | takes, and what the camera guessed | both pictures | Smooth, the foot picked, Trim and loop, Hands, Limits | **Timeline** |
| **Put it in the game** | his clips | the character | Replace a clip or Add a new one, Check, Save | |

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

Bones over the person are where the camera saw them. A ring is a joint it was
unsure of. One it did not see at all is left out.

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
- Pictures stay in memory, for as long as ick is open. They are never written
  to a file and never sent anywhere.
- `studio/mocap/<name>/` in the data root has `capture.json` (what was
  decided) and a file for each take, with where the joints were. A capture
  that is opened again shows bones without a picture.

## Clean up

Each take has its own `mocap::Clean`. Nothing in the take is changed by it.
The bars of **Left foot** and **Right foot** are found in the movement until
one is moved, added (a double click on the lane) or taken away. From then on
they are the person's, and **Find the feet again** goes back. Shift and a drag
on the ruler marks a part that repeats, and **Trim to the action** keeps it.

A change is worked out on a thread (`App::mocap_solved`), and the last clip is
shown until it is done. Save works out what is not done yet
(`App::mocap_solved_now`), so every change is in what is written.

## Put it in the game

**Save** writes the clip into the package that is saved to. In place of a clip
it goes the way of an edit to that clip (`App::anim_save`). A new one is kept
as a drawn clip is (`App::clip_keep`), under the capture's name. The clip on
the disc is left as it is.

## Agent API

`mocap.view` answers what the page shows, and `mocap.do` does what a press
does (`app::mocap::Act`). Shapes are in
[agent-api-methods-assets.md](agent-api/agent-api-methods-assets.md).
`tour.mocap` puts an invented take on the page of an isolated serve.

## Limits

| Drawn or asked for | What there is |
|---|---|
| Fingers | how each hand is held all through: open, relaxed or closed |
| The face | not there |
| **Before and after**, and a curve for each part of the body | how high each hand is, as the camera saw it |
| Pictures in the list of takes | an icon |
| **How it joins up**, **Blend** | not there: the game blends as it does for the clip that is replaced |
| A weapon in his hands | not there: his hands go where yours went |
| **Try it in the game**, **Put the old one back** | not there. Undo and the package's changes take a clip out |
| The browser | not there: it reads no body from a camera |

## Related

- [pose-studio.md](pose-studio.md): the character, and poses made by hand.
- [animation-editor.md](animation-editor.md): the clips he has.
- [lips.md](lips.md): his mouth.
