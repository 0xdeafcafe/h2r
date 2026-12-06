# Halo 3 particles evidence

Evidence for [h3-particles.md](../h3-particles.md): what Halo 3's effects hold in particle systems, lights and decals, and where `default.xex` makes, updates and draws particles. Nothing here states what our code does; the design page does.

## 2026-12-06, at 14fd65829d

Method. Tags: `guardian.map`, `riverworld.map` (Valhalla) and `010_jungle.map` on the owner's `halo3.iso`, read by a scratch Python mirror of the `h3-map` tag reader (the h3probe `h3.py` other Halo 3 lanes used) with the `effe` layout of `crates/games/h3-map/src/defs/effe.txt`; `prt3`, `pmdf` and `pmov` have no definition file yet, so their offsets below are found from the data (tag references, blocks and data references at fixed offsets across all 482 `prt3` of Guardian). String IDs through `h3_map::map::string_index`'s set table. Code: `default.xex` in the Ghidra project `h3` (`disc/ghidra/h3`), its `.rdata`, `.text`, `.data` and `.pdata` read through the ghidra-cli bridge's `memory read` (the project unchanged) and disassembled with `llvm-objdump` 22 (`--mcpu=pwr7`); function bounds from `.pdata`, callers by scanning `bl` targets and `lis`/`addi` pairs. Only retail data: no community Halo 3 source, no summers-aaron/halo-3, no blam-tags Xbox 360 code. Reproduce the counts with the scripts' logic over the `effe` definition, or with the disc tests the slices add.

Labels: **D** read from the disc's tags or microcode, **X** read from the XEX, **S** supposed (with what would verify it).

### Census

| | Guardian | Valhalla | Sierra 117 (`010_jungle`) |
|---|---|---|---|
| `effe` tags; with particle systems | 699; 620 | 841; 686 | 795; 689 |
| events; parts | 970; 887 | 1156; 1107 | 1069; 966 |
| particle systems; emitters | 2734; 2741 | 3013; 3021 | 2886; 2891 |
| systems with two emitters | 7 | 8 | 5 |
| distinct `prt3` named; `prt3` tags | 477; 482 | 494; 499 | 514; 520 |
| `pmdf`; `pmov` | 19; 15 | 18; 15 | 23; 17 |
| local-space systems (`coordinate_system` 1) | 375 | 490 | 396 |

Parts by group (**D**):

| Group | Guardian | Valhalla | Sierra 117 |
|---|---|---|---|
| `decs` | 414 | 409 | 417 |
| `snd!` | 149 | 212 | 171 |
| `proj` | 83 | 85 | 82 |
| `bloc` | 47 | 125 | 90 |
| `ligh` | 40 | 63 | 36 |
| `sefc` | 31 | 36 | 35 |
| `lens` | 29 | 46 | 33 |
| `ltvl` | 28 | 46 | 29 |
| `rwrd` | 25 | 31 | 28 |
| `jpt!` | 17 | 18 | 21 |
| `cntl` | 15 | 28 | 21 |
| `beam` | 6 | 6 | 0 |
| `weap`, `drdf` | 2, 1 | 1, 1 | 2, 1 |

Emitters on Guardian (**D**):

| Field | Values |
|---|---|
| `emission_shape` | sprayer 1355, tube 913, globe 224, halo 107, impact_area 71, disc 51, line 12, breakable_surface 6, implode 2; impact_contour and debris 0 |
| `particle_movement_flags` | physics alone 1421, none 1028, physics and collide with structure 290, plus vehicles 1, plus media 1 |
| `movements` | physics (parameter ids 0, 1, 2) 1713; collider (ids 0, 1) 292; swarm and wind 0 |
| `template` (`pmov`) | none 1090; `fx\physics_templates\_default` 613, `effects\particle_physics\default` 408, `impact_smoke` 233, `impact_sparks` 183, others under 75 |
| runtime GPU tables | 13 properties on every emitter; 6 to 13 functions; 4 to 6 colours |
| particle system flags | bit 11 (override near fade) 351, 6 (inherit effect velocity) 227, 2 (LOD always 1) 164, 1 (continue offscreen) 56, 8 (render when zoomed) 23, 12 (die when effect ends) 17, 3 and 4 (splitscreen) 9 and 8; 9 and 10 (force CPU, force GPU) 0 |

A `pmov` holds a parent `pmov` (`+0x0`), flags (`+0x10`) and a `movements` block (`+0x14`, elements 0x18 like the emitter's). `_nil` and `effects\particle_physics\default` list all four kinds (physics 3 parameters, wind 3, swarm 9, collider 2). Every emitter carries its own copy of its movements, so a template is not read to move a particle (**D**: emitter movement counts equal the physics flag counts).

### `prt3` root (**D**, Guardian, 482 tags)

Root size 0x194: the word at `+0x194` differs from tag to tag and the next structures start there.

| Offset | What the data shows |
|---|---|
| `+0x0` | flags: 0x20 on 438, 0x80 on 20, 0x22, 0x100, 0x42, 0x82, 0x86, 0x180 |
| `+0x4` | block, elements tag references: `foot` 14, `snd!` 13, `effe` 10 on 37 tags (death or collision attachments) |
| `+0x10` | flags (0x40f, 0xa1, 0x1047, 0x1007, ...) |
| `+0x14` | `i16` 0 to 9 (0 on 289, 2 on 145, 9 on 19, 8 on 11) |
| `+0x1c..+0x2c` | floats: `+0x20` mostly -0.5 to 0, `+0x28` 30 on 392 (10 to 55), `+0x2c` 0 to 35 |
| `+0x30`, `+0x34`, `+0x38` | 1, 1, 0.5 on every tag but one |
| `+0x3c` | render method, 0x40: `rmdf` `shaders\particle`, options block (10 `i16`), parameters block (1 to 8), postprocess block (1), then flags 0x200 |
| `+0x7c`, `+0x9c`, `+0xbc`, `+0xdc` | four properties of 0x20 (input, range, modifier, modifier input bytes; function data reference; constant; flags) |
| `+0xfc` | `u32` 4 on 392, 0 on 90 |
| `+0x100`, `+0x120`, `+0x140` | three more properties |
| `+0x160` | tag reference, `pmdf` on 39 tags |
| `+0x170`, `+0x174`, `+0x178` | runtime masks (0x11, 0x7f, 0) |
| `+0x17c` | block of 1 float4: the sprite window, `(-1, -1, 2, 2)` on the assault rifle's muzzle flash |
| `+0x188` | block of 2 to 7 float4: the frame count `(2, 0, 0, 0)` then each frame's `(u, v, w, h)` |

### `shaders\particle` render method (**D**)

| Category | Options | Guardian `prt3` by option |
|---|---|---|
| albedo | diffuse_only, diffuse_plus_billboard_alpha, palettized, palettized_plus_billboard_alpha, diffuse_plus_sprite_alpha, palettized_plus_sprite_alpha | 196, 23, 18, 162, 9, 74 |
| blend_mode | opaque, additive, multiply, alpha_blend, double_multiply, maximum, multiply_add, add_src_times_dstalpha, add_src_times_srcalpha, inv_alpha_blend, pre_multiplied_alpha | 8, 8, 3, 192, 0, 0, 0, 1, 232, 0, 38 |
| specialized_rendering | none, distortion, distortion_expensive | 477, 3, 2 |
| lighting | none, per_pixel_ravi_order_3, per_vertex_ravi_order_0 | 442, 18, 22 |
| render_targets | ldr_and_hdr, ldr_only | 445, 37 |
| depth_fade, black_point, fog, frame_blend | off, on | 315/167, 145/337, 251/231, 442/40 |
| self_illumination | none, constant_color | 304, 178 |

Valhalla's counts are within 10% of Guardian's in every row.

### GPU tables in the tags (**D**)

The assault rifle's `fx\firing` emitter (`muzzle_flash_round`): 13 `runtime_gpu_properties` float4s whose words pack small integers as floats (`2^21`, `2^17` multiples) beside constants; 11 `runtime_gpu_functions` of 16 floats, word 0 a type (1, 7), words 8 to 11 cubic coefficients on type 7; 5 `runtime_gpu_colors` float4s. The counts match the update shader's constant arrays below (13 properties, 25 functions of four registers, 8 colours).

### Explicit shaders (**D**)

`globals\rasterizer_globals`' explicit shader block (`+0x38`, elements 0x20, bound by index at `0x8216d438`):

| Index | Shader | Vertex constants |
|---|---|---|
| 26 | `particle_update` | `delta_time` c21, `hidden_from_compiler` c22, `tile_to_world` c23+3, `world_to_tile` c26+3, `world_to_occlusion` c32+3, `g_all_functions` c36+100, `g_all_colors` c136+8, `g_all_properties` c144+13, `g_all_memexport` c160+22, `g_all_state` c184+27, `g_update_state` c252+3; bools `tiled` b20, `collision` b21; sampler `sampler_weather_occlusion` s1; 27 GPRs |
| 27 | `particle_spawn` | `g_all_memexport` c152+22; 11 GPRs |
| 43, 44 | `contrail_spawn`, `contrail_update` | update: `delta_time`, `g_all_functions` +100, `g_all_colors` +8, `g_all_properties` +11, `g_all_state` +26 |
| 57 | `light_volume_update` | `g_all_functions` +100, `g_all_properties` +4, `g_all_state` +18, `g_strip` +9 |
| 69 | `beam_update` | `g_all_functions` +100, `g_all_properties` +8, `g_all_state` +26, `g_strip` +8 |

Each pixel shader of these is a stub (one GPR). The draw is `shaders\particle_shared_vertex_shaders` (`glvs`), two compiled shaders: a billboard (`view_projection`, camera axes, `local_to_world` c33+4, `g_all_sprite_frames` c40+16, `g_sprite` c69, `g_render_state` c70+10, `g_motion_blur_state` c66+3, the ten `category_*` constants, atmosphere and exposure constants) and a mesh particle (the same plus `g_all_mesh_variants` c16+16 and position and UV decompression). The render method's vertex types include `particle` (10) and `particle_model` (3).

### `default.xex` (**X**)

| Address | What |
|---|---|
| `0x82232d60` | effects start-up: calls each of the four inits below and the contrail, light volume and beam inits; `0x82233230`, `0x82233438` the matching disposes |
| `0x822b3e30` | particle data arrays (`0x821ec160`: name, count, size): `particle_system` 320 × 0x58, `particles` 512 × 0x7c, `particle_emitter` 576 × 0x90, `particle_location` 576 × 0x60; then `0x8245f4d8` |
| `0x8245f4d8` | `c_particle_emitter_gpu`: `s_gamestate_proxy` 576 × 24, `s_row` 448 × 20, and the GPU state memory: rows (448) × particles a row (16) × the stride of vertex declaration 16, rounded to 128 bytes (config at `0x827be794`: `+0x2c` 16, `+0x30` 16, `+0x34` 448) |
| `0x82461210`, `0x824638f0`, `0x824646b0` | the same for `c_contrail_gpu` (160 × 16, rows 160 × 20), `c_light_volume_gpu`, `c_beam_gpu` |
| `0x82236260` | effect part creating a particle system (profile label `creating-particle-system`), called from `0x822388a0`; `..\effects\effects.cpp` asserts in `0x82239928`, `0x8223a398` |
| `0x824474f0` | per-frame GPU pass, called from the frame `0x82197c70`: calls `0x824606a8` (0x414 bytes) and `0x82460bd8` (0x3a0, particle emitter GPU), `0x82462718` (contrail), `0x824641b8` (light volume), `0x824656f0` (beam) |
| `0x8245f680` | a particle system's draw (0x5a8 bytes, reached through a table): reads the `prt3` flags `+0x10` and the `pmdf` datum `+0x16c`, binds the render method (`0x8215eb80`), sets constants (`0x82182718`, `0x82182818`) and draws (`0x82174830`) |
| `0x82461ca8`, `0x82461a08` | contrail update and draw; `0x82464f60`, `0x82464b90` beam update and draw; `0x82463ba0` light volume draw (both draws from `0x8220d7c0`) |

**S**: which of `0x824606a8` and `0x82460bd8` binds `particle_update` and which `particle_spawn`, and which systems retail updates on the CPU (the 512 `particles`) rather than the GPU rows. A trace of the explicit-shader bind with index 26 and 27, and of the `particles` array's writers, settles both.
