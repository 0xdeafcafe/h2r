# Lockout CPU by thread, 2026-12-15

Which threads the game's CPU goes to while a player stands still on
Lockout. Evidence for the not-adopted row "Merging frame-graph passes" in
[not-adopted.md](../../../tools/notes/not-adopted.md).

## Runs

`lab-mac` (M3 Pro, Metal, clang tier, `H2_OPT=2`), `--level halo2/lockout`,
a local Slayer game with no input, 30 fps, lighting Dynamic, shadows ultra,
reflections full, sound on.

| Job | Commit | Build | Read |
|---|---|---|---|
| 0017 | 91dd4a8753 (master 4839599978 and the pass merge) | plain | `host.threads` 10 s at map tick 600, `frame`, `profile.gpu`, `profile.counters` |
| 0018 | a66048f545 | `--perf` | `host.threads` 10 s at map tick 600, `profile.sample` 20 s at 1000 Hz |
| 0019 | a66048f545 | `--perf` | `host.threads` 10 s after each `settings.set graphics.fps` |

## CPU by thread

Percent of one core over 10 s (`host.threads {"window_ms": 10000}`).

| Thread | 0017 | 0018 |
|---|---|---|
| `guest` | 49.0 | 28.2 |
| `render` | 12.7 | 9.6 |
| unnamed (six: Metal, GCD) | 12.4 | 11.2 |
| `dsound-output` | 5.6 | 2.7 |
| `com.apple.audio.IOThread.client` | 3.0 | 3.4 |
| `main` | 1.9 | 1.1 |
| `h2-perf-sampler` | | 1.1 |
| Process | 85.4 | 57.7 |

The two runs differ by 21 points on the game thread at the same map tick.
The cause is not found: 0017 ran the pass merge and no sampler, and neither
was measured twice.

## By frame rate

Job 0019, `settings.set {"key": "graphics.fps", "value": N}` (the reply
said `running: N`), 90 ticks later a 10 s `host.threads`.

| `graphics.fps` | Process | `guest` | `render` | unnamed |
|---|---|---|---|---|
| 60 | 59.1 | 29.4 | 9.6 | 11.5 |
| 120 | 58.7 | 28.0 | 10.3 | 11.9 |
| 30 | 58.9 | 27.9 | 10.5 | 12.1 |

The rate changed nothing: `render.stats` `display_rate.made` read 0 at the
end, so the render thread made no in-between frames in this run. Whether
that is the standing view or the lab window is not established.

## The game thread

`profile.counters` in 0017, mean over 150 frames: a frame is 34.2 ms, of
which 21.4 ms is the frame wait (`sim_frame_frame_wait_ns`).

| Phase | ms |
|---|---|
| `sim_frame_tick_ns` | 4.75 |
| `sim_frame_other_ns` | 1.51 |
| `sim_frame_draw_view_ns` | 1.12 |
| `sim_frame_gather_ns` | 0.92 |
| `sim_frame_player_ns` | 0.84 |
| `sim_frame_loop_frame_update_ns` | 0.60 |
| every other phase | under 0.5 each |

The sample of 0018 (4375 samples over 20.4 s) has the thread in the pacing
sleep for 2961 of them and in `kernel::Machine::run` for 1267. Self time is
flat: `_platform_memmove` 84 samples, `WriteWatch::mark` 29, nothing else
over 25.

## The render thread

`frame` in 0017: 233 draws in 49 render passes with the pass merge, 56 with
it off (the walk keeps each stage's pass while `profile.gpu` times them).

## Reproduce

```sh
h2 lab run --name "Lockout threads" --host lab-mac --branch BRANCH \
  --build-env H2_OPT=2 --level halo2/lockout --serve
h2 lab agent --host lab-mac ID when '{"phase":"gameplay","map_ticks":600}' 180000 --timeout 200
h2 lab agent --host lab-mac ID host.threads '{"window_ms":10000}' --timeout 30
h2 lab agent --host lab-mac ID profile.counters
h2 lab stop --host lab-mac ID
```

Add `--perf` to the run for `profile.sample.start {"hz":1000}` and
`profile.sample.stop {"symbols":true}`.

## Campaign: Outskirts

Job 0020, a66048f545, `--perf`, `--level 03a_oldmombasa`,
`H2_SKIP_CUTSCENES=1`, no input: the squad fights at the crash site.

| At map tick | Shown fps | `guest` | `render` | unnamed | Process |
|---|---|---|---|---|---|
| 900 | 24.3 | 92.3 | 36.1 | 17.9 | 157.4 |
| about 1900 | 18.5 | 83.7 | | | 161.7 |

`render.stats` gave 39 ms then 47 ms of CPU a frame against 33.3 ms: the
game thread is the limit.

`profile.counters` at tick 1160: `sim_frame_tick_ns` 15.8 ms (phases 11, 12,
3 and 10 at 4.0, 3.1, 2.6 and 2.1 ms), `sim_frame_other_ns` 2.5,
`sim_frame_tick_poses_ns` 2.5, `sim_frame_draw_view_ns` 2.2,
`sim_frame_effects_draw_ns` 2.1, `sim_frame_loop_frame_update_ns` 2.0,
`sim_frame_gather_ns` 1.6, the frame wait 7.4.

The sample (19.6 s at 1000 Hz, 4000 running samples of the game thread) by
the module of the leaf frame:

| Module | Share |
|---|---|
| `h2` (our Rust) | 63.5% |
| system libraries | 18.7% |
| `libh2game.dylib` (the recompiled game) | 17.8% |

No function holds more than 8% of self time. Inclusive shares of the
running samples:

| What | Share |
|---|---|
| `_platform_memmove` | 7.0 |
| the particle walk (`render_bridge::native_particle_walk`, `particle_births`, `engine::particle_walk`) | 5.0 |
| the animation manager (`sim_bridge::sim_native::install_anim_bodies`) | 5.3 |
| `WriteWatch::mark` | 4.4 |
| `sim_post_pose::node_matrices_entry` | 3.3 |
| the AI update row | 3.1 |
| `native_scene_lists::setup::frame_models` | 3.0 |
| the Havok shell row | 2.8 |
| `ObjectReads::sync` and `ObjectTable::resync` | 2.7, 3.5 |
| `_platform_memcmp` | 2.2 |
| `ffi::memory::Memory::lock` | 2.1 |

## Outskirts with enemies added

A served run of this level has no player and no enemy alive: four marines
stand at the crash site, so the figures above are the level at rest.

Jobs 0031 and 0032, `--perf`, the view placed with
`render.view {"eye":[-602,-637,9],"yaw":0.6,"pitch":-0.38}` at map tick
1500, then `sim.ai.place` of squads 5 (grunts), 7 (elites) and 8 (jackals)
around (-572, -618, 1.3), each step read over two 10 s windows. The
placed actors guard or patrol; none fights. CPU is the game thread's
`cpu` field of `render.stats`, ms a frame. One run each.

| Actors alive | 73570ff9b4: fps, ms | b493755708: fps, ms |
|---|---|---|
| 4 | 19.9, 44 | 24.6, 38 |
| 11 | 16.4, 52 | 20.5, 43 |
| 16 | 12.5, 68 | 15.2, 55 |
| 23 | 10.2, 86 | 14.6, 59 |

b493755708 is 73570ff9b4 plus block reads and writes through the object
walk's overlay
([native-objects.md](../../../engine/native-render/objects/native-objects.md)).
At 23 actors `native_scene_lists::setup::model_records` is 13.0% of the
game thread's running samples before it and 7.9% after; with four actors
it was 3.0%. The game thread stays near 85% of a core at every step, so
the frame rate is what falls.

At 23 actors after the change: the sim tick table 18.0%, `draw_view`
10.9%, `_platform_memmove` 9.2%, the AI update 5.4%, the Havok shell
5.1%, `ObjectReads::sync` 4.9%.

Readings in this scene move by several fps between runs of one build;
a step of less than about 15% needs repeated runs.

## Outskirts, 2026-12-16: idle actors against a fight

Same recipe on `4ebc56ac82` (job 0035, a fresh boot), one run:

| Actors alive | fps | Game thread, ms a frame |
|---|---|---|
| 4 | 30.0 | 18 |
| 9 | 30.0 | 23 |
| 15 | 30.0 | 27 to 31 |
| 22 | 30.0 | 20 to 26 |
| 38 | 30.0 | 22 |

The 38-actor row is job 0036 (`3325559fdb`). The same steps on
`8000b01606` a day earlier read 24.6, 20.5, 15.2 and 14.6 fps. No commit
between the two was found that explains the difference; the AI update
and the Havok shell take far fewer samples in the later run.

Placed actors with nobody to shoot are close to free: the AI update is
1.2 to 1.4% of the game thread's samples at 22 actors. A fight is the
load. Job 0038 (`deeadfa74d`): `sim.state.set` puts `player.0` at
(-575, -618, 1.3), `player.bot {"on":true,"difficulty":"normal"}` plays
it, and the same squads are placed around it. 10 s windows:

| Actors alive | Bot goal | fps | Game thread, ms | Longest frame, ms |
|---|---|---|---|---|
| 8 to 12 | roam, chase | 30.0 | 21 to 27 | 62 |
| 14 to 16 | roam, fight | 24.7 to 29.9 | 33 to 39 | 447 |
| 20 to 25 | chase, fight | 22.1 to 26.0 | 38 to 43 | 639 |
| 40 | fight | 12.7 | 69 | 513 |

After the 40-actor window the game closed: `stop: thread 2:
TransferLimit`, `last eip: 0x00270610`, inside the path builder's set
test `270600`.

A 30 s profile at 1 kHz over the 20 to 25 actor step, share of the game
thread's running samples:

| Where | Share, % |
|---|---|
| `havok_shell::row_body`, of which `sim_havok::island_solve::solve` | 12.1, 9.3 |
| `_platform_memmove` | 7.7 |
| software SSE float (`simd::add1`, `norm_round_pack`, `mul1`, `round_pack`), self | 6.6 |
| the AI update row | 5.5 |
| `runtime::runner::step`, self | 4.0 |
| guest `270600`, entered by transfer | 4.4 |
| `BTreeMap<u32, u32>::insert` under `sim_havok` | 2.6 |
| `ObjectReads::sync` | 3.2 |

To reproduce: `h2 lab run --level 03a_oldmombasa --perf --build-env
H2_OPT=2 --env H2_SKIP_CUTSCENES=1 --serve`, then the calls above with
`host.threads {"window_ms":10000}`, `render.stats`, `world.ai` and
`profile.sample.start {"hz":1000}`.
