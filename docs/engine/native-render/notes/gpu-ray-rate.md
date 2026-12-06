# GPU ray rate: the light bake's tracer

Evidence for [gpu-lightmaps.md](../lighting/gpu-lightmaps.md) (slice 1 and
"Tiers and times"). Entries are dated, newest first; `h2 lighting rays`
adds one. Nothing here states what the code does today; the design page
does.

## 2026-12-04: Apple M1 Max (Metal), 03a_oldmombasa BSP 0

Commit `f00889a86b`, `h2 lighting rays --map 03a_oldmombasa --bsp 0`, a dev-profile `h2` (the GPU time is the shader's; the Rust opt level does not reach it). Other sessions were compiling at the time. The invented rooms (20 by 20, 229,920 triangles) at the same commit: 31.3 M rays a second, all 100,000 checked rays agreeing.

| | |
|---|---|
| scene | 03a_oldmombasa BSP 0: 38,919 triangles, 66 materials (0 masked), read in 0.28 s |
| BVH | 28,685 nodes, 3.7 MB of buffers, built and flattened in 0.01 s |
| rays | 4,194,304 surface rays, 8 rounds after a warm-up |
| GPU | 1.139 s: **29.5 M rays a second** |
| CPU (`Bvh::closest`, 10 threads) | 100,000 rays in 0.058 s: 1.7 M rays a second |
| agreement | 100,000 of 100,000 rays hit at the CPU's distance |
| bar | no go (50 M rays a second, gpu-lightmaps.md slice 1) |
