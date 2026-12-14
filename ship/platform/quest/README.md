# Quest apps

**H2 Standalone** runs the game locally on a virtual screen. From the root,
`just quest-install` builds, installs and launches it. `just quest-data`
resumes a disc transfer. Use `just quest-debug` to follow game logs.
The [standalone guide](../../../docs/apps/h2host/quest.md) covers the disc,
controls and hardware checks. Both packages can stay installed.

With Homebrew installed, `make quest-install` also gets `just` if missing.
Setup installs missing Android tools, offers the SDK license in Terminal
and creates a signing key if necessary. The native apps have no Java
bytecode. SDK and signing tools use a JDK on the build Mac.

For another Mac, use `just quest-viewer-kit` for streaming VR or
`just quest-kit` for the standalone game. Copy the
whole output folder and double-click `install.command`. Only
ADB is needed there (the kit carries its own checks as a prebuilt `h2quest-tools`
binary). The installer can get ADB from Homebrew. Building the kit needs Go.

Keep the headset awake while the standalone installer checks for the
first game frame. Open `check.command` in the standalone kit or run
`make quest-check` to check the last launch without installing again.

## h2 quest player

The native Quest app for VR head look: a floating screen in passthrough
playing the game's eye stream, one eye per lens, the head's motion
posted to the game. It replaces the WebXR page on the headset (the
browser's WebCodecs path hung on this stream with no way to debug it
from outside).

It is a plain client of the game's pose server
(`crates/extensions/game-vr/src/head_pose_server.rs`, `H2_HEAD_POSE`):

- `GET /eyes/wire` - the eye wire (`h2-eye-wire/1`, `eye_wire.c`), read
  over the headset's own loopback (`adb reverse tcp:8771 tcp:8771`, which
  the game sets up with `H2_HEAD_POSE_ADB=1`). Each frame is a `FRAME`
  message (seq, ids, the render record, times), an optional `HUD`
  message, and `SLICE` messages that the reader copies straight into a
  MediaCodec input buffer (`codec_frame_begin`, `codec_frame_at`,
  `codec_frame_end`); MediaCodec decodes into a SurfaceTexture the GL side
  owns. The first frame is a key one, whose parameter sets configure the
  decoder. A feedback thread writes `RECEIVED`, `DONE` (shown, superseded,
  dropped), `RECOVER`, `PONG` and once-a-second `STATS` back on the same
  socket; the game paces, sets the rate and recovers lost frames from
  them. The format is in docs/extensions/game/vr-head-look.md, "The eye
  wire".
- `POST /pose` - `{"dyaw", "dpitch"}` motions (the page's form: the
  window's edge spends them turn by turn) and `{"recenter":true}` on
  either controller's trigger.
- `POST /knock` to `127.0.0.1:8772` - the app is open and a controller
  button or trigger was pressed while the eye wire is not connected
  (`stream_knock` in `stream.c`, called from the frame loop in `xr.c`): one
  short request, at most one per 3 s. With a headset plugged in and VR off,
  `h2 play` listens on 8772 behind `adb reverse tcp:8772 tcp:8772`. The
  headset shows whether the game acknowledged the request. The game's
  `vr.on_headset` setting decides whether to ask "Switch to VR?" on the
  monitor. Plugging in alone never asks. With the eye wire live the app
  does not knock.

Rendering is OpenXR (the vendored Khronos loader in `third_party/openxr`
finds the Quest's runtime): one projection layer with both eyes drawn
into a two-eye-wide swapchain, each eye sampling its half of the
side-by-side frame onto a world-space quad; an `XR_FB_passthrough` layer
under it puts the screen in the room rather than in a void.

The left Menu button opens the app menu (`ui.c`, "The app's own menu" in
docs/extensions/game/vr-head-look.md). Point with the laser and squeeze a
trigger. While offline, press A or select Ask to switch to VR. If the
picture stops updating for five seconds, check for a level load on the
Mac. Select Reconnect to restart the video connection.

The menu also offers Pause or Resume game, Recenter, Stats, Quality, Game
menu, Back to flat screen and Quit. The game pauses when the headset comes
off or focus is lost. Use Resume game to continue. Menu requests use
`POST /app` on the pose server (`app_link.c`). For host checks, see the first
lines of `test/ui_test.c` and `test/stream_link_test.c`.

An immersive frame is drawn by its render record (`record.c`), not by
halves: each eye's rect is un-warped (foveated encoding) and, when the
record names insets (inset foveation, the game's default), the eye's
inset is laid over its centre with a feathered edge
(`record_eye_inset`, `record_inset_weight`, `gl.c`'s `insetWeight`).
The frame is then an atlas: the two eyes side by side and the two
insets in a column to their right; the record says where each one is,
so the layout can change with any frame
(docs/extensions/game/vr-head-look.md, "Inset foveation").
`test/record_test.c` pins the record's parsing and the inset's weight
against the game's fixture.

A delta frame whose `FRAME` header finds no decoder input buffer free
is not dropped there: its bytes wait on the heap, each slice asks again,
and the last one waits up to 6 ms (`codec.c`, `take_input`). A frame
with still no buffer is `DONE` busy and followed by `RECOVER`. A
recovery that no key or refresh answers within 250 ms is asked for again,
so a lost request cannot leave the decoder waiting indefinitely.
A decoder that reports an error is deleted by the reader thread and the
next key configures another. A frame whose slices do not add up to its
size or arrive out of order is rejected. After draining any read-ahead,
the reader receives bulk slices directly into the destination.

The decoder output thread hands the newest ready picture to SurfaceTexture
as soon as MediaCodec returns it. It allows at most two pictures awaiting
a latch and wakes when the GL thread takes one. Shutdown and profile
changes join the output thread before deleting the decoder.

The feedback writer sends `STATS` once a second even during continuous
acknowledgements. The display rate uses OpenXR’s predicted display period.
The periodic `codec:` log reports received units, decoder outputs and
texture updates. The `wire:` lines say when the eye wire opens and why it
closed. The XR loop runs faster than the stream, so it latches the same
picture repeatedly: `shown`, the stage times and `DONE` count a picture
once, when its SurfaceTexture timestamp is new. A picture still queued in
the surface behind an older one is latched in the same XR frame. `fresh
texture PTS` counts new timestamps per elapsed second. Its `last` and
`max complete` gaps measure completed intervals between fresh textures.
`current` measures the time since the latest one. These timings end
when the texture updates, before the XR frame submission.

The stream is HEVC Main10 by default (the game's VR tuning
`stream.ten_bit`). `codec.c` reads the profile from each key unit's SPS
and configures `video/hevc` with `profile` 2 for Main10, rebuilding the
decoder when the profile changes mid-stream. Log lines to look for:
`decoder ...: HEVC Main10 listed` (limits probe at start),
`codec: running HEVC Main10 (10-bit, P010 decode)`, and
`codec: output colour-format ... profile 2 (HEVC Main10)`. When the device
lists no Main10 decoder, or configure, start or the input queue fails on a
Main10 stream, the app logs `codec: HEVC Main10 cannot be decoded here`
and reconnects; its eye wire `HELLO` then leaves out the Main10 bit, which
the game answers with 8-bit Main until a headset connects with it.

## Building

`build.sh` compiles with the NDK's clang through CMake and Ninja. The
Android SDK packages the app and signs it with `~/.android/debug.keystore`.

```sh
just quest-viewer-install
```

The native build keeps its CMake and Ninja outputs under `app/build/manual`
for each toolchain configuration. Packaging stages a candidate beside the
published APK and replaces it only after signature verification. The last
published APK stays available when a build or signing step fails.

The vendored OpenXR loader uses the generated headers and sources from
Khronos OpenXR SDK `release-1.0.34`. The Android linker map also exports
`xrInitializeLoaderKHR` for the app's native activity bootstrap.
[Khronos SDK release](https://github.com/KhronosGroup/OpenXR-SDK/tree/release-1.0.34)

`ship/platform/quest/shot.sh <dir> [name]` pulls a screenshot of what the
headset shows (the capture service `com.oculus.metacam`) into `<dir>`;
with the game's `head.testcard` it is the colour and sharpness ground
truth (docs/extensions/game/vr-head-look.md, "Colour and the test card").

The host tests build with the system `cc`; each file's first lines hold
its command (`test/eye_wire_test.c` checks the wire's bytes against the
same hex as `eye_wire.rs`'s tests; `test/codec_test.c` runs `codec.c`
against a fake decoder and surface, `test/codec_stubs/`).

Gradle works too (`gradle -p quest :app:assembleDebug`), for those who
want it, and produces the same app with more ceremony.

In game menus, navigate with the left stick, select with A and go back
with B. In the viewer, aim the dominant controller and pull the trigger
to click. Release it after opening a menu or regaining tracking before
clicking. Movies have a dark surround and no laser.

In Standalone, hold Menu for 0.7 s to recenter the screen. Keep holding
and flick the right stick up or down to resize, centering between steps.
Menus, cutscenes and gameplay share that placement.

Gameplay controls. `pose.h` names the Touch controls on the wire (`PAD_*` bits and
the analog `lt`, `rt`, `lg`, `rg`), not actions; the game maps them in one
table, `headset::BINDINGS`
(`crates/platform/input-hands/src/headset.rs`, listed in
`docs/platform/input/input.md`). Right hand: grip fire, index trigger
melee, A jump, B reload / use / pick up, stick click zoom. Left hand: grip
grenade (or the left weapon when dual wielding), index trigger switch
weapons (hold to pick up a second weapon), X flashlight, Y change grenade
type, stick click crouch. Menu (tap Start, hold to recentre) and
left grip + Menu (Back) are unchanged. `test/pad_test.c` covers the
packing.

The game side runs as ever:

```sh
H2_HEAD_POSE=8771 H2_HEAD_POSE_ADB=1 H2_HEAD_STEREO=1 h2 play <disc>
```

then open the app on the headset (the USB cable carries both the stream
and the poses; there is no wireless path in the app).
