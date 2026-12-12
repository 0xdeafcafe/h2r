# Lighting Dynamic's GPU memory: kept buffers, no per-frame churn

Status: Built. Not yet measured on a game run (see "Not verified").
Code: `crates/engine/native-render/src/sun_world.rs` (`caster_meshes`, `SunDepth::face_writes`, `SunDepth::record_faces`), `sun_tiles_gpu.rs` (`SunMesh::refill`, `held_or_new`), `local_shadows.rs` (`LocalShadowMaps::prepare`), `gpu.rs` (`GpuWorld::sun_frame`), `clouds.rs` (`Clouds::apply`), `atmosphere.rs` (`Atmosphere::record`), `live_bounce.rs` (`LiveBounce::plan`), `volumes_gpu.rs` (`Volumes::encode`), `glow.rs` (`Compiled::textures`), `light_toggles.rs` (`ordinal`), `crates/platform/gfx/src/ring.rs` (`SubmissionUploads::resident_uniform_run_with`), `depth_bits.rs` (`DepthBits::convert_region`), `churn.rs` (`totals`). Tests: `gfx::churn::tests`, `gfx::ring::tests`, `gfx/tests/depth_bits.rs`, `sun_world::tests`, `sun_tiles_gpu::tests`, `light_toggles::tests`, `tests/world_layers_gpu/local_shadows.rs`.
Switch: none.

In a settled frame, Dynamic's own passes (the cascades' casters, the local
lights, the clouds and the volumetrics) make no GPU buffer, texture or bind
group. Every per-frame value goes into a kept buffer, written in record
order: the bytes are staged in the submission's upload ring and copied in
ahead of the passes that read them (`SunFrame::writes`,
`gfx::ring::EncoderUploads`), so two views (or two eyes) drawn one after the
other each read their own. A buffer is replaced only when it has to grow.

## How it works

| Per frame | Kept as | Made again when |
|---|---|---|
| Caster meshes (`sun_world::caster_meshes`) | One mesh per game view and object handle (`HeldCasters`); a caster posed as last frame is neither skinned nor written | its triangles outgrow the buffers (`sun_tiles_gpu::room`, a power of two); dropped after 32 calls unused, or on a new map or device |
| Local lights' records and faces (`LocalShadowMaps::prepare`) | Two storage buffers, written whole each frame | the plan outgrows them; `Published::generation` changes only then, so the light passes' receiver groups (`light_gpu`, keyed on it) and the volumetrics' local group stay |
| Local depth array (`LocalShadowMaps::prepare`) | One `Depth32F` 2D array at 1024 squared, at most 64 layers (`local_shadows::BYTE_BUDGET`, 256 MiB); a plan past that keeps its first-ranked lights | the need passes its layers (grown to the need rounded up to a multiple of 8, `local_shadows::grown`), or half of them or fewer were needed for 120 frames (`local_shadows::shrinks`) |
| Baked lightmap layers 1 to 5 (`ProgramSet::sync_baked_layers`) | Each bundle page's red, green, blue, sun and shade textures, while Retail or Evolved draws; the one-texel zero layer under Dynamic, whose arm reads none of them (`bundle_world::layers_needed`) | the Lighting value changes between Dynamic and another (an unchanged value does nothing): read again from the bundle's file (`bundle_world::reread`, which refuses a file whose state hash is not the installed one, logs a gap and keeps the zero layers) and uploaded, then dropped, or dropped; the bundle's groups bound again. The set keeps the path and the state hash, not the bundle's texels |
| Sun cascades (`sun_world::sync_cascades`) | One `Depth32F` 2D array of 3 layers at 2048 squared (48 MiB), and the static cache beside it (48 MiB), while Dynamic draws; a one-texel placeholder otherwise | the first frame of Dynamic builds it, a switch away frees it; each bumps `sun_world::cascade_generation`, and every holder of a group over the array (`Shared::sun_group`, `GpuWorld`'s sun frame, the smoke, `ProgramSet::refilter`) makes it again |
| Sun cascades' static depth (`SunDepth::record`) | A second `Depth32F` array of the same shape (3 layers at 2048 squared, 48 MiB), built and freed with the live array (`SunShared::cache`); each layer holds the static world's depth for the cell its centre was snapped to, and is copied over the live layer each frame. One scroll group over the array (`SunDepth::blit_group_for`) | its sun, lens or anchor step (`sun_world::RowsKey`), the world's vertices, ranges, cutouts or an in-place edit change, the array is made again, a frame's writes were lost, or the centre moves an edge or more (`sun_world::CascadeCache`); a smaller move scrolls the layer instead (`sun_world::scroll`) |
| Local face rows (`SunDepth::face_writes`) | One uniform and group per face slot, written when its rows change (compared bit for bit, so rows holding a NaN match themselves) | more faces than ever before |
| Local face depth (`SunDepth::record_faces`) | The layer itself | its rows, the world (vertices, ranges, an in-place edit, `sun_world::world_edited`) or the revisions of the casters whose sphere meets it change (`sun_world::sphere_meets`, `SunMesh::revision`) |
| Clouds' params and groups (`Clouds::apply`) | One params buffer; inputs groups by depth texture and sky cube; pair groups by history slot and scene colour (four sets at most, `PairCache`) | the targets are resized |
| The cloud shadow map's band (`Clouds::apply`, `cloud_shadow::due`) | One block and group; the band's block is written ahead of the passes | never |
| The atmosphere's four passes (`Atmosphere::record`) | One group per pass, made with the LUTs | never |
| The live bounce's sun map and attached cube faces (`LiveBounce::plan`) | Their `SunDepth` face slots, written through `face_writes` with the plan's writes | more faces than ever before |
| Volumetrics' grid and apply blocks, tile buffer and groups (`Volumes::encode`) | Each view's grid holds both blocks, its tile buffer (sized for the tallest grid) and its groups (`Groups`: froxels, local, tiles, apply), keyed by what else they bind; the blue noise is one buffer a device | the grid is resized |
| The roof map (`LiveBounce::record`) | One texture a BSP, drawn through its own `SunDepth`, whose kept face skips the draw until the world changes | the BSP goes |
| Glow texture groups (`QuadDrawer`) | The last 8 per program, by stage views and wrap | the stages bind other views |
| Resident uniform runs (`resident_uniform_run_with`: the light and object passes) | One slot per run of a pooled submission ring, sized to a power of two; a run whose place another took (a light that came or went ahead of it) takes the fitting slot from up to 16 places ahead | a run outgrows its slot, or no slot near its place fits its layout |
| A frozen shadow map's conversion (`DepthBits::convert_region`, `light shadow freeze`) | The words buffer, params and group of the last 8 conversions, by depth texture and region | the target or region changes |
| A frozen shadow map (`host::shadow::kept_output`) | One texture a light datum and size, written ahead of that light's receivers in draw order; the receivers' group on it (`light_gpu` `shadow_groups`, keyed by its view) stays | the light's map size changes; dropped after 8 presents unused, at most 64 a device |
| Decorator uniforms (`decorators_gpu::bind`) | One run of the submission's arena at dynamic offsets under one shared layout; the arena's group | the arena's ring grows |
| A served cull pyramid (`GpuCull::served_pyramid`) | The pyramid's own group, bound as is by the layer and decorator culls | the pyramid is made again |
| Contact AO's inputs (`ContactAo::encode_with`) | The params block, depth view and both groups a depth target (4 kept); the params copied in from the arena ahead of the passes | the depth target, the half target or the pipelines change |
| Reflections' view rows (`frame_graph::reflections`) | Staged in the submission's arena and copied in draw order | never |
| Particle smoke (`Smoke::kept_shade`, `kept_splat_group`) | The shade's view block and group by target format and depth, the splat groups by particles, sprite and sampler; dropped after 8 views unused | a new depth, format or system |
| World accumulation groups (`ProgramSet::accumulation_group`) | Every group of the last 3 targets a material drew (a view's, the other eye's, one across a resize), by every resource they bind, whatever its page count | a target, page or sampler changes |

A level with no sun (no bundle and no sun in its sky) skins no caster: `GpuWorld::sun_frame` takes the
casters as a closure and calls it only for a frame that draws the
cascades. A world stage that draws nothing drops its writes and says so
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

The report this answers: on the owner's laptop, Ascension under Dynamic
with no bundle grew from 1.4 to 8.6 GB in four minutes, with
IOAccelerator at 4.2 GB dirty over 46k regions, then wgpu failed to wait
for the GPU. That the footprint now holds needs the same run, read through
`host.memory` and the `gfx.churn_*` probes.

A later lab run on Coagulation under Dynamic, a minute apart, read
`gfx.churn_bind_groups` 21,404 to 416,804 (about 110 a frame),
`gfx.churn_buffer_bytes` 103 MB to 1.12 GB, and the live
`wgpu.buffer_count` 12,328 to 13,202 and `wgpu.bind_group_count` 6,312 to
7,573, with one light's number climbing from 34 to 114 in the log. The
fixes above (the numbering's tolerance, the kept atmosphere, cloud band,
live bounce face and depth-bits resources, the shifted resident runs) are
read against that run's numbers; which share of the 110 groups a frame each
removed, and whether the live counts then hold, needs the run again.

## Related

- [dynamic-lighting.md](dynamic-lighting.md): the live sun and the local lights (slice 6).
- [dynamic-live-gi.md](dynamic-live-gi.md): the volumetrics ("Haze and shafts").
- [native-renderer.md](../native-renderer.md): the `gfx::churn` accounting of stages.
