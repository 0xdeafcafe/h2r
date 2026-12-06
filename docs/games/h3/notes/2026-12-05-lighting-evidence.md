# Lighting evidence

Evidence and measurements for [lighting.md](../lighting.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3-convert` (the rows that name a `disc_*` test), or the script named in the row.

### Evidence

| Claim | Label | Where |
|---|---|---|
| Slice reads, pair sums, `2 x - 2`, the alpha products, which constant scales which pair, the luminance direction, the projection taken out, the band weights, `/ pi` and the dominant cosine | **V**, read from the disassembly of the commonest `rmsh` set's `static_per_pixel` | `disc_the_common_rmsh_static_pixel_shaders_disassemble` (`crates/games/h3-map/src/shader_tests.rs`) |
| The four alpha products: the disassembler hides a scalar op that writes no register, so the first factor of each product (`ps`) is inferred from the pattern of the other three | **S** | print scalar ops with an empty write mask |
| The basis order and signs | **Test** | `halo3_signs_follow_the_real_sh_basis`, `halo3_a_projected_light_leaves_only_its_cosine` |
| The five scales sit at `+0x8 + 0x18 i`, every other float of the nine rows is 0; their order matches the constants' | **V** for the bytes (a script against Guardian), **S** for the order: the dominant's is the largest | `disc_guardian_lighting_bundle_writes_and_reads_back` prints them |
| Both arrays are one 1024 x 1024 DXT5 image, no mips, linear curve | **V** (script) | the same test |
| The per-pixel, per-vertex and unlit counts above | **V** (script) | the same test |
