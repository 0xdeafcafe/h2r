# AI waves on 06b: what a port's callout costs

Evidence for [ai-boundary.md](../ai-boundary.md), "Two copies, one state".

## 2026-12-03: waves under the overhead view

Branch `rush/eb09eec0`: arm A at `6886eacbd` (lab job 0036, the
`overhead-a` build), arm B at `4b3e4c26c` (job 0037). Apple M3 Pro, lab host
`local`, clang tier, `H2_OPT=2`, `--feature perf`, 1920x1080, muted
(`-- --no-audio`), Retail.

### How

`06b_floodzone`, `profile.view {"over":"fight"}` (the camera 30 above the
first Covenant fight), then waves placed with `sim.ai.place` around the
fight's centroid: each wave places `n` actors of each of six squads
(`qz_ext_a_dam_flood_ini`, `gorge_flood_ini`, `qz_cov_def_spec_ops`,
`qz_ext_a_dam_human`, `qz_ext_a_dam_sen`, `qz_cov_def_enforcer_a`) and
`n / 4` of four vehicle squads (`qz_ext_b_warthog`, `qz_ext_b_ghosts_a`,
`qz_ext_a_flood_wraith_fr`, `qz_ext_a_flood_ghosts`), `n` = 4, 8, 16,
each group 12 world units from the centroid with a spread of 6. After each
wave, 90 ticks to settle, then `profile.capture {"ticks":300,"spikes":30}`
and `profile.gpu {"ticks":300,"spikes":10,"passes":true}`. The waves add
up; actors die between them, and by the third the game refuses more
vehicles (its pools are full). The script is `wave.py` in the run's
outputs (`$RUSH_KEEP/overhead-profile/`).

### Arm A: where the time went

Per-tick means over the 30 spike ticks of each capture:

| Wave | fps | busy p50 / p95 ms | `ai` | `objects_after_physics` | `objects_before_physics` | `havok_step` | `sim_ai_263ed0` | GPU mean |
|---|---|---|---|---|---|---|---|---|
| none (2 actors) | 29.9 | 15.7 / 20.4 | 1.6 | 1.2 | 1.9 | | | 6.6 |
| 1 (about 30 and 6 vehicles) | 11.2 | 73 / 93 | 20.0 | 12.0 | 17.9 | 11.8 | 3.2 | 8.8 |
| 2 (about 60 and 12) | 6.8 | 123 / 146 | 39.4 | 24.8 | 34.1 | 12.0 | 12.4 | 8.5 |
| 3 (about 100) | 4.7 | 200 / 263 | 65.8 | 66.9 | 51.5 | 15.7 | 38.2 | 5.4 |

Every wave is CPU-bound; the GPU never passes 9 ms a frame. In one spike
tick of wave 3, `sim_ai_263ed0` (perception's "does the actor notice the
point") made 204 calls for 22.9 ms, 112 us a call, of which
`sim_ai_callout_11bf30` was 408 calls for 12.9 ms and
`sim_ai_callout_1e51a0` 206 for 6.7 ms: 31 us a guest call for a cluster
flag and a tag lookup. The `sim-ai callout stores` seam took 26.9 ms over
1810 callouts. Each callout scattered the AI before the call and read every
pool back after it with the unwatched `Ai::refresh`, which drops every record
the port had loaded, so the next actor the port touched was read from the
guest again: perception's cost grew with actors times callouts.

### Arm B: the callouts that move no store

`4b3e4c26c`: perception's range is `1e51a0`'s port, the level lookups of
`x::coll` move no store (`Args::storeless`), and a port's callout reads the
AI back over the entries' write watch. The same waves, the same pose (map
tick 7310 against 7375). Per tick, over the 30 spike ticks (`percall.py`
in the outputs):

| Wave | Arm | `sim_ai_263ed0` calls, ms, us a call | `sim-ai callout stores` calls, ms | `sim-world ai` ms | busy p50 ms |
|---|---|---|---|---|---|
| 1 | A | 41, 3.2, 79 | 431, 4.5 | 4.7 | 73 |
| 1 | B | 6, 0.1, 18 | 60, 0.2 | 4.0 | 48 |
| 2 | A | 113, 12.4, 110 | 1213, 17.8 | 12.3 | 123 |
| 2 | B | 41, 0.6, 16 | 212, 0.8 | 12.7 | 115 |
| 3 | A | 322, 38.2, 119 | 2903, 46.9 | 20.3 | 200 |
| 3 | B | 82, 1.1, 13 | 226, 0.6 | 12.8 | 118 |

A perception call costs 13 to 18 us in place of 79 to 119, and the store
moves around a port's callouts fall from 17.8 and 46.9 ms a tick to under
1 ms. The waves are not the same fight twice: arm A's first wave was placed
by hand in parts, with three extra vehicles on one point, and arm B's third
wave placed fewer actors (the game refused the sentinels, the enforcers and
every vehicle: its pools were full), so the busy column compares loosely and
the per-call columns closely. In wave 2, where both placed the same squads,
the `ai` row is about 40 ms a tick in both: what is left is the world row's
callout seam (`sim-world ai` and `world scatter ai`, about 1600 calls and
17 ms a tick), the guest's own calls into `1e51a0`'s port (`ai_1e51a0`, 25 us
a call) and the objects' rows, which this change does not touch.

### Arm C: the AI row's callees declare less

`b58bb8c77` (job 0038, the waves again from map tick 7300, the same pose):
the AI row's level lookups declare no store and its getters (`b9dd0`,
`badc0`, `1e4f90`, `1e51a0`, `1e5240`) write none, so the seam imports
nothing after them (`engine/src/ai_update/callees.rs`).

| Wave | Arm | `sim-world ai` calls, ms | `world scatter ai` calls, ms | `ai` row ms | busy p50 ms |
|---|---|---|---|---|---|
| 1 | B | 806, 4.0 | 808, 2.2 | 15.0 | 48 |
| 1 | C | 476, 2.5 | 573, 1.6 | 19.1 | 48 |
| 2 | B | 1580, 12.7 | 1582, 4.8 | 39.9 | 115 |
| 2 | C | 919, 6.3 | 1057, 4.3 | 31.2 | 109 |
| 3 | B | 1826, 12.8 | 1828, 6.2 | 38.9 | 118 |
| 3 | C | 1318, 9.5 | 1501, 4.4 | 38.0 | 121 |

The row's AI imports fall by a third to a half. A getter still scatters what
it reads (about 3 us a call), and the imports left are the callees that write
(the actor and unit functions, `1f38c0`, `1a7cc0`, `1fc7e0`), at about 7 us
each. Wave 1's `ai` row is a different fight each run (its spike ticks are
the 30 slowest of 300), so read the seam columns.
