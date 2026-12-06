# Particles: the setup's routines, read

Evidence for [retire-d3d-r2.md](../../../graphics/retire-d3d-r2.md), "R2's materials", and [native-particles.md](../objects/native-particles.md), "Orientations" and "Templates". Nothing here states what the code does today; the design pages do. Entries are newest first.

## 2026-12-01: the alpha-test and alpha-blend-tint passes, held inputs, and an exact census

Read at `4c3203df93`. Passes from the tag repository's `stem` and `spas`
files (decoded by hand from the H2TG nodes, `defs/stem.txt`,
`defs/spas.txt`); the pixel programs' combiners from their
`D3DPIXELSHADERDEF` bytes.

| Pass (implementation 0) | Render states | Final combiner |
|---|---|---|
| `particle_alphatest` | `COLORWRITEENABLE` RGB, `ALPHABLENDENABLE` 0, `ZWRITEENABLE` 1, `ALPHATESTENABLE` 1, `ALPHAFUNC` greater, `SAMPLEALPHA` (`0x9e`) `0x110`, `CULLMODE` none; restores `ALPHATESTENABLE` 0, `SAMPLEALPHA` 0 | `r0 r0.a`, alpha `r0.a`: the glass pass's program byte for byte |
| `effect_shader_alphablend_tint` | `effect_shader_alphablend`'s: `SRCALPHA`, `INVSRCALPHA`, `ALPHATESTENABLE` 1, `ALPHAREF` 1, greater | stages 0 to 3 as `effect_shader_additive_tint`; final `D` = `r0`, alpha `t0.a` (that is `t.a v.a`); its template binds no colour |

`ALPHAREF` over every `spas` in the repository: 25 implementations set it
(1 six times, 255 seventeen, 128 twice), all 25 restore it to 0, and no
implementation drives it (`animated_render_states` target 2). Engine code
outside passes is not read for it.

Census: `python3 scripts/particle-census.py`, 8,729 (map, `prt3`) pairs,
257 paths. "Old" is the script at `4c3203df93` (any input a property
names counted, an upper bound); "exact" models the baker's reads
(function kinds, ranged, colour stops, the frame on the sprite path) and
its first refusal, before and after this change.

| First refusal | Old pairs | Exact before | Exact after | Paths after |
|---|---|---|---|---|
| drawn | 8,122 | 8,346 | 8,625 | 253 |
| `lacks_4` | 350 | 173 | 0 | 0 |
| `template_particle_alpha_blend_distortion` | 104 | 104 | 104 | 4 |
| `template_particle_alpha_test_no_lighting` | 51 | 51 | 0 | 0 |
| `lacks_13` | 47 | 0 | 0 | 0 |
| `lacks_5` | 42 | 42 | 0 | 0 |
| `template_particle_alpha_blend_tint` | 13 | 13 | 0 | 0 |

`lacks_13` was `plasma_drift` and `streaks`' constant rotation, which
reads nothing. Of the drawn pairs 131 (4 paths: `fire_emitter_fade`,
`smoke_soft_emitter_fade`, `smoke_volumetric_dark_emitter_fade`,
`mortar_detonate_spill`) take alpha from a spline of input 4, so they
draw on a frame the system's age is in 0..1. `water_burst_small` reads
input 5 as a range, `plasma_generic` input 4 through an identity.

Distortion (drawn since 2026-12-01, see the last section): `distortion_ripple`'s (and `distortion`'s)
compiled shader has two implementation records, `04 00 00 00 00 00 00 00
00 00` and `08 00 04 00 01 00 00 00 04 00`, and eight animations
`01 04 01 00`, `01 05 01 01`, `01 06 01 01`, `01 06 01 00`, twice (stage 1,
state-table entries 4 to 6, two properties: constant 5.0 and constant
0). Read as the shad's packed ranges every record's counts are 0, so
which animations `0x00017532` gives implementation 0 is not this layout;
the disassembly there is the next read.

## 2026-11-30: the orientation programs, the tint and distortion passes, and a refusal census

Read at `2774af4418`. Programs from `h2 extract-shaders --out <scratch>`
(its `manifest.tsv` names each `<sha>.xvu` by `vrtx` and index), decoded
with `shaders::vsh`'s field table; passes and bindings from the tag
repository (`h2 tags extract`) `stem`, `spas` and `prt3` files.

| `particle` program | Corner offset `turned.x u + turned.y v` | Alpha factor `k f + (1 - k)`, `k` = `v15.w` |
|---|---|---|
| 7 (`3cc3d35a41c96091`) | `u` `c[5]`, `v` `c[4]` (view right, up) | `f` 1 |
| 8 (`d26ff2fda42091c5`) | `u` `normalize(v1)`; `v` `normalize(cross(centre - c[7], u))` | `f` = `1 - d^4` |
| 9 (`d9bb0c93e67ccece`) | `r` = `(1, 0, 0)` if `v1.z^2 >= c[168].z dot(v1, v1)` else `(0, 0, 1)`; `u` `normalize(cross(v1, r))`; `v` `normalize(cross(v1, u))` | `f` = `1 - (1 - d)^4` |

`d` is `abs(dot(normalize(centre - c[7]), normalize(v1)))`; `v1` the
emitter's axis, `c[7]` the eye. All three share the rest (fog-like `r8`
from `c[12..15]`, windows `v3`/`v7`, frame blend `v2.x` into `oD0.w`).
`c[148..169]` is one upload in `0x0023e460` (`0x0023ea5c`: 0x58 dwords at
`c[0x94]`); `c[168]` is `([0x45dbc0] 1.0, 0, [0x45e0dc] 0.99,
[0x45e3b0] 42.0)` (`0x0023e7b2..0x0023e7f6`).

Bindings of implementation 0 (`stem` compiled postprocess): the four
transparent templates and `particle_additive_tint` bind `c[18]` to the
`prt3`'s vector 0 whole (`0x01b0`) and `v15.w` to vector 1's `w`
(`0x1c6f`, mode 3); glass binds neither. `particle_additive_tint` also
binds the final combiner's `c0` to colour 0 under lane mask 3 (alpha).
On the disc every `prt3` of these templates has vector 0 `(1, 1, 0, 0)`
and no animation; vector 1's `w` is 1 or 0; colour 0's alpha 0, 128 or 255.

`effect_shader_additive_tint` implementation 0 (`28148657ccf35ebc`):
`t0`, `t1` the sprite's two windows; stage 0 `t0 = mix(t0, t1, v0.a)`,
1 `r0 = t0.rgb^2`, `t0.a *= v1.a`, 2 `r0 = r0^2`, 3 `r0 = (1 - v1) r0 +
v1 t0`; final `c0.a (t0 v1) + (1 - c0.a) r0`, alpha `t0.a`. States
`SRCALPHA`, `ONE`, `BLENDOP` add, colour write RGB, no Z write, cull none.

`effect_shader_alphablend_distortion` implementation 0 (`cc888406dc61c739`),
vertex `particle_distortion` program 7 (`8087762549a70544`): stage 0 the
sprite (projected), stage 1 `BUMPENVMAP` of engine texture 23 (the frame)
at `oT1` = the corner's screen position in pixels (`oPos` after the
viewport scale), offset by stage 1's bump matrix times `t0.rg` (dot
mapping `-1..1`); final `t1.rgb v1.rgb`, alpha `v1.a`; `SRCALPHA`,
`INVSRCALPHA`, alpha test greater (`ALPHAREF` not set by the pass). The
program's `oT0.y` is `v0.y v3.w + v3.x` (`v3.xxxx`, not `v3.xyyy`). The
bump matrix is not in the pass's stage states; `distortion_ripple`'s
`prt3` holds eight animations of stage-state targets 4 to 6 (parameter
`value` 5.0), not yet read through.

Census (`python3 scripts/particle-census.py`): 8,729 (map, `prt3`) pairs
over 52 maps, 257 paths, by the first refusal in the walk's order.

| First refusal | Pairs before | Paths before | Pairs after | Paths after |
|---|---|---|---|---|
| drawn | 4,689 | 134 | 8,122 | 232 |
| `orientation_1` | 2,283 | 64 | 0 | 0 |
| `template_particle_additive_tint` | 913 | 32 | 0 | 0 |
| `orientation_2` | 352 | 13 | 0 | 0 |
| `lacks_4` (upper bound) | 293 | 7 | 350 | 9 |
| `template_particle_alpha_blend_distortion` | 104 | 4 | 104 | 4 |
| `template_particle_alpha_test_no_lighting` | 51 | 1 | 51 | 1 |
| `lacks_13` (upper bound) | 0 | 0 | 47 | 2 |
| `lacks_5` (upper bound) | 42 | 1 | 42 | 1 |
| `template_particle_alpha_blend_tint` | 2 | 1 | 13 | 8 |

"Before" is classes 0 and the four templates; "after" adds classes 1, 2
and `particle_additive_tint`. A `lacks_<n>` count is an upper bound: a
property whose function does not depend on input `n` is not refused.

## 2026-11-28: the particle setup `0x0023ea80` and what it calls

Read at `fa25b82bd` with the static disassembler:
`h2 disasm "$HOME/Library/Application Support/h2recomp/data/disc/default.xbe" <addr> <count>`.

| Routine | What it does |
|---|---|
| `0x0023ea80` | The particle setup (ECX shader, EAX view; stack class, layer, pass). Shader to template: a `shad`'s `[data + 0x24]`, a `PRTM`/`prt3` through `0x00137bd0` then `[vtable + 0x28]`. Writes `[0x00470a2c] = 1`, `[0x004b8348] = 0`, `[0x004075e4] = 0`; `STIPPLEENABLE` off (`0x003f5cf0`, `0x4147c`); the view's 3x4 to `c78..c80` (`0x003f7330`, ECX `0xae`), and to `0x00408218` when `[0x00404fe8]` bit 4 is clear. Then `0x0001bbf0`, `0x0001cf50`, program `class + 7` of `vrtx` `[impl + 0x100]` (`0x0001c590`, BL 1). Returns AL 0 when the `vrtx` is -1, the index is past its count or the program is empty (`+0xc >> 4` zero): the walk does not run. Then the declaration (below), `0x0023e460`, `0x0023ecd0`; AL 1. |
| `0x00137bd0` | DX a tag: `PRTM` sets singleton `0x00479874`, `prt3` sets `0x00479868` (`[vtable + 0x50](../../../graphics/notes/datum)`), and returns it; any other group returns 0. |
| `0x002243a0` | Both singletons' `[vtable + 0x50]`: `+4` the datum, `+8` its tag data. |
| `0x002242a0` | `prt3`'s `[vtable + 0x28]`: `[[+8] + 0x90]`, the template reference the `prt3` carries itself. |
| `0x00224d70` | `PRTM`'s `[vtable + 0x28]`: the `shad` at `[[+8] + 0x1c]`, its `[data + 0x24]`. |
| `0x0001bbf0` | The shader begin (EDI shader). With `[0x004670bc]` set: a device reset (`0x00016b10` on `0x00485b48`, `0x003f5b40(0)`, `0x003f54f0(2)`, state `0x40354` = `0x203`, `0x003f59b0(0)`, state `0x40300` = 0, `0x003f5b20(0)`, state `0x40340` = 0, `0x003f53d0(0x900)`, `0x003f5450(0x900)`, `[0x00407490] |= 0xf`, stage words `0x00404df8 + 0x80 n` and `0x0051f3d8..e4` zeroed), then the byte cleared. A `shad` writes the engine inputs `[0x00485a64..70]` from its `+0x3e`, `+0x40` (u16), `+0x44`, `+0x48`; any other tag zeroes them. Then `0x00016b90(0x00485b48, shader, 0, layer, pass, 0, 10000)`. |
| `0x00016b90` | The material setup: the template as `0x0023ea80` finds it, its `+0x5c` lod/layer/pass tables, the pass's implementation (`0x132` bytes each). |
| `0x0001ccb0` | EAX a stream type: `0x0001c6b0` on the stream cache `0x0051f0f0`, stream 0's format the type's record (`0x0043f408 + 0x15 type`), the declaration dirty when it was another, then `0x0001c710`. The particle setup runs it for `0x2b` with `[0x00470a38]` and `[0x00470a39]` both set, and inline for `0x2a` otherwise (`0x0023ec7f`). |
| `0x0001c6b0` | Clears the stream cache: `+0x2d0` count 0, `+0x2d4` and `+0x20c` dirty, the sixteen `+0x210` stream records, `+0xcc` and `+0x8c` (the format pointers). |
| `0x0001c710` | When dirty, builds the declaration (`0x0001c330`) and copies it (`0x100` bytes) to `0x0040852c` for D3D. |
| `0x0001c330` | The declaration: the program's inputs (`vrtx` element `+4` count, `+8` u16 list; register `i` reads entry `i`; with no program semantics 0, 3, 9 in `v0`, `v3`, `v9`), then per stream its record's (semantic, code) pairs: a register's (stream, offset, `0x00035790` type), `0xfe` skips bytes, another negative ends it. |
| `0x0023ecd0` | The emitter's register table `0x00470a3c..58` = 1..8. |
| `0x0023ed30` | The emitter: nothing with `[0x00470a38]` clear; writes the registers the table names, then four inline `SHORT4` corners. |
| `0x0023e460` | Runs with `[0x00485af0]` set: builds a table of sines and cosines (`0x0045dbe0`, `0x0045e418`, `0x0045e410`); not read further. |

Stream records on the disc: `0x2a` (`0x0043f77a`) is float4, float3,
float1, float4, float3, float2, float4, float4 and a `D3DCOLOR` (semantics
0 to 7 and 9, 104 bytes); `0x2b` (`0x0043f78f`) is semantic 0 as four
shorts (8 bytes).

## 2026-12-01: the distortion pass drawn

`particle_alpha_blend_distortion` is `Blend::Distortion` ([Distortion](../objects/native-particles.md#distortion)). The pass facts above are the draw's: `oT1` the screen pixel, stage 1 `BUMPENVMAP` of engine texture 23, final `t1.rgb v1.rgb`, alpha `v1.a`, `SRCALPHA`, `INVSRCALPHA`, alpha test greater than 0. The eight animations are stage-state bindings `[stage, table index, 1, property]` (`01 04 01 00` and so on), not constants of the shad's packed ranges: `layer_pass::sample_with_frames_and_states` samples them.

Not read here, to check live: whether the sprite's `rg` is signed in the retail bitmap format (the draw maps unorm `rg` to -1..1), and the guest's producer of render target `0x17` (the draw reads a copy of the colour before the particle stage). Census re-run: `python3 scripts/particle-census.py`.
