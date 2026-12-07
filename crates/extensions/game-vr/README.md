# game-vr

The headset's side of our additions to the game: the head pose server and the eye stream, the hand aim, grip and interact hooks, the reticle's cast, the pickup cue and the VR capture. It sits above `game-core` and below the `game` façade, which re-exports it (docs/dev/crate-structure.md).

## Where it sits

`extensions`. Depends on `game-core` (every `crate::x` core path resolves through a private glob at the root) and on the platform and rewrite crates below it, on `game-render` (frame capture, `render_agent`) and on `agent-proto-vr` for the `vr.*` methods. It does not depend on `game`. Used by `game`.

## Layout

- Head: `src/head_pose_server.rs` (and `head_pose_page.html`), `head_pose_adb.rs`, `head_look_glue.rs`, `head_audio.rs`, `head_testcard.rs`, `xr_projection.rs`.
- The eye stream: `src/head_eyes.rs` and `src/head_eyes/`, `render_record.rs`.
- Hands: `src/hand_aim_glue.rs`, `hand_authority.rs`, `hand_interact.rs`, `shield_hand.rs`, `grunt_carry_glue.rs`, `pickup_cue.rs`, `aim_hit.rs`.
- Rig and capture: `src/vr_rig.rs`, `vr_grip.rs`, `vr_capture.rs`, `vr_wide.rs` (`vr.capture {view: "wide"}`), `frame_writer.rs`, `vr_cull_snapshot.rs` (`vr.cull_snapshot`).

## Features

- `desktop-runtime`, `gpu`: the same features of `game-core`; `gpu` also turns on the native renderer glue and `head-eyes`.
- `head-eyes`: the eye stream's sidecar ffmpeg encode.

## Tests

`cargo xtask test -p game-vr`. The tests use `game-core`'s `testing` feature.

## Docs

- [vr-head-look.md](../../../docs/extensions/game/vr-head-look.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
