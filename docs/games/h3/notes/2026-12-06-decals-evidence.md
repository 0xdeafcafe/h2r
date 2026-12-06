# Decals evidence

Evidence for [decals.md](../decals.md): how Halo 3 builds a scenario decal, and what Riverworld's decals are. Nothing here states what the code does; the design page does.

## 2026-12-06, commit 87654d8475

Method: `default.xex` from the owner's `halo3.iso`, its `.text` dumped from Ghidra project `h3` (`disc/ghidra/h3`) and disassembled with `llvm-objdump` (PowerPC), and reads of `riverworld.map` by a scratch Python mirror of the `h3-map` tag reader. Only retail data: no community Halo 3 source. Reproduce: `cargo xtask test --disc -p h3-convert disc_riverworld`, `cargo xtask test --disc -p h3-map disc_riverworld_decal_systems`; the rest by the addresses named.

### The build

| Claim | Label | Where |
|---|---|---|
| Decals are built per cluster from its `runtime_first_decal_index` and count, the palette at `scnr+0x360` | **E** | 0x8222efd8 |
| A quaternion becomes rows forward, left, up (`R x`, `R y`, `R z`) | **E** | 0x8209d0d0 |
| The projection is minus up; `T0` minus forward; `L = normalize(T0 x D)`, `T = D x L` | **E** | 0x8222f218 |
| `decs.flags` bit 0 picks a random rotation, bits 1 and 2 a mirror | **E** | 0x8222f218 |
| The ray starts `0x3f2f3e8a` (0.684548) behind the position along the projection and is `runtime_maximum_radius` long; no hit, no decal | **E** | 0x8222f808, the constant at 0x820349a8 |
| Surfaces are gathered by a sphere query of radius `runtime_maximum_radius`, at most 16 | **E** | 0x8222f808 |
| The decal's half height is `radius` (a random pick in its range), its half width that times `runtime_bitmap_aspect` (+48, +44) | **E** | 0x82230150 |
| `u = left / (2 * (+44)) + 0.5`, `v = up / (2 * radius) + 0.5` | **E** | 0x82231038 |
| The projector takes the cull and clamp angles; a surface with `-N.D < cos(cull)` is rejected | **E** | 0x8222dff0, 0x8222e0a8 |
| Vertices are 32 bytes: position, `u v`, packed normal and tangent | **E** | 0x82231c70 |
| The scenario decal's own scale is not read by the build | **E** | 0x8222efd8 to 0x82231c70 |

### Riverworld

| Claim | Label | Where |
|---|---|---|
| About 230 decals in BSP 0, from 13 palette entries | **V** (script) | `sbsp.runtime_decals`, `scnr.decal_palette` |
| Most are the rock and grass systems over the terrain: radius 0.2 to 2.5, aspect 0.375 to 4, clamp 20, cull 90, fade from 50 to 60 | **V** (script) | `decs.decal_system[0]` |
| The rock and grass systems pick `diffuse_only`, `alpha_blend` (blend mode 3), `standard` bump; the grass sets flag 5 (single material) | **V** (script) | `options`, `postprocess[0].blend_mode` |
| Scorch and blast marks multiply (mode 2); one blast mark sets flag 8 (not on instances); the algae multiplies with clamp 0, cull 15 | **V** (script) | same |
| The date decal flips its frame index by an animated parameter | **V** (script) | `parameters[].animation` |
| `rmdf` `shaders\decal` has six categories (albedo 8, blend_mode 11, render_pass 2, specular 2, bump_mapping 3, tinting 4 options) and one entry point, default | **V** (script) | the `rmdf` |
| The `decs` layout (root 0x24, element 0x74) is Assembly's retail plugin; every Riverworld field read is in range | **S** | `disc_riverworld_decal_systems_read_and_write_back_to_their_bytes` |
