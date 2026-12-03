# GPU stage times on 06b

Evidence for [agent-api-render.md](../../../extensions/agent/agent-api-render.md), "GPU time per stage" and "`profile.gpu`", [graphics-options.md](../post/graphics-options.md) and [native-particles.md](../objects/native-particles.md), "The frame graph's particle stage".

## 2026-12-03: per-stage GPU time at 1080p and 4K, Retail and Enhanced

Commit `4efb91ecf` (own times); the particle change is `d898515e1`. Apple M3 Pro (Metal, `TIMESTAMP_QUERY` only), clang tier, `H2_OPT=2`, muted.

Reproduce:

```sh
h2 lab run --host local --branch <branch> --level 06b_floodzone --serve \
  --build-env H2_OPT=2 --env H2_RESOLUTION=3840x2160 -- --no-audio
h2 lab agent --host local <job> session.when '{"until":{"phase":"gameplay","map_ticks":300},"timeout_ms":180000}'
h2 lab agent --host local <job> settings.set '{"key":"graphics.fps","value":0}'
h2 lab agent --host local <job> settings.set '{"key":"graphics.preset","value":0}'
h2 lab agent --host local <job> profile.gpu '{"ticks":600,"spikes":20,"passes":true}'
```

Every window is 600 ticks at the spawn, frame rate uncapped (`graphics.fps` 0; the store is in memory in the lab, so the setting is the run's alone). The player stands at the spawn and dies to the Flood around map tick 5000, after which `sim.state.set` cannot place them, so no other view was measured. Columns are each stage's own time in ms a frame (what it adds after the passes ahead of it end), averaged over every frame of the window.

| Stage | 1080p Retail | 1080p Enhanced | 4K Retail | 4K Enhanced |
|---|---:|---:|---:|---:|
| `0/after_lights/particles` | 2.79 | 2.87 | 0.10 | 3.29 |
| `0/opaque/world` | 1.72 | 1.76 | 2.28 | 2.30 |
| `0/opaque/layers` | 0.86 | 1.45 | 0.79 | 1.02 |
| `0/after_lights/objects` | 1.07 | 1.07 | 1.32 | 1.24 |
| `0/frame/smaa` | - | 0.79 | - | 1.04 |
| `0/after_lights/fog other` | 0.61 | 0.58 | 0.84 | 0.82 |
| `0/transparents/post: glow` | 0.49 | 0.49 | 0.59 | 0.63 |
| `0/after_lights/fog` | 0.44 | 0.43 | 0.51 | 0.52 |
| `0/overlay/overlay` | 0.44 | 0.45 | 0.33 | 0.50 |
| `0/after_lights/ribbons` | 0.32 | 0.32 | 0.49 | 0.49 |
| `0/transparents/layers` | 0.35 | 0.37 | 0.31 | 0.33 |
| `0/opaque/objects` | 0.31 | 0.30 | 0.09 | 0.14 |
| `0/transparents/first_person` | 0.27 | 0.28 | 0.24 | 0.24 |
| `0/after_lights/decals` | 0.07 | 0.07 | - | 0.07 |
| `0/frame/present` | 0.04 | 0.05 | 0.02 | 0.04 |
| **frame span mean** | 11.02 | 12.37 | 8.53 | 15.39 |
| **frame span p95** | 13.93 | 15.33 | 13.12 | 20.52 |
| **covered (own sum) mean** | 9.81 | 11.33 | 7.92 | 12.77 |
| **uncovered mean** | 1.21 | 1.04 | 0.61 | 2.62 |
| frames in 600 ticks | 1056 | 1069 | 1706 | 1074 |

The 4K Retail window ran before the Flood reached the spawn: particles drew in 70 of its frames. The other three windows have the fight in view, particles in every frame.

What the numbers say:

- **The particle stage is the costliest when a fight is in view**, and its cost is passes, not pixels: 2.8 ms at 1080p, 3.3 ms at 4K, p95 7.2 ms and max 9.4 ms at 4K, from 114 to 119 compute passes a frame at about 28 us each (`particle update`; the sprite draw, `particles`, is 0.05 ms). The 4K Enhanced window's worst frames are particle frames (8.5 to 9.4 ms of particle stage in 26 to 27 ms frames). The next commit runs a view's systems in one pass ("After" below).
- **The world and objects scale little with pixels**: `world` 1.72 to 2.28 ms and `objects` 1.07 to 1.32 ms for four times the pixels. `world`'s own time is two thirds culled draws (`native world culled`) and one third the depth pyramid (`native world depth pyramid`, 0.46 ms at 1080p, 1.04 ms at 4K).
- **Uncovered time** (clears, the particle stage's per-system copies, the GPU idle) is 0.6 to 2.6 ms; it is highest with particles in every frame.
- At 1080p the game is not GPU-bound (about 53 frames a second uncapped with 10 ms of GPU work), and at 30 fps (`graphics.fps` 30, the run's default) the GPU works about half the frame: there the frame span is near the frame interval whatever the work, and toggling `pass.post`, `pass.fog`, `pass.water`, `pass.objects` or `pass.particles` moved the mean span by under 1 ms (from 13.3 to 14.4 ms, inside the run's noise). Read the stage times as shares of the GPU's work, not as frame time saved.

### Each graphics row at 4K

Each row set on top of Retail, the fight in view, same recipe:

| Row | covered mean | Its stages |
|---|---:|---|
| Retail (rows below are each alone on top of it) | about 9.1 | |
| Lighting: Vibey | 9.15 | no new stage at the spawn |
| Shadows: Ultra | 9.10 | no new stage at the spawn |
| Reflections: Full | 13.45 | `reflection_march` 3.32 (transparents) and 1.29 (opaque) |
| Ambient Occlusion: Contact | 11.52 | `contact occlusion` 2.50 (`contact apply` and `contact occlusion` passes) |
| Texture Filtering: 16x | 9.49 | `opaque/layers` 0.79 to 1.08 |
| Anti-Aliasing: Edge (Enhanced) | | `frame/smaa` 1.04 (0.79 at 1080p): `SMAA edges`, `SMAA blend weights`, `SMAA blend` |

### Span against own time

The first windows ranked stages by span, first pass start to last pass end. On a tile GPU a pass's start is sampled when its vertex work begins, while the passes ahead still run, so spans overlap: at 1080p with the run's settings the HUD overlay's 19 passes summed to 40 ms a frame in an 18 ms frame, glow's six passes to 35 ms, and the stage table summed to 114 ms. `own_ns` (`gfx::timing::read_frame`) counts each pass only after the latest end before it; the same window's own times sum to the covered time (16.4 ms) and put the overlay at 0.33 ms. Raw answers for both are kept with the run's outputs (`gpu-profile/1080p-retail-spawn.json`, span-ranked; `own1080-retail-spawn.json`, own-ranked).

### After: one compute pass for a view's particle systems

Commit `d898515e1`: the stage stages every system's copies, then records every system's kernels into one compute pass. Same recipe and windows, a fresh run (so the fight is not frame for frame the same):

| 4K | Enhanced before | Enhanced after | Retail before | Retail after |
|---|---:|---:|---:|---:|
| `0/after_lights/particles` | 3.29 | 1.73 | 0.10 | - |
| its compute passes a frame | 114 | 1 | 114 to 119 | - |
| particles p50 / p95 / max | 3.11 / 7.19 / 9.44 | 1.38 / 4.76 / 7.68 | | |
| `0/opaque/world` | 2.30 | 2.33 | 2.28 | 2.29 |
| `0/after_lights/objects` | 1.24 | 1.28 | 1.32 | 1.30 |
| `0/frame/smaa` | 1.04 | 1.02 | - | - |
| **frame span mean** | 15.39 | 12.74 | 8.53 | 8.27 |
| **frame span p95** | 20.52 | 17.16 | 13.12 | 11.81 |
| **covered mean** | 12.77 | 11.30 | 7.92 | 7.80 |
| **uncovered mean** | 2.62 | 1.44 | 0.61 | 0.47 |
| frames over 16.7 ms | 305 | 71 | 13 | 5 |

The other stages are unchanged, so the drop is the particle stage's: its own time halves and the uncovered time (the copies that sat between the passes) drops by 1.2 ms.

The pass count is not the whole of the particle stage's cost. In the heaviest fights the kernels themselves are the cost: the 1080p after-run's Retail window has the stage at 7.1 ms a frame, p95 15.5 ms and max 22.5 ms in its one pass (`after1080-retail-spawn.json`; the sprite draw at 0.11 ms says many more particles were alive than in the earlier windows), and the earlier run's first window had 8.9 ms p50 when particles drew. A system is three dispatches (update, offsets, scatter), each depending on the last, so a frame with 119 systems has 357 small dependent dispatches whatever the pass count. That this, and not the kernels' arithmetic, is the rest of the cost is not measured: one timestamp pair a pass cannot split a pass's dispatches. Running every system's update in one dispatch, then every offsets, then every scatter, would test it; it is not built.

### Overhead

Unarmed, a walk takes no query set and each pass's stamp request is one atomic load (`gfx::timing::armed`); no run measured an unarmed frame against an armed one, since every window here is armed by `profile.gpu` and the game is CPU-bound at 1080p.
