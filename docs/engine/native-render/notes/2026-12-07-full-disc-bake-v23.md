# Full-disc bake at bake version 23

Evidence for [gpu-lightmaps.md](../lighting/gpu-lightmaps.md) ("Tiers and
times", "Rebuild at launch").

## 2026-12-07

Lab job 0006 on the laptop (Apple M1 Max), `h2 lab bake --current --all
--tier standard` at `3894181123` (4-wide BVH `182419e541`, C6 to C8,
chart repack), full GPU share, no game running.

| | |
|---|---|
| BSPs baked | 51, in 1477 s: mean 29.0 s, max 107.1 s (05b_deltatowers BSP 0) |
| BSPs kept | 25 (a bundle of the same state already on the host) |
| Failed | 07b_forerunnership BSP 6, mainmenu BSP 0: "first lightmap group belongs to another BSP checksum" (`cmd-live` `lighting/solver/input.rs`), also at `08c7b6e158` |
| Whole disc, estimated | 76 BSPs x 29 s: about 37 min, the launch rebuild's length in menus |

Per-BSP times include each BSP's transport trace (its first bake). Multiplayer
BSPs took 6 to 23 s; campaign BSPs 1 to 107 s. Reproduce: the command above,
then `bake.tsv` in the job's folder.

### SH gradient precision

Lab job 0008, `--current` at the same image, Coagulation, Vibey, bundle
tier standard, 12 views from sunlit field to base interiors
(`host.screenshot` after `sim.state.set` teleports). The darkest soft
shadows, cropped and stretched about 3x (`ffmpeg curves 0.3/1`), show no
contour steps: the 8-bit (`Rgba8Snorm`) gradient layer holds, and 16-bit
gradients are not needed. The same crops show hard straight-edged
brightness seams between neighbouring ground patches, a chart-edge fault
and not a precision one.
