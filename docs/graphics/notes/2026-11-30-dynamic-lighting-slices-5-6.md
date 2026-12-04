# Dynamic lighting: where slices 5 and 6 live in the code

Supports [dynamic-lighting.md](../../rewrites/native-render/lighting/dynamic-lighting.md), "Slices". Both slices
run behind the launch's Lighting `dynamic` (`H2_LIGHTING`); with it off or
on another value no program, resource or draw below exists.

## 2026-11-30

Slice 5, objects receive the sun's shadow:

| Piece | How |
|---|---|
| Which passes | an object's base layer-3 pass whose implementation reads the object's lighting, translated with `PixelOptions::sun_receive` (the pass compiles whatever the row holds and a draw takes the shadow only in a Dynamic view; other layers and unlit passes stay retail's program) |
| The shadow | the pixel program rebuilds the fragment's world position as the world's does and scales the diffuse `v0` by `xps_sun_receive`, `1 - share * (1 - S)`, `S` the same cascade lookup |
| The share | `sun_world::direct_share`: the luma of the record's `+0x30` colour over the luma of it and the `+0x10` colour, packed per object into `PixelUniforms::eye[3]` by `object_pixel_uniforms` |
| The resources | the sun's block, cascades and sampler as bind group 3 of the object pipeline (`SUN_RECEIVE_GROUP`), the buffer the world stage writes before its draws, so an object's shadow and the world's agree |
| Where it is off | `LitObjects::set_sun_live` zeroes the share in the ocean's mirror and while the row is not Dynamic; the first person's draws, under their own projection, are zeroed per draw |

A zero share and a block that is off leave the colour exactly retail's. A
pass compiled without the option is retail's program byte for byte.

Slice 6, local lights:

| Piece | How |
|---|---|
| Which lights | `local_shadows::Source::of`: a sphere volume is a sphere light, a frustum (shape code 2) is a cone as `cone_shadows::Cone::of` fits it; any other light has no source. `Candidate::of` adds the brightness and leaves out host lights |
| Faces | a frustum has one face, its `Cone::rows`; a sphere has six, `cube_face` (+x, -x, +y, -y, +z, -z), each a 90 degree perspective a texel wider than its edge |
| No cap | `local_shadows::plan` gives each source its faces in the caller's rank order until the depth array's layers (`max_layers`, the device's limit up to 1024) are used; a source that does not fit is in `Plan::refused`. `cone_shadows::SHADOW_CAP` is Vibey's atlas slots and is not read |
| The rank | `local_shadows::rank`: the distance from the view's eye to the edge of the light's reach (0 inside it) first, then the brighter light, then the lower datum |
| The offer | `Glue::frame_light_items` offers the guest's lights that have a source to their view (`local_shadows::offer`); the view's `WorldPass` takes them when it records |
| The frame | `GpuWorld::sun_frame` (`local_frame`) ranks and plans the offer, names each refused light once with `logging::gap!`, makes the buffers and depth array (`LocalShadowMaps::prepare`) and publishes them for the device (`local_shadows::publish`); `SunFrame::record` draws the faces after the cascades. A view with no sun frame withdraws the last one |
| The depth pass | `SunDepth::record_faces`: the sun's own pipelines, the world's index ranges then the scene's `caster_meshes`; the depth shader's fourth output is the rows' fourth row, `(0, 0, 0, 1)` for the sun's cascades and the depth for a perspective |
| The lookup | `xps_local_lit(light, world, normal)`: the face by the largest axis of the offset from the light, the point offset 1.5 texels along the normal and one towards the light (a texel taken at the point's depth), one comparison through the 2 by 2 filter; a point past the radius, outside its face, or a light with no faces is lit |
| The receivers | a layer-11 receiver that compares a depth map is also compiled with `PixelOptions::local_shadow` (`shadow_look::compile_receiver_local`, `Compiled::local`): each shadow stage is `xps_local_receive(position, xps.eye.w)`, which rebuilds the world position from the sun's block and calls `xps_local_lit`. Its group 1 holds the sun's block (bindings 8 to 11) and the lookup's resources (`LOCAL_RECEIVE_BINDINGS`, 12 to 15, `local_shadows::receive_layout_entries`); the group is kept per publication |
| The sequence | `Glue::shadowed_light` with `local`: layers 11, 14, 12 and 13 as the guest's shadowed light draws them, with no target 9, caster draw or freeze. `RunPass::draws` gives each receiver its light's record by datum (`LocalDraw`, `xps.eye.w` the record plus one); a light with no record, or a view with no frame, draws no receiver and is lit |

A pass compiled without `local_shadow` is retail's program byte for byte,
and retail and Vibey draw the guest's and Vibey's own passes as before.
