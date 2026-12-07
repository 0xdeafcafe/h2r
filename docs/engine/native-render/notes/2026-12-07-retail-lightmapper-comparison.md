# Bungie's lightmapper against ours

Research for [gpu-lightmaps.md](../lighting/gpu-lightmaps.md). Nothing
here states what the code does; the design page does. Public pages only.

## 2026-12-07

Read: c20's H2 Tool pages ([MCC H2EK](https://c20.reclaimers.net/h2/tools/h2-ek/h2-tool/),
[H2V](https://c20.reclaimers.net/h2/tools/h2v-ek/h2v-tool/)), its
[PRT guide](https://c20.reclaimers.net/h2/guides/prt/) and the H2EK
overview. The `scenario_structure_lightmap` and `light` tag pages are empty
stubs. Our side read at `origin/master` `b08f8842c2`.

### What tool does

A CPU photon map with a final gather, one BSP at a time:
`lightmaps <scenario> <bsp> <quality>`.

| Quality | Photons | Gather samples | Gather distance | AA | Bounce |
|---|---|---|---|---|---|
| checkerboard | 10k | 1 | 1.0 | 1 | no |
| cuban | 50k | 1 | 1.0 | 1 | no |
| direct_only | 100k | 0 | 1.0 | 1 | no |
| draft_low / medium / high / super | 5 / 10 / 15 / 20 M | -1 (none) | 1 / 2 / 3.5 / 4 | 1 / 2 / 2 / 2 | yes |
| low / medium | 5 / 10 M | 3 / 5 | 1 / 2 | 1 / 2 | yes |
| high / super | 15 / 20 M | 8 | 4 | 2 / 4 | yes |

- The draft tiers have no final gather: light is the photon density, so
  blotches and leaks.
- The best tier gathers 8 samples a texel over distance 4, a wide kernel
  that softens contact shadows and leaks through thin walls. c20: `super`
  is "close to the limit" and "will take a long time even with a fast CPU
  and multiple instances".
- Farming (`lightmaps-farm-worker <i> <n>`, then `lightmaps-farm-merge`)
  splits one step only, so `n` workers do not divide the time by `n`.
  Worker 0 must start 30 to 60 s after the rest or scenery bakes black.
- `lightmaps-debug` takes a range of light indices; any edit still
  re-bakes the whole BSP.
- `lightprobes` bakes HDR cubemaps and SH at lighting points placed by
  hand in Sapien, read only by objects with PRT shaders.

### Ours, side by side

| | tool | ours |
|---|---|---|
| Method | photon map + 0 to 8 gathers | GPU paths, 16 points a texel, cached transport, à-trous denoise |
| Stored | one colour a texel (retail pages) | HDR `ambient`, linear SH gradient, a sun layer |
| Time a BSP | minutes to hours | 1.9 to 5.9 s without transport ([bundle sizes](2026-12-06-bundle-sizes.md)) |
| Parallel | one step over processes | the GPU, deterministic |
| Edits | whole BSP | per page (`--pages`); live re-bake is slice 6 |
| Objects | one sample; PRT objects at hand-placed points | one sample |
| Texel density | retail charts | retail charts scaled whole (8.6 to 24.1% of the atlas used, [coverage](2026-12-06-lightmap-coverage.md)) |

### Where to beat it

1. Accuracy against retail first: sunlit Coagulation read 0.47 to 0.74
   of retail before the fill reached the pages
   ([sunlit dark](2026-12-07-coagulation-sunlit-dark.md)); re-measure.
2. Density: repack the charts by world area so the same page bytes hold
   2 to 4 times the texels (risk 6 in the design page).
3. Speed: 29.5 M rays a second against a 50 M bar
   ([ray rate](gpu-ray-rate.md)); BVH layout and rays grouped by direction.
4. Directional quality: non-linear L1, L2 projected to L1 and bicubic
   sampling (C6 to C8 in
   [directional lightmaps](2026-12-07-research-directional-lightmaps.md)).
5. Objects: an automatic SH probe grid would beat hand-placed points,
   after the bake meets the retail bar.
