# My face: your own lips on a character

Status: Built, natively only. What it does not do is in [Limits](#limits).
Code: `crates/apps/studio/src/ui/screens/face/` (the page), `crates/apps/studio/src/app/faces.rs` and `app/faces/` (what it shows and does), `crates/apps/studio/src/api/faces.rs` (`face.view`, `face.do`), `crates/tools/face-desk` (what a take comes from, the guesses, when a person stops talking), `crates/apps/studio/src/ui/kit/two_up.rs` (the two pictures). The face is found by `body-camera` and read by `mocap::face` ([face-capture.md](../../tools/mocap/face-capture.md)). Tests: `cargo xtask test -p face-desk`, `app/faces/tests.rs`, `ui/screens/face/tests.rs` and in its parts, and the walk `headless/walks/face.rs`.
Switch: none.

A `snd!` that is speech has **My face** beside **Wave** and **Lips**. A
person says the line in front of the Mac's camera, or in a video, and the
speaker says it with their mouth. The line is the one the Lips page has.

```mermaid
flowchart LR
  C[camera, microphone] --> S["body_camera::face"]
  F[MP4 or MOV] --> S
  S --> R["mocap_desk::Recorder<br/>count, stop, throw away"]
  R --> T["Take, one or more a line"]
  T -->|"face_desk::made"| M["the face, the words and the sound, blended"]
  W[the line's words] --> M
  M -->|live| V[the character on the page]
  M -->|Put it in the game| D["one step of the sound's document"]
  D -->|Save| P[the package that is saved to]
```

## The four parts

| Part | Left | Middle | Right | Foot |
|---|---|---|---|---|
| **Set up** | cameras, a video, what is kept | both pictures | **You**: how you are seen, whose face it goes on | |
| **Record** | takes, what the next is recorded with, how you are seen | both pictures | | **Recording**: Stop or Record, the time, when each part was seen |
| **Clean up** | takes, what the camera guessed, the words, the voice | both pictures | Comes from, Whole take, What the game plays | **Timeline** |
| **Put it in the game** | takes | the character | what the line gets, and why it cannot | |

The left side has the level's **Lines** too, in every part. The four layouts
are the ones [motion capture](mocap.md#how-the-two-pictures-stand) has, with
the same keys. Overlaid, `mocap_desk::Fit` lays the character's
head over the person's by the edge of the face, the eyes and the mouth.

## Recording

| | A camera | A video |
|---|---|---|
| Starts | a press, then a count of three | after its first two seconds |
| Ends | Space, Stop, a pause after speech with **when you stop talking** ticked, or 60 s | with the video, or after 60 s |
| Thrown away by | Escape | Escape |

The first second is lips at rest and the second is a mouth wide open: the
face is measured by both. A video has to begin with them too.
`face_desk::Hush` hears the pause from the loudness of the voice.

## The camera and what is kept

- The camera and the microphone are turned on by a press on the page and by
  nothing else. A call to `face.do` that would turn them on is `REFUSED`.
- They are let go when another page comes in front, in Clean up and in Put it
  in the game.
- Pictures stay in memory for as long as ick is open. They are never written
  to a file and never sent anywhere.
- `studio/faces/<sound>-<range>-<take of the sound>/` in the data root
  has `capture.json` (what was decided) and a file for each take, with where the
  points of the face were and the voice. A take that is opened again shows its
  points without a picture.

## Clean up

A take is never changed. `face_desk::Settings` says what is made of it, and
`face_desk::made` makes it.

| Control | Does |
|---|---|
| **All of it from** | The whole take from the face, the words, the sound or a blend of them |
| **Comes from** | The same for the stretch under the playhead. Moving a share makes it a blend |
| **Camera guessed** | Each stretch where the face was not found, was turned away or was not seen well. **Looks right** keeps it, **Use the words for every guess** takes the rest from the words |
| **Smooth**, **Mouth**, **Brows** | How much shake is taken out, and how far each goes, times what was seen |
| **Lips shut on M, B and P** | The lips meet there whatever the camera saw |
| **Blinks as I blinked** | Off, the eyes stay open |
| **Lips lead by** | How long before the sound the lips move |

The ends of a stretch drag on the timeline, and **Slice** cuts it at the
playhead. Undo takes back the page's own steps first, then the sound's.

## What the game plays

| Of the face | A line drives it by | Seen in the game |
|---|---|---|
| Mouth open | the curve every line has | yes |
| Mouth shapes, brows, blinks | an optional face track | not proven |
| Looks at | no way was found | no |

**Only how open the mouth is** is on until it is turned off, and then no face
track is written. Off, **Facial poses** names which frame of the character's
own facial animation is which control. Nothing in the tags says it, so a
person does. A pose that is not named is not written.

**Put it in the game** gives the line the take as one step of its document,
and Save writes it. Each word of the take goes to where the line says it
(`face_desk::timed`), so the two may differ in length. It is off, with the
reason, while the take is being read, when **Yours** is picked under The
voice, and with a face track that names no pose.

## Agent API

`face.view` answers what the page shows, and `face.do` does what a press does
(`app::faces::Act`). They work on the sound in front: `lips.view {tag}` puts
one there. Shapes are in
[agent-api-methods-assets.md](agent-api/agent-api-methods-assets.md).
`tour.face` puts an invented take on the line in front of an isolated serve:
nobody is filmed. It is kept as any take is.

## Keyboard

The Shortcuts page has them all, under My face (`app/shortcuts.rs`).

| Key | Does |
|---|---|
| 1, 2, 3, 4 | side by side, overlaid, you large, the character large |
| Space | records or stops. In Clean up it plays |
| Escape | throws the recording away |
| P, M, T | the points, the mirror, the line over the picture |
| G, Enter | the next guess, this one looks right |
| K | cuts the stretch here |
| Comma, full stop, Home, End | a tick back, a tick on, the start, the end |

## Limits

| Drawn or asked for | What there is |
|---|---|
| **Key** on the timeline | not there: a take has no keys drawn by hand. The Lips page has them, on the curve the take gave |
| What someone looks at, by name | a curve of where the eyes went |
| A guess because of a hand or a blur | the camera says that a face was lost, turned away or badly seen, and no more |
| Too dark to see the lips, for a kept take | said while the camera is on only |
| Your own voice in the line | played on the page, and kept with the take. The package gets the line's own sound |
| The turn of the head | `face.do`'s `head`, onto a node of an animation that is open |
| The browser | not there: it reads no face from a camera |

## Related

- [lips.md](lips.md): the line, its words and the curve by hand.
- [mocap.md](mocap.md): the same for the body.
- [face-capture.md](../../tools/mocap/face-capture.md): how a face is found and measured.
