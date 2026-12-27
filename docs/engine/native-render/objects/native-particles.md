# Native particles and effect geometry

Status: Built. The Rust particle walk publishes guest particles as births for the frame graph's slot 9 GPU particle stage (`native_particle_walk::take`, `native_particle_systems::accepts`). A refused walk is a gap, logged once by name and `prt3` tag, counted by name in `render.stats`' `effects.particles`, and draws no particles. The ribbon stage draws contrails and billboard items for light volumes, trails and lens flare reflections. The weather and material-strip leaves panic by name when reached from an owned caller. Pixel parity and timing are not verified.
Code: `crates/engine/render-bridge/src/native_particles.rs`, `native_effects.rs`, `native_billboards.rs`, `crates/extensions/game-render/src/native_particles_glue.rs`, `native_particles_admission.rs`, `crates/engine/native-render/src/particles.rs`, `particle_system.rs`, `particle_definition.rs`, `particle_compute.rs` (`particle_common.wgsl`, `particle_compute.wgsl`, `particle_draw.wgsl`), `particle_light.rs` (the sun on blended particles and their smoke's shadow), `effect_geometry.rs`, `effect_immediate.rs`, `ribbon_draw.rs` (`particle_draw.wgsl`'s strip entry points), `effect_bitmaps.rs`, `frame_graph/ribbons.rs`, and `crates/extensions/game-render/src/native_effect_items.rs`. Tests: `crates/engine/render-bridge/tests/native_particles.rs`, `native_render::particle_light::tests` (the draw module with the sun validates; the gate, the factors and the dials), `game_core::hot_glue::tests` (`particle.sun`, `particle.shadow`), `render_bridge::native_effects::tests`, `crates/engine/native-render/tests/particles_compute_gpu.rs`, `render_bridge::native_billboards::tests`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

On the admitted path the guest keeps all particle, beam and contrail simulation, property evaluation and geometry construction; the stage reads the completed geometry and replaces only the draw packet. A GPU particle system ("GPU particle systems" below) holds its particles in GPU buffers and updates and draws them there. Part of [native-renderer.md](../native-renderer.md).

| Producer | Guest entry | Native admission |
|---|---|---|
| Particles, beams | `0x002243c0` via emitter `0x0023ed30` | GPU particle births from the Rust walk |
| Contrails | dynamic entry `0x0004b220`, builder `0x00042cf0` | Completed triangle strip |
| Effect quad | `0x00052040`, builder `0x00052020` | Four-vertex strip, fan or quad |
| Light volumes (`MGS2`), trails (`tdtl`) | `0x0004f010`, `0x000508d0` via `0x0004f7e0` | Billboard items (`native_billboards`) |
| Weather | `0x00037a60`, `0x000391f0` | Named refusal at the immediate leaf |
| Material strips | `0x00244610`, `0x002be650` via `0x0019f680` | Named refusal at the immediate leaf |
| Lens flare reflections | `0x0002e9e0`'s loop, `0x0002f023` | Billboard items (`native_billboards`) |
| Lens flare visibility | `0x0002e540` | `native_flare_query` (Rust count pass) |

## How it works

### Particle boundary

Code evidence from the owner's executable, inspected with `h2 disasm`:

- `0x00174420` updates particle/effect state while rendering. It is **never
  skipped** here (R2's answer makes it in Rust, retire-d3d-r2.md); neither are property evaluation or emitter iteration.
- `0x002243c0` sets up the particle material, selects the vertex program
  through `0x0023ea80`, then walks particles with callback `0x00224550`.
- `0x00224550` evaluates colour, alpha, rotation, size and sprite windows;
  `0x00224cd2` calls `0x0023ed30` with eight stack words and an EBX pointer.
- `0x0023ed30` writes dynamic attribute registers selected at
  `0x00470a3c..0x00470a58`, then one four-corner quad. The two-float writes
  reset z/w to 0/1. Packed colour is little-endian RGBA, **not** ARGB.
  `0x0023ecd0` initializes the register assignments; we read the live
  assignments and refuse overlaps or register 0 rather than copying that
  table. `0x00470a38` gates emission.
- The Rust walk evaluates the callback's inputs and stages particle births.
  See [Walking a system's particles](#walking-a-systems-particles) for the
  batch and refusal rules.

### Contrails and other effects

- `0x00042b20` enumerates contrail records and channels. `0x00043740`
  queues a sorted entry through `0x0001e5e0`, with material setup
  `0x00043720`, builder `0x00042cf0`, stride 24 and two vertices per point.
  The sorted handler `0x00035b00` runs the setup, selects the declaration
  and invokes `0x0004b220`. The native views run neither the walk (slot 9,
  `0x0002c18d`, mask -13) nor the handler: `one_frame::effects` makes both
  ([Contrails, light volumes and lightning in the native
  views](#contrails-light-volumes-and-lightning-in-the-native-views)).
- `0x00042cf0` retains ownership of ribbon construction: camera facing,
  endpoint fading, curve evaluation and point state. The native decoder
  checks its completed bytes, with a live FLOAT3/FLOAT2/D3DCOLOR layout at
  offsets 0/12/20. Register locations come from the live declaration.
  Packed BGRA goes to GPU vertex fetch unchanged. Triangle strips retain
  vertex order, duplicate/degenerate points and strip topology.
- `0x0004b220` receives stride in ECX and mode, primitive index, vertex
  count, builder and context on the stack. Only mode zero is admitted.
  The primitive index is resolved through the live table at `0x0043fdc0`;
  it is not assumed to be the NV2A topology. Its push-size limit is checked
  before allocation. Where the guest helper runs, its callback and
  allocator run; for the native views' contrails `one_frame::effects`
  makes the helper's work without the allocator (the push reserve is a
  D3D gap there) and runs only the callback.
- `0x00052040` calls the same upload helper with builder `0x00052020`,
  which copies four 20-byte FLOAT3/FLOAT2 vertices. These effect quads are
  admitted only with a proven declaration and strip/fan/quad topology.
  No semantic label such as lens flare is inferred from this helper alone.
- Effect-event beams pass through `0x00179e80` → `0x00156b60`; the sorted
  and direct beam render paths reach `0x00157020`, whose call at
  `0x0015743d` uses the same `0x0023ed30` emitter as particles. They share
  the particle decoder and admission without skipping the beam parents.
- Other effect builders and unsupported declarations remain D3D-owned.
  The lens, MGS2 and tdtl leaves and the remaining refusals are catalogued
  below; admission is per draw, never an entire effect-event handler.


### Bound admission contract

`game::native_particles_glue::install()` installs the effects and particle
walk hosts. Material hooks capture the particle and contrail setup inputs.
The particle walk publishes GPU particle systems. The dynamic upload hook
reads the completed contrail stream and adds it to the open view's effect
items.

### Billboards

The billboard leaf `0x000480a0` (one four-vertex strip, screen facing,
its material the device state its caller set) has two callers, both
Rust (`render_bridge::native_billboards`); the leaf and the callers'
material setups never run.

| Guest | Rust | Item |
|---|---|---|
| `0x0004f7e0(ecx bitmap, samples, count, image, cos, sin, chain, option, depth)` (`ret 0x20`), from the light volume `0x0004f010` and the trail `0x000508d0` | `sprites`: one billboard a sample (stride `0x18`: position, two sizes, colour), the larger size its width, turned by words 3 and 4; with `chain` (the trail's), `chained`: see below; the bitmap and image by `material` (see below) | `Billboard`, `BillboardPass::LightVolume`, blend mode 3 |
| `0x0002e9e0`'s reflection loop, from `0x0002f023` (`FLARE_REFLECTION_DRAW`) to the billboard call's return `0x0002f24c` | `reflection`: the bitmap the lens tag's (`+0x24`), the image the reflection's (`+4`), depth tested by its flag bit 3 | `Billboard`, `BillboardPass::Reflection { secondary }` |

The one frame makes the reflection loop in Rust (`render_bridge::flare_pass`): at the end of a late game view's post it resets the late list (`0x004c19c0`, `0x004c1a04`), walks the view's active class 0 to 3 flares as the walker `0x00020bb0(view, 0xf, 0, 0, 0, 0x0002e9e0)` does, and ports the callback's culls and per-reflection set-up (visibility `0x00020d80`, the spin `0x0002f2d0`, the lens's functions through `engine::screen_effects::{property_at, function_at}`). Each reflection that survives is a `ReflectionFrame` turned into a billboard item of the open view by `native_billboards::reflection_billboard`, the code the hook at `0x0002f023` also uses. Tests: `flare_pass` `the_passs_reflections_and_glows_reach_the_frame`, `frame-scene` `a_flare_reflection_reaches_the_views_frame`.

```mermaid
flowchart LR
  LV[0x0004f7e0 call] --> S[sprites]
  RF[0x0002f023 site] --> R[reflection]
  S --> P[scene_step::push_effect]
  R --> P
  P --> E[slot 9 ribbon stage]
  P --> L[late ribbon stage, after the post passes]
```

`frame_graph/ribbons.rs` makes each billboard's corners on the view
camera's right and up (`ribbon_draw::billboard_vertices`) and draws it
with the contrails' pipeline. A light volume draws in slot 9; a
reflection in the view's second ribbon stage, after its post passes,
where the flare pass draws: the flare combiner (`s (1 - v) t^6 + v t`,
alpha the vertex alpha, `s` register 8) is `StripDraw.mode.z` of
`particle_draw.wgsl`'s strip draw. The bitmap is decoded from the
running map by the effects' host (`Host::register_bitmap`).

The leaf binds its bitmap at `0x0004f831`..`0x0004f857`
(`native_billboards::material`). A layer's bitmap (ECX, the light volume
layer's `+8`) binds through `0x00014560`. A layer with no bitmap (-1),
such as the bolt bodies of the plasma pistol, needler, Covenant turrets
and Sentinel Enforcer rockets, and the Pelican, Phantom, Spectre and
Wraith thrusters and vents, binds the rasterizer data's glow
(`[[0x00485a80] + 0x34]`, `rasterizer\glow`,
`tags_material::RASTERIZER_GLOW`) through `0x00014480`. Both wrap the
image (word 2) by the bitmap's image count (`bitm +0x44`, `idiv`, so the
remainder keeps the image's sign). Tests: `native_billboards::tests`
(`a_layer_with_no_bitmap_draws_the_rasterizers_glow`,
`a_binding_the_leaf_cannot_make_is_named`).

A chain (`0x0004f87b`..`0x0004f9e5`) is one sprite a pair of samples.
For each pair, the leaf:

- calls the guest's sample maker `0x000501e0` (ECX the first sample, ESI
  the sample it makes, DL word 6);
- takes the direction from the first sample to the second, normalised
  unless shorter than `[0x0045dbdc]` (the length is the x87's, in `f64`;
  the divide is SSE);
- projects it with `0x00030830` (ECX `0x004b9e14`, EDX the made sample,
  the matrix `0x004b9ecc`);
- turns the sprite by the cosine and sine of the projection's angle
  (`fpatan`, in `f64`), or (1, 0) when it does not project.

The made samples, the direction and the projection sit in the leaf's
frame below its return address, as the guest's do. The leaf is an async
entry (`native_light_volume_sprites`) so it can make those calls. Tests:
`native_billboards::tests`
(`a_chain_makes_a_sprite_of_each_pair_turned_along_it`,
`a_chains_direction_is_normalised_unless_shorter_than_the_least`,
`a_chain_longer_than_the_frame_is_refused`).

Gaps, logged once by name (`light volume sprites: <cause>`): the
depth-faded sprite (`0x000484b0`); a layer with no bitmap when the
globals have no rasterizer data (`default_bitmap_no_rasterizer`, where
retail's read faults) or its glow is unset (`default_bitmap_unset`,
where retail draws with the texture the stage held); a bitmap with no
images (`bitmap_no_images`) or an image that wraps below zero
(`image_negative`), where `0x00137550` finds none and retail keeps the
stage's texture; a chain of more than 256 samples (`chain_count`, more
than the leaf's frame holds); a bitmap that does not decode; no open
view.

Counters (`render.scene`): `scene_effect_sprites_pushed` (billboards
the leaf pushed to the open view), `scene_effect_sprites_glow` (of
those, the ones drawn with the rasterizer's glow) and
`scene_effect_sprites_refused_<cause>` (calls that drew nothing, by the
cause's first word, such as `depth_faded` or `default_bitmap_unset`).

### Additional immediate effect leaves

`native_effects` observes begin and end sites for the weather layer,
weather particles and material-strip leaves. An owned caller reaching a
leaf with the effects host installed panics with the site name.
`engine`'s `point_shapes::no_effect_leaf_site_is_a_calls_continuation`
checks every site of `scene_effects::EFFECT_LEAVES` against the retail XBE.

### Effect-handler census and remaining refusals

This census follows both calls to the common sorted-entry allocator
`0x0001e2d0` and producers that allocate entries directly. Entries are
0x70 bytes with handler at +0x20 and data at +0x24. It is not a blanket
claim that every runtime callback is known. The shared sorted dispatcher
is unchanged; each owned leaf executes at its original position.

| Handler / producer | Evidence and disposition |
| --- | --- |
| Particle `0x002243c0` | Material and particle iteration reach the existing `0x0023ed30` decoder. Parent and `0x00174420` writes remain guest-owned. |
| Sorted beam `0x00156e10` | Producer `0x00156b60` also queues direct-layer callback `0x00156fe0`. Both call `0x00157020`. Its only geometry emission is `0x0015743d` → `0x0023ed30`; there is no separate unresolved beam draw in this helper. Property evaluation and material/program selection still run. The native views do not dispatch its rows: a gap (`one_frame: sorted effect beams`). |
| Sorted dynamic `0x00035b00` | Producer `0x0001e5e0`, used by contrails. Exact builder `0x00042cf0` admitted; others give `UnownedDynamicBuilder` or `DynamicDeclarationOrMode`. In the native views the handler is Rust (`one_frame::effects::draw_contrail`). |
| MGS2 `0x0004f010` | Producer `0x00042850`; reached by effect parts, object attachments and lights. Evaluated volume elements feed shared billboard helper `0x0004f7e0`, admitted per leaf. The native views call it per row from `one_frame::effects`. |
| tdtl `0x000508d0` | Producer `0x000429a0`; reached by attachments/lights. Curve/state updates precede `0x0004f7e0` (a chain, `0x00051648`); they remain guest-owned. The native views call it per row from `one_frame::effects`. |
| Geometry `0x00041020` | Producer `0x00041040`; the transparents stage owns this handler and its `0x0004cbf0`/`0x0004d0b0` callbacks. No particles-stage hook is installed here. |
| Layered geometry `0x00041cc0` / `0x000423c0` | Producers `0x000420a0` / `0x00042760` queue camouflage and hologram. The object layers own their planned ranges, and the transparents stage records remaining standard indexed ranges at their guest layer targets. |
| Material callbacks `0x00244610` / `0x002be650` | Generic producer `0x00041490`, material callback `0x000d4bc0`, geometry callbacks `0x00244470` / `0x002be5d0`. Both reach `0x0019f680`: admits its completed triangle strip, preserving ring/outline construction, material evaluation and degenerates. |
| Other callbacks queued by `0x00041490` | Handler pointer comes from stack +0x18 at entry; data-driven registration through `0x000d4d85` may supply others. `UnownedMaterialCallback` for a handler outside the two researched wrappers. No guessed semantic type or ownership. |
| Wrapper `0x00048e40` | Producer `0x00047870`. Its sole statically found caller, `0x001160b3`, is the antenna draw `0x00116080`: the last slot of the `ant!` row in widget table `0x00467498`. That caller supplies callback `0x0024dc50`, a bare `ret 8` with no geometry. `native_effects::wrapper_callback` owns it as `Antenna`: nothing to draw on the GPU, nothing left on D3D. The wrapper's layer setup (`[0x004670bc]`, `0x00016b10` on `0x00485b48`) still runs in the guest. Any other callback, or an unreadable entry, is `unimplemented!("particles: the callback wrapper ...")`. |
| Four-vertex builder `0x00052020` | Called through `0x00052040` and the existing dynamic-upload adapter; covered without assigning an unsupported effect-family label. |

The material strip's publication/finish pair is `0x0019fc3e/0x0019fc40`.
At publication, the saved caller at stack +0x40 must be `0x002445fa` or
`0x002be647`. The draw must be a resolved triangle strip with an even
count of at least four vertices and the same validated immediate register
declaration as billboards.

The guest still publishes END and restores its
render state afterwards. Other callers give `UnownedCaller`.

#### Lens flares

Lens flares use a separate queue: `0x0002dba0` → `0x000209b0`, populated
from sky, object attachments, lights and effect parts. Pass `0x0002dd30`
invokes callback `0x0002e540` through `0x00020bb0` with query work enabled;
that walker call is Rust (`native_flare_query`, [d3d-visibility.md](../../../graphics/d3d-visibility.md),
"The query in Rust"), so the guest's query fan never runs.

Reflection pass `0x0002df00` invokes `0x0002e9e0` with counting disabled.
Its reflections are billboard items ("Billboards").

#### Weather

Weather is a BSP weather-palette path, not one of the effect sort-list
handlers. The palette is `sbsp+0x84`, stride 0x88, weather datum +0x24;
cluster weather selection is +0x76. All updates, exclusions and cluster
selection stay in the guest.

The plates of the layer block (+8/+12) are read in Rust
(`scene_extract::weather::extract_clusters`, over the portal flood's
visible clusters) and pushed into the view's effects as
`EffectItem::WeatherPlate`, so they reach the frame with the view's scene.
`native_decals::register_plates` registers each layer's bitmap for the
effect stage (`native_render::effect_bitmaps`); one the host cannot decode
is not registered, and the ribbon stage logs it once and draws no plate.

The ribbon stage draws the plates in slot 9, in their place among the
view's effect items (`frame_graph::ribbons`). `native_render::weather_scene::placed`
runs the guest's placement (`weather_place`, kind 3, with the depth scale
and limit the plate carries), the state function's result and
`weather_quad::quad`. A refused plate is not drawn, as the guest does not
draw it.

A placed plate is one four-vertex strip of `PLATE_STRIDE`
(pixel position and the three layers' coordinates) through the ribbon
pipeline's plate entry points (`particle_draw.wgsl`, `vs_strip_plate`,
`fs_strip_plate`; `ribbon_draw::RibbonDraw`): blend `ONE / INVSRCALPHA`,
no depth write, alpha test `GREATER 0`, drawn where the scene's depth is
greater than the sheet's W-buffer value. The sheet stands at the
placement's near end (`render.effects` `depth`, in world units).

The fragment runs the guest's combiner: the definition
`weather_place::kind3` builds (60 words at `0x00484f68`, zeroed first, eight
stages, four `PROJECT2D` texture stages), read back by
`weather_fade::PlateCombiner::of` into the plate uniform. Stage 0 is
target 3, the depth buffer read as `A8R8G8B8`; the ribbon stage records
it from the scene depth (`fog_quad::DepthWords`, `a` bits 23..16, `r`
15..8, `g` 7..0) before its pass and binds it at binding 10. Stages 1 to
3 are the layers.

```
near16 = floor(near * 65536)          near = extent[0] / scale
d16    = scene depth word >> 8        (a, r bytes)
fade   = clamp((d16 - near16) * far / 65025, 0, 1)   far = scale / (extent[1] - extent[0]), cap 128
cover  = 1 - (1 - t1.a tint.r)(1 - t2.a tint.g)(1 - t3.a tint.b)
out    = (fill * fade * cover, fade * cover)
```

The combiner does the subtraction a byte at a time (stage 2's mux is the
borrow) and scales by the far end's level `n` (`2^n >= far`): stages 4
and 5 double or quadruple `r1.a` to `2^(n-1)`, stage 6 adds the low
byte's term (`hi = far * 256 / 2^n`, `lo = far / 2`, each a byte) and
doubles. Every stage holds `[-1, 1]`. `PlateCombiner::fade` and `shade`
run the same steps on the CPU, and `weather_fade`'s tests hold them to
the ramp above. So the misty rain is 0 at the sheet and thickens to full
over `extent[1] - extent[0]` world units beyond it, with no edge where
the sheet stands. `pass.weather` skips the plates alone.

The shader reads only the vertices' pixel positions. The guest's layer
coordinates are affine over the sheet (`-size` to `size`), so the plate
uniform (`ribbon_draw::plate_uniform`) carries each layer's coordinates at
the sheet's centre, scrolled and taken into `[0, 1)`, and half its span
(`weather_scene::layer`, in `f64`), plus the viewport.

A fragment
computes its coordinates from its place in the viewport and samples with
that one-pixel gradient (`textureSampleGrad`), so every pixel of the sheet
samples the same mip. Interpolated coordinates with the 2x2 quad's
derivative sampled another mip in 2-pixel stripes on Apple's 32-pixel
tile grid in the strip's second triangle on Delta Halo (lab jobs 0024,
0026); `ribbons_gpu::a_weather_plate_samples_one_mip_over_the_whole_sheet`
holds the sheet to one value. The combiner and the scroll-and-size
mapping of the coordinates are read from the definition words, not
compared with the guest's pixels.

| Block | Stride | Update | Draw |
|---|---|---|---|
| +8/+12 (layer) | 0x3a8 | `0x00037260`, in the loop around `0x00036e32` | `0x00037a60` |
| +0/+4 (particles) | 0x8c | `0x00038450` | `0x000391f0` |

The particle draw selects PointList or LineList from its mode field
(+0x6c); admission uses the actual resolved primitive. Rain and snow names
are not a reliable mode decoder: the repository's Live weather viewer
infers them from palette and tag labels. Admission therefore covers
rain and snow **line draws**, while any rain or snow **point draws**
refuse with `WeatherPointRasterization`. Nothing assumes all snow is one
mode or all rain another.

Other named admission refusals are `MissingColorTarget`,
`MissingDepthTarget`, `UnsupportedClip`, `GlyphFiltering`,
`UnresolvedState`, plus renderer `State`, `Shader` and `Geometry`.
Preparation uses the live shader, textures and state on each copy; it
never substitutes an approximate material. Diagnostics are bounded and are
not replacement receipts.

### Contrails and effect quads

The sorted contrail handler's draw (`0x0004b220`, builder `0x00042cf0`, 24-byte vertices) is cut at `EFFECT_PUBLISH`, where its generated stream is complete: `native_effect_items::draw` reads it (`effect_geometry::read_generated`) and pushes a `frame_scene::effect::Ribbon` into the open view's effects (`scene_step::push_effect`), with the material the contrail setup `0x00043720` left (`effect_materials::take_contrail_inputs`: bitmap, image, blend mode, flags). The bitmap's image is decoded from the running map once and registered under its datum and image (`native_render::effect_bitmaps`). The guest's draw does not run.

`frame_graph/ribbons.rs` gives each game view with such items one stage in slot 9, right after the particles, at the same place ([Effects in the sorted order](#effects-in-the-sorted-order)). It draws the items in the guest's order, each as one triangle strip of its own vertex bytes (`ribbon_draw`). A stage's records pack every item's draw uniform into one uniform buffer (each at the device's uniform offset alignment) and every strip into one vertex buffer (`ribbons::Pack`), so a record makes three buffers whatever its item count, and each item binds and draws its own range: culling off, colour write RGB, depth tested `LESSEQUAL` against the guest's W-buffer value and not written, no alpha test, the blend factors and operation of the setup's blend mode (`0x000142f0`'s tables).

Mode 10 blends nothing. Modes 8 and 9 blend by the device's blend colour, which no effect tag carries (`0x000142f0` sets only the factors) and no disc contrail takes ([the note](../notes/2026-11-28-effect-leaves.md)): they are refused by name (`blend_constant`).

The material block's flag bit 1 selects the three-stage combiner: the bitmap's colour squared twice, then blended to the bitmap by the vertex colour (`(1 - v) t^4 + v t`), with alpha as the two-stage combiner's. The combiner is stage 0 (the bitmap times the vertex colour) plus the stage the mode adds (`contrail_material::material`).

Modes 0 and 7 take alpha from the vertex alpha too, 1 and 5 fade the colour to white by it, 2 to grey, 3, 4, 6 and 7 multiply the colour by it.

The map flags set the sampler (bit 0 point filter, bit 1 clamp U, bit 2 clamp V).

Refused by name, as a panic: modes 8, 9 (`blend_constant`) and 11 (`blend_mode`), a bitmap that does not decode, a contrail with no setup's inputs, and an effect quad that is not the UI's inline rectangle (the HUD's own, `native_hud::ui`). The image has no other effect-quad producer: the builder `0x00052020` is passed at one site, `0x00052cd3` in `0x00052040`, whose callers are the UI's.

The stage also draws `EffectQuad` items (20-byte vertices, white); no producer pushes one, as the image makes no effect quad outside the UI. The ribbons draw with the particles, at the effects' place, not each at its own key.

### Walking completed emission inputs

The particle walk publishes batches of births or panics with the refusal
name. Contrails run their original builder before the hook at `0x0004b28c`
reads the completed stream.

### GPU particle systems

A system's particles live in GPU buffers for their whole life. The CPU
stages births and records three dispatches (an update) or one (a mirror)
and one draw a frame; it never
reads a count back or writes a vertex
(`native_render::particle_compute`, records in `particle_system`).

| Buffer | Holds |
|---|---|
| particles, two | 160-byte `Particle`: state, then what the update evaluated for the draw. They swap each update |
| scan, blocks | each particle's place in its block (bit 31 alive), each block's total then offset |
| counts | `Counts`: `count`, `old`, `alive`, `spawned` |
| indirect | the next update's dispatch (`args::UPDATE`), this scatter's (`args::SCATTER`), the draw (`args::DRAW`: 6 vertices, `count` instances) |
| spawns, step | births and `dt`, written through the queue at `update`, or staged in the submission's upload arena and copied in encoder order at `mirror_staged` |
| definition, sprites | the `Definition` uniform and its `Sprite` table |

```mermaid
flowchart LR
  E[emit: births staged] --> U
  U[update, indirect: age, kill, integrate, evaluate; workgroup scan] --> O
  O[offsets, one workgroup: block offsets, births that fit, counts, indirect args] --> S
  S[scatter, indirect: survivors in order, then births, evaluated] --> D
  D[draw_indirect: an instance a particle, read from the buffer]
```

- **Order.** Survivors keep their order and births follow them, so blending
  is stable from frame to frame. A system holds at most `MAX_CAPACITY`
  (65,536) particles: the block scan is one workgroup of 256 block totals.
  Births past the room the survivors leave are dropped.
- **Integration.** `age += dt`; a particle with `age >= lifetime` dies.
  Otherwise `velocity = (velocity + gravity * dt) * max(0, 1 - drag * dt)`,
  then `position += velocity * dt` and `spin += spin_rate * dt`. Births are evaluated, not aged, on the
  frame they arrive, at their `Spawn::age` (0 for a new particle).
- **Mirror.** `GpuParticles::mirror` keeps no survivor: the system is the
  staged births alone, a mirror of particles the guest owns. With nothing
  to age or compact it is one kernel, `mirror`, dispatched directly for
  the births: each birth evaluated into the other particle buffer, and the
  counts and indirect arguments as `offsets` writes them with none alive.
  An update after it ages the mirrored particles as survivors. Its births
  come from the guest's walk, answered in Rust ("Walking a system's
  particles" below).
- **Evaluation** is `0x00224550`'s, as `engine::particle_emission` models
  it, with the tag function baked:

| Step | GPU form |
|---|---|
| inputs | `Input`: life (age over lifetime), age, four random lanes fixed at birth, one, zero, spin (the phase `spin` in turns, wrapped to 0..1 as `0x002490f4` does), four held lanes fixed at birth ([Held guest inputs](#held-guest-inputs)) |
| property (`0x00246cd0`) | two 16-sample curves (the function at range 0 and 1), lerped by the range input; `map` clamps to 0..1 and maps to `lo..hi`; modifier adds or multiplies another input |
| colour (`0x00246d80`) | the same function's value into an 8-stop gradient |
| alpha, colour | alpha times `tint.x`; RGB times `tint.yzw` and, with flag `0x180`, the particle's packed tint; clamped, packed RGBA (`pack4x8unorm`) |
| rotation | property times `angle_scale`, plus `spin` with flag `0x2000` |
| window, corners | flag `0x10000`: the definition's (`+0xac`; `+0x9c` is origin and extent `(x, y, w, h)`, so `(-1, -1, 2, 2)` spans -1 to 1 and the GPU holds it as `(x0, y0, x1, y1)`). Otherwise the sequence (`sequence_first`, plus the word's high half modulo `sequence_pick` with flag `0x10`), frame `t = frame property * frames` (less one with flag `0x8`), its sprite and the next, blended by `t`'s fraction unless flag `0x20`; corners from the registration point and each frame's aspect |
| flips | flags 2 and 4 with the particle's word bits 0 and 16 |
| size | property times `size_scale` |

`particle_definition::definition(tag, sheet, image)` builds the
`Definition` from the `prt3` tag, the bitmap's sprite sequences (`Sheet::of`,
a type 3 bitmap) and the values the guest reads from its image:

| Tag (`prt3`) | `Definition` |
|---|---|
| `+0` flags, `+2` (one u32) | `flags` |
| `+8`, `+0xa` | `sequence_first`, `sequence_pick` (at least 1) |
| `+0x1c` colour | `colour`: curves, and the function's colour stops sampled at the 8 gradient stops |
| `+0x2c`, `+0x3c`, `+0x4c`, `+0x5c` | `alpha`, `size`, `rotation`, `frame`: the function at range 0 and 1 over 16 samples, `lo`/`hi` its output range, `map` unless its output is raw |
| property `+0`, `+2`, `+6` | `input`, `range`, `modifier_input`: guest input 0, 1, 2, 3, 14, 15 to life, age, random 0 to 3; 11 to spin; 4 to 10, 12, 13 to a held lane (`held`) |
| property `+4` | `modifier` (add, multiply; else none) |
| `+0x98` | checked: every input a property reads that the GPU computes is in the mask |
| `+0x9c`, `+0xac` | `fixed_corners`, `fixed_window` |
| bitmap sequences | `frames`, `sequences`; `Sheet::sprites` the table |
| image `0x0043f17c`, `0x004123ec` | `angle_scale`, `spin` |

An input the function's value does not depend on reads `Zero`. The
emitter's and movement's `tint`, `size_scale`, `gravity` and `drag` are
one and zero for the system's owner to set. `Refused` names the tags with
no exact GPU form: an input the GPU neither computes nor holds (16 up,
negative) or one it computes that the mask leaves uncomputed, more held
inputs than four lanes (`held_lanes`), a function of the age that does
not hold its value past 1 (only identity and transition do), a wave or
shape not in the tables, a missing or unparsable function the callback
reads. Flag `0x180` scales the colour by `BYTE * 255 * TINT` (`0x0045dbb4`, `0x0045dc0c`: the callback's `(c * BYTE) * TINT`, 2.0 on the disc), carried in the definition's tint rgb and folded into the callback's by `particle_mirror::owned`. Sequences of different sprite counts share a stride of the longest (`Definition::frames`), each sprite holding its sequence's own count in `_pad.x` for the callback's `k % count`; an empty sequence has count 0 and keeps the default window. An input the GPU lacks is
counted as `input_the_gpu_lacks_16`, else `input_the_gpu_lacks_other`. Two bakes are approximate: a ranged function whose sets leave
0..1 is clamped after the blend, not per curve, and three or four colour
stops fall between gradient stops.

#### Held guest inputs

`0x00248df0`'s inputs 4 to 10 (the system's age `+4` and phases `+0x28`,
`+0x2c`, the location's emission `+0x1c`, the game clock, the effect's
scales `+0x6c`, `+0x70`) and 12, 13 (the particle's direction against the
view, times its angle, wrapped) are not the GPU's to compute. A mirrored
particle carries them as the guest has them at the callback: the block's
cached inputs (`Emitted::inputs`) into `Spawn::guest`, in
`particle_system::HELD_INPUTS` order. The definition holds up to four
(`Held`): the baker gives each one a property reads a lane
(`Input::Held0` to `Held3`) in the order it reaches them, and the scatter
copies the birth's slot into `Particle::held`. A held value is the
guest's, so the `+0x98` mask is not checked for it.

The baked curve spans 0..1. A held input that is the argument of a
function that does not hold its value past 1 (not identity, transition or
constant), and is not 12 or 13 (wrapped, so in 0..1), sets its lane's
`Held::bounded` bit: a frame whose birth holds a value outside 0..1 there
(`particle_mirror::beyond_the_curve`) is refused for that frame,
`held_beyond_the_curve`, not kept (the system's emitter-fade alpha splines
over the system's age, which is seconds when the effect's duration is not
positive, `0x17add0`).

Input 11 is the particle's spin phase: `0x00248df0` case 11 wraps the
particle's `+0x38`. The phase is random 0..1 at birth (`0x002481bc`), and
the update adds `+0x34` times `dt` (`0x00247307`), `+0x34` being the
emitter's `+0x38` property over 360 (`0x00249b10`): degrees a second as
turns. `Particle` and `Spawn` carry it as `spin` and `spin_rate`. A
mirrored birth's `spin` is its cached input 11, already wrapped, and its
`spin_rate` zero; a guest phase that wraps to exactly 1 reads 0 on the GPU.

The draw (`ParticleDraw::draw`) is the entry a render pass calls: it binds the system's current buffer, the `View` uniform (clip from world, the billboard's right and up, the eye), the sprite texture and the system's `Definition` (for its `look`), and records one `draw_indirect` at `args::DRAW`. The vertex shader expands six corners with the D3D diagonal, scales by size, turns by rotation, lays the corner on the quad's two axes ([Orientations](#orientations)) and samples both frame windows; the system's `Blend` ([Templates](#templates)), depth tested, written only by `AlphaTest`. `ParticleDraw::w_buffered` tests the guest's W-buffer instead of the clip's z: the `View`'s `w_row` and `depth` (full scale, clip range, floor and clamp flags) give each fragment the depth the guest's programs store (`fs_w` and its program variants, [R2's particle mirror](../../../graphics/retire-d3d-r2.md#r2s-particle-mirror)).

**Depth from the vertex stage.** `fs_w` writes `frag_depth`, which keeps a GPU from testing depth before the fragment shader runs: every covered pixel is shaded, including those behind a wall. A blend that writes no depth (every one but `AlphaTest`) has a second pipeline, `vs_early` with the plain fragment, which `ParticleDraw::draw_with(.., early)` takes when `particle_system::early_depth` holds: the system is `orientation::VIEW` and the view's `w_row` has no component along `right` or `up` (`View::w_is_flat_across_facing_quads`, to a millionth). The quad then lies at one view depth, so the W-buffer value is the same at every pixel; `vs_early` computes it once with `w_depth` (the function `w_stored` uses: held to the clip range, floored, over the full scale) and stores it as clip z over clip w, which the hardware tests `LESSEQUAL` before shading. The matrix's own z clip and the W clip range, which cull a quad's fragments in the other path, cull the whole quad here (every vertex is sent outside). The axis orientations tilt the quad, so their W varies across it and they keep `fs_w`. The two paths decide alike except within one depth step of the stored depth, where the vertex path's `d * w / w` and the fragment's per-pixel interpolation differ by float noise. Each pipeline has bind groups of its own (the vertex-only view gives it another layout), built in `bind_frame`. Tests: `particle_system` `the_early_depth_decides_as_the_fragments_per_pixel_depth_does` (CPU: every corner of sample quads against the centre, decisions against buffers either side, four camera poses), `only_a_depth_free_camera_facing_system_takes_the_early_depth`; `particles_compute_gpu` `the_vertex_stage_depth_draws_the_pixels_the_fragments_depth_does` (the same picture by both paths, every depth-free blend, over a depth buffer the squares fall either side of).

#### The per-view update

The walk is reached through a system's per-view update `0x00174420`, which
the guest's visibility pass `0x00040e90` makes for the main view
(`0x00040f18`..`0x00040f2a`): `0x00176bb0` (each effect in play and not
culled, stopped or ended takes `0x00179880` and `0x00179e80`), then
`0x00174220(0)`, which updates each selected system. In game mode 3 (the
main menu, `[[0x004e6948] + 8]`) it is `0x00176cb0` alone. The native views
do not run that pass, so `one_frame` makes the step itself after the view's
clusters are marked (`one_frame::effects::update`,
`first_person_effects::main_view`): the two prepares are guest calls, and
the selection of `0x00174220` is Rust (`first_person_effects::select`,
argument 0 the world's systems, 1 the first person's), each selected update
a guest call. Before the first person's effects the frame makes the
pass's list resets (`0x00040ec0`..`0x00040ed8`: scene list 0's count,
layers and first item, the sorted list's end and mark;
`one_frame::effects::reset_lists`), which the first person's effects
queue after in the game. `render.scene` counts it: `scene_effect_views`,
`scene_effect_systems` (active systems walked), `scene_effect_unseen`
(of those, outside the view's visible clusters),
`scene_effect_system_updates`, `scene_effect_stopped`.

The selection and the update read the main visibility struct V
(`0x00547f88`) as retail's gather `0x001320f0` leaves it:

| Read | Where | Written by (retail) |
|---|---|---|
| visible-cluster bits `V+0x21c` (`0x005481a4`) | `0x001742a9`, `0x0017471e` | reset `0x001348e0`, then `0x00134390` per region (`0x001343f9`) |
| region of a cluster `V+0x1c` (`0x00547fa4`) | `0x00174759` | reset (0xff), then `0x00134390` (`0x00134416`) |
| region rows and windows in `[V]` | `0x00165010` (`0x00174776`) | the flood `0x00173130` (`0x00172ee0`) |
| the view's window `[V]+0x94` | `0x00174785` | the setup `0x00132b80` (frustum 0 at `[V]+4`) |

The native views run none of these: the gather is Rust
(`scene_step::game_record`). `one_frame::main_vis::publish` writes
them from the Rust gather after the clusters are marked: the reset, the
bits and region of each visible cluster, the region rows (cluster, one
window run for frustum 0), the window frusta (box `+0x60`, planes
`+0x78`, region `+4`) and the view's own window. Without it the bits
stay 0, the selection passes every system by (`scene_effect_unseen`
equal to `scene_effect_systems`) and only a definition with bit 9 or a
system in the viewer's own cluster is updated. The sorted region order
(`[V]+0x1770`) and a window's rectangle are not written; a window
whose rectangle makes no frustum takes no slot (in retail it takes one
its region does not count, `0x00172f4d`).

#### From the update to the walk

The update draws nothing. For each location it keeps (`[system+0x30]`,
`0x34`-byte locations in `[0x0051ec8c]`, chained at `+0xc`) it queues
the location by its definition's shader layers (`0x001744b3`):

| Layers | Queued by | Drawn by |
|---|---|---|
| bit 15 (layer 15) | `0x0001e4e0` (`0x001748cc`): a sorted entry, class 3, handler `0x00173c90`, payload the system and the location | the sorted dispatch `0x0001e370` (`0x0001e3f1`) |
| any other | `0x00040e30` (`0x00174902`): a scene list 0 item, build `0x00173cb0`, draw `0x00173d80` | the layer draw, per layer |

`0x00173c90` and `0x00173d80` call `0x00174f80` (ESI the system) with the
location: the definition (`0x001751d0`), its group's singleton
(`0x00137bd0`, `prt3` `0x00479868`, `PRTM` `0x00479874`) and the
singleton's draw `[vtable + 0x2c]`: `prt3`'s `0x002242b0` → `0x002243c0`
→ the walk with callback `0x00224550`, `PRTM`'s `0x00224d90` →
`0x00224db0` → the walk with `0x00224fd0`. These are the walk's only
callers. Around the draw, `0x00174f80` sets `c[15]` (`0x0016e210`,
`0x00025ca0`, `0x00175056`), device state no stage reads.

The native views run neither the sorted dispatch nor the layer draws.
`one_frame::effects::draw` makes the sorted half after the view's draws:

- Rows: the main view's (from the sorted list's end after the first
  person's effects), then the first person's (from 0), as the dispatches
  at `0x0002c19a` and `0x00040870` take them, each in the comparator's
  order (`native_scene_lists::dispatch_order`).
- Views: the draw comes after the game view's late draws, where the
  first person has opened its own scene view
  (`native_first_person::frame_draw`), but in the game the main view's
  rows are drawn before it. The main view's rows are the world's (a
  projectile's contrail and light volumes): `scene_step::set_world_effects`
  marks them, and their ribbons and billboards go to the view the first
  person was opened over (`SceneBuilder::push_world_effect`). The first
  person's own rows, and the flare pass after them, go to the open view.
  Tests: `frame_scene::effect::tests::a_world_effect_after_the_first_person_opens_lands_in_the_game_view`,
  `scene_step::tests::world_effects_drawn_after_the_first_person_opens_go_to_the_game_view`.
- Each `0x00173c90` row: the definition, singleton and draw as guest
  calls, without the `c[15]` pair. A `PRTM` row (`0x00224d90`) is
  not called (its device setup is the stage's): its prologue and walk are
  made in Rust and its particles drawn by the particle model stage, in the
  row's place ([Particle models](#particle-models), `effects::draw_model`). A singleton or draw not known is a gap, not called.
- Scene list 0's particle items have no drawer: counted, and a gap.
- Counters: `scene_effect_sorted_draws` and `scene_effect_layer_items`
  (`render.stats` `effects.sorted_draws`, `effects.layer_items`), and
  `scene_effect_model_particles` (`render.scene`: the `PRTM` rows' particles).
- Tests: `one_frame::effects::tests`.

#### Contrails, light volumes and lightning in the native views

The same `one_frame::effects::draw` makes the rest of the view's effect
rows. Before it reads the rows, it runs the contrail walk that the native
views skip (`0x00042b20`, slot 9 at `0x0002c18d`, just before the dispatch
at `0x0002c19a`):

- The walk (`queue_contrails`): each used record of the contrail array
  `[0x004ea944]` in index order (the used bits at `+0x48`, the count at
  `+0x38`, records of `0x48` at `+0x44`). The record's definition is the
  tag instance of its `+4`. Each of the four channels is queued by
  `0x00043740` (ESI the record, EBX the definition, the channel on the
  stack) when the definition's layer (`+0x18`, shifted by its low five
  bits) is in the mask `0xfffffff3` and the channel's point count (the
  signed word at `+0x30 + 2 * channel`) is 2 or more.
- A contrail row (handler `0x00035b00`, `draw_contrail`): the setup
  `[data]` (`0x00043720`) with the context `data + 0x1c` is made by
  `effect_materials::contrail_setup`, which holds the setup's inputs for
  that context and has the host make the material. Then what the dynamic
  upload `0x0004b220` does with the handler's call (ECX the stride
  `[data + 0x14]`; 0, the primitive `[data + 0xc]`, the count
  `[data + 0x18]`, the builder `[data + 4]`, the context) is made in Rust
  (`stage_contrail`), not by calling it: the guest helper reserves its
  words in the device's push buffer (`0x0001cf50`, then `0x003fae10`,
  which reaches `D3D_MakeRequestedSpace`) before it reaches
  `EFFECT_QUAD_READY` or `EFFECT_PUBLISH`, and the native views have no
  push buffer, so the reserve is a D3D gap. `stage_contrail` writes the
  helper's frame (the return address `0x00035b81` and its five stack
  arguments) below the frame's reserve, with room under it for the
  largest stream the helper draws (fewer than `0x800` words with its five
  header words, `0x0004b23e`; a longer one is drawn by neither). The
  builder (stdcall `(stream, bytes, context)`) runs as a guest call into
  that stream, and the host draws it as `EFFECT_PUBLISH` hands it
  (`native_particles::draw_staged`, then `Host::try_dynamic`), which makes
  the ribbon item (`native_effect_items`). The handler's device setup
  (`0x00016b10`, the declaration, `0x0001c6b0`, `0x0001c710`,
  `0x0001cf50`) is not made: `0x0001c710` reaches D3D gaps, and the ribbon
  takes its material from the setup's inputs and its format from the
  builder. A setup other than `0x00043720`, a builder other than
  `0x00042cf0`, or a post (`[data + 8]`), is a gap and the row is not
  drawn.
- A light volume row (`0x0004f010`) or a lightning row (`0x000508d0`):
  its handler runs as a guest call with the payload. The rows come from
  an object's `MGS2` and `tdtl` attachments (`one_frame::attachments`),
  a light's volume (`one_frame::lights`) and effect parts. It reaches the sprite
  leaf `0x0004f7e0` ([Billboards](#billboards)), and the lightning reaches
  it as a chain.
- A sorted beam row (`0x00156e10`) is a gap: no stage draws it.
- Counters (`render.scene`): `scene_effect_contrails_queued`,
  `scene_effect_contrail_draws`, `scene_effect_light_volumes`,
  `scene_effect_lightning` (rows whose handler ran, counted before it
  runs), and the sprite leaf's `scene_effect_sprites_pushed`,
  `scene_effect_sprites_glow` and `scene_effect_sprites_refused_<cause>`
  ([Billboards](#billboards)): what the rows drew.
- Tests: `one_frame::effects::tests`
  (`the_contrail_walk_queues_the_masked_channels_of_two_points_or_more`,
  `contrail_light_volume_and_lightning_rows_are_drawn_by_their_handler`,
  `a_contrail_stream_past_the_push_limit_is_not_built`,
  `a_contrail_row_not_the_queues_is_not_drawn`; their guest faults on a
  call of `0x0004b220`, `0x0001cf50`, `0x003fae10` or `0x003faae0`).

#### Walking a system's particles

`engine::particle_walk::walk` models the walk `0x00175610(system,
location, callback, draw)`, EDI the input block, to its return. It makes
each callback's arguments in the guest's order without calling the
callback, and the walk's writes (the input block's and, for a child
system, the particle-model singleton's); nothing is written to the guest.
`render_bridge::particle_births` turns them into births through
`particle_mirror::spawn` and batches a run of one `Key` (one tint and
size); the host builds each batch's system with `particle_mirror::owned`.

The walk reads each word once where it can (`particle_walk::walk`, "Read
once"). Inside its loops it writes only the input block (0x54 bytes at
EDI), so a word outside the block reads the same every time. A particle
record's 0x40 bytes, the block's sixteen inputs, and its mask with the
three records are each one read.

The emitter and particle arrays, the
callback's input mask and an emitter definition's `+0xb0` are kept from
their first read. A word inside the block, or a span that faults, is read
field by field in the guest's order, so a fault is the same fault.

The walk's writes sit in an overlay (`particle_emission::Overlay`), kept in
64-byte aligned chunks with a mask of the bytes written
(`particle_emission/overlay.rs`, `Writes`). A read finds the few chunks
under it by a binary search and copies a chunk's written run whole, and
a store to bytes already written does not probe the guest again. The
walk's answer turns the chunks into its byte map once, at its return.
`overlay::tests` holds the chunks to a plain map of bytes, read for
read and fault for fault, at chunk edges, a faulting span and the
address space's ends. A test-only copy of
the field-by-field walk (`particle_walk::reference`) holds the walk to the
same result on synthetic memory (`particle_walk::tests`).

`render_bridge::native_particle_walk` hooks the walk's entry
(`PARTICLE_WALK`, `0x00175610`) inside `native_particles`, so it is on
with the native renderer (`impl.render.native`).

```mermaid
flowchart LR
  W[walk entry] -->|callback 0x00224550| K[known refusal?]
  W -->|other callback| X
  K -->|name| X[panic]
  K -->|none| B[births]
  B -->|Err name| X
  B -->|Ok| A[host accept]
  A -->|Err name| X
  A -->|Ok| R[block writes, ret 0x10]
  R --> F[frame's batches]
  F -->|scene seal| P[host publish: particle_set]
```

| Step | What it does |
|---|---|
| known | `known_refusal`: `[draw]`'s flags and class fail `particle_mirror::check`, or the host kept a refusal for `[draw]`, `[draw + 4]` this map (`Host::refused`). Refused at once, the model not walked; a draw that does not read goes on to the walk |
| births | `particle_births::births`: the batches and the walk's writes, nothing written yet |
| accept | the host (`native_particle_systems` in the game) builds each `Key`'s system once a map, or names why not |
| answer | the writes go to the guest and the walk returns `ret 0x10` without running: the callback never runs, so nothing reaches the D3D emitter or the admission |
| refuse | any `Err` is a gap, logged once a name and definition as `particle walk 0x00175610 refused: <name> (prt3 <path>)` (the path from the host's map, `Host::tag_name`; left out where it is not known); nothing is written and the walk is answered with no particles (counted `particle_walk_refused`, and by name in `render.stats`' `effects.particles.refused`); a walk that does not read (`fault`) panics |
| frame | at `scene_step::seal` the frame's batches go to the host's `publish`; a frame `render_views` opens again before a seal drops them |

The host builds a system from the `prt3` tag and its bitmap in guest
memory (`mirror_host::build`: `Definition` and sprites) once a map, and
keeps a refusal by definition and bitmap for `Host::refused`, so a system
that does not build costs one lookup a walk after its first. The blend
comes from the tag's shader template ([Templates](#templates)) and the
image from the running map, found by its tag data address (`SpriteBitmap`, one a bitmap and
image). The image is the one the shader names, as the retail draw binds it: the compiled shader's first
parameter bitmap (`+0x5c`, `0x00224459`) selects an entry of its bitmaps (`+4`), whose image (`+4`, set as the slot frame by
`0x00016f60`) `0x0001b0a0` wraps by the bitmap's image count (`level_objects::particle_templates::sprite_page`). Neither the draw nor
the callback `0x00224550` reads a sprite's own image (`+0`), so a sheet whose sprites sit on several images would draw each
sprite from this one: a hard-edged patch of other sprites. Such a sheet (a converted Halo 1 bitmap: `smoke tank cannon` has 16
sprites on a 128 px image and 2 on a 64 px one) is stacked into one square power-of-two image, its sprites' windows and
registrations moved onto it (`native_particle_systems::stacked`, `native_render::sprite_stack`, `Sheet::restack`). A sheet
whose sprites share one image keeps the bound image.


| Outcome | Counts |
|---|---|
| `taken`, `particles` | walks answered, and their births |
| `refused` (a gap, `particle walk 0x00175610 refused: <name> (prt3 <path>)`; `fault` panics) | the walk's, the mirror's or the host's refusal, named in the log: `held_beyond_the_curve` (this frame's only, [Held guest inputs](#held-guest-inputs)), the mirror's `orientation_<class>` (the `prt3`'s `+4`, `0x0023ea80`'s program class, 3 or 4, else `orientation_other`: classes 0 to 2 have a draw, [Orientations](#orientations)), `fault`, `no_host`, `no_bitmap`, `tag_unread`, `bitmap_unread`, `bitmap_image`, `map_name`, `map_unopened`, `template_<part>` (a template not drawn, by its path's last part), `bump_animated`, `shader_library`, `template_unnamed`, the template constants' (`native_particle_systems::look`: `no_postprocess`, `animated_constants`, `uv_transform`, `vector_missing`, `colour_missing`, `edge_fade_unbound`), `bitmap_tag`, `bitmap_decode`, or `particle_definition`'s |
| `other_callback` | walks with a callback other than `0x00224550` and the particle model's `0x00224fd0`: a gap, `particle walk 0x00175610 refused: callback_<address>`, the walk answered with no particles; also counted `refused` |
| `write_fault` | a block write that faulted after the host took the batches |
| `unpublished`, `unbuilt` | batches dropped unsealed, and batches whose system a map change let go |

A refusal names the system, not only the cause, because one cause covers many tags. 05a's slipspace rupture (`effe effects\cinematics\05\slipspace_open`, a `scen` attachment the intro script `x05_slipspace_open` creates) has its `lens` part submitted at render (`0x00179d23` to `0x0002dba0`) for the flare pass and three particle systems: `effects\cinematics\03\slipspace_core` (class 2, `particle_additive_tint`) and `effects\generic\energy\hyperspace_ripple_expanding` (class 2, `particle_additive`) draw; `effects\generic\distortion\distortion_ripple` is `particle_alpha_blend_distortion`, drawn as [Distortion](#distortion) (`h2 effect 05a_deltaapproach <tag> prt3`).

#### Particle models

A `PRTM` draw (`0x00224d90` to `0x00224db0`) walks with callback `0x00224fd0`,
which draws each particle as one of the model's mesh parts. The guest draw is
never called: `one_frame::effects` runs its walk in Rust
(`native_particle_walk::walk_model`, from `effects::draw_model`) over the model
data at `[singleton + 8]` (`0x00224d90`: `mov eax, [ecx + 8]`).
The draw's prologue is `engine::particle_model::start`: the input block in the
guest's scratch (`MODEL_SCRATCH` bytes below the frame's reserve) takes the
system `+0x48`, the location `+0x4c` and the inputs `[model + 0xd8] & 0x107f0`
cached (`0x00173ba0`); its device setup (the shader begin, the vertex program,
the stream, `0x0012de70`'s residency check) is the particle model stage's
([The model stage](#the-model-stage)).

The walk model takes the callback (`particle_walk::MODEL_ENTRY`): its input
mask is the model's `+0xd8`, and each `Emitted` carries the particle's `+0x1a`
lane. `particle_births::model_births` turns the walk into `ModelParticle`s: the
model data (`[draw]`), its `shad` (`+0x1c`), the part slot (lane modulo the
model's `+0x80` count, a zero count is the refusal `no_parts`), the part
record's two words at `+4` and `+6` of the 8-byte record at `+0x84` (the first
index and the index count of `DrawIndexedVertices(TRIANGLELIST)` over `[model +
0x94]`), the callback's arguments and their placement. A refusal of the
placement is a gap by name (`orientation_other`, a class past 4). `walk_model`
returns them to the sorted row, which hands them to the model stage at once. A
walk the hook answers instead (`answer_model`, a guest call of the draw) keeps
them for the frame; at the seal `Host::publish_models` takes them (every frame,
an empty one included), and no stage draws those: one gap, logged once
(`particle model: placed PRTM instances ... have no mesh stage to draw them`).

#### Placement

`engine::particle_model::place` is the callback's transform, from its first
instruction (`0x00224fd0`) to the three pushes, op for op on the game's SSE and
x87 (`Ops`, `X87`), over the inputs the walk cached:

| Step | Callback | Rust |
|---|---|---|
| angle | property `[model + 0x50]` times `[0x0043f17c]`, `fsin` and `fcos` stored as f32 | `place_with`, `sin_cos` |
| scales | properties `+0x20`, `+0x30`, `+0x40`, each times the size | `place_with` |
| rotation | axis-angle matrix about the vector `[0x004687ac]` points at (classes 0, 1, 3; `0x002250bb`) or `[0x004687b0]` (2, 4; `0x002251bc`): nine floats, its columns times the scales; the cases differ only in how `xy` associates | `Ops::rotation` (`Axis::A`, `Axis::B`), `Ops::scaled` |
| basis | the jump table `0x002256e8`: class 0 `(-forward, up x -forward, up)` from `[0x00485624]`, `[0x00485630]`; classes 1, 2 the particle's axis through `0x00030bf0` and `0x0011d000`, crossed with it; classes 3, 4 `(t x u, t, u)` for `u` `[0x004687b0]`'s vector and `t = u x forward` | `basis`, `perpendicular` |
| product | `0x00142eb0` (basis, then the scaled rotation) | `sim_effects::particle::place::mat3_mul` |
| pushes | the three rows `(m[0], m[3], m[6], x)`, `(m[1], m[4], m[7], y)`, `(m[2], m[5], m[8], z)` as `SET_VERTEX_DATA4F` at methods `0x1ac0`, `0x1ad0`, `0x1ae0` (`v12..v14`, the decorator's own row layout, [native-decorators.md](native-decorators.md)); the tint as (red, green, blue, alpha) to the register of the shader's input `0xe` (`[draw + 4]`, `0x00224f2c`) | `Placement` |

`render_bridge::native_particle_models` is the stage's side: each particle as an
`Instance` (`native_render::particle_models::Placed`: model, shader, the part's
index range, rows, tint) in the guest's order. A sorted row's instances go to
the host at once (`native_particle_models::draw`, the game view the row is
drawn for); the hook's go to the frame's list (`publish`, `take`, `runs`),
which `native_particle_systems::Systems::publish_models` fills and counts
`particle_model_instances`.

#### The model stage

The draw `0x00224db0` sets up the device before its walk, and the stage takes
each step from the tags instead:

| Step | Draw | Stage |
|---|---|---|
| mesh | the model's geometry block info at `+0xa0` made resident (`0x0012de70` at `0x00224e93`), its one vertex descriptor `[model + 0x9c]` bound as stream 0 (`0x0001c620` at `0x00224ed3`: byte 0 the type, byte 1 the stride, `+8` the offset); the callback draws over the index block at `+0x90` (`[model + 0x94]`) | `decorators_load::load_particle_model_geometry` from the `PRTM` tag (the decorator set's layout at other offsets, `load_set_geometry`); the stream's format from guest memory (`StreamFormats`) |
| pass | the `shad` at `+0x1c` begun at detail level 0, layer 15, the row's pass 0, implementation 1 (`0x0001bbf0` at `0x00224f20`, `push 1` at `0x00224f1a`); `0x00016b90` indexes the implementation with no range check | `decorators_load::decorator_look_at` with `particle_models::{LOD, LAYER, PASS, IMPLEMENTATION}` |
| program | classification 1 of implementation 1's `vrtx` (`0x00224e5d`, the record at `+0x132`; `0x0001c590` at `0x00224eaf`, `push 1`) | the same program (`DECORATOR_CLASSIFICATION`), translated by `decorators_load::compile_particle_model` |
| tint register | the first input of semantic `0xe` (`0x00224f29`..`0x00224f49`), -1 for none | `particle_models::tint_register` |
| per particle | `v12..v14` and the tint register, then the part's indexed draw | one instance-rate row of `v11..v15` (`particle_models::registers`); neighbours of one model, part and shader are one instanced draw (`particle_models::plan`) |

`compile_particle_model` is the decorator stage's translation with what this
draw gives: the instance buffer supplies `v12..v14` and the tint register (one
of `v11..v15`, else refused), so a program reading another of `v11..v15` or
`c[53]` (the draw sets no batch constant) is refused by name; the pixel shader
is one-sided (the draw sets no `TwoSidedLighting`, which the decorator draw
leaves off).

The game host (`native_particle_models_glue`) builds a model's
material at first sight on the game thread, as the particle walk's host builds
a sprite system: the running map opened, the `PRTM` tag found by its data's
address, the shader resolved, the stage bitmaps decoded and the material
uploaded (`decorators_gpu::MaterialGpu`, instanced). A material that does not
build is logged once with its reason (`particle model <model> shader <shad>
does not draw: <why>`) and kept refused for the map. Each row's instances are
pushed as one stage at the game view's transparents slot
(`Slot::Transparents`, the `Particles` pass switch), drawn under the stencil
and cull the guest's render-state shadow holds at the dispatch
(`native_targets_glue::stencil_state`, `cull_state`), with no GPU cull: the
walk placed only what the location keeps. A row whose instances draw nothing
is a gap by the first material's reason (`particle model: <why>; its
particles draw as nothing`).

Counters (`layer_plan_15_particle_walk_*`): `model_taken`, `model_particles`,
`model_refused`, `model_unpublished`; `layer_plan_15_particle_model_drawn` and
`_refused` (a row's instances), and `layer_plan_15_particle_model_instances`.

Tests: `engine::particle_model::tests` (the maths with hand-computed values,
the placement end to end over a property, the class refusal),
`native_particle_walk::tests` (the draw's prologue block, the seal),
`one_frame::effects::tests` (the row walked in Rust, not called),
`native_particle_models::tests` (the host's call), `native_render::particle_models::tests`
(the tint register, the instance rows, the batches),
`decorators_load::tests::a_particle_models_mesh_is_read_from_its_prtm_root`,
`decorators_load::tests::a_particle_models_program_takes_the_rows_and_tint_from_the_instances_and_nothing_else`,
`native_particle_systems::tests` (the host's publishing). The retail values are
not compared against a run: no trace or lifted oracle of `0x00224fd0` was made,
and the stage was not seen drawing on a running game.

`cargo xtask probe particle-census` counts the systems each static refusal blocks over every disc map's `prt3` tags; the last count is in [notes/2026-11-28-particle-routines.md](../notes/2026-11-28-particle-routines.md).

```mermaid
flowchart LR
  S[system: definition via 0x001751d0] --> E[emitters: location +4, then +8]
  E --> P[particles: emitter +4, then +4]
  P --> C[callback arguments: Emitted]
  C --> B[Key and Spawn: particle_births]
```

| Step | Guest | Model |
|---|---|---|
| definition | `0x001751d0`: the tag of `system + 0x10`; an `effe`'s event `system + 0x14`, a `bsdt`'s `+0x18` block; system `+0xe`, stride 0x38 | `definition` |
| child system | a `prt3` or `PRTM` tag: the parent `system + 0x48`'s definition (the same lookup, up to 64 deep), its particle tag `+4`; `0x00137bd0` sets that group's singleton's `+4` tag and `+8` data, `[vtable+0x1c]` the system `+0xe` of `prt3 + 0x88` or `PRTM + 0x7c` | `definition`, the singleton writes among the walk's |
| block records | a new system, location or particle takes `+0x48`, `+0x4c`, `+0x50` and clears inputs `0x670`, `0x13080`, `0xf80f` | the same writes |
| emitters | `[0x51ec88] + 0x44`, stride 0x4c: `+4` the first particle, `+8` the next; their definitions the system's `+0x34`, stride 0xb8. One with no particle is passed by unevaluated | the same order |
| emitter inputs | `+0xb4 & 0x107f0` (`0x00173ba0`, `0x00248df0` cases 4 to 10 and 16: system `+4`, `+0x28`, `+0x2c`, location `+0x1c`, the clock `[0x510c54]`, `[0x4ea93c]` records `+0x6c`, `+0x70`, location byte 3) | `Model::cache` |
| particles | `[0x51ec84] + 0x44`, 0x40 bytes: `+4` the next, `+0x1c` position, `+0x28` axis; inputs `+0xb4 & 0xf80f` (life `+8`, age `+0x10`, lanes `+0x14` to `+0x1a`) | the same |
| size, tint | emitter `+0x48` size, `+0x58` colour, `+0x68` alpha (`0x00246cd0`, `0x00246d80`); `+0xb0` bits 2, 1, 0 evaluate once per emitter, clear per particle | `particle_emission`'s evaluators |
| callback | `(particle, block, &position, &axis, size, &tint, draw)`; `0x00224550` caches the definition's inputs (`+0x98 & 0xf80f`) first | `Emitted`, its `inputs` after that caching |

A system whose `+0xc` bit 10 is set multiplies each size by the viewer's
local-space scale (`particle_walk::local_size_scale`, `0x0003eb70`: the
float at `+0x14` of the viewer's cluster tag, `[0x4b9ee9]` valid,
`[0x4b9eec]` the cluster, `[0x4e0350]` the cluster record; 1 with no
viewer), else by 1 (`0x001756c2`).

Refused by name (`particle_walk::Refused::name`), before an emitter is
evaluated:

| Name | Why |
|---|---|
| `no_model` | a child system whose parent's particle tag is neither `prt3` nor `PRTM`: `0x00137bd0` answers 0 and the guest calls through it |
| `singleton_vtable` | a particle-model singleton (`0x00479868` `prt3`, `0x00479874` `PRTM`) whose vtable is not the retail one (`0x004535f0`, `0x00453598`) |
| `depth` | more than 64 parents: a cycle |
| `callback` | not `0x00224550`, whose input caching the next particle reads |
| `unbounded` | more than 65,536 emitters and particles: a cycle in a list |

`tests/particle_walk_differential.rs` runs the lifted walk with the
lifted callback from seeded states (`effe` and `bsdt` systems, and child
systems one and two parents deep) and checks every callback's
arguments, its inputs at the emitter call, the block and the singletons
at the return against the model; a scaling system's scale is the lifted
`0x0003eb70`'s over a seeded viewer cluster.

A definition with `+0xc` set is local space (`particle_walk::Frame`,
`0x00248450`): each emitter takes its instance's matrix (`+0x10`, nine
floats) and origin (`+0x34`), and each particle's position goes through
the matrix and then the origin, its axis through the matrix alone
(`0x001758b2` to `0x00175a18`). When the location's byte 2 is set the
matrix is first multiplied by the view's basis (forward `0x00485624`, its
cross product with up `0x00485630`, `0x00142eb0`) and the origin turned by
it and moved to the view position (`0x00485618`). Every product and sum
keeps retail's operand order.

Particles are visual only. A system's state is in its own buffers; nothing
reads or writes the sim arena or enters its hash. The CPU evaluator is a
test (`tests/particles_compute_gpu/reference.rs`), not a runtime path.

#### Templates

A `prt3` names its shader template (`+0x0c`, a `stem`). Each particle template has one pass, and implementation 0 of it (vertex shader `particle`) is the sprite draw. The draw matches a template only when that pass's pixel program is the sprite pair mixed by the frame blend and the vertex colour, with no engine texture but the distortion pass's frame, no second bitmap, and every constant it binds is one the draw takes; then its combiners, render states and colour mask are the pipeline's (`Blend::plan`, `level_objects::particle_templates::TEMPLATES`).

| Template (`transparent\`) | Pass | `Blend` | Blend, mask | Final colour | Alpha test |
|---|---|---|---|---|---|
| `particle_alpha_blend` | `effect_shader_alphablend` | `Alpha` | `SRCALPHA`, `INVSRCALPHA`; RGB | `s` | greater than 1 |
| `particle_additive` | `effect_shader_additive` | `Additive` | `SRCALPHA`, `ONE`; RGB | `s` | none |
| `particle_alpha_multiply_add` | `effect_shader_alpha_multiply_add` | `MultiplyAdd` | `ONE`, `INVSRCALPHA`; RGB | `s.rgb * colour.a` | greater than 1 |
| `particle_alpha_test_no_lighting_fixed_for_glass` | `particle_alphatest_fixed_for_glass` | `Glass` | `ONE`, `INVSRCALPHA`; RGBA | `s.rgb * s.a` | none |
| `particle_additive_tint` | `effect_shader_additive_tint` | `AdditiveTint` | `SRCALPHA`, `ONE`; RGB | `c0.a (t v) + (1 - c0.a) ((1 - v) t^4 + v t)`, alpha `t.a v.a` | none |
| `particle_alpha_test_no_lighting` | `particle_alphatest` | `AlphaTest` | unblended; RGB; depth written | `s.rgb * s.a` | greater than 0 |
| `particle_alpha_blend_tint` | `effect_shader_alphablend_tint` | `AlphaTint` | `SRCALPHA`, `INVSRCALPHA`; RGB | `(1 - v) t^4 + v t`, alpha `t.a v.a` | greater than 1 |
| `particle\particle_alpha_blend_distortion` | `effect_shader_alphablend_distortion` | `Distortion` | `SRCALPHA`, `INVSRCALPHA`; RGB | `f v.rgb`, alpha `v.a`, `f` the frame read at the offset pixel ([Distortion](#distortion)) | greater than 0 |

`s` is the sprite times the colour; its alpha is the output's. `t` is the sprite pair, `v` the colour. The blend op is add and colour and alpha take the same factors; `ZWRITEENABLE` is off but for `AlphaTest`, `CULLMODE` none on all eight (`DrawPlan`). The test is in the fragment (`alpha_over`, on the 8-bit alpha).

`particle_alphatest` sets `ALPHATESTENABLE` and `ALPHAFUNC` but not `ALPHAREF`, so it tests against what the device holds. Every disc pass implementation that sets `ALPHAREF` (25: 1 six times, 255 seventeen, 128 twice) restores it to 0, none drives it (`ANIMATED_RENDER_STATES` target 2), and 0 is D3D's default, so the draw takes 0. Its `SAMPLEALPHA` (`0x9e` = `0x110`, to coverage and to one) acts only on a multisampled target; the stage's is single-sampled. `effect_shader_alphablend_tint` is `effect_shader_additive_tint`'s four stages with the final combiner `r0` alone, and its template binds no colour, so `fs_tint_tested` mixes with `c0.a` 0 whatever `Look::tint_mix` holds.

The constants each template binds from the `prt3`'s compiled shader (`+0x8c`), read once a system by `level_objects::particle_templates::look` into `Definition::look`:

| Binding (`stem` target) | Templates | `prt3` source | Draw |
|---|---|---|---|
| `c[18]` (`0x01b0`) | all but glass | vector 0 | the window's scale and offset: taken as `(1, 1, 0, 0)`, else refused `uv_transform` |
| `v15.w` (`0x1c6f`) | all but glass and `particle_alpha_test_no_lighting` | vector 1's `w` | `Look::edge_fade`, the axis classes' fade; an axis class under a template that binds none is `edge_fade_unbound` |
| final combiner `c0` (`0x0200`, lane 3) | `particle_additive_tint` | colour 0's alpha byte | `Look::tint_mix` |

A compiled shader with animations (`+0x54`) is refused `animated_constants`, but for the distortion template's, which are stage states ([Distortion](#distortion)); none of the other templates' `prt3`s has one on the disc.

#### Distortion

`particle_alpha_blend_distortion` (`effect_shader_alphablend_distortion` implementation 0, vertex program `particle_distortion` 7, so class 0 only: an axis class is `edge_fade_unbound`) reads the frame, not a bitmap, through its stage 1. `Blend::Distortion`'s fragment (`distorted`, `fs_distortion`, `fs_w_distortion` in `particle_draw.wgsl`) is that pass:

| Pass | Draw |
|---|---|
| `oT1`, the corner's screen pixel (`oPos` after the viewport scale) | the fragment's own position, in target texels |
| stage 0, the sprite pair mixed by the frame blend | `t`, as the tint passes mix it |
| stage 1 `BUMPENVMAP` of engine texture 23 (render target `0x17`), `du = m00 s + m10 t`, `dv = m01 s + m11 t` of `t.rg` mapped to -1..1, in guest pixels | `Look::bump` `[m00, m01, m10, m11]`; the offset times `View::eye.w`, the render scale (target texels over `GUEST`), added to the position, the frame sampled linearly, clamped |
| final `t1.rgb v1.rgb`, alpha `v1.a`; alpha test greater than 0 | `f.rgb * colour.rgb`, `colour.a`; `alpha_tested_zero` after the sample |

The matrix is the `prt3`'s: its stage-state animations (`distortion_ripple` holds eight, on stage 1, table indices 4 to 6, constant properties 5.0 and 0) set `BUMPENVMAT00` `0x16`, `01` `0x17`, `10` `0x18` and `11` `0x19` as `0x00018560` does. `native_particle_systems::admit` reads the map's shader library once a map and takes `particle_material::bump_matrix`: `layer_pass::sample_with_frames_and_states` at two clock values, the matrix of stage 1 (`bump_of`), the first selectable (layer, pass) of implementation 0. A matrix that differs between the two is `bump_animated`, since the draw holds one a system.

The material path (`particle_material::Particle::material`) binds engine texture 23 as `effect_material::Texture::Target { target: 0x17 }`; another render target is still `engine_texture`.

The frame is a copy of the stage's colour target (`frame_graph/particles.rs`, `snapshot_gpu::ColourCopies`, the full-size texture copy the water edge blend uses), since an attachment cannot be sampled as it is drawn into. The systems are drawn in order and cut into runs by `runs`: each run of distortion systems begins with the copy, taken after every system drawn before it (the glow it bends), in a pass of its own; the other runs share passes between the copies. The copy is bound at binding 9 of the distortion pipelines alone. A target that does not allow a texture copy (`snapshot_gpu::can_copy`) logs the system as a gap and draws nothing.

Retail's texture 23, read from the XBE (`0x00019a68` region of the engine texture select, `0x000199f4` for 23; entries `0x0001d770`, `0x0001df20`):

| Field | Retail | Source |
|---|---|---|
| texture 23 | table entry `0x17`, a 320 x 240 `LIN_A8R8G8B8` surface, pitch 1280, placed at `[0x004b4c78]`, the data of entry 1 | `0x0001dade` (`0x0001df20` args: memory, 240, 320) |
| its producer | none: no code binds `0x17` as a target, no copy into it; it aliases entry 1's memory | `0x00014bc0` select has no `0x17` |
| lookup | `0x00014f60` then `0x0001dd60`; refused when `[0x4b5988]` is 0 or the clear byte `[0x4b5995]` is set | `0x000199f4` to `0x00019a30` |

Who writes entry `0x17`'s memory before the particle stage, read from the XBE (`h2 disasm`, static; E):

| Question | Retail | Address |
|---|---|---|
| What binds texture 23 | `0x00019530` (engine texture bind and size; jump table `0x00019b68`, index id - 1). Case 23: `0x00014f60` with EDI `0x17` (stage texture := `0x0001dcc0(0x17)`, entry `+4`, into `[0x0051f3d8 + 4 stage]`), then the size words entry `+0x80`, `+0x84` (`[0x004b5980]`, `[0x004b5984]`), refused when `+0x88` is 0 or `+0x95` is set. No copy, no draw, no clear | `0x000199f4` to `0x00019a30` |
| Siblings that do copy | id 17 binds target `0x13` and the sorted layer's `0x000352e0(-1, 1)` fills it (`-1` is `0x13`, `0x00035338`); id 20 is `0x16` (`0x0003bed4`: `0x000352e0(0x16, 1)`); id 18 is `0x14` or `0x12` (`0x00025923`). `0x000352e0` has five callers and none passes `0x17`, 5 or 6 | callers `0x0001c116`, `0x00025923`, `0x0003bed4`, `0x00041d31`, `0x000423f1` |
| Where the 320 x 240 views sit | entry 5 at entry 1 `+0`, entry 6 at `+0x4b000` (`[0x004b4c7c]` is the running offset), `0x17` at `+0` again (`[0x004b4c78]` alone). Entry 5 and `0x17` are the same bytes | `0x0001d7b8` to `0x0001d7f5`, `0x0001dac6` to `0x0001dae3` |
| Who binds 5, 6 or `0x17` | nothing: every constant index `0x00014bc0` takes is 0, 1, 2, 3, 7, 8, `0xe`, `0x10`, `0x12` to `0x15` or `0x1d`; the rest are the saved current target `[0x004858b8]` or a caller's argument (the layer dispatcher `0x0002bd..` pushes `[0x004858b8]` and records the layer kind in `[0x00467130]`, not an index) | the 89 call sites of `0x00014bc0` |
| What does write entry 1 | a layer with bit 1 of `[0x004c1a50]` binds target 1 (`0x00042435`, `0x0004243f`) and clears its colour to 0 (`0x00014b60`, EAX 1, at `0x0004245c` while `[0x00485a75]` and `[0x00485a76]` are clear); layer 1's object draws put each object's albedo there; layer 15's accumulating draws add to it. `0x000289e0` clears it too when its flag `[0x004670cc]` is set | `0x00042439`, `0x00028aa6` to `0x00028acd` |
| What is in it at the particle stage | the layer 1 and 15 object albedo in screen space, not the lit frame. The ref build's D3D record at tick 230 (`refdraws/frame-230.json`, 05a) shows 3 passes on 2 targets: the back buffer and a 640 x 480 `LinA8R8G8B8` (entry 1) with 8 object draws, which 8 layer-3 draws sample on stage 0; 0 copies, no 320 x 240 target is ever drawn into | recorder |
| How it is read | texel `(x, y)` of `0x17` is entry 1 pixel `(x + 320 (y & 1), y >> 1)`. `oT1` is the viewport pixel (0..640 by 0..480) and stage 1 is clamp, so every pixel with `x >= 320` or `y >= 240` reads the edge texel `(319, 239)` = entry 1 pixel `(639, 119)`, plus the bump offset; only the top quarter is ever read | arithmetic of the two pitches; stage state as in the table above |

So retail never copies the frame for texture 23. The guest result of the distortion pass is the object albedo accumulation (dark where no object was drawn: zero) times the particle colour, blended with `SRCALPHA`, `INVSRCALPHA`. Reading the lit frame through the alias (rejected on screen: the rupture lost its glow) or a fresh frame copy (the dark ring patch) are both unlike that. A native match is a read of `Game(1)` at the particle stage through the alias, with `Game(1)` holding what the layer 1 and 15 object draws put there; whether the native frame fills `Game(1)` in a cutscene with the objects' albedo is the open check (engine texture 3 binds `Game(1)` only for parts that sample it).

Which tags make the 05a rupture (`effe effects\cinematics\05\slipspace_open`, `0xe8790704`; the intro script `x05_slipspace_open` creates its `scen`):

| Part | Template (`stem`) | Bitmap | Native |
|---|---|---|---|
| `lens` part | the flare pass (`0x00179d23` to `0x0002dba0`) | | not a particle |
| `effects\cinematics\03\slipspace_core` (`prt3` `0xe87d0708`, flags 4, class 2) | `particle_additive_tint` (`0xe200008b`) | `effects\bitmaps\lens_flares\soft_flares` (`0xe32201ad`) | draws: the soft glow |
| `effects\generic\energy\hyperspace_ripple_expanding` (`0xe87e0709`, flags 7, class 2, quad `(-0.996, -1.004, 2, 2)`, a colour function on property 2) | `particle_additive` (`0xe212009d`) | `effects\bitmaps\energy\hyperspace_ripple` (`0xe87f070a`, DXT1 256 x 256) | matched template; the ring of white wisps on black in its bitmap is the shape of the swirl in `sw-ref/t230.png` |
| `effects\generic\distortion\distortion_ripple` (`0xe3990224`, flags 7, class 0) | `particle_alpha_blend_distortion` (`0xe39a0225`) | `effects\bitmaps\distortion\distortion_ripple` (`0xe39d0228`, V8U8 128 x 128), bump matrix 5.0 by animation | `Blend::Distortion`; reads `Game(0x17)`, see above |

The additive ripple's bitmap is a ring of crisp white wisps, which a bump of a smooth glow cannot make; the distortion pass reads zero where no object was drawn. The lavender swirls in the reference are therefore most likely `hyperspace_ripple_expanding` tinted by its colour function, not the distortion. Our frame shows the soft glow and no ring and logs no gap, so the ripple's draw (system placed, size and age functions, colour alpha, `lod [600, 10, 0.1]`) is the next check, not the distortion read. Not proved: that the ripple is drawn at all in ours (no live check made; no game was run for this page), the stage 1 sampler states of the distortion pass (taken from the earlier reading, not re-read), and which of the two systems the reference's bright core comes from.

`hyperspace_ripple_expanding`'s emitter in `slipspace_open` (`h2 effect 05a_deltaapproach <effe> effe` prints each emitter's properties): shape 4, `+0xb0` 4 and `+0xb4` 17, so only the size (`+0x48`, a spline over the system's age, held input 4, range 0 to 4) is the walk's per emitter and the alpha (`+0x68`, a spline over input 0 falling from 1 to 0) and tint (`+0x58`, lavender `0x00b99eeb` at the start) are per particle (`engine::particle_walk`). Rate is 1 times held input 7 (the location's emission), lifespan 1 to 1.33 s, so the ring is one particle a second. The prt3's own size is a spline that shrinks to 0 by life 0.25 and grows to 1; its colour is a constant white and its quad the fixed window (`flags_2` 1). The ripple's `prt3` reads inputs 0, 2, 11 and 14 (`+0x98` is `0x4805`), never input 1, so the callback never caches input 1 and `Emitted::inputs[1]` holds the block's old bytes (`0xe1640001`, -2.6e20 on 05a, in `slipspace_core` too). The mirror's birth took that as its age, so its lifetime (age over life) was negative, which the GPU reads as life 0, where the size spline is 0: `particle_mirror::spawn` takes the age only when `Emitted::cached` has bit 1, else the life with lifetime 1. The walk is Rust and every refusal is counted and logged, none is for this system, so a missing ring is a zero in `key.size` or `key.tint[0]` (the emitter's own value, which Halo 2 draws as nothing too) or a zero past the walk (the definition's own size, alpha or colour on the GPU, or the class 2 axis: `v1` zero makes both axes NaN).

A size or alpha from the walk that is not a finite number is named by `native_particle_systems::vanishing`, logged once a system as `particle system <path>: the walk's alpha is NaN for N births`, with a warn line giving the block's inputs 4 to 10 at the first birth and its age and lifetime. Only the inputs the emitter's `+0xb4` mask names are the system's; the other slots hold what the block last held. A zero or negative one is not named: it is the emitter's. `cov_flak_death_explosion`'s `shrapnel_sparks` and `electric_discharge` emitters (`+0xb4` 9: inputs 0 and 3) take alpha from a periodic function (type 3, wave 9) of the particle's life, `-5 + 8 * wave` clamped to 0..1, so their alpha flickers and is 0 on most frames; their slots 5, 6 and 9 hold other systems' bytes, never read.

Refused by name, and why:

| Template | What the draw lacks |
|---|---|
| `particle_plasma` | its own vertex shader, `c0` and `c1`, and a second bitmap from slot 1 |
| `particle\particle_alpha_test` (`particle_alphatest`) | not matched: no disc `prt3` names it |

The table comes from the disc's `shared` and `single_player_shared` passes read through Studio (`tag.read` on each `stem` and `spas`); the tint and distortion passes' combiners and the bindings are in [notes/2026-11-28-particle-routines.md](../notes/2026-11-28-particle-routines.md).

#### Orientations

`0x0023ea80` draws a system with program `class + 7` of the `particle` `vrtx`, the class its `prt3`'s `+4` (`Look::orientation`). Each program lays a corner's turned offset `(x, y)` on two axes `u`, `v` and scales the colour's alpha by `k f + (1 - k)`, `k` the `v15.w` the template binds (`Look::edge_fade`). The draw's `facing` (`particle_draw.wgsl`) is that arithmetic; `v1` is the callback's `axis` (`Spawn::axis`, `Particle::axis`, the particle's `+0x28`), `c[7]` the eye (`View::eye`), and `d = abs(dot(normalize(centre - eye), normalize(v1)))`.

| Class | Program | `u`, `v` | `f` |
|---|---|---|---|
| 0 | 7 | the view's right and up (`c[5]`, `c[4]`) | 1 |
| 1 | 8 | `normalize(v1)`; `normalize(cross(centre - eye, u))` | `1 - d^4` |
| 2 | 9 | `normalize(cross(v1, r))`; `normalize(cross(v1, u))`, `r` x when `v1.z^2 >= 0.99 dot(v1, v1)` (`c[168]` `(1, 0, 0.99, 42)`, set in `0x0023e460`), else z | `1 - (1 - d)^4` |

Classes 3 and 4 (programs 10, 11) are refused `orientation_<class>`; no disc `prt3` uses them. A zero axis is the programs' own `rsq` of 0.

#### The frame graph's particle stage

The frame graph draws GPU particle systems in each game view's slot 9
(`ViewSlot::Transparents`, the transparents and effects). The seal carries
the Rust walk's sprite batches to the game, which resolves them into the
frame's set (`native_particle_walk`, `native_particle_systems`). Each eye,
scope and repeat draw plans from that set
(`native_render::Frame::particles`, `frame_graph/particles.rs`).
The latest published set answers diagnostic queries.

| Published (`particle_set::System`) | Holds |
|---|---|
| `bitmap` | the bitmap tag's datum and decoded image (`SpriteBitmap`), uploaded once a device while published |
| `definition`, `sprites` | `particle_definition::definition` then `particle_mirror::owned`; the bitmap's sprite table |
| `blend` | the template's `Blend` ([Templates](#templates)) |
| `births` | the frame's particles as `Spawn`s, in the guest's order; past `MAX_CAPACITY` dropped |
| `first_person` | `Some(view)` for a first-person weapon's system (muzzle flash and its particles): the walks answered while `one_frame::effects::draw` draws the first person's sorted rows are marked with the game view (`native_particle_walk::set_origin`, `Batch::first_person`) |

| Step | What it does |
|---|---|
| place | the view's effects place in its sorted list (`frame_graph::EffectsPlace`, slot `Transparents`), which the list's maker puts before its first entry of the effects' class 3 or higher (`layer_sort::effects_place`; [Effects in the sorted order](#effects-in-the-sorted-order)); a view whose list has none: after its last op of carried `Opaque`, `AfterOpaque` or `AfterLights` (`AfterLights` spans slots 5 to 9), before the sorted transparents `0x0001e370`, after the op's sun stages, before the bodies and markers at the same op |
| view | `particle_set::view`: clip from the camera's view-projection, the billboard on its right and up, the W-buffer row `w * 16777215 / far`, floored, culled outside `[0, full scale]` |
| record | per system: a pooled `GpuParticles` (one per game view and system, shared by that view's eyes; its room the births rounded up to a power of two from 64, made again only when the room or the sprite table differs; its definition, view uniform, step and births are staged each frame in the submission's upload arena, the view's bytes once for all its systems, and copied in encoder order ahead of the kernels: no queue write of their own, `GpuParticles::{set_definition_staged, stage_mirror}`), `mirror` (no survivor, each birth at its own age: the one `mirror` kernel, dispatched directly for the births, in place of the update's three; `GpuParticles::kernels`) with every system's kernels in one compute pass after all the copies (`GpuParticles::dispatch_all`; the systems share no buffer, and a compute pass per system cost Apple's GPU about 28 us each, [2026-12-03-gpu-stage-times.md](../notes/2026-12-03-gpu-stage-times.md)), then one `ParticleDraw::w_buffered` per system (`w_buffered_soft` under Soft Particles, [Soft particles](#soft-particles)) into render passes on the scene's colour and depth, one a run of systems alike in whether they read the frame and draw soft, inside the view's viewport, sampling the system's bitmap with a linear sampler |

Encoder transitions and dispatches, not particles, are the stage's GPU cost. Metal System Trace (M1 Max, 3 s, `03a` start, VR stereo, 100 to 350 live particles in about 50 systems): with three kernels a system and a pass an eye, the "particle update" compute encoders took 1124 ms of the 3000 ms of GPU time (37%), 173 encoders in the 3 s (about two a frame, one an eye), about 6.5 ms each; everything else a few percent. The kernels were not slow: 50 systems of a few particles are 150 dispatches in one pass, and each dependent dispatch (update, offsets, scatter, each reading what the last wrote) is a serial step with its own barrier on Metal, about 40 microseconds a step, whatever it computes. On `06b` at the first fight (job 0035, 1080p Retail) the stage was the top GPU stage in heavy frames, 8.6 to 12.5 ms in one pass.

Three things cut it:

1. **One kernel a system.** A mirror has no survivor, so the update and offsets kernels, which only age, kill and scan survivors, have nothing to do. `GpuParticles::dispatch_in` records the `mirror` kernel alone for a mirror step, `max(1, ceil(births / 256))` workgroups sized to the births, not the room: it evaluates each birth into the other buffer, and its first thread writes the counters (`Counts`) and the indirect arguments as `offsets` writes them with none alive (`args[0]` the next update's groups, `args[4]` the scatter's, `args[8..10]` the draw's). The queue-written `mirror` runs the same kernel; `update` runs the three.
2. **Once a set, not once an eye.** A mirror is its births evaluated at their own ages with the system's definition: no view enters. Only the draw is the view's (the view uniform, the billboard axes, the W-buffer row, the first-person camera), and it is bound to the pooled system's buffers. A `Pooled` system records the set (`Weak<Set>`) and the index in it that it mirrors; the second view of the same published set (the other eye, a scope's walk) claims the same pooled system again (`Pooled::owned_by`) and finds it `updated`, so it copies its own view uniform in encoder order and draws, and runs no staging and no kernel (counted `shared` in `effects.particles`). A fresh set claims by room as before, never one that mirrors a system of the set it draws. The same set across present frames with no new publish is mirrored once. This relies on the eyes' command buffers being submitted in the order they are recorded, as the frame graph submits them.
3. **One compute pass** a set: every fresh system's kernel is recorded into it, after all the copies (`GpuParticles::dispatch_all`, which returns the passes and dispatches it recorded).

So a frame of N systems and two eyes is 1 compute pass of N dispatches, not 2 passes of 3 N. Tests: `particles_compute_gpu::a_mirror_is_its_births_alone_each_evaluated_at_its_own_age` (one kernel for a mirror, three for an update, and an update after a mirror ages its particles), `a_staged_mirror_is_one_dispatch_sized_to_its_live_count_and_the_kernels_bytes` (live counts 0, 1, 3, 255, 256, 257, 600 and 1024 over a room of 1024: one dispatch, `args[0]` = `ceil(n / 256)`, the same counters, indirect arguments and particle bytes as the queued mirror's), `a_staged_mirror_is_the_queued_one_with_one_queue_write_a_submission` (three systems in one shared pass, byte for byte), `n_staged_systems_run_their_kernels_in_one_compute_pass` (1, 5 and 50 systems: one pass, `N` dispatches, the same bytes as the per-system path), `frame_graph::particles::tests::a_distortion_run_gets_its_own_pass_after_the_systems_it_bends` (the render passes).
| skip | no sealed set or none with a birth, no D24 depth, a view with no op before its sorted transparents; a view whose camera has no viewport (counted `no_camera`); a system `GpuParticles::new` refuses (`Capacity`, `Sprites`) is a gap, `particle stage: the system of bitmap <tag> is not made: <cause>`, counted `capacity` or `sprites` (`render.stats`' `effects.particles.skipped`) |

A first-person system's births are in the world of the camera the view was
sealed with (the tick's render camera `0x4b9da0`), while the weapon is drawn
relative to the camera drawn (a made frame's blend, a head look). Only its
own view draws it, with `particle_set::first_person_camera`: the sealed pose
(`Cameras::sealed`) under the drawn lens. A point `p` placed at `Vs p = l`
draws through `P Vd (Vd⁻¹ Vs) p = P Vs p`, so the system rides with the gun
as the gun does under any drawn camera.

A stereo or immersive eye is the drawn camera taken through the eye (the
tracked pose and its asymmetric lens, `immersive::eyes`; the IPD offset,
`stereo::eyes`), while the gun's rows stay in the drawn camera's frame. So
`frame_graph::walk_eyes` hands each eye's walk (and its scope walk) the
sealed camera taken through the same eye as that view's sealed pose: the
first-person camera is then the eye's own pose and lens over the sealed
frame, and a birth at the gun's marker projects to the view model's marker
in each eye under head turn, IPD and the off-centre lens.

A view's systems are pooled per game view; the views of one set (the eyes) share them, each writing its own view uniform in encoder order before its draws. Pipelines, kernels and sprite textures are kept per
device; a bitmap no longer published is dropped. The stage counts as
`timeline::native::Stage::Effects`, one range a system with births.
`frame_scene::effect::ParticleQuad` (an emitter's registers) is not what
the stage draws.

#### Effects in the sorted order

The guest draws its effects inside the sorted list: a particle system's
location with layer 15 and a contrail's polygon are entries of class 3
(`0x0001e4e0`, `0x0001e5e0`; `layer_sort::EFFECT_CLASS`), keyed by the
depth of their position with no radius. The comparator `0x0001e700` reads
the class first, so every entry of class 0, 1 or 2 draws before any
effect, whatever its depth, and class-3 geometry interleaves with the
effects by depth.

The frame graph draws a view's effects as one particle stage and one
ribbon stage, so it keeps the class rule and puts them at the head of
class 3:

```
sorted list (slot 9):  water | class 0..2 entries | EffectsPlace | class 3 entries
                                                   ^ particles, then ribbons
```

- The list's maker (`game_render::native_layers_glue::sorted_plan`,
  `place_effects`) inserts an `EffectsPlace` stage where
  `layer_sort::effects_place` puts it; it draws nothing.
- `frame_graph::effects_anchors` gives the particle and early ribbon
  stages that op, in slot `Transparents`. A view with no sorted list
  keeps the stage after its last op before the sorted transparents.
- A Halo 3 transparent part of the structure takes class 2
  (`h3_render::world::SORT_CLASS`), so glass draws before the effects:
  fire over a glass floor is drawn over the glass, and fire behind glass
  shows through it untinted, since the glass writes no depth.
- Class-3 geometry still draws after every effect, nearer or farther.

Tests: `layer_sort::tests::the_effects_go_after_the_lower_classes`,
`sorted_plan::tests::the_effects_draw_after_a_near_halo_3_glass_panel`,
`frame_graph::particles::tests::a_view_with_an_effects_place_draws_its_particles_there`.

#### Soft particles

Halo 2 retail had no soft particles: a sprite is tested against the
W-buffer and nothing more, so a smoke quad that crosses a floor or a wall
is cut along a hard straight line. The Graphics page's Soft Particles row
(`graphics.soft_particles`, `H2_SOFT_PARTICLES`; on by default for the
player, Off in `RenderOptions::default`) fades each fragment by how far it
is in front of the scene behind it, for every game's particles. Off draws
the retail test, pipeline for pipeline.

| Part | Rule |
|---|---|
| Which systems | every blend but `particle_alphatest`, which writes depth (`particle_compute::soft_blend`); it stays hard and draws in a pass that writes depth |
| The depth it reads | the pass's own depth attachment, held read-only (`depth_ops` and `stencil_ops` `None`) and bound at binding 17 through a depth-only view (`scene_depth`, `frame_graph/particles.rs`). No copy is made: the soft runs and the depth-writing runs get passes of their own (`particles::runs` over `(reads frame, soft)`). Binding 18 holds the surfaces' depth ([Surfaces in front](#surfaces-in-front)), or the same depth again when the view has no surface |
| The fade | `particle_draw.wgsl` `soft_k`: the gap is the scene's W less the fragment's, both in W-buffer units (the stored depth times `view.depth.x`); behind the surface the fragment is discarded, the hard test's answer, and in front it is `smoothstep` of the gap over the fade distance. The `*_soft` entries scale alpha (blends by source alpha) or the whole colour (premultiplied blends) by it (`soft_alpha`, `soft_whole`) |
| The fade distance | half the particle's own radius (`SOFT_SHARE`, 0.5): the vertex stage's largest corner reach times the particle's size, carried to the fragment in W units (times the length of `view.w_row.xyz`, `Out.soft`). A 1.125-unit plasma cloud fades over about 0.56 units; a spark over a hair. Strips (contrail-like systems) carry 0 and keep the hard test |
| Pipelines | `ParticleDraw::w_buffered_soft`: the main pipeline compares `Always` (the fade discards what is behind), the early one (`vs_early`) keeps `LessEqual` so the GPU can still reject behind the surface before shading |
| Per frame | `frame_graph::walk` sets the row for the stage (`options::set_soft_particles`); a pooled system is bound again when the depth texture it read changes |

```
fragment W          scene W
    |<---- gap ---->|
    alpha *= smoothstep(0, 1, gap / (0.5 * radius))     gap < 0: discarded
```

Tests:
`frame_graph::particles::tests::soft_and_depth_writing_systems_draw_in_passes_of_their_own`,
`every_soft_blend_has_its_soft_entry`, `options::tests`,
`graphics_options::tests`.

#### Surfaces in front

Glass writes no depth. Over a glass floor, the scene depth is whatever
lies under the glass. A smoke cloud standing on the floor would draw its
lower half through the panel at full strength, and the recess walls
underneath would cut it along a hard edge. Under Soft Particles, the
transparent surfaces in front of a particle hide it the way a wall does,
in every game. An explosion seen through a window still draws.

| Part | Rule |
|---|---|
| The surfaces | the structure's transparent parts that the view's sorted list draws before the effects' place (class below `layer_sort::EFFECT_CLASS`). This covers Halo 2's and Halo 1's structure glass and Halo 3's parts. The glue (`native_layers_glue::sorted_plan`, `StructureSurfaces`) gives them to the effects' place (`frame_graph::EffectsPlace::surfaces`, `Stage::surfaces`), and the particle stage reads them there |
| Not surfaces | a part that only adds light: every pass blends Add with destination factor One, or writes no colour (`surface_depth::adds_light`, `GpuWorld::is_surface`). Glow cards and light shafts hide nothing |
| The depth | `surface_depth::SurfacePass`: one depth-only pass per view and eye into a `Depth32Float` target that is cleared to 1.0. It uses one `draw_indexed` per surface part from the world's placed vertices and indices (`GpuWorld::surfaces`). The nearest surface wins (`LessEqual`). The fragment writes the same W-buffer value that the scene's depth holds. The pass runs in the particle stage's commands before its particle passes, and only when the view draws soft and has a surface |
| The tested point | the system's origin: where its effect location was born, the same point for all of its particles (`particle_set::System::born`, `View::origin`). The walk gives it as the location's first emitter instance's matrix position, `+0x34` (`render_bridge::particle_births::location_origin`). A detonation that scatters its particle centres both sides of a glass floor is on one side, its origin's. A system with no origin tests each particle's centre: a location that rides with the camera (byte 2 set: its position is camera-relative), one whose read faults or is not finite, first-person systems, and the pogo layers. A moving emitter (one attached to a projectile or an object) gives its origin as of this tick, not where each particle was born |
| The bias | the tested point moves 0.05 world units towards the eye (`depth::SURFACE_BIAS`), so an effect born on the glass (a grenade lying on it, an impact on it) is on the camera's side and does not change sides from frame to frame |
| The side test | once per particle, in the vertex stage (`vs_soft`, `vs_early_soft`, `surface_side`). The tested point is projected to its pixel through `view.viewport`, and its depth is compared with the surfaces' depth there. A point nearer than the surface, with no surface at that pixel, or off screen is on the camera's side: every fragment of the particle takes `min(opaque, surface)` as the depth behind it, for both the cut and the fade, wherever the particle's own centre lies. A point behind the surface keeps the opaque depth alone, so an explosion seen through a window still draws. The answer is flat across the quad (`Out.surface`), so a particle is never split along the glass |
| The flag | `particle_system::depth::SURFACES` (4) in `view.depth.w`, set on the view uniform only when the pass drew. A system with an origin gets view bytes of its own with `View::origin` set (`Drawn::own_view`), staged into its pooled view buffer. First-person particles never take the flag |
| Off | Soft Particles Off draws the retail test: no surface pass, no binding 18 read |

```
eye ----- glass ----- origin      origin behind the glass: opaque depth only
eye ----- origin ---- glass       origin in front: depth = min(opaque, glass)
                                  for every particle, centres below the glass too
```

**Cost.** The cost is one depth-only pass for each view and eye, made up
of a fast clear and one indexed draw per surface part. There is no second
full scene pass and no copy. Memory is one `Depth32Float` target per
target size: about 33 MB at 3840x2160 and 8 MB at 1920x1080. A target
that goes unused for 240 calls is freed. The pass reports to the GPU
timer as `surface depth`.

**Not covered.** Object glass (vehicle windows, scenery) is not a surface:
only the structure's parts are. Ribbons (contrails and effect strips) do
not take the surfaces. Their draw has no soft path, and a strip has no
single centre to test a side from.

**Checking it.** `render.particles` gives `surface_parts` for the main
view, and `origin` and `behind_surface` for each system. `behind_surface`
is the CPU copy of the side test (`surface_depth::behind_surface`): with
an origin it is 0 or `live`, as the eye-to-origin segment, biased, crosses
a surface triangle; without one it counts the centres whose segment does.
On a glass floor, a detonation on the floor reads `behind_surface: 0`.
The same detonation seen from under the glass reads `live`.

Tests:
`surface_depth::tests::the_side_of_a_glass_floor_is_the_eyes_segment_crossing_it`,
`a_part_that_only_adds_light_is_no_surface`,
`render_particles::tests::particles_seen_through_a_surface_count_behind_it`,
`particle_births::tests::a_locations_origin_is_its_first_emitters_position`.

#### Sun and smoke shadows

Under Lighting Dynamic, where the sun's cascades are drawn
([dynamic-lighting.md](../lighting/dynamic-lighting.md), "The frame"), the
alpha-blended templates take the live sun with its shadow and cast a soft
shadow of their own. Retail draws the retail programs, and so
does Dynamic with `particle.sun` 0: their pipelines are not the lit ones,
so not a pixel changes (`particle_light::share_for`).

| Part | Rule |
|---|---|
| Which systems | `particle_alpha_blend`, `particle_alpha_multiply_add`, `particle_alpha_blend_tint` (`particle_light::lit_blend`). Additive ones are light, the distortion bends the frame, glass and the alpha test are not smoke |
| The lit draw | the same program with its colour times `(1 - s) + s * S * T * strength` (`particle_draw.wgsl` `particle_lit`, the `fs_lit_*` entries; `ParticleDraw::w_buffered_lit`): `s` is `particle.sun` (0.6), `S` the cascades at the fragment's world position, 1.5 texels towards the sun, four 2x2 compares half a texel apart, `T` the smoke between it and the sun, `strength` the live sun's scale with the Glamour boost, as objects take it (`xps_sun_receive`). In shade the smoke keeps `1 - s` of its colour: dim, never black |
| The opacity map | 1024 x 1024 over 96 world units about the eye, square to the sun, its centre snapped to its texels, 400 units deep (`particle_light::{EDGE, HALF_WIDTH, HALF_DEPTH}`). Each blended world system's particles are drawn into it as sun-facing quads of their size, turn and sprite (`vs_smoke`, `fs_smoke`): one `R16Float` multiplies in `1 - a * particle.shadow`, another keeps the least depth along the sun of a particle that covers the texel |
| The smoke's `T` at a point | the map's transmittance where the point lies past the nearest smoke along the sun, faded in over one world unit; 1 nearer the sun than the smoke, off the map or with no map this frame |
| The ground's shade | one full-screen pass on the view's colour before the particles draw (`fs_smoke_shade`): the scene's W-buffer depth back to a world point through the view's clip rows and W row, then the colour times `1 - s * min(S * strength, 1) * (1 - T)`. Ground in the cascades' shadow, the sky and ground with no smoke over it keep their colour |
| Order in the stage | the kernels, then the map, then the shade, then the systems' draws, so the particles' own light reads this frame's map |

First-person systems are lit but cast no shadow. The cost is one pass of
the blended particles' quads into a 1024 x 1024 map, one full-screen pass,
and five compares a lit fragment (**Estimate**, unmeasured).

#### Part events

`FrameScene::part_events` holds the decal, light and lens flare parts the
sim's effects phase made ([effects-parts.md](../../sim-effects/effects-parts.md)).
`native_render::part_scene` names the stage that owns each and counts it at
every seal (`scene_part_<kind>_<owner>` in `render.scene`); it adds no
stage, pipeline or shader.

| Event | Owner | Drawn from the event |
|---|---|---|
| decal or light, made by the guest too | the decal stage (`DecalItem`) or the light stages, from the guest's datum | no: an event carries a tag, a place and a scale, no geometry, so drawing it too would draw the part twice |
| flare, not made by the guest | none | no: retail draws no flare for `lens` and `MGS2` parts |
| decal or light the guest did not make | none (`unowned`) | no: the decal stage's input is the vertex build, which is not ported |

A decal event becomes a stage input when the decal vertex build is Rust's
and the guest stops making the datum; a light event when the light arm
stops calling `0xc0350`.

## Rules and limits

- Coverage comes from the `particles` stage counters in `H2_FRAME_STATS` (suppressed, and positive reference and display ranges in view bucket `other`). Resource and range refusals are named counters, not receipts.
- The feature test `crates/engine/render-bridge/tests/native_particles.rs` requires render-safe leaf and visibility hooks and verifies that the particle update and layered handlers have no particle hooks.
- `crates/engine/native-render/tests/particles_compute_gpu.rs` runs an invented system for forty frames on the GPU and on the CPU reference, more than a workgroup of particles dying across blocks, and requires the same particles in the same order within float tolerance (frame windows are skipped within 1e-3 of a frame boundary). It checks that a dead particle is compacted out, that births past the capacity drop, and that the draw's instance count is the GPU's: a stale record past it is not drawn. It skips without a GPU adapter.
- One `GpuParticles::update` or `mirror` per submission: the step and births go through the queue. `mirror_staged` copies them in encoder order, so a system may be mirrored again later in the same encoder.
- `particles_compute_gpu.rs`' `a_staged_mirror_is_the_queued_one_with_one_queue_write_a_submission`: three systems mirrored through one arena make the arena's single queue write and the same particles and draw arguments as the queue-written mirror.
- `frame_graph/particles.rs` tests: a published system plans one stage a view, after the op that ends in slot 9 and before the next that starts there, holding the system's own bitmap; no system, no birth, no D24 W-buffer or no game view plans none.
- `frame_graph/ribbons.rs` tests: a view with a contrail or effect quad plans one stage after its last stage before the sorted transparents; particles alone, no item or no game view plan none. `ribbon_draw::tests`: each blend mode is the image's table row; mode 10 is opaque; the constant-colour modes, the invalid mode and the three-stage combiner are named refusals. `effect_bitmaps::tests`: a bitmap is taken by datum and image until cleared.

## Not verified

- Pixel parity of colour, depth and particle evolution against D3D over the first 4,000 presents of the Old Mombasa level, including a contrail-bearing projectile and the four-vertex effect builder.
- Combat and explosion sections at render scale 1 and 2 and two views, with a receipt on each copy: sprite blending, near clipping, alpha test, additive particles and D3D-only neighbours.
- Sorted and direct beams, a lens with changing occlusion, a light volume or trail, both material-strip callbacks, and a weather BSP in line and point modes.
- Query results and weather and beam simulation state equal to the D3D baseline; refused point draws keep their D3D receipts.
- Timings: warm p50 and p95 with diagnostics off.
- GPU particle systems: the walk's answer and the frame graph's particle stage on a running game (which walks are taken, against the D3D draw), that the guest's bitmap pointer is the map tag's data address, which templates the menu and levels refuse by name, a `Definition` from a disc particle tag, the mirror's game host, that the three classes' quads and fades and the additive tint match the D3D draw, and that the guest's `axis` is in the position's space (the programs transform `v4` by `c[174..176]` but not `v1`); update and draw cost at 1k, 10k and 65k particles.

## Related

[native-renderer.md](../native-renderer.md), [native-transparents.md](../world/native-transparents.md), [native-decals-research.md](native-decals.md).
