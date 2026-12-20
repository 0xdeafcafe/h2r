# Live hull faces past 65,536

Evidence for [collision-queries.md](../collision-queries.md), the
paragraph on how many live faces are held (`live_faces::MAX_FACES`).

## 2026-12-20: three retail rooms as live instances, 16-bit and 18-bit slots

Parent commit `862aebfbef`, the change in `sim_collision::live_faces`
(slot 16 bits to 18, generation 12 bits to 10). Local laptop (Apple
silicon, M1 Max), `target/debug/h2` (Rust dev profile), clang tier,
Incursion seed 42, `--offline --no-audio`, one game at a time. "Before"
is the same tree with `SLOT_BITS = 16`.

The driver, `$RUSH_KEEP/interiors/proto-budget.mjs` (outside the repo,
with the retail chunks it reads), sets the step 1 prototype: chunks 20,
3 and 18 (06a and 05b), 784 instances, 12,531 slab hulls, all colliding.
It reads `profile.capture {ticks: 300}`, `host.metrics` and
`world.instances` before the set, after it, and after one more instance.

| Reading | 16-bit slot | 18-bit slot |
|---|---|---|
| faces held after the set | 65,536 | 73,479 |
| faces dropped | 7,943 | 0 |
| 17 `world.instance.set` calls, wall ms | 1,707 | 1,681 |
| one more instance (republish of the whole set), ms | 79 | 76 |
| frame ms, no instances (mean / p95) | 33.3 / 35.3 | 33.3 / 35.3 |
| frame ms, with the set (mean / p95) | 39.1 / 42.4 | 37.6 / 38.9 |
| game CPU ms a tick, with the set | 38.3 | 37.0 |
| RSS MB, before → after the set | 2,589 → 2,618 | 2,403 → 2,433 |

The 8,000 faces the 16-bit slot dropped cost nothing measurable: the
frame with all 73,479 faces held is no slower than with 65,536. The
4 to 6 ms the set adds in both comes from the 784 instances themselves
(drawing them and publishing their hulls), not from the face count.
No box query reached the faces in either window (`queries` 0: the player
stood 40 wu off the rooms), so query cost over the larger set is not in
these numbers; the index answers by slot leaves, whose count grows with
the faces.

Reproduce: build `cli`, then
`H2_BIN=target/debug/h2 H2_DISC=<iso> CHUNKS="20:0,3:0;20:3,18:0" node proto-budget.mjs`
with the step 1 `chunks.jsonl` beside the driver.
