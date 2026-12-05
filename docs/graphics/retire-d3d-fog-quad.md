# Native fog

Status: Built. The quad has not been seen in a run.
Code: `crates/rewrites/render-bridge/src/native_fog_quad.rs` (`draw_view`), `crates/rewrites/engine/src/planar_fog.rs` (`setup`, `draws`, `fan_rect`, `quad_in`, `other_in`), `crates/rewrites/native-render/src/fog_quad.rs` (`FogQuadDraw`, `FogOtherDraw`, `FogQuadGpu`), `crates/extensions/game-render/src/native_fog_quad_glue.rs` (the host). Tests: in those files.

`one_frame` draws the planar fog in two parts: the screen quad of `0x00025d50` and the layer-16 materials ([native-water-fog.md](../rewrites/native-render/world/native-water-fog.md)). The quad is the atmosphere's haze: the view's fog block colour (`[0x004857a8]`) at its density (`[0x004857b4]`) blended over the finished world, so far geometry fades into it. A view without the quad draws crisp, dark distance.

`one_frame::late::draw` calls `native_fog_quad::draw_view` after the sky and before the layer-16 stage, as `render_scene_passes` calls `0x00025d50` (`0x0002c0d1`). A Halo 1 sky draws after it instead, unfogged ([retire-d3d-r5.md](retire-d3d-r5.md#the-sky-and-the-fog)). It follows the guest's branches (`engine::planar_fog::setup`):

| Fog byte `[0x00485a75]`, mode `[0x0048574c]` | Draws |
|---|---|
| set | nothing |
| 1, 4, 5, or `[0x00485860]` set | the other setup's strip (`other_in`): a texture-shader fog from the depth, or the weather plate |
| 2, 3 | one quad when the density is above 0 (`draws`, `quad_in`) |
| any other | nothing |

The fan's rectangle is the one `0x00034420` makes (`fan_rect`): the window words at `0x00485648`, or the whole target when the view's target is the copy's. The quad is a stage in the view's `AfterLights` slot over the bound colour and depth, drawn through the post's `QuadDrawer`; a quad the stage cannot draw stops the frame as `unimplemented!("fog quad: <cause>")`.

The second fog (`0x00025dc0`, the scenario's patchy fog) is [retire-d3d-fog-fans.md](retire-d3d-fog-fans.md).

## Related

[native-water-fog.md](../rewrites/native-render/world/native-water-fog.md) describes the native fog and water stages; [native-renderer.md](../rewrites/native-render/native-renderer.md) describes the frame path.
