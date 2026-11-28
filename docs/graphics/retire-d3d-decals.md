# Retiring D3D: R1, the decal call

Status: Built from the scene; not verified in a run (no pixel check, and the decal vertex program's constants are the view's alone, see [Limits](#tests-and-limits)).
Code: `crates/rewrites/render-bridge/src/native_decals.rs` (the hooks, `Host`), `crates/extensions/game/src/native_decals_glue.rs` (the scene host, `MapData`, `mode_state`, `DecalPass`), `crates/rewrites/native-render/src/decal_scene.rs` (groups), `decal_material.rs` (material, `tint`), `decal_gpu.rs` (the draw). Tests: in those files.

A slice of [retire-d3d.md](retire-d3d.md); the callback and its records are in [native-decals-research.md](native-decals-research.md).

The decal callback `0x00044040` returns without its body. The decals are the
scene's: `scene_extract::decals` reads each view's records at its layer 3
(`frame_scene::decal::DecalItem`, in the guest's order), so the callback
reads nothing and writes no marker, and no texture bind, tint set or
`D3DDevice_DrawVertices` reaches D3D.

## How it works

```mermaid
flowchart LR
  E[layer 3: scene_extract::decals] --> S[(open view's DecalItems)]
  M[0x0002c370, EAX the mode] --> H[Host::mode]
  S --> H
  H --> G[decal_scene::groups: the mode's items]
  G --> P[one Prepared per item] --> F[FrameOp::Stage in the carried slot]
  C[0x00044040 per cluster] --> R[return, ret 8]
```

| Piece | Rust | Guest equivalent |
|---|---|---|
| The call | `native_decals` observes `RENDER_DECAL_MODE` (`0x0002c370`, EAX the mode) and asks the host for that mode | the mode wrapper `0x00043a40`, then `0x00163cd0` calling the callback per cluster |
| The items | `scene_step::with_open`, `decal_scene::groups` (slot 2 mode 0, slot 5 mode 1, slot 7 modes 2 to 6) | `0x00044040`'s bucket walk |
| State and combiner | `decal_material::material` applied with `RenderState::set_guest` (`mode_state`) | `0x00043a40` |
| Vertex program | engine vertex shader 3's program 0 in the map's `vrtx` tag (`MapData::load`); the register of semantic 3 is the packed input | `0x0001cc30` |
| Constants | the view's, at record (`program::frame_vertex`); the tint is vertex default `v10` (`decal_material::tint`) | the view upload, `D3DDevice_SetVertexData4ub(10, ...)` |
| Texture | the decal tag's bitmap (`+0x8c`), the selector modulo its image count where that image is 2D, else image 1 of the default bitmap; decoded from the map (`map_bitmap`) | `0x000144f0`, `0x00137550`, `0x0001cf50` |
| The draw | one `DecalPass` per mode and view, pushed in the carried slot spanning the group's slot (`ViewSlot::carried`), recorded with `DecalCache::draws` | `D3DDevice_DrawVertices(QUADLIST, ...)` at `0x00044190` |

An item that cannot be drawn is counted `scene_dropped_decal_<cause>`
(`unread`, `mode`, `bitmap`, `reservation`, `geometry`) in `render.scene`.
A map whose engine vertex shader 3 cannot be read, or whose program
reads a constant the view does not give (`program::ungiven_view_read`,
`program::CAMERA_GIVEN`), panics by name (`decals: engine vertex shader 3:
...`).

## Tests and limits

Tests: `native_decals_glue.rs` (`each_decal_slot_is_pushed_in_the_carried_slot_that_spans_it`,
`every_modes_state_is_the_one_the_stage_admits`, `a_window_is_the_cameras_viewport_as_a_rectangle`),
`decal_scene.rs`, `decal_material.rs`, `native-render/tests/decals_gpu.rs`.

Not verified in a run: that the decal program reads no constant beyond the
view's (the panic names the first it does), and the stage-0 filter and
addressing (linear, clamped).
