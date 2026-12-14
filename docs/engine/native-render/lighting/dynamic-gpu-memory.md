# Lighting Dynamic's GPU memory: kept buffers, no per-frame churn

Status: Built. Not yet measured on a game run (see "Not verified").
Code: `crates/engine/native-render/src/sun_world.rs` (`caster_meshes`, `SunDepth::face_writes`, `SunDepth::record_faces`), `sun_tiles_gpu.rs` (`SunMesh::refill`, `held_or_new`), `local_shadows.rs` (`LocalShadowMaps::prepare`), `gpu.rs` (`GpuWorld::sun_frame`), `clouds.rs` (`Clouds::apply`), `atmosphere.rs` (`Atmosphere::record`), `glow.rs` (`Compiled::textures`), `light_toggles.rs` (`ordinal`), `crates/platform/gfx/src/ring.rs` (`SubmissionUploads::resident_uniform_run_with`), `depth_bits.rs` (`DepthBits::convert_region`), `churn.rs` (`totals`). Tests: `gfx::churn::tests`, `gfx::ring::tests`, `gfx/tests/depth_bits.rs`, `sun_world::tests`, `sun_tiles_gpu::tests`, `light_toggles::tests`, `tests/world_layers_gpu/local_shadows.rs`.
Switch: none.

In a settled frame, Dynamic's own passes (the moving map's casters, the local
lights, the clouds and the atmosphere) make no GPU buffer, texture or bind
group. Every per-frame value goes into a kept buffer, written in record
order: the bytes are staged in the submission's upload ring and copied in
ahead of the passes that read them (`SunFrame::writes`,
`gfx::ring::EncoderUploads`), so two views (or two eyes) drawn one after the
other each read their own. A buffer is replaced only when it has to grow.

## How it works

| Per frame | Kept as | Made again when |
|---|---|---|
| Caster meshes (`sun_world::caster_meshes`) | One mesh per game view and object handle (`HeldCasters`); a caster posed as last frame is neither skinned nor written | its triangles outgrow the buffers (`sun_tiles_gpu::room`, a power of two); dropped after 32 calls unused, or on a new map or device |
| Local lights' records and faces (`LocalShadowMaps::prepare`) | Two storage buffers, written whole each frame | the plan outgrows them; `Published::generation` changes only then, so the light passes' receiver groups (`light_gpu`, keyed on it) stay |
| Local depth array (`LocalShadowMaps::prepare`) | One `Depth32F` 2D array at 1024 squared, at most 64 layers (`local_shadows::BYTE_BUDGET`, 256 MiB); a plan past that keeps its first-ranked lights | the need passes its layers (grown to the need rounded up to a multiple of 8, `local_shadows::grown`), or half of them or fewer were needed for 120 frames (`local_shadows::shrinks`) |
| Baked lightmap layers 1 to 5 (`ProgramSet::sync_baked_layers`) | Each page of a custom map's bundle: its red, green, blue, sun and shade textures, while Retail draws; the one-texel zero layer under Dynamic (`bundle_world::layers_needed`) | the Lighting value changes between Dynamic and another: read again from the bundle's file (`bundle_world::reread`, which refuses a file whose state hash is not the installed one, logs a gap and keeps the zero layers) and uploaded, then dropped, or dropped; the bundle's groups bound again |
| Sun maps (`sun_world::sync_cascades`) | One `Depth32F` 2D array of 3 layers at 1024 squared (12 MiB) while Dynamic draws: two static layers (the one the block reads, and the one a redraw fills) and the moving map's; a one-texel placeholder otherwise | the first frame of Dynamic builds it, a switch away frees it; each bumps `sun_world::cascade_generation`, and every holder of a group over the array (`Shared::sun_group`, `GpuWorld`'s sun frame, the smoke, `ProgramSet::refilter`) makes it again |
| The static map (`SunDepth::plan`, `sun_world::Planner`) | Its layer, read in place: nothing is copied. The rows of the pass are one 64-byte buffer a layer | the camera nears its coverage's edge, the world's vertices, ranges, cutouts, an in-place edit or the cascade array (`cascade_generation`: a switch to Retail and back makes a new, empty one) change (`sun_world::WorldKey`) or a frame's writes were lost: drawn whole. The sun turns past `REDRAW_ANGLE_DEG`: drawn into the other layer, one band a frame, and swapped in when whole. No sun or moon casting: not drawn at all |
| Local face rows (`SunDepth::face_writes`) | One uniform and group per face slot, written when its rows change (compared bit for bit, so rows holding a NaN match themselves) | more faces than ever before |
| Local face depth (`SunDepth::record_faces`) | The layer itself | its rows, the world (vertices, ranges, an in-place edit, `sun_world::world_edited`) or the revisions of the casters whose sphere meets it change (`sun_world::sphere_meets`, `SunMesh::revision`) |
| Clouds' params and groups (`Clouds::apply`) | One params buffer; inputs groups by depth texture and sky cube; pair groups by history slot and scene colour (four sets at most, `PairCache`) | the targets are resized |
| The atmosphere's four passes (`Atmosphere::record`) | One group per pass, made with the LUTs | never |
| Glow texture groups (`QuadDrawer`) | The last 8 per program, by stage views and wrap | the stages bind other views |
| Resident uniform runs (`resident_uniform_run_with`: the light and object passes) | One slot per run of a pooled submission ring, sized to a power of two; a run whose place another took (a light that came or went ahead of it) takes the fitting slot from up to 16 places ahead | a run outgrows its slot, or no slot near its place fits its layout |
| A frozen shadow map's conversion (`DepthBits::convert_region`, `light shadow freeze`) | The words buffer, params and group of the last 8 conversions, by depth texture and region | the target or region changes |
| A frozen shadow map (`host::shadow::kept_output`) | One texture a light datum and size, written ahead of that light's receivers in draw order; the receivers' group on it (`light_gpu` `shadow_groups`, keyed by its view) stays | the light's map size changes; dropped after 8 presents unused, at most 64 a device |
| Decorator uniforms (`decorators_gpu::bind`) | One run of the submission's arena at dynamic offsets under one shared layout; the arena's group | the arena's ring grows |
| A served cull pyramid (`GpuCull::served_pyramid`) | The pyramid's own group, bound as is by the layer and decorator culls | the pyramid is made again |
| Reflections' view rows (`frame_graph::reflections`) | Staged in the submission's arena and copied in draw order | never |
| Particle smoke (`Smoke::kept_shade`, `kept_splat_group`) | The shade's view block and group by target format and depth, the splat groups by particles, sprite and sampler; dropped after 8 views unused | a new depth, format or system |
| World accumulation groups (`ProgramSet::accumulation_group`) | Every group of the last 3 targets a material drew (a view's, the other eye's, one across a resize), by every resource they bind, whatever its page count | a target, page or sampler changes |

A level with no sun (no bundle and no sun in its sky) skins no caster: `GpuWorld::sun_frame` takes the
casters as a closure and calls it only for a frame that draws the
sun maps. A world stage that draws nothing drops its writes and says so
(`sun_world::writes_lost`); the kept casters and face rows are written in
full on the next frame.

## Interfaces

`gfx::churn::{create_buffer, create_buffer_init, create_texture,
create_bind_group}` count every creation into process totals
(`gfx::churn::totals`), which the memory watchdog reads as the probes
`gfx.churn_buffers`, `gfx.churn_buffer_bytes`, `gfx.churn_textures`,
`gfx.churn_texture_bytes` and `gfx.churn_bind_groups`. They are in
`host.memory`'s `probes`, in `host.memory.gpu`'s census, and in the flight
recorder, so `host.memory.diff` lists a path that keeps making resources
as a grower ([agent-api-host.md](../../../extensions/agent/agent-api-host.md#explain-memory-growth)).
`native.sun_caster_mesh_bytes` is the kept caster meshes' GPU bytes.

To check a running game, read `host.memory.gpu` twice a few seconds apart
under Dynamic with the view still. `gfx.churn_buffers`,
`gfx.churn_textures` and `gfx.churn_bind_groups` stay flat, and so do
`wgpu.buffer_count` and `wgpu.bind_group_count`. Moving the camera or the
casters writes bytes but makes nothing; only growth or a resize adds to the
totals.

## Rules and limits

- A kept buffer is written only through the frame's ordered writes, never
  `queue.write_buffer`, which would land ahead of every pass of the
  submission and give an earlier view a later view's bytes.
- Paths that do not run under Dynamic still make per-frame buffers: the
  Vibey object shadow tiles (`frame_graph::shadows`, `SunShadows::uniforms`).
- The layer passes that sample engine textures make their texture group
  once per views they bind (`FogSet::supply`, `WaterSet::groups_for`),
  not once per run and view of a frame: a scene with refracting or
  glass materials made a group per such pass every frame.
- A kept group holds what it binds alive until it goes: a material's
  accumulation groups keep an old target's texture across a resize until
  four newer keys push it out.
- A light is numbered by its origin (`light_toggles::ordinal`), and an
  origin within `light_toggles::TOLERANCE` of a numbered one is that
  light: a light the game recomputes a few low bits apart each frame
  keeps its number rather than logging a new one every frame.
- The pass counts (`SunFrame::draws`) count a face that is not drawn again.

## Not verified

That the footprint holds on a game run needs one read through `host.memory`
and the `gfx.churn_*` probes, on a custom map with a bundle and on a retail level,
with the view still.

## Related

- [dynamic-lighting.md](dynamic-lighting.md): the live sun and the local lights (slice 6).
- [dynamic-live-gi.md](dynamic-live-gi.md): the sky and atmosphere.
- [native-renderer.md](../native-renderer.md): the `gfx::churn` accounting of stages.
