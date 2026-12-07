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
