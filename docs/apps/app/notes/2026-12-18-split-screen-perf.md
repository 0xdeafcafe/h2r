# Split screen frame cost: measurements

Evidence for [../level-boot.md](../level-boot.md) ("Local players").

## 2026-12-18: 1 to 4 local players, multiplayer and co-op

Commit `ee6d28df07` plus `h2 play --players N`. Apple M4, 16 GB, macOS,
2560x1440 drawable, clang tier at `H2_OPT=2`, `--no-audio`, the data
root's saved Graphics settings (Dynamic lighting and Glamour on), two
Linux VMs holding about 7 GB beside the game. Each run: boot with
`--level`, wait for gameplay plus 300 ticks, hold every port's pad on
walk forward and turn right (`input.pad`, left `[0, 0.8]`, right
`[0.35, 0]`), then `capture 600` (CPU) and `profile.gpu` over 600 ticks
(GPU). "GPU work" is `covered_us`, the timed passes.

| Level | Players | fps | CPU busy p50 / p99 (ms) | GPU work p50 / p95 (ms) | Game thread ms/tick |
|---|---:|---:|---:|---:|---:|
| Lockout, Slayer | 1 | 30.0 | 8.4 / 10.4 | 11.6 / 14.5 | 8.5 |
| Lockout, Slayer | 2 | 30.0 | 9.5 / 11.0 | 12.3 / 16.6 | 9.6 |
| Lockout, Slayer | 3 | 30.0 | 10.8 / 13.2 | 12.7 / 15.8 | 12.0 |
| Lockout, Slayer | 4 | 30.0 | 12.7 / 18.0 | 15.6 / 16.7 | 12.5 |
| Coagulation, Slayer | 1 | 30.0 | 12.0 / 13.4 | 11.5 / 15.3 | 11.7 |
| Coagulation, Slayer | 2 | 30.0 | 13.6 / 15.3 | 11.8 / 14.2 | 12.6 |
| Coagulation, Slayer | 4 | 30.0 | 19.9 / 23.5 | 17.1 / 19.3 | 18.3 |
| Outskirts, Normal | 1 | 29.5 | 18.5 / 86.2 | 12.6 / 16.1 | 17.4 |
| Outskirts, Normal | 2 | 29.65 | 27.1 / 63.8 | 12.0 / 14.2 | 23.2 |

At `--fps 60` (display frames drawn by `profile.gpu` over the same 600
ticks):

| Level | Players | Display frames in 20 s | Rate | GPU work p50 (ms) |
|---|---:|---:|---:|---:|
| Lockout | 2 | 1181 | about 59 fps | 9.0 |
| Lockout | 4 | 978 | about 49 fps | 15.8 |

- Multiplayer holds 30 with 1 to 4 players on both maps. GPU work grows by
  a third to a half from 1 to 4 views (each view has a quarter of the pixels; the
  per-view passes add). View 0 also carries the frame's post-processing.
- Co-op campaign is CPU bound: 2 players on Outskirts busy the game thread
  for 27 ms of the 33 ms frame at p50 and miss it at p99.
- 60 holds with 2 players on Lockout; 4 players reach about 49.
- A campaign with 3 or 4 players fails retail's options check and never
  starts ticking (the run stays in `loading` at tick 0).

Seen in the captures of these runs: view 0's first-person weapon and arms
drew past its viewport into the views below it. The frame graph clips a
view's world stages to its viewport after this note's commit
([native-renderer.md](../../../engine/native-render/native-renderer.md#split-screen));
`render.capture` on 2-player Outskirts and 4-player Lockout then shows each
weapon cut at its own view's edges. The clip is a scissor and does not
change the numbers above.

Also seen: for a round's first second or two, each split view was black
except a strip of it beside the screen's centre line (160 target pixels at
4 players). The black is the HUD's screen rectangle over the whole view
(`0x00036880`, found in `render.scene {"dump": true}`'s overlay: one
`Fill` per view, its rectangle the view's), placed in the view's menu fit
about its centre and widened only on its canvas-edge side. Such a fill is
now marked whole-view and draws over its whole view
([native-menus-overlay.md](../../../engine/native-render/ui/native-menus-overlay.md#widescreen-menus));
`render.capture` at map ticks 3 to 43 on 4-player Lockout and 8 to 30 on
2-player Lockout shows each view evenly black, then the game.

On a Halo 1 level (`--level halo1/beavercreek --players 4`), with both
fixes in, a view's water still drew past its viewport into the views
below it. `frame snap` on view 1's `h3 water` pass shows the spill, and
it wrote depth there: view 3's far world and sky failed the depth test
and left a blue and black band at its top. The water, like other stages
that begin their own render passes, was outside the frame graph's packet
clip. Those stages now clip to the view's window
([native-renderer.md](../../../engine/native-render/native-renderer.md#split-screen)).
`render.capture` on 4-player Battle Creek then shows each view's water,
world, sky and first person inside its own quarter; 4-player
Coagulation is unchanged.

Not split screen: Battle Creek's creek drew blue with black holes at
Reflections Planar and Full, in one view as in four (`sim.state.set`
to `[14.2, 20.0, 1.5]` facing `[0, -1, -0.4]`, or `[14.1, 20.0, -0.95]`
facing `[1, 0, 0]`); at Retail it drew whole.

The water reads the live
probe there, and `render.reflection_probe` showed the probe holding only
the sky. `render.stats`' `probes[].stage_draws` counted world draws in
the faces, and those draws tested depth `Equal` against a depth no
replay lays.

The world's replay now lays its own
([graphics-options.md](../../../engine/native-render/post/graphics-options.md#the-mirrors-replay),
step 6). The probe then holds the canyon, and the creek reflects it
without holes at Planar and Full in one view and in four. The creek
reads darker than at Retail, whose cube is painted bright.

Reproduce: `h2 play --level lockout --variant slayer --endless --players 4`
with `H2_AGENT` set, then the steps above through `h2 agent`.
