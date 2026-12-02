# h2 quest player

The native Quest app for VR head look: a floating screen in passthrough
playing the game's eye stream, one eye per lens, the head's motion
posted to the game. It replaces the WebXR page on the headset (the
browser's WebCodecs path hung on this stream with no way to debug it
from outside).

It is a plain client of the game's pose server
(`crates/extensions/game/src/head_pose_server.rs`, `H2_HEAD_POSE`):

- `GET /eyes` - the Annex-B H.264 stream, read over the headset's own
  loopback (`adb reverse tcp:8771 tcp:8771`, which the game sets up with
  `H2_HEAD_POSE_ADB=1`). The reader splits access units at their
  delimiters and MediaCodec decodes them straight into a SurfaceTexture
  the GL side owns; the first unit is the server's pinned key frame,
  whose parameter sets configure the decoder.
- `POST /pose` - `{"dyaw", "dpitch"}` motions (the page's form: the
  window's edge spends them turn by turn) and `{"recenter":true}` on
  either controller's trigger.

Rendering is OpenXR (the vendored Khronos loader in `third_party/openxr`
finds the Quest's runtime): one projection layer with both eyes drawn
into a two-eye-wide swapchain, each eye sampling its half of the
side-by-side frame onto a world-space quad; an `XR_FB_passthrough` layer
under it puts the screen in the room rather than in a void.

## Building

Needs JDK 17+, the Android SDK (platform 34, build-tools 34.0.0, CMake
3.22.1, NDK 27), and Gradle 8.9+:

```sh
ANDROID_HOME=~/Library/Android/sdk gradle -p quest :app:assembleDebug
adb install -r quest/app/build/outputs/apk/debug/app-debug.apk
```

The game side runs as ever:

```sh
H2_HEAD_POSE=8771 H2_HEAD_POSE_ADB=1 H2_HEAD_STEREO=1 h2 play <disc>
```

then open the app on the headset (the USB cable carries both the stream
and the poses; there is no wireless path in the app).
