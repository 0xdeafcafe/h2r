# Exposure: what default.xex does with g_exposure

Evidence for [materials.md](../materials.md), "Exposure". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: `default.xex` in the Ghidra project `h3` ([Halo 3 executable](../../../apps/cli/zword.md), "Halo 3 executable") through ghidra-cli. Much of the code is not disassembled in the project, so calls were found by scanning the code words for `bl` to a target and for `lis`/`addi` pairs, and read with Ghidra's pseudo-disassembler. Guardian's tags: read from `guardian.map` on the owner's `halo3.iso`; the disc tests `disc_guardian_lighting_carries_the_camera_exposure` (h3-convert) and `disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes` (h3-map, `cfxs`) check them. Commit: the one that adds this note.

### The constant

| Address | What | Evidence |
|---|---|---|
| 0x8216edb0 | writes c0 and c12 of the pixel bank (device shadow `+0x1780`, `+0x1840`; dirty bits `1 << 63`, `1 << 60` of the pixel mask) and the same to vertex c232, c239 | the stores and masks; pixel c0 is at `0x780 + 0x1000`, c12 at `+0xc0` |
| | c0 = `(f1, 2^f3, 1 / 2^levels(target 1), 1 / 2^levels(target 0))`, c12 = `(f2, f1 * f2, 0, 0)` | `pow(2.0, f3)` (0x82098c90, base the double at 0x82001258), 0x8216ef90 |
| 0x82164948 | the view's draw passes `f1 = view.0x29c`, `f2 = view.0x2a0` | `lfs` then `bl 0x82179140`, which calls 0x8216edb0 with them |
| 0x8216ad08 | per view: `view.0x29c = 0x8216bce0(state)`, `view.0x2a0 = 0x8244ccb8(state)`, `state = view.0x298 + 0xe4` | the stores after each call |
| 0x8216bce0 | `1.0 * 2^((1 - s.c) * state.c + s.0x10 * s.c + s.8 + state.0x108 + 0) * 0.66943` | `s` the scripted exposure block (TLS `r13 + 0xe0`, 0x34 bytes, "scripted exposure globals"); 0.66943 is the `f32` 0x3f2b5ff5 at 0x82000c3c; the 1.0 at 0x82737658 |
| 0x8244ccb8 | `2^(state.0x15c - (the same sum without state.0x108))` | |

### The stops

| Address | What |
|---|---|
| 0x8216ae48 | picks the settings: the view's own, else (bit 0 of their first `u16`) the cluster palette entry's `cfxs`, else the scenario's `camera_effects` (`scnr + 0x6b0`, datum at `0x6bc`), else a globals tag (`+0x508`). A palette entry's flags override the exposure (bit 0) and the target (bit 1), both from its `0x18`, and the bounds (bit 2, `0x20`, `0x24`). Reads `cfxs + 0x4`, `0x18`, `0x10`, `0x14` and the flags. |
| 0x8216b4b8 | bit 2 of the flags on: target = `state.8 + cfxs.0x18 - measure`, `measure` a half read back (0x8216b908 converts it); off: target = `cfxs.0x4`. Then `state.8 = state.c`, the target clamped (`max(t, min) >= max` gives `max`, else `t` above `min`, else `min`), then `state.c` moves toward it, rate-limited by `cfxs.0xc`. |

### Guardian

| Tag | Bytes 0x0 to 0x1c |
|---|---|
| `levels\multi\guardian\guardian` (`cfxs`, 0xe4 bytes), the scenario's `camera_effects` | flags 0x0014 (bits 2, 4), 0, 0.2, 0.02, min 1.25, max 2.5, target -4.4739, 0.0333 |
| `globals\default` (`cfxs`) | flags 0x0010, 0, 0.05, 0.01, min -6, max 6, target -4.8365, 0.0333 |

Guardian's `camera_fx_palette` blocks (scenario and structure) are empty. `g_exposure.x` on Guardian is 0.66943 times 2^1.25 to 2^2.5: 1.592 to 3.787. The stand-in before this drew at 12.29 on Guardian (pi over the bundle's mean lit luminance), 3.2 times the retail maximum.

Not traced: `state.0x108` (the `f1` into 0x8216ad08), `state.0x15c`, the `aux_exposure` shader and what it measures, bit 4 of the flags, the fields at 0x8, 0xc and 0x1c.
