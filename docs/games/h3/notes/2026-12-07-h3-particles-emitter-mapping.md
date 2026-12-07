# Halo 3 particle emitter mapping

Evidence for [weapons.md](../weapons.md), "Particles". Read off `guardian.map` on `halo3.iso` with a scratch Python reader (the disc reader of `scripts/h3-render-method-dump.py`, tag data at `file = vaddr + mask`), at the commit that adds `crates/games/h3-convert/src/particles.rs`. Reproduce: read `effe` `objects\weapons\rifle\assault_rifle\fx\firing`, its `particle_systems` (block `+0x38`, 0x5c each), each emitter (block `+0x4c`, 0x2f0 each) and the data references at `+0x1c`, `+0x54`, `+0x8c` to `+0x14c` (step 0x20) and `+0x18c` to `+0x2a4`; a data reference's size is its first word and its address the word at `+0xc`.

| Emitter data reference | Flash (`muzzle_flash_round`) | Smoke (`muzzle_smoke`) | Reading |
|---|---|---|---|
| `+0xec` (`ending_interpolant_function_4`) | constant 1, 1 | 2, 1 | starting count (**S**) |
| `+0x12c` (`_6`) | range 14.7 to 15 at `+0x10`, times location LOD | constant 1, 1, times LOD | emission rate a second (**S**) |
| `+0x14c` (`_7`) | 0.1 to 0.115 | 0.5 to 0.35 | lifespan: a flash of three frames, a smoke of half a second (**S**) |
| `+0x1c4` initial velocity | 0 or 0.25 | 1.5 to 0.5 | speed |
| `+0x224` size | 0.0625 to 0.05 (0.125 to 0.1) | 0.1 to 0.15 | size in world units |
| `+0x244`, `+0x264` scales | 0.5 to 1, 1 | 0.25 to 1, 1 | multiples of the size |
| `+0x284` alpha | curve 0 to 1 | curve 0 to 0.75 | alpha |

A function's bytes are 32 bytes (a curve 60 to 88): byte 0 the type, byte 1 flags (`0x30`, `0x34`, `0x35`), the output range as two big-endian floats at `+4` and `+8`. The `prt3` (`defs/prt3.txt`): the render method at `+0x3c` is `rmsh`'s first 0x34 bytes; `shaders\particle` with picks `albedo palettized_plus_sprite_alpha`, `blend_mode add_src_times_srcalpha` on the flash and `alpha_blend` on the smoke; textures `base_map`, `alpha_map` (the same bitmap) and `palette` (a gradient); `frames` at `+0x188`: `(2,0,0,0)` then two `(x, y, w, h)` on the flash (a sheet of two side by side), `(1,0,0,0)` on the smoke. **S**: which of the three reads is which, until a game run shows the flash, the smoke and the count.

## Second reading

Same disc, map and reader, a later commit (palette, cone, physics and sprite animation). Reproduce: the `effe` walk above over every `effe` whose name holds `weapons` (1,249 sprayer, 749 tube, 100 globe, 97 halo, 35 disc, 12 line and 2 implode emitters), plus the `movements` block at `+0x17c`, the `prt3` parameters at `+0x58` and `frames` at `+0x188`.

| Reading | Evidence | Label |
|---|---|---|
| emitter `+0x8c` (`ending_interpolant_function`) is a distance (0.01 to 0.25; a tube's or halo's radius) | tube 0.1, 0.025, 0.035, halo 0.025 to 0.05, line 0.025 to 0.25, all small | **S** |
| emitter `+0xac` (`_2`) and `+0xcc` (`_3`) are angles in degrees | ranges 0 to 15, 25, 35, 45, 65, 75, 110, 120, 180 on sprayers, tubes, halos, discs; the smoke's `_2` is 0 to 15 | **S** |
| `movements` (`+0x17c`, 0x18 each): type (`+0`) 0 physics, parameters block (`+4`, 0x24 each: id, input and range variables, modifier, a data reference at `+8`, the constant at `+0x1c`), words `7`, `0` at `+0x10`, `+0x14` | every physics stage has ids 0, 1, 2; the same two words as Halo 2's kind 0 | **D** |
| physics parameter 0 is the gravity scale | `impact_sparks` 1 (73 of 160), `bullet_casings` 1, `sparks` 0.25 to 0.75, `impact_smoke` -0.15 (121 of 158), `fire` 0 to -0.4, `explosion_fireball` -0.2, `_default` mostly 0 to 1.25 | **S** |
| physics parameter 1 is a drag | 1 to 3 on most, 0.05 and 0.15 on casings, 8 to 10 on a few | **S** |
| physics parameter 2 is a third value | 0 on most, 1 to 5 on some | unnamed |
| `particle_self_acceleration` vectors are a drift, not gravity | smoke (-0.1, 0.1, 0) to (0.1, -0.1, 0), fire (0, 0, 0.25 to 1.5), ember (0, 0.5, 0) | **S** |
| a bitmap sheet: the `prt3` `frames` block (a count word, then x, y, width, height each) matches the bitmap's sprite sequence | the flash's bitmap `muzzle_flash_round_fiery` has one sequence of two sprites and its `frames` is (2) and two windows; `spark_ember` one sprite; `fire_large` none and one window; of 482 `prt3` the `frames` block has 2 elements on 371, 3 on 38, 5 on 71, 6 and 7 on one each | **D** |
| the palette is the `palette` texture of the `prt3` render method | `fx\particles\_gradients\fire_01` on `fire_large`, `muzzle_flare_plasma_rifle` on the plasma flash | **D** |

The palette's colour is taken as one tint (the average of the far half of the gradient, full strength) because the Halo 2 emitter has one tint property and the gradient maps the sprite value, not the age; it is a first colour, not the gradient.
