# Water surfaces

Status: Partly built. Halo 3's water (`rmw `) draws: tessellated, displaced, refracting, reflecting, foamed, lit by the view's dynamic lights and under the level's atmosphere. Its ripples draw (stamp and step passes before the water). The underwater view is not drawn. Not checked in a running game yet.
Code: `crates/engine/native-render/src/water/` (`mod.rs` tessellation and the look block, `water.wgsl`, `ripple.rs` with its two passes, `gpu.rs`, `reference.rs`, `sim.rs` the waves for the simulation), `crates/engine/sim-core/src/water.rs` (the clock, the wave maths and the query), `h3/water.rs` (the Halo 3 adapter), `crates/formats/level-packs/src/water_pack.rs`, `crates/games/h3-convert/src/water.rs`. Tests: `water/tests.rs`, `h3-convert/src/water_tests.rs`, `water_pack.rs`.
Switch: the Reflections row (`H2_REFLECTIONS`), listed in [switches.md](../../runtime/switches.md).

A game-neutral water renderer: a BSP's water surfaces and their looks come from a water pack beside the map, are tessellated at load, displaced by the look's wave arrays in the vertex stage, and shaded in one pass that reads a copy of the scene behind. The maths is Halo 3's water shader ported from its retail microcode; nothing in `water/` names a game, so Halo 1 and Halo 2 water can feed it a pack and a light. The surface reflects the look's cube, or under Reflections Planar and Full the frame's own mirrors and probe.

## How it works

```mermaid
flowchart LR
  I["h3-convert: cluster mesh water parts + decl 26/27"] --> P["water.h2wp: looks + surfaces"]
  T["h3_convert::water::texture: arrays, cube stacked"] --> X["textures.h2tp"]
  P --> L["native_world_glue::halo3_water"]
  X --> L
  L --> W["water::gpu::Water: tessellate, maps, light"]
  W --> S["H3WaterStage: first stage of the sorted list"]
  S --> D["copy colour+depth, draw surfaces"]
```

### The water pack

`level_packs::water_pack` (`.h2wp`, `<data>/materials/<map>-bsp<N>/water.h2wp`, beside the texture pack). Little-endian, checked on read and write.

| Part | Holds |
|---|---|
| header | magic `H2WP`, version, the BSP's structure checksum, look and surface counts |
| look | name; `Options` (global shape none/paint/depth, foam none/auto/paint/both, reflection, refraction, bank alpha, colour map); 59 `f32` by `param::*`; seven maps (`map::*`: texture pack key, `Layout`, layers, clamp) |
| surface | look index, lightmap page (-1 none), cluster, vertices (25 `f32`: position, uv, normal, tangent, binormal, lightmap uv, the nine water values), triangles (`u32` x3) |
| ripples | a flag byte, then when 1: the pattern map (the `water_ripples` array's texture pack key), the `rwrd` definitions (path, header word, up to three entries of eight `f32` named `unknown_0` to `unknown_7`) and the liquid global materials' three definition indices (small, medium, large) |

A look's arrays and cube are pack textures with their square slices stacked down one 2D texture, mips made per slice (`h3_convert::water::stacked`); an array's slice count is its height over its width. `v8u8` (the slope array) is stored biased: byte `b` is `(b - 128) / 127`, so the shader's `(t * 255 - 128) / 127` gives back the signed texel.

### Halo 3

`h3_convert::structure::convert` takes each cluster mesh's water parts out of the sections (`water::split`): each part's triangles over the vertices they name, each vertex with the nine floats of its water vertex (`geometry::Mesh::water`, from declaration 27 through declaration 26's corners). The import writes the pack (`cmd-h1::h3_store_import::water_pack`) with one look per `rmw ` method (`water::look`), and the texture pack gains the looks' maps (`textures::map_paths`, `water::texture`). An instance mesh's water stays in its section, untessellated, named as a loss.

`water::ACCEPTED` lists the picks the decode covers; another refuses the look by name and its surfaces are left out, named. `watercolor` `pure` draws the flat `water_color_pure` in place of the colour map and `bankalpha` `paint` takes the bank from the colour map's alpha ([notes/2026-12-06-water-shader-evidence.md](../../games/h3/notes/2026-12-06-water-shader-evidence.md), "Options of the other maps").

### Tessellation

`water::tessellate` splits each triangle into `level²` at load, `level` the largest that keeps the level under 600,000 triangles (`level_for`), 15 at most (retail's cap). A point on an edge is made from the edge's two vertices in index order, so neighbours make it bit for bit alike and the displaced surface has no cracks. Retail's `water_tessellation` pass sets a factor per edge by distance (**S**: uniform here).

### The shader

`water.wgsl`, after Halo 1's view block, the adapter's WGSL (`water_light`, `water_dynamic`, `water_fog`) and the reflections' declarations (`shaders::psh::ssr::wgsl_water`). `water::reference` is its CPU copy.

Vertex (`static_per_pixel`'s vertex shader):

1. The frame: tangent `T`, side `B' = -binormal`, normal `cross(T, B')`.
2. The global shape at the water's coordinates (values 6, 7): painted, the shape map's red (height) and green (choppiness); by depth, `saturate(depth / globalshape_infuence_depth)`; none, 1.
3. Two fetches of the displacement array: the main at the uv through its transform, slice `time_warp`; the aux through the slope array's transform, slice `time_warp_aux`. Each texel is `(g, r, b) * range - range / 2` (forward, side, up).
4. `d = (main * wave_height + aux * wave_height_aux) * amplitude / sqrt(max scale)`; forward times `choppiness_backward` where it leans back, `choppiness_forward` ahead; side times `choppiness_side`; both times the shape's choppiness; up times the shape's height.

Pixel:

1. Three slopes from the slope array: main, aux, detail (the main's coordinates and slice scaled by `detail_slope_scale`). `slope = aux * sqrt(shape h_aux) + detail * steepness + main * sqrt(shape h)`, over the level of detail `max(distance / wave_visual_damping_distance, 1)`; the refraction's uses `max(sqrt(shape h), minimal_wave_disturbance)`.
2. The bent normal `normalize(nz N + sy B' + sx T)`.
3. Refraction: the scene copy at the pixel moved by `refraction_texcoord_shift * slope * saturate(3 thickness) * saturate(2 / distance)`, back to the unmoved pixel where the moved one is in front of the water. `T = exp(-murkiness * lerp(ray, drop, refraction_depth_dominant_ratio)) * saturate(1 - distance / refraction_extinct_distance)`; the refraction is the colour map times `watercolor_coefficient` and the light, mixed to the scene by `T`.
4. Reflection: the cube along `reflect(-V, N)` times `reflection_coefficient`, weighed by `min(a, sunspot_cut) + saturate(a - cut) * saturate(light - shadow_intensity_mark)^2`.
5. Fresnel `F0 + (1 - F0)(1 - N.V)^2.5`, `F0` the look's `fresnel_coefficient`.
6. Diffuse `saturate(N.z) * water_diffuse * light`; bank `saturate(depth / bankalpha_infuence_depth)`, or with painted bank alpha (option 2) the colour map's alpha at the colour uv.
7. Foam: by height `saturate((rise - foam_height) / (top - foam_height))^foam_pow`, painted the shape map's blue, or the larger; times the foam maps' alphas.
8. `lit = lerp(lerp(scene, lerp(refraction, reflection, F) + diffuse, bank), foam, foam amount)`.
9. The atmosphere, last (`reference::fogged`): `lit * extinction + inscatter * exposure`, the extinction and inscatter from the adapter's `water_fog` at the vertex (the displaced position and the eye). Then the dynamic lights (`reference::with_lamps`, `lit_by`): `water colour * watercolor_coefficient * water_dynamic(world, N)` weighted by `bank * (1 - foam amount)`, so they light the water where it is the surface drawn and not the scene it shows through. Then to the screen as the level families take it (`h3_to_screen`).

The scene copy is the frame's display colour; `water_from_screen` inverts `h3_to_screen` (`x = 2 cos(acos(-s²)/3 - 2π/3)`) so the scene and the water's light add in exposed units. The water's own terms are times the camera's exposure (`h3::world::current_camera`).

### Drawing

`H3WaterStage` (`game-render::native_layers_glue::h3`) is the sorted list's first stage when the BSP has water (`Ready::h3_water`): over the opaque world, under every transparent the list sorts. Its record (`h3_render::water::draw` over `GpuWorld::level_water` → `Water::encode`) copies the view's colour and depth into the water's own copies (made again when the attachments' size or formats change), writes the view block and each look's block (`look_block`: the animation stepped to the clock, the exposure, the Reflections mode, the eye), then draws every surface with depth tested and written, no blend: the pass composes the scene itself.

### Reflections

| Reflections | The water reflects | Fresnel |
|---|---|---|
| Retail | the look's cube, as retail | `fresnel_coefficient`, 2.5 |
| Planar | the lake mirror where the fragment is within 0.5 units of a mirror's height (`MIRROR_REACH`), else the cube's sky; the cube's sun spot on top | `fresnel_coefficient`, 2.5 |
| Full | the march first, then the mirror, then the live probe (campaign) or the cube's sky; the sun spot on top | `WATER_F0` 0.04, `WATER_K` 2 (`shaders::psh::water_fresnel`) |

The stage reports its flat stretches as mirror planes (`water::planes`: triangles flat within `WATER_FLAT`, grouped within `lake::SAME_HEIGHT`), so `frame_graph::lake` plans the mirrors before it and the reflection copy is taken there ([graphics-options.md](post/graphics-options.md), "Reflections"). A sloped stretch (a river's run downhill) has no mirror; under Full the march still answers there. The row reaches the stage through `options::reflections()`.

## Interfaces

| Caller | Calls |
|---|---|
| `game-render::native_world_glue` (BSP load) | `halo3_water` reads the pack by structure checksum; `h3_render::water::install` → `ProgramSet::install_level_water` (`h3_render::water::new` → `water::gpu::Water::new`) |
| `native_layers_glue::sorted_plan` | `H3WaterStage` first in the transparents slot when `Ready::h3_water` is set |
| `H3WaterStage::record` | `h3_render::water::draw`: the look blocks (`look_block`) and `Water::encode` (copies, uniforms, draws) |
| `Water::encode` | `frame_graph::reflections::group_for` for group 2 |

Groups: 0 the view block and the adapter's view block (`VIEW_BINDING`, a read-only storage buffer of `Light::view_bytes`, written each draw from `Water::encode`'s `view` bytes); 1 the look block, the seven maps, two samplers, the light (`LIGHT_BINDING` on); 2 the reflections; 3 the scene copies.

A game's adapter gives a `water::Light` (`water/mod.rs`): WGSL defining `water_light(lightmap, n)` (irradiance over pi), `water_dynamic(world, n)` (the dynamic lights' irradiance before the albedo) and `water_fog(world, eye)` (a `WaterFog`: extinction and inscatter, `1` and `0` for none), its group 1 bindings, and the size of the view block it fills each draw.

Halo 3's (`h3_render::water`): `water_light` reads the surface's SH lightmap page through `xps_lightmap_halo3`; `water_dynamic` is the family's light list (`lights_core.wgsl`: `H3Light`, `h3_light`, `h3_lights_plain`) at the water's view block, each light through `h3_light` as the family's loop runs it, none shadowed; `water_fog` is the family's `h3_scatter` (`atmosphere.wgsl`) over an atmosphere uniform in group 1 (`level_atmosphere`: the level's materials' atmosphere, off under Halo 2's authored fog). The light list is `lights::bytes` for the view's lights, nearest the eye first, with the day's words (the atmosphere's sun turns with the true sun as the family's does).

## Rules and limits

- The water draws first in the sorted list: over the opaque world, under every sorted transparent; it writes depth. A transparent under the surface is hidden by it.
- Multiview passes draw no water (logged once).
- A map the texture pack lacks draws a neutral stand-in (no displacement, no slope, white, a black cube), logged once.
- Not drawn: the underwater fog. The dynamic lights draw unshadowed (no sun cascades, no local shadow lookups on the water) and always: the `no_dynamic_lights` pick is not read from the look.
- Every surface draws each frame; no cull by bounds.
- The animation runs on game time: the tick the frame noted (`sun_live::noted_tick`), as seconds (`water::sim::time_at`), stepped at the tick rate (30 a second), so a pause holds the waves and a replay reads the same ones. A frame between two ticks draws the last tick's waves.

## Ripples

Halo 3's ripple pass, game-neutral in `crates/engine/native-render/src/water/ripple.rs` (`ripple_stamp.wgsl`, `ripple_step.wgsl`); the evidence is [the ripple note](../../games/h3/notes/2026-12-09-h3-water-ripple-underwater.md). Constants marked **S** are values the disc does not give; they are named once, in `ripple.rs` (`BUFFER_SIZE` 256, `WINDOW_RADIUS` 24, `MAX_PARTICLES` 256, `RING_SPEED`, `RING_CYCLES`, `WINDOW_OUTER`, `WINDOW_FALLOFF`, `MAX_FRAME_DT`) and in `h3-render/src/water.rs` (`SMALL_BELOW`, `MEDIUM_BELOW`, `STRENGTH_SCALE`, `SPREAD_SCALE`, `SAME_IMPACT`).

```mermaid
flowchart LR
  E["part events (decal, light)"] --> C["ripple::note_contact"]
  C --> A["h3_render::water::stamps"]
  A --> P["Particles (CPU ring, ages by frame time)"]
  P --> S["stamp pass: quads, additive, Rgba16Float"]
  S --> T["step pass: height, 2 slopes, weight"]
  T --> W["water.wgsl: slope, foam, vertex lift"]
```

| Piece | What it does |
|---|---|
| `Stamp` | position, radius, strength, pattern slice, ring cycles, life, spread: the neutral input; `Ripples::spawn` |
| `Particles` | the live stamps, a ring that drops its oldest past `MAX_PARTICLES`; aged by real frame time (`Ripples::frame`, at most `MAX_FRAME_DT`); retail's memexport spawn and update are this CPU copy (**S**) |
| Stamp pass | each particle a quad in the camera-centred window (`ripple_uv`: `d / sqrt(|d|)`, shared WGSL with the water), `x = (pattern.r - 0.5) * amplitude` times a ring cosine, `y` a window weight, summed additively (`stamp_texel`) |
| Step pass | `step_texel`: height, slopes by one-texel differences, weight, each 0.5-biased, edge mask 0.497 |
| Water read | slope added (gain 6, buffer v to the frame's x), the slope divisor's floor becomes `1 + sx + sy` in 0.3 to 2.1, foam `max(foam, weight)`, vertex lift `0.1 h min(10 bank + 0.1, 1)` with the chop divided by `1 + 3 |h|` |
| Off | the window block's `w` is 0 with no live particle; every read sits behind it and the neutral values add nothing, so the output is the water without ripples |

Bindings: group 0 from `gpu::RIPPLE_BINDING` (window block, slope buffer, sampler). The pattern is the pack's `water_ripples` array; without it the buffers exist and no ripple starts.

Stamps come from the engine's decal and light part events (`part_scene::account` offers each as a `Contact`); the Halo 3 adapter keeps those within `MIRROR_REACH` of a water plane's height and inside its bounds, sizes them by the effect's scale, and makes each stamp from the first liquid material's definition (`stamp_of`: `unknown_0` amplitude, `unknown_2` radius, `unknown_5` life, `unknown_6` growth, all **S**). 

Objects moving through water start none yet: no object frame stream gives a handle and a world position at the draw. Whether a bullet that hits water makes a part event is unchecked in a running game.

## Waves as simulation state

The waves carry buoyancy, so they are simulation state every peer shares: a function of the surface's place and the game tick, never a wall clock, with no render type in the maths.

| Piece | Where |
|---|---|
| The clock: `game_seconds(tick)` (30 ticks a second) | `sim-core/src/water.rs`; `water::sim::time_at` is what the water stage reads |
| The wave maths: `signed`, `displacement_texel`, `Wave`, `displace` (the vertex stage's, one source; `water::reference` re-exports it) | `sim-core/src/water.rs` |
| A look's wave values and a displacement array read on the CPU (`WaveLook`, `Texels`: bilinear within a slice, two slices mixed, as `water_array`) | `sim-core/src/water.rs` |
| The query: `WaveSurfaces::sample(position, tick)` gives the surface height and normal; `Bodies::depth` how far a point is under it | `sim-core/src/water.rs` |
| The seam: `sim_core::water::bodies()`, the level's bodies; a game's loader registers, a map change clears | `native_render::water::sim::register` builds a body from a water pack and its texture pack; `native_world_glue` calls it beside `h3_render::water::install` |

The query takes the triangle of the surface holding the point's x and y (of several, the one whose height is nearest its z), mixes its corners' uv, amplitude, depth and shape coordinates, and adds the displaced rise times the normal's z to the surface's height. The normal is the slope of that height 0.05 world units either side. The forward and side shifts the vertex stage also makes do not change a point's height to first order and are left out; the painted global shape is read from its map as the shader does.

The simulation has no water test for Halo 3 levels yet: no buoyancy or swim step reads `Bodies`. Halo 2's sim has none to route either: no Rust sim crate (`sim-havok`, `sim-objects`, `sim-world`, `sim-bridge`) reads a water plane, volume or medium, `disc/ghidra-functions.tsv` names no water, buoyancy or liquid routine, and `h3_convert` emits water only as the render pack's surfaces (no plane or volume for the sim). Halo 1's `sim-collision` `queries::liquid` is a flat-plane test on Halo 1's structure, not reachable from a Halo 2 level. A buoyancy step is a new feature with no retail Halo 2 behaviour to match; its design (Halo 3's water drag by material, `matg` extension `+0xc4`) is open. The first step to ask it is `sim_core::water::bodies().depth(position, tick)` (positive under the surface). Tests: `sim-core` `water::tests` (the clock, the array's slice mixing, the height and its tick dependence, the registry), `native_render::water::sim::tests` (the query against `reference` at fixed ticks, the clock, a missing map, the registry's depth).

## Evidence

- The shader's decode, values and maps of Valhalla's `riverworld_water_rough`: [tools/h3/notes/2026-12-06-water-shader-evidence.md](../../games/h3/notes/2026-12-06-water-shader-evidence.md).
- The streams: [tools/h3/notes/2026-12-06-water-streams-evidence.md](../../games/h3/notes/2026-12-06-water-streams-evidence.md).
- **S**: the light. Retail reads its lightmap's two layers (`(a + b) * 2 - 2` times `c210` and the layers' alphas); the bundle holds SH, so the water takes the SH irradiance for its bent normal.
- **S**: the atmosphere. The `rmw ` look holds none; the water takes the level's materials' (every material of a level takes the camera's setting), evaluated per vertex on the displaced position as the family evaluates it on the undisplaced one. The lamps' albedo is the water colour times `watercolor_coefficient` and their weight the bank less the foam; retail's water light pass is not traced.
- **S**: the animation functions. Every animated value is read as a ramp from its function's first value to its second over its period (types 2 and 8 on Valhalla).
- **S**: the slices. The arrays' two nearest slices are mixed; Xenos' filter across slices is not traced.
