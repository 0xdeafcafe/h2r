# The wide shot's faces

`vr.capture {view: "wide"}` ([agent-api-input.md](../../../extensions/agent/agent-api-input.md#vrposeset-vrcapture-and-vrrig-the-rig-without-a-headset))
needs the world drawn along up to six directions from the head's centre
eye. `native_render::wide_face` draws each as an ordinary immersive frame
whose pose is swapped, so a face is the whole scene the headset sees (world,
objects, transparents, effects, sky), through the same frame graph, at the eye
targets' own size and in RGBA (no foveation).

## One face, three reads

| Step | Where | The face's part |
|---|---|---|
| Claim and gather | `scene_step::begin_step` (`on_scene_begin`), `game_record` (`scene_pose`) | The next scene begun is claimed. Its player view is gathered by the face's two eyes, so its cover frustum, portal flood, clusters, objects and shadow casters are the face's: its own gather and cull, not the headset's |
| Draw | `Renderer::draw` (`draw_sample`) | The claimed scene's first draw takes the face's pose as its draw pose. Both eyes are the centre eye; the lens is 45 degrees each way (`projection_xy` 1, 1, 0, 0). The pose id carries `FACE_BIT` and the face's index; `eyes_at_scale` keeps the face's pitch (a face may look straight up) and `eyes_in` its eyes in a cutscene. `walk_eyes` draws it without the HUD plane, reticle or scope unless the shot asked for the HUD |
| Read | `frame_writer::readback_for`, `vr_wide::face_read` | While a face is claimed or drawn every sealed frame carries an RGBA eye read. The read of the draw whose pose id is a face's goes to the shot (the left eye's rows), not to the headset's stream |

A face whose claim is not drawn in 12 scenes, or whose read does not come in
180, is claimed again; a refused read is retried 12 times, then the shot fails
with its reason. `vr_wide::poll` cancels the job at 30 s.

## What the headset sees

Hand aim, the pose the game reads (`immersive::latch`) and the pose the stream
sends are untouched: only the gather and the draw read the face's pose. A face
takes the headset's frame for the one scene it claims, which the stream skips,
so the headset shows its last picture for those frames (at most six, one a
face). That scene's later presents (the renderer's made frames) draw the
headset's eyes over the face's cull, so a frame or two can show objects
missing at the edges.

## Gaps

| Gap | Effect |
|---|---|
| The first-person gun and arms are the scene's, drawn in front of every face | A wide shot shows the gun in each face's frame |
| A face is the sealed scene's world at a tick, so each face is a tick or more later than the last | Fast action can tear along a seam |
| A sky or probe the gather draws once a frame is shared across faces | Rarely visible |

The maths is `crates/extensions/agent-proto-vr/src/wide.rs`; the state machine
and its tests are `crates/engine/native-render/src/wide_face.rs`.
