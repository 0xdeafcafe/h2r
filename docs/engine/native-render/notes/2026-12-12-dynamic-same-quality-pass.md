# Dynamic lighting and reflections: a same-quality speed pass

Evidence for [contact-ao-speed](2026-12-12-contact-ao-speed.md), [sun-cascade-cache](2026-12-12-sun-cascade-cache.md) and [reflections-speed](2026-12-12-reflections-speed.md).

## 2026-12-12: measured

Lab Mac (lab-mac, Apple M3 Pro), Coagulation, the spawn camera at the main menu's load of the level, `H2_OPT=2`, `profile.gpu` 240 ticks with passes, Lighting Dynamic. GPU ms a frame (means):

| Pass | Before (`c18a344107`) | Four changes (`bad5e4e856`) |
|---|---:|---:|
| Frame, Reflections Full | 18.24 | 24.74 |
| Frame, Reflections Retail | 17.01 | 23.36 |
| sun cascade | 5.82 | 5.73 |
| native world culled | 4.35 | 4.62 |
| reflection_march | 1.31 | 1.48 |
| volumes grid | 0.95 | 7.09 |
| contact apply | 0.48 | 0.07 |
| contact occlusion | 0.19 | 0.11 |

Kept: Contact AO's discard and scissor (apply 0.48 to 0.07 ms, occlusion 0.19 to 0.11). The lake fetch's one load is too small to see here.

Reverted: the volumes grid's 4x4x8 workgroup (8 lanes a column folding in order) was 7.5 times slower than one thread a column marching to its reach; and the sun lookup's Vogel tables in `var<private>` arrays, dynamically indexed, cost 0.27 ms on the world pass where the per-tap sin and cos they replaced cost less.

Reproduce: `h2 lab run --host lab-mac --name <n> --branch <branch> --level coagulation --serve --build-env H2_OPT=2`, then `h2 lab agent <job> game.load '{"scenario":"coagulation"}'`, `settings.set` `graphics.lighting` `dynamic` and `graphics.reflections` `full` (then `retail`), and `h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'`.

## 2026-12-12: the sun cascade cache

The same run on `59fe678459` (the cache, Contact AO's cut, the reverts), lab job 0039. GPU ms a frame (means), against the first column above:

| Pass | Before (`c18a344107`) | Cache (`59fe678459`) |
|---|---:|---:|
| Frame, Reflections Full | 18.24 | 17.23 |
| Frame, Reflections Retail | 17.01 | 16.06 |
| sun cascade | 5.82 | 0.35 |
| native world culled | 4.35 | 6.45 |
| contact apply | 0.48 | 0.09 |
| Glamour composite | 0.87 | 1.08 |
| SMAA edges | 0.26 | 0.31 |

Passes this branch does not touch (Glamour, SMAA, layers, objects) read 20 to 30% slower in this run than in the first, so the Mac ran slower here, and the frame's own saving is larger than the totals show. The world pass's rise (48%) is more than that and is not explained; a run of both commits back to back settles it. The camera stood still: a walking camera scrolls the cascades (strips drawn, the overlap blitted), which this run does not measure.

## 2026-12-12: the march pipelined

Lab job 0048 on `d0d188bcac`, the same steps. `reflection_march` (the layer-8 stage, its passes and the march together) read 1.86 ms against 1.58 on `59fe678459`, while Glamour, SMAA and objects read the same or lower: the pipelined loop is slower on the M3 Pro and is reverted. `sun cascade` read 0.92 against 0.35 in the same run, with the camera standing still; a run of both commits back to back is needed before reading that.
