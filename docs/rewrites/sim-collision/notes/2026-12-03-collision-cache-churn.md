# The collision world dropped every tick under AI waves

Evidence for [collision-queries.md](../collision-queries.md), the
paragraph on `CollisionWorld`'s generations.

## 2026-12-03: 06b, overhead view, AI waves

Branch `rush/eb09eec0`. Before: `b58bb8c77` (lab job 0039). After:
`381c42c69` (job 0040). Apple M3 Pro, lab host `local`, clang tier,
`H2_OPT=2`, `--perf`, 1920x1080, muted (`-- --no-audio`), Retail. The
waves are the ones in
[the AI waves note](../../sim-ai/notes/2026-12-03-ai-waves-callouts.md)
(`wave.py` in the run's outputs, `$RUSH_KEEP/overhead-profile/`), and
`collision.stats` was read before and after each.

### Before

With waves 4 and 8 placed, 301 ticks apart:

| | start | end | a tick |
|---|---|---|---|
| `flushes` | 7061 | 7362 | 1.0 |
| `decodes` | 422,890 | 443,086 | 67 |
| `bsps`, `mopps` held | 1, 1 | 1, 1 | |

The BSP sources watch the pages under ZERO and the projection rows, and
the game writes other globals on those `.data` pages every tick. Each
write moved the sources' generation, `Inner::select` flushed the whole
world, and every object shape's MOPP was decoded again: its bytecode
hashed, its stored copy mapped and its sha256 checked. The sampler at
wave 8 (1000 Hz, game thread, 5085 samples) had `sha2::compress256` at
16.5 per mille of samples and `sim_collision::bsp::hash` at 8.3.

### After

The sources compare the watched bytes inside the written pages, and a BSP
generation keeps the MOPP trees:

| Ticks | Wave | `flushes` | `decodes` | `bsps` held | `mopps` held |
|---|---|---|---|---|---|
| 924 | none | 0 | 0 | 18 | 25 |
| 991 | 4 | 0 | 158 | 171 | 30 |
| 822 | 8 | 0 | 60 | 226 | 35 |
| 757 | 16 | 0 | 40 | 266 | 35 |

Every decode left is a shape's first use. The sampler at wave 16 (9539
samples) shows neither sha256 nor `bsp::hash` among the top frames, and
`sources::Subscription::changed` does not appear.

The busy time per tick is no lower (wave 8: 109 ms p50 before, 116 after;
wave 16: 121 and 155). Job 0040 placed its waves at map tick 23,000
against job 0038's 7,300, so the fight under them differs: wave 16's
`havok_step` is 25 ms a tick against 12, with the same squads placed. The
saving is the collision work counted above, not a measured busy-time
drop; the corpus A/B carries that measurement.
