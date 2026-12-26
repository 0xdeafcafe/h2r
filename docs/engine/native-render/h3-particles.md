# Halo 3 particles, native

Status: Design. Halo 3's own particle system is not built: `h3_convert::particles` converts each system to a Halo 2 one and names what that drops, and lights and decals convert to Halo 2's `ligh` and `deca` ([weapons.md](../../games/h3/weapons.md#particles)). "Slices" is the build order; "Open choices" waits on the owner.
Code: the conversion is `crates/games/h3-convert/src/particles.rs` over `crates/games/h3-map/src/defs/prt3.txt`. The slices add `pmdf.txt`, a tag definition for the new group in `crates/formats/tag-defs-data/defs/`, a births module in `crates/engine/sim-effects`, and extend `crates/engine/native-render/src/particle_*.rs` and `frame_graph/particles.rs`. Tests: "Test plan" below.
Switch: none.

Halo 3 effects keep their particles, lights and decals. A Halo 3 particle system becomes a tag of a new group that holds Halo 3's own particle system; the converted `effe` stays a Halo 2 `effe` and names it from a part. The sim makes each particle's birth, deterministically, from the effect's own random stream; the native renderer ages, moves and draws the particles on the GPU through the buffers, kernels and stage that already draw Halo 2's. Lights and decals are converted to Halo 2's `ligh` and `deca` and go through the existing effect part arms and native light and decal stages. The rule: a birth is a function of sim state alone, and nothing after the birth reaches the sim.

## How Halo 3 does it

Facts and counts are in [the evidence note](notes/2026-12-06-h3-particles-evidence.md) ("Evidence" below).

### The tags

```text
effe ─ events[] ─┬─ parts[]            (snd!, jpt!, decs, ligh, lens, ltvl, cntl, beam, ...)
                 └─ particle_systems[] 0x5c   location, coordinate system, flags, LOD and near fade
                      ├─ particle ──► prt3 0x194   look: render method, 7 properties, sprites, pmdf, attachments
                      │                  └─ pmdf          mesh particles (debris), 19 on Guardian
                      └─ emitters[] 0x2f0  shape, 18 properties, movements, runtime GPU tables
                           └─ template ──► pmov            editor template; the emitter holds its own copy
```

| Piece | Holds | On Guardian |
|---|---|---|
| particle system (`effe` event, `h3-map` `effe.txt` `particle_systems`) | `particle` (`prt3`), `location_index`, `coordinate_system` (world, local), environment, violence and camera modes, `sort_bias`, flags (offscreen, LOD, splitscreen, inherit velocity, die with the effect, near fade override), `pixel_budget`, near fade and LOD in and out ranges | 2734 systems in 620 of 699 effects; 375 local |
| emitter (`emitters`, 0x2f0) | `emission_shape` (sprayer, disc, globe, implode, tube, halo, impact contour, impact area, debris, line, breakable surface), model axis, bounding radius, UV scrolling, 18 properties: translation and direction (vectors), seven scalars at `+0x88` to `+0x148` that `effe.txt` names only `ending_interpolant_*` (counts, emission rate and lifespan by their values: **S**), then self acceleration, initial velocity, rotation, rotation rate, size, two scales, alpha and alpha black point, `particle_movement_flags`, `movements`, `runtime_gpu_properties` (13 float4), `runtime_gpu_functions` (16 floats each), `runtime_gpu_colors` (float4) | 2741; one per system but 7 |
| property (0x20, emitter and `prt3`) | input, range input, output modifier, modifier input (one byte each, 21 inputs: particle age, system age, particle and system random, four particle and two system correlations, emission time, location LOD, game time, effect A and B scale, particle rotation, location random, distance from emitter, explosion animation and rotation), a function, a constant, flags | per-particle inputs (age, random) drive size, scale and alpha; system inputs drive the emitter's counts and placement |
| `prt3` (0x194) | flags, attachments (`foot`, `snd!`, `effe` on death or collision), an `i16` at `+0x14`, 0 to 9 (the billboard style: **S**), a render method of `shaders\particle` (10 option categories), seven properties at `+0x7c` to `+0x140` (aspect, colour, intensity, alpha, frame, animation rate and palette by their values: **S**), `pmdf`, the sprite window and frame table | 482 tags, 477 named; 37 with attachments, 39 with a `pmdf` |
| `pmov` | parent `pmov`, flags, movements (physics 3 parameters, collider 2, wind 3, swarm 9) | 15; only physics and collider used |
| movements on emitters | physics (ids 0, 1, 2) on 1713, collider (0, 1) on 292, the collider only with collide-with-structure | swarm and wind unused |

The `runtime_gpu_*` blocks are retail's bake of the emitter's per-particle properties for the GPU, in the layout the update shader's constants take (13 properties, up to 25 functions, 8 colours). The `prt3`'s last two blocks are the draw's sprite window and frames.

### The runtime

```mermaid
flowchart LR
  part[effect event 0x822388a0] --> create[particle system create 0x82236260]
  create --> arrays[particle_system 320, particle_location 576, particle_emitter 576]
  arrays --> cpu[CPU particles: 512]
  arrays --> proxy[c_particle_emitter_gpu: proxy a emitter, rows of 16]
  proxy --> spawn[particle_spawn: memexport births into rows]
  spawn --> update[particle_update: memexport age, move, collide]
  update --> draw[particle_shared_vertex_shaders: billboard or mesh, draw 0x8245f680]
```

| Step | Where | What |
|---|---|---|
| Start-up | `0x82232d60` → `0x822b3e30`, `0x8245f4d8` | the four data arrays and the GPU state: 448 rows of 16 particles (7168), one proxy an emitter |
| Create | `0x82236260` (`creating-particle-system`) | an event's particle systems, their locations and emitters |
| Births | `particle_spawn` (explicit shader 27) | its only constant is the memexport stream: the CPU computes every birth and the shader writes it into a row |
| Update | `particle_update` (explicit shader 26), per frame from `0x824474f0` | `delta_time`; the emitter's properties, functions and colours; system state; collision against the weather occlusion map (`collision`, `tiled`, `world_to_occlusion`) |
| Draw | `0x8245f680`; `particle_shared_vertex_shaders` | the vertex shader reads the particle state and builds the billboard (camera axes, sprite frames, motion blur) or the mesh (`g_all_mesh_variants`); the pixel shader is the render method's option set |

Contrails, light volumes and beams have the same shape: a GPU class, a spawn and an update shader (43, 44, 57, 69) and a shared vertex shader.

## The new group

The group carries one Halo 3 particle system as Halo 3 stores it, made ready for our GPU. Halo 2's `prt3` FourCC is taken, and Halo 3's `prt3` is a different layout, so the group has a FourCC of its own ("Open choices" 1).

| Part of the tag (proposed) | From | Notes |
|---|---|---|
| system | the `effe` particle system element | location index stays the effect's; flags, sort bias, budgets, fades, LOD ranges |
| emitters | each emitter | shape, axis, radius, UV scroll, the 18 properties as functions, movements (physics, collider), the retail GPU tables kept as bytes |
| look | the `prt3` | billboard style, the 10 render-method options, the shader's bitmaps and constants resolved from its parameters, the 7 properties, sprite window and frames, attachments |
| mesh | the `pmdf` | through `h3-convert`'s render geometry path, or a reference to a converted model ("Open choices" 3) |
| bitmaps | the render method's parameters | `bitm` references converted by the existing bitmap step ([bitmaps.md](../../games/h3/bitmaps.md)) |

Every field is Halo 3's value in Halo 3's units, little-endian once stored. Names come from `h3-map` definition files made with `cargo xtask gen h3-def` and proved by the tag round trip on every `prt3` and `pmdf` of Guardian and Valhalla, as for the other groups ([tags.md](../../games/h3/tags.md)). Whether the tag also carries the Halo 3 format marker another lane is adding is "Open choices" 2.

## The converted effect

The converted `effe` keeps Halo 2's layout. Each Halo 3 particle system becomes a part of its event whose `type` names the new tag:

| Halo 2 part field | From the Halo 3 particle system |
|---|---|
| `type` | the new group's tag, `halo3\<effect path>` plus the event and system index ("Open choices" 1 decides one tag a system or a shared look) |
| location | `location_index` |
| create in, violence mode | `environment`, `disposition` |
| flags | camera mode; local or world space travels in the tag |
| velocity, cone, scale bits | unused: emitters place their own particles |

Halo 2's own `particle_systems` block (`prt3` or `PRTM` only, `0x00173cb0`) stays empty. The part switch (`sim_effects_parts`, [effects-parts.md](../sim-effects/effects-parts.md)) gains an arm for the group: it starts the system's births in Rust and draws nothing from the RNG streams Halo 2's arms use. Today a group with no arm takes retail's return, so a build with the parts and no arm plays the rest of the effect.

Lights and decals use the paths Halo 2 effects use:

| Halo 3 part | Converted to | Drawn by |
|---|---|---|
| `ligh` (40 parts on Guardian) | a Halo 2 `ligh` ([formats/tags/effects.md](../../formats/tags/effects.md)): shape, radius, colour, intensity function, gel | the light arm (`0xc0350`) and the native light stages ([native-lights.md](lighting/native-lights.md)) |
| `decs` (414 parts on Guardian) | a Halo 2 `deca`: the render method's base map and blend mode, radius, lifetime and fade | the decal arm (`DECAL_CREATE` `0x17e670`) and the native decal stage ([native-decals.md](objects/native-decals.md)) |

The Halo 3 render-method looks of lights (gel) and decals (bump, palettized albedo) that Halo 2's layouts lack are named losses in the converter's report.

## Where each step runs

```mermaid
flowchart LR
  subgraph sim[sim, 30 Hz, deterministic]
    ev[event part arm] --> st[system start: seed]
    st --> em[emitter step: count, shape, birth values]
  end
  subgraph scene[frame scene]
    b[births by system and tick]
  end
  subgraph render[render, per frame]
    up[GPU update: age, kill, properties, movement] --> dr[draw: slot 9]
  end
  em --> b --> up
```

| Step | Side | Rule |
|---|---|---|
| system start, end, LOD state | sim | from the effect's datum and its event clock (`sim_effects::events`) |
| emission (how many, when) | sim | the emitter's count and rate properties at system inputs, an accumulator per emitter, whole births a tick |
| a birth's values | sim | shape, position, direction, initial velocity and rotation, the per-particle randoms and correlations, from the system's own stream seeded by the effect (`fixed_random_seed` when set) |
| ageing, properties over age, movement, collision, death | render | per frame on the GPU from `dt`; no result returns to the sim |
| attachments on death or collision | render | sound and effect events local to the renderer ("Open choices" 5) |
| draw, LOD fade, near fade, pixel budget | render | per view |

Births are visual state: outside the game-state hash, as Halo 2's effect part events are (`visual_events_leave_hash_unchanged`). A peer and a Theater seek that replay the same effect starts get the same births with nothing sent: the stream is the effect's, the tick is the sim's. The sim keeps live births in a store beside Halo 2's `ParticleStore` so a Theater seek restores systems mid-life ([sim-effects.md](../sim-effects/sim-effects.md)).

## In the frame

Halo 3 particles reuse the Halo 2 particle stage ([native-particles.md](objects/native-particles.md), "GPU particle systems"). Nothing is written twice:

| Existing piece | Use |
|---|---|
| `GpuParticles` (`particle_compute.rs`): buffers, `update` (age, kill, scan, scatter), `draw_indirect` | as is, in `update` mode: survivors age on the GPU. Halo 2 runs `mirror` |
| `particle_system::Definition`, `Property`, `ColourProperty` | extended with Halo 3's inputs and its seven look and emitter per-particle properties ("Open choices" 4) |
| `particle_compute.wgsl` integration | gains Halo 3's physics and collider movements |
| `particle_draw.wgsl` billboard, sprite table, `Blend`, distortion run | Halo 3's billboard styles and option set join as cases; `Blend` gains maximum, multiply add, the two `add_src_times_*`, inverse alpha and premultiplied alpha (`add_src_times_srcalpha` is 232 of Guardian's 482) |
| `particle_set::System`, publish, `frame_graph/particles.rs` | one published system per Halo 3 system; slot 9 (`ViewSlot::Transparents`), at the sorted list's effects place, after its Halo 3 glass; eyes share one update |
| `effect_bitmaps`, `SpriteBitmap` | Halo 3 sprites as converted `bitm` |
| `h3::probe::Probes`, `h3` fog and exposure constants | the `lighting` (probe order 0 or 3) and `fog` options, the exposure divide |
| `ribbons` stage | contrails, light volumes and beams when they come ("Halo 1 and Halo 2 later") |

The view's depth feeds `depth_fade`. Mesh particles draw the converted `pmdf` mesh instanced from the same particle buffer. Systems sort among themselves by `sort_bias`, then by distance; their place among the `h3` world's transparents is checked in a running game.

## Halo 1 and Halo 2 later

The group describes a whole system in Halo 3's terms, which hold Halo 2's and Halo 1's:

| Source | Fits by | Gains |
|---|---|---|
| Halo 2 `prt3`, `PRTM` with `effe` emitters | its properties (same input, range, modifier shape) and its emitters | Halo 2 particles off the guest walk: births from Rust, GPU ageing, the mirror retired |
| Halo 1 `pctl`, `part` | the same, simpler | Halo 1 particle systems drawn natively |
| Halo 3 `cntl`, `ltvl`, `beam` | their own spawn and update shaders (43, 44, 57, 69), the `ribbons` stage | contrails, light volumes and beams on converted weapons |

## Test plan

| Test | Tier | Shows |
|---|---|---|
| `prt3`, `pmdf` definitions round trip every tag of Guardian and Valhalla | disc (`h3-map`) | the layouts |
| census: every particle system of Guardian, Valhalla and Sierra 117 converts or names its loss; counts as in the note | disc (`h3-convert`) | the conversion's reach |
| a property's baked curve against the tag's `runtime_gpu_functions` at 64 samples | disc | the function evaluation matches retail's own bake |
| converted `effe`: one part a system, sound and damage parts unchanged, Halo 2's `particle_systems` empty | unit | the effect stays an `effe` |
| births: two runs, a seek and replay, and 30 against 60 Hz presents give the same births; the game-state hash is unchanged | unit (`sim-effects`) | determinism |
| emitter shapes and accumulator on invented emitters | unit | birth placement and counts |
| GPU against CPU reference for Halo 3 movement (physics, collider against a plane) over 40 frames | GPU test (`particles_compute_gpu.rs`) | the update |
| a Halo 3 system plans one stage a view in slot 9, shared by both eyes | unit (`frame_graph/particles.rs`) | frame placement |
| `ligh` and `deca` conversions of Guardian's parts read back through Halo 2's definitions | disc | lights and decals take the old paths |
| ucode text of `particle_update`, `particle_spawn` and the shared vertex shaders (`h3_map::shader`, `xenos-ucode`) | disc | the GPU state and the property encoding the port follows |
| on a running game (`h2 agent`): fire the assault rifle and throw a frag on Guardian; `render.stats` `effects.particles` counts Halo 3 systems, a frame capture shows the muzzle flash and smoke | run | the whole path |

## Slices

| # | Slice | Size |
|---|---|---|
| 0 | Evidence: the update and spawn binds, the CPU particle rule, the property encoding and the state layout from the ucode text | S, research |
| 1 | `h3-map` `prt3` and `pmdf` definitions with round trips | S |
| 2 | The new group: definition, `h3_convert::particles`, the converted `effe` part; census test | M |
| 3 | `ligh` and `decs` to Halo 2 `ligh` and `deca`; parts kept | M |
| 4 | Sim births: the part arm, system clock, emitter step, shapes, the store; determinism tests | L |
| 5 | Render: `Definition` and update for Halo 3, sprites, billboard styles, blends, publish from births | L |
| 6 | Options: depth fade, black point, fog, palettized albedo, self illumination, lighting, frame blend, distortion | M |
| 7 | Mesh particles (`pmdf`) | M |
| 8 | Attachments, LOD and pixel budget, near fade, local-space systems riding their marker | M |

Slices 1 to 3 need no running game. 4 and 5 land together for the first particle on screen.

## Open choices

1. **FourCC and split.** One new group a system (look copied into each of the 2734), or two (a system group naming a shared look group, 477 looks), and their FourCCs.
2. **The `·h3` format marker.** Carry it on the new group too, or let the group's FourCC say the format.
3. **Mesh particles.** The `pmdf` mesh inside the new tag, or a converted `mode` it names.
4. **Property evaluation.** Bake our 16-sample curves from the tag's functions (Halo 2's `Definition` form), or port retail's GPU encoding and read `runtime_gpu_*` as stored.
5. **Attachments.** Render-side sound and effect events (cosmetic, may differ between peers), or the 37 `prt3` with attachments simulated on the sim side as retail's CPU particles.
6. **Collision.** Retail's GPU collides with a weather occlusion map; ours against the view's depth, a level height field, or the sim's collision for collider systems only.
7. **Births in Theater.** Kept in the film's world sections (seek restores live systems) or rebuilt from effect starts on seek.
8. **Contrails, light volumes and beams.** In this group's family now, or a later design of their own.

## Rules and limits

- The converter keeps every particle system it can and names each loss by tag and reason; no system is dropped silently.
- A system the renderer refuses (capacity, a sprite table, an option not built) is a gap logged once by tag and counted in `render.stats`' `effects.particles`, and draws nothing.
- No birth draws from the gameplay RNG streams; no GPU result enters the sim.
- Capacity: retail holds 7168 GPU particles in 448 rows and 512 CPU particles; `GpuParticles` holds up to 65,536 a system.

## Evidence

Labels as in [materials.md](../../games/h3/materials.md): **D** read from the disc's tags or microcode, **X** read from the Halo 3 XEX, **S** supposed. Every count, offset and address on this page is in [the evidence note](notes/2026-12-06-h3-particles-evidence.md) with its method; the page's own choices are design.

## Not verified

- Which systems retail updates on the CPU, and which explicit shader each per-frame routine binds (evidence note, **S**).
- The meaning of the `prt3` words the note lists by value only, until slice 1's definitions are proved.
- The particle state's layout in the GPU rows and the packing of `runtime_gpu_properties`, until slice 0 reads the ucode.
- The place of Halo 3 particles among the `h3` world's transparents in a running game.

## Related

[native-particles.md](objects/native-particles.md), [effects-parts.md](../sim-effects/effects-parts.md), [sim-effects.md](../sim-effects/sim-effects.md), [native-decals.md](objects/native-decals.md), [native-lights.md](lighting/native-lights.md), [weapons.md](../../games/h3/weapons.md), [import.md](../../games/h3/import.md), [Halo 3 executable](../../apps/cli/zword.md) ("Halo 3 executable"), [evidence note](notes/2026-12-06-h3-particles-evidence.md).
