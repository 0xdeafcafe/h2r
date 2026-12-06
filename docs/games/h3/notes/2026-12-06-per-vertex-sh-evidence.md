# Per-vertex SH evidence

Evidence and measurements for [lighting.md](../lighting.md), "Per-vertex SH". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: reads of `guardian.map` and `default.xex` on the owner's `halo3.iso`, by scratch Python scripts (a mirror of the `h3-map` tag and resource reader, and a Python port of the `xenos-ucode` disassembler), and the Ghidra project `h3` (`disc/ghidra/h3`, program `default.xex`). Only retail data: no community Halo 3 source. Reproduce: `cargo xtask test --disc -p h3-convert` for the rows that name a `disc_*` test; the rest by the reads named in the row.

### Where the data lives

| Claim | Label | Where |
|---|---|---|
| An instance lit per vertex has `pervertex_block_index` to a `bsp_per_vertex_data` element; its `light_probe_vertex_buffer_index` names a vertex buffer of the lighting geometry resource (`zone_asset_datum`) | **V** (script) | `disc_guardian_per_vertex_sh_decodes` |
| Each such buffer has declaration 6 and stride 20, one element per vertex of the instance's mesh, in vertex-buffer order: all 426 counts equal the meshes' vertex counts, 111,447 in all | **V** (script) | the same test |
| Instances lit per vertex use the rigid (vertex type 1) `static_per_vertex` entry point; the shared vertex shaders are in glvs `shaders\shader_shared_vertex_shaders` (the rmdf's `+0x44`); `rmsh` compiled shader 16 (`rmtr` 10) | **V** (script) | glvs: `+0x0` vertex types (`0xc` each) of entry points (`0x10` each: a 12-byte block, an `i32` shader index); `+0x10` compiled shaders (`0x50` each) |

### The encoding

| Claim | Label | Where |
|---|---|---|
| Declaration 6 is five elements on stream 4 at offsets 0, 4, 8, 12, 16, type `0x1a2186`, usage 5 (`TEXCOORD`) index 3 to 7 | **V** | `D3DVERTEXELEMENT9` array at `0x827361f8` in `default.xex` (Ghidra, and a scan of the `.data` dump for `D3DDECL_END`) |
| `0x1a2186` is `FMT_8_8_8_8` (6) with the signed, normalised bit (`0x100`) and the identity swizzle in bits 10 to 21: `BYTE4N`. `D3DCOLOR` (`0x182886`) carries the `zyxw` swizzle, so `0x1a2186` reads a big-endian word's low byte as `x` | **V** for the fields, **S** for the 8-in-32 byte order (no swap) | the type words |
| The container's usage table maps fetch slots 17 to 21 to `TEXCOORD3..7` (entries `0x00035011` to `0x00075015`: index, usage 5, slot) | **V** | `static_per_vertex` vertex shader container, `vs_ep4_vt1_16` |
| Each word: the shader multiplies `w` by `c255.z = 31.75` and takes `exp`, then scales `xyz`; `31.75 = 127 * 0.25`, so a signed byte `e` gives `2^(e / 4)` | **V** (ucode), **S** that the signed fetch is `v / 127` with -128 clamped to -1 (the exact 127 makes the quarter-stop step whole) | ucode slots 30 to 31 (`mul ... c255.zzzz`, `mulsc ... c255.z`), the `exp` ops after |
| Outputs: `o5`, `o6`, `o7` the red, green, blue of words 1 to 4 (`L00`, `L1-1`, `L10`, `L11`), `o8.xyz` word 0 (the dominant intensity); no compression scale is applied | **V** | slots 107 to 112 |
| The `static_per_vertex` pixel shader runs `static_per_pixel`'s maths on interpolators `r5..r8`: the luminance direction, the dominant's projection taken out (0.282095, 0.4886), the band weights (0.886227, -1.023328), `/ pi`, plus `0.281 max(0, n.d) D` | **V** | `ps_ep4` of a Guardian `rmsh` set and `guardian_tree_branch_a_blend` (`rmtr`) |

### Plausibility of the decode on Guardian

| Measure | Value |
|---|---|
| Vertices | 111,447 in 426 buffers |
| Exponent bytes | -127 to 31 |
| `L00` | never negative; mean (0.318, 0.445, 0.406), max (70.7, 66.5, 50.9) |
| `L10` (world up) | mean (0.110, 0.162, 0.133): light from above, as a world-space basis with `z` up gives |
| `L1-1`, `L11` | means within 0.03 of 0 |
| Dominant intensity | mean (0.73, 1.03, 0.92), max (201.7, 191.5, 149.2) |

The swapped byte order fails this: read with the exponent in the low byte, `L00` has a negative channel on 95,432 of the 111,447 vertices (0 with the order used).

### Not verified

- The signed fetch's `v / 127` against `(v + 0.5) / 127.5`: the two differ by under 0.4% of a value.
- A render of an instance against a Halo 3 capture.
