# VR head look

Status: Built. While the offset is non-zero the HUD reticle marks the
aim's place in the game's own view, not the turned one (Rules and
limits).
Code: `crates/platform/input/src/head_look.rs` (`set`, `current`), the
glue in `crates/extensions/game/src/head_look_glue.rs` (the `head-look`
feature and the agent methods), the application in
`crates/rewrites/render-bridge/src/scene_step.rs` (`game_record`,
`head_turned`). Tests: `head_look.rs`, `head_look_glue.rs`,
`head_look_turns_only_its_own_game_view` in `scene_step.rs`, the
`turned` tests in `crates/platform/frame-types/src/camera.rs`.
Switch: `head-look` (on by default, `H2_FEATURES=-head-look`), listed
in [switches.md](../../runtime/switches.md).

VR head look is a view-only (yaw, pitch) offset that turns the camera
the game draws for one local player, and nothing else. The game's own
camera record keeps the controller's view, so aim, movement, vehicles
and netcode behave as with no head at all; with no producer speaking,
the drawn camera is the game's own, bit for bit. Producers today: the
agent API's `render.head`. A headset over the network is another
producer of the same offset.

```mermaid
flowchart LR
  P["a producer (render.head)"] --> A["input::head_look<br>four atomics, clamped"]
  A -->|"published each view"| G["head-look render row<br>At::View, ObserveBefore"]
  G --> S["scene_step::game_record<br>RenderCamera::turned"]
  S --> D["the drawn camera: gather, fog,<br>shadow casters, present take it"]
  S -.->|"never writes"| R["the game's own camera record"]
  R --> N["aim, movement, vehicles, netcode"]
```

## How it works

### The offset

`input::head_look` holds the offset in four process-wide atomics, no
lock: a producer writes, the glue reads once a view. `set` names the
player and poses the offset, `add` accumulates for the stored player,
`recenter` zeroes it (a headset recalibrated to looking straight) and
stays enabled, `clear` drops it (the producer is gone). `current` is
`None` until a producer speaks, and stays `Some` across `recenter`
(enabled at (0, 0)).

| Constant | Value | Meaning |
|---|---|---|
| `YAW_LIMIT` | `FRAC_PI_4` (45°) | how far the drawn camera may yaw either way |
| `PITCH_LIMIT` | `FRAC_PI_6` (30°) | and pitch, up positive |

A non-finite angle leaves everything unchanged. Angles are radians in
the world frame: yaw about +z from +x towards +y, pitch up positive.

### The row

`head_look_glue` registers the presentation-only `head-look` feature.
Its one render row, at each view's start (`At::View`, `ObserveBefore`),
publishes `input::head_look::current()` to the frame step
(`scene_step::set_head_look`), so an offset set mid-frame applies from
the next one. The row reads no guest memory and writes none.
`H2_FEATURES=-head-look` leaves the row out and clears any published
offset: the drawn camera is the game's own, whatever a producer set.

### The turn

`scene_step::game_record` turns the extracted camera of the offset's
own game view with `RenderCamera::turned` (yaw about the world's +z
from +x towards +y, then pitch about the turned camera's right, up
positive) before the gather camera, the view opening, the fog block,
the shadow casters and the present metadata are taken from it, so the
portal flood, the GPU cull inputs and the marks all see the turned
camera consistently. The step records what it turned
(`scene_step::head_applied`), cleared each scene.

| View | Turns |
|---|---|
| the offset's player's game view | yes |
| the texture camera's view (its index carries `VIEW_BIT`, 0x80) | no |
| a playerless view (`player` is `u8::MAX`) | no |
| another player's view | no |

An offset at (0, 0) turns nothing.

### Beside the other turns

`touch_look` writes the player's facing through the player-control
record and the camera follows it. Co-op's `coop_look` turns the same
views through its own copy of the guest record, for co-op prediction.
Each is unknown to the other: the offsets compose.

## Interfaces

| Side | Who | What |
|---|---|---|
| producer | `render.head`, `render.head.current` ([agent-api-render-checks.md](../agent/agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes)) | set, recenter, read |
| producer, another | a headset over the network | the same accumulator |
| consumer | the `head-look` render row | publishes to `scene_step::set_head_look` |
| consumer | `scene_step::game_record` | turns the view, records `head_applied` |

## Rules and limits

- View-only. Nothing simulated reads the offset; the game's camera
  record keeps the controller's view in every mode.
- Off means off. `H2_FEATURES=-head-look` and a silent producer both
  draw the game's own camera, bit for bit.
- The clamp is the whole range: no producer turns the view past ±45°
  yaw or ±30° pitch (`input::head_look::set`, `add`).
- Known gap: the HUD reticle keeps the canvas point the game projected
  through the unrotated camera, so while the offset is non-zero it
  marks the aim's place in the game's view, not in the turned one.
  Reprojecting it through the turned camera is not built.

## Evidence

- **Code** `crates/platform/frame-types/src/camera.rs`
  (`RenderCamera::turned`): yaw then pitch as above; position, lens
  and viewport unchanged.
- **Test** `head_look_turns_only_its_own_game_view` (`scene_step.rs`):
  the offset's own game view turns; the texture view, a playerless
  view, another player's and a menu's keep their cameras.
- **Test** `head_look.rs`: `set_clamps_to_the_limits`,
  `add_accumulates_and_clamps`, `recenter_zeroes_but_stays_enabled`,
  `clear_disables`, `non_finite_is_ignored_by_set_and_add`.
- **Test** `head_look_glue.rs`:
  `the_published_offset_keeps_its_player_and_angles`,
  `a_disabled_producer_reports_disabled`.
- **Code** `crates/extensions/game/src/coop_look.rs`: the co-op
  prediction turns the same views through its own copy of the guest
  record; the two offsets never meet.

## Not verified

No game was run. Whether the first-person arms stay controller-aligned
while the offset is non-zero: the first-person view re-reads the game's
own camera, so they should, and only a run shows it. Whether the gather
margin keeps the edges of the turned view filled at the clamps (±45°
yaw, ±30° pitch).

## Related

- [agent-api-render-checks.md](../agent/agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes):
  `render.head` and `render.head.current`.
- [input.md](../../platform/input/input.md#on-screen-touch-controls-touchrs-ios):
  `touch_look`, the opposite turn - it writes the facing and the
  camera follows.
- [live-coop-live.md](../../live/coop/live-coop-live.md#154-prediction):
  the drawn-look prediction (`coop_look`), which turns the same views
  by its own offset.
- [switches.md](../../runtime/switches.md): the `head-look` feature
  row.
