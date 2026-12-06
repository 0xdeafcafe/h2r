# VideoToolbox sessions die after one frame in the game's process

Date: 2026-12-01. Branch `vr-camera` (the eye stream's first encoder,
since replaced by the ffmpeg sidecar). Reproduce: `H2_HEAD_POSE=<port>
h2 play ...`, then `curl http://127.0.0.1:<port>/eyes-selftest` (the
route encodes ten grey frames twice, spaced at the game's cadence and
back-to-back) and read the statuses it prints.

Every `VTCompressionSession` created inside the game's process encodes
exactly its first frame and then every `VTCompressionSessionEncodeFrame`
answers `kVTVideoEncoderMalfunctionErr` (-12903), synchronously. The
first frame's output callback fires and its sample is well formed;
frame 1's call fails before any callback. What was ruled out, each with
a live run:

| Knob | Result |
|---|---|
| encoder: hardware, and software asked for by the specification | both fail |
| pixel buffer: made per frame, and one reused per session | both fail |
| frame properties: a ForceKeyFrame dictionary and `None` | both fail |
| calling thread: the frame owner's render thread, and a dedicated encoder thread | both fail |
| frames: the real readback rows, and synthetic grey | both fail |
| cadence: the game's ~2 Hz hand-off and back-to-back | both fail |
| process: a bare test process (the `head_eyes` smoke test), even while the game ran | encodes frame after frame |

The same session shape in a bare process is clean, so the poison is
process-global state, and it acts between the first callback's return
and the second encode call. `h2 serve` (no window, no swapchain) is
poisoned the same way, which rules the wgpu window path out; the
fastmem SIGBUS machinery is off (`H2_FLAT_RAM` unset); no DYLD or
malloc interposition is present; the unified log (`com.apple.coremedia:
VTCompression`) says only "signalled err=-12903" and nothing at debug
level. What the game process has that both play and serve share and a
test lacks is the loaded, running recompiled guest (the `libh2game`
dylib and its boot). The mechanism is unidentified.

The eye stream therefore encodes through a sidecar `ffmpeg`
(`crates/extensions/game-vr/src/head_eyes.rs`), which runs in a clean
process. When someone next wants VideoToolbox (hardware encode, no
external binary), the cheapest next bisect is a binary that dlopens the
guest dylib and boots it no further than the pose server's install,
then runs the selftest's ten frames: poison before the first guest
frame points at the dylib's static initialisers, after it at the
guest's execution.
