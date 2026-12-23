# Auto exposure: how default.xex measures the frame and moves the stops

Evidence for [materials.md](../materials.md), "Exposure". Nothing here states what the code does; the design page does. Follows [2026-12-06-exposure-evidence.md](2026-12-06-exposure-evidence.md) (the constant, the clamp) and [2026-12-06-composite-evidence.md](2026-12-06-composite-evidence.md) (the postprocess).

## 2026-12-06

Method. Code: `default.xex` in the Ghidra project `h3` ([Halo 3 executable](../../../apps/cli/zword.md), "Halo 3 executable") through ghidra-cli's bridge. Most of the code is not disassembled in the project, so it was read with ghidra-cli `script run` of a script that pseudo-disassembles a range (`ghidra.app.util.PseudoDisassembler`, the program unchanged), and callers found by scanning the code words for `bl` targets, `li rX, imm` and `stw`/`stfs` offsets. Shaders and tags: `guardian.map` on the owner's `halo3.iso`, read and disassembled by a scratch Python mirror of `h3_map::shader` and `xenos-ucode` (the one [2026-12-06-composite-evidence.md](2026-12-06-composite-evidence.md) used). The disc tests `disc_the_explicit_shaders_are_named_by_index` (h3-map: the explicit shader table and the measure's ucode, to `$H3_EXPLICIT_SHADERS_OUT`) and `disc_guardian_lighting_carries_the_camera_exposure` (h3-convert: the law's settings and the weight map) check the same reads in Rust; they have not run. No summers-aaron/halo-3 or blam-tags code was read. Commit: the one that adds this note.

### The chain

| Step | What | Evidence |
|---|---|---|
| 1 | `downsample_4x4_block_bloom` (explicit 0x30) reads the HDR target (surface 0xe) into the bloom surface (`base + 0x1e`, `base` the postprocess's 4th argument): four bilinear taps squared, `* g_exposure.y`, so `c` is the exposed colour, unclamped; alpha `y = dot(c, intensity_vector)` | 0x82184670 (`li r3, 0x30`, `li r4, 0xe`); its ucode: `dp4`/`dp3` with c3, `max oC0, r0.xzwy` puts `y` in alpha |
| 1b | with bit 0 of the rasterizer flags (`0x8273762c + 0xc`, 3 in `.data`) and bit 0 of `0x828368d0` clear, `downsample_4x4_block_bloom_ldr` (0x43) reads the LDR target (0xd) and writes `max(` its result `, ` the bloom surface `)` | 0x82184710; its ucode ends `max oC0, r0.xzwy, r1` (`r1` the bloom surface at the pixel) |
| 2 | 0x82456778 (the bloom) calls 0x82185b38 with the bloom surface, the camera state and `base + 0x22`, `base + 0x26` | 0x8245678c..0x824567a4 |
| 3 | 0x82185b38: `downsample_4x4_gaussian` (0x31) bloom surface → `base + 0x22` → `base + 0x26` (nine taps, 1/16 1/8 1/4) | 0x82185b94, 0x82185c0c; the ucode's `c255 = (0.125, 0.0625, 0.25)` |
| 4 | `state + 4 = state + 0`; `state + 0` = the counter at `0x828c4700`, which counts 0 to 7 | 0x82185c58..0x82185c84 |
| 5 | binds sampler 1 to `rasterizer_globals`' default bitmap 7 (`rasg + 0`, 0x14 bytes each, datum at `+0x10`; entry 0 when the block has 7 or fewer) | 0x82185c88..0x82185ce4, 0x82185ff0 (`lwz r3, 0x10(r11)`, index `* 0x14`) |
| 6 | `exposure_downsample` (0x23) reads `base + 0x26` into surface `state + 0 + 0x2a`, `c2.x` (`scale`) = `state + 0x10c`, then resolves it (0x82177748) | 0x82185d30..0x82185d78 (`lfs f1, 0x10c(r29)`, `addi r5, r11, 0x2a`, `li r3, 0x23`) |
| 7 | the next frame, 0x8216b4b8 reads the first half of surface `state + 4 + 0x2a` (0x8216b718 locks it, `lhz`, 0x8216b908 converts the half) | 0x8216b4fc..0x8216b56c |

`state` is the camera state, `view + 0x298` then `+ 0xe4` ([2026-12-06-exposure-evidence.md](2026-12-06-exposure-evidence.md)).

The surfaces' sizes are not read from the code. `auto_exposure_weight` is 18 by 10 `y8` (`bitm` image 0: width 18, height 10, format 1), which Halo 3's 1152 by 640 frame gives after the 4x4 block (288 by 160) and two 4x4 Gaussians (72 by 40, 18 by 10).

### exposure_downsample

Pixel shader, 175 slots, 31 GPRs; `c2` `scale`, `s0` `source_sampler`, `s1` `weight_sampler`, `c255 = (1e-5, 0, 1, 0)`.

```text
32 taps of each at offsets x in -3, -1, 1, 3 and y in -7, -5, ... 7 (texels), bilinear:
  Y_i = tfetch(s0, uv + o_i).a        w_i = tfetch(s1, uv + o_i).g
r1.y = sum(w_i * log2(|Y_i + 1e-5|))     slots 78..167 (add c255.x, log, mul/mad)
r1.x = sum(w_i * Y_i)
r0.y = sum(w_i)
mean_log = r1.y / r0.y                   slots 168..170 (rcp)
log_mean = log2(|1e-5 + r1.x / r0.y|)    slots 171, 172
oC0      = scale * log_mean + (1 - scale) * mean_log      slot 173: mad oC0, r0.yyyy, c2.xxxx, r0.xxxx
```

With the target drawn at one texel at the source's centre (**S**: the target's size and the samplers' address mode are not read), the taps' corners fall on texel corners, so each tap is the mean of four texels: columns 5 to 12 of 18, rows -3 to 12 of 10.

### The law, 0x8216b4b8

Arguments: `r3` the `cfxs` 0x8216ae48 picked for the exposure setting, `r4` the state, `r5` its flags (bit 2 the feedback), `f1` exposure (`+0x4`), `f2` target (`+0x18`), `f3` minimum (`+0x10`), `f4` maximum (`+0x14`); called once a view each frame from 0x8216ad08 (the view's draw, 0x82164628).

```text
target = flags & 4 ? state.8 + f2 - measure : f1           0x8216b4fc..0x8216b570 (measure 0 while state.4 == -1)
state.8 = state.c                                          0x8216b57c
target = clamp(target, f3, f4)                              0x8216b578..0x8216b5a8 (max wins)
ring[state.104] = target; state.104 = (state.104 + 1) % 60  0x8216b5cc..0x8216b5f0 (ring at state + 0x14)
c = state.c
if c < target and c < min(last n targets)     or
   c > target and c > max(last n targets):    move          0x8216b65c..0x8216b694 (0x8216ba68 min, 0x8244dab8 max)
else: state.10 = 0, done                                    0x8216b704
r = min(cfxs.c, |c - target| * 0.05)                        0x8216b698..0x8216b6b4 (0.05 the f32 at 0x82022838)
state.c = (1 - r) * c + r * target                          0x8216b6e0..0x8216b6f0
n = clamp(trunc(ticks_per_second * cfxs.1c), 1, 60)         0x8216ba68: the i16 at +4 of the TLS block r13 + 0xbc; FLT_MAX at 0x82021694 (min), -FLT_MAX at 0x82022024 (max)
```

The i16 at `+4` of `r13 + 0xbc` is read here as the game's ticks a second (**S**: 30, the block not traced); with Guardian's and the globals' window of 1/30 s any rate up to 59 gives one frame.

Two paths skip the move: the byte at `0x8273765c` (0 in `.data`), and the scripted exposure block (`r13 + 0xe0`): bit 1 of its first word skips the ring and the move; bit 0 alone takes `state.c = 0.1 * c + 0.9 * target` instead (doubles at 0x820586b0, 0x82058780). Its contents at run time are not read.

`state.c` is what 0x8216bce0 draws with: `g_exposure.x = 0.66943 * 2^(state.c + state.108)` with no scripted exposure; `state.108` is the screen effect's exposure (0x8216aa78's first float, 0 with none).

### The settings, 0x8216ae48

| `state` | From | Guardian (`guardian`'s `cfxs`) | `globals\default` |
|---|---|---|---|
| the law's `cfxs` | the tag picked for the exposure (`+0x0` flags) | flags 0x14 | 0x10 |
| rate | `cfxs + 0xc` | 0.02 | 0.01 |
| window | `cfxs + 0x1c` (seconds) | 0.0333 | 0.0333 |
| `+0x10c` (`scale`) | `cfxs + 0x24`, its own setting (flags `+0x20`) | 0.2 | 0 |
| `+0x110` | `cfxs + 0x2c` (flags `+0x28`), read by the postprocess (0x8218456c), not traced | 0 | 0 |

`cfxs + 0x8` (Guardian 0.2, globals 0.05) is not read by 0x8216ae48 or 0x8216b4b8.

### Not traced

- Where the state starts: no store of the stops or of `state + 4 = -1` was found outside these functions.
- The surfaces' sizes, formats and the measure's address mode; which pixel of the readback surface `exposure_downsample` draws.
- The scripted exposure block's contents during play; `state + 0x10`'s readers.
- `cfxs + 0x8`.
