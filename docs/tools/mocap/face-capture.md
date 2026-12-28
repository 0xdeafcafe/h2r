# Face capture

Status: Built. The page that uses it is [My face](../../apps/studio/face-page.md).
Code: `crates/platform/body-camera/src/face.rs`, `crates/tools/mocap/src/face/`, `crates/apps/studio/src/app/faces.rs`.
Tests: `crates/tools/mocap/src/face/solve/tests.rs`, `crates/apps/studio/src/app/faces/tests.rs`.
Switch: none.

Face capture turns a local camera or video file into expression tracks at
30 Hz and keeps its voice on the same timeline. Looking for
cameras leaves the camera and the microphone closed: a person's press on the
page opens them. Recording a file uses its audio track and needs no
device permissions.

## How it works

The Mac worker uses Vision revision 3 with the 76-point constellation,
plus a rectangle request for roll, yaw and pitch. Landmarks include each
pupil.

Coordinates use an upright image with its origin at the top left.
Each point has picture and face-box coordinates. Each landmark group has
a visibility estimate and the raw Vision placement estimates when available.

The live queue replaces an unconsumed picture with the newest
one and keeps the audio. The file reader emits every picture and PCM
buffer with their presentation timestamps. The preview is at most 320
pixels across its longest side.

The first second sets the resting face and the second sets the open
mouth. The live One Euro filters adapt to motion and reserve full lip
contacts and blinks. The portrait uses the supplied head dimensions,
tracked face bounds and angle estimates to position and scale the overlay.
The optional automatic stop waits for a pause after it detects speech.

Offline cleanup resamples at 30 Hz, fills each group from nearby usable
samples, and smooths forwards and backwards. The confidence mask marks
filled spans. Local voice analysis supplies a jaw estimate in missing mouth
spans and reinforces a closure when it agrees with a nearly shut mouth.
An audio closure cue is an estimate based on the waveform.

## Interfaces

The page's methods are `face.view` and `face.do`
([agent-api-methods-assets.md](../../apps/studio/agent-api/agent-api-methods-assets.md)).
`face.do`'s `from` lays a stretch over the take, `put` gives the line the take
and `head` puts the head turn on a node of an open animation.
A stretch is `{from,to,source}` in 30 Hz ticks, with `from` included and `to` excluded.

A word stretch uses the line's fitted words. A sound stretch uses the
captured audio. A `blend` stretch uses `weights` with `face`, `words` and
`sound` entries from 0 to 1.

The other face controls follow the captured performance through all
stretches. Studio can audition the captured voice from memory.

A `binding` entry `{frame,channel,gain}` associates a face control with
a frame of the speaker's own facial pose animation. The package writes
the facial sequence beside the jaw curve in the sound gestalt's extra
info. Signed gaze controls can drive either direction by changing the gain
sign.

Without a binding the take supplies the jaw curve for game playback.
Head rotation goes to the animation document, outside the sound gestalt.

## Rules and limits

Calibration needs both eyes and the mouth in view. Turned faces and missing
measurements lower coverage. A hand that Vision tracks as a plausible
mouth can evade the confidence estimate. The audio cue sharpens likely
closures and cannot identify every phoneme.

The page times the take to the line word by word, so that the two match in length.
A facial payload needs a package
save target. Studio keeps the pictures in memory only. The
landmarks and the voice are in the take's file, and the derived tracks are a
step of the sound's document.

## Evidence

The [retail facial sequence notes](../../formats/tags/notes/2026-11-24-facial-sequences.md)
describe the on-disc sequence, the frame index for each track, the 30 Hz
jaw data and which pose weights the game blends.

## Not verified

Live permissions, character-specific pose frame bindings, and facial
playback need a recording and an in-game check on the owner's Mac.

## Related

- [Markerless capture](markerless-capture.md)
- [My face](../../apps/studio/face-page.md)
- [Lips](../../apps/studio/lips.md)
