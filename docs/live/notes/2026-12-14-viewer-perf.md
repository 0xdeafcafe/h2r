# 3D viewer render performance, 2026-12-14

Measured on an M1 Max (Chrome headless, 884x497 at pixel ratio 1; the Mac was under heavy load from other jobs, load average 60 to 80, so load times swing by a second or more). Commit `d4e90e0dfe` plus the change in this branch. Games from live.forbes.red: lockout (`45feaa5899b5ea4f72e7a590fd1827bd`), zanzibar (`d8b1c2a14f9a27394a2d7b00092204c0`), ascension (`8c5c242583694ce8c21f5fd3cb516999`), each with 8 players or bots; the 8-player damnation and hangemhigh games have no map art on the server and never texture.

Reproduce, in `web/` (the bench is built against the same `dist/`; build the old commit to compare):

```
bun install --frozen-lockfile && bun run build
bun run bench:viewer --runs 3 --seconds 8 --games 45feaa5899b5ea4f72e7a590fd1827bd,d8b1c2a14f9a27394a2d7b00092204c0,8c5c242583694ce8c21f5fd3cb516999
bun run bench:viewer --runs 5 --seconds 1 --throttle 10 --games 8c5c242583694ce8c21f5fd3cb516999,d8b1c2a14f9a27394a2d7b00092204c0
bun run bench:viewer --why ...      # which code asks for a redraw while paused
bun run bench:viewer --pre 'JS' ... # try a setting (JS runs with `s` the scene) before measuring
```

## Where the frame goes (playing, AO on, before)

| | lockout | zanzibar | ascension |
|---|---|---|---|
| draw calls / triangles | 356 / 108.7k | 681 / 202k | 329 / 95k |
| update ms (CPU) | 0.6 | 0.5 | 0.3 |
| draw ms (CPU, three's submission) | 2.9 | 4.1 | 2.7 |
| GPU ms (timer query) | 2.4 | 3.6 | 2.6 |
| GPU ms, AO off | 0.9 | 1.8 | 0.6 |

- The CPU side is small: `update()` 0.3 to 0.6 ms, `draw()` 2.7 to 4.1 ms, all of it inside three's per-object submission. About 1.1 ms of zanzibar's 4.1 is the sun's shadow pass, which draws every caster (about 300 meshes: the level, never moving) again each frame. Freezing the level's matrices (`matrixAutoUpdate = false`) changed nothing measurable.
- On the GPU, ambient occlusion is 1.5 to 2 ms of the 2.4 to 3.6 ms at this size (the GTAO pass itself 1.6 ms; the composer's MSAA target, resolve and output about 0.3 ms), and it scales with pixels: a retina window is four times that.
- A paused view drew 60 frames a second on all three games (a model's idle clip, water and weather count as motion), each with shadows and AO.

## Changes and what each shows

| change | before | after |
|---|---|---|
| Paused or at rest: ambient motion alone (water, weather, plasma, spawner pulses, a model's clip running on its own) draws at about 30 a second (`AMBIENT_FRAME_MS`, `scene.ts`); anything else that changed still draws that frame | paused 60 fps on all three | paused 30 fps (lockout, zanzibar), 0 fps (ascension, whose players carry the game's own animation) |
| A resting model's pose is not redone, and does not ask for a frame, while its clip is pinned to the game's frame, nothing else plays and its aim has moved by less than 0.0002 rad (`BipedAnimator.update` returns whether it posed); a resting vehicle's last-digit quaternion flip no longer counts as moving | every biped and vehicle redrew each frame | ascension paused: 0 draws |
| The viewer's chunk starts loading at once on `?view=3d` (`index.tsx`), not when the game page has its snapshot (840 KB) and mounts it | first frame 4156 / 4905 ms (ascension / zanzibar, 10 Mbit/s) | 3803 / 4418 ms |
| The route chunks wait for `h2-viewer:textured` (or 20 s) on a `?view=3d` landing before loading, so they do not share the line with the level's pictures | textured 5675 / 6311 ms (10 Mbit/s) | 4896 / 5949 ms |

Playing, the numbers do not move (they are the same frame, drawn at the same rate): lockout 2.9 ms draw, 2.4 GPU; zanzibar 4.1 to 4.9 draw (the after run was under more load), ascension 2.8 draw, 2.7 GPU. Cold load unthrottled, median of 3 (load swings by a second between runs here): lockout first frame 1530 to 1514 ms, textured 2526 to 1565; zanzibar 1497 to 1291 and 3280 to 2726; ascension 1913 to 1580 and 4485 to 2751.

## Not done, and why

- A cached static shadow map (the level's casters drawn once, players and objects on top) would halve the draw calls and about a quarter of the CPU per frame. three.js has one shadow map per light and no way to layer casters, so it needs a second light or a custom depth pass; the cutaway's see-through materials also read the camera in the shadow pass (`attachShadow`), so skipping the shadow pass when only the camera moves would leave stale shadows.
- Merging the level's meshes by material (276 meshes on 129 materials on zanzibar) would cut about 300 of its 681 draw calls, but zones, the cutaway and the reveal address meshes by name and path.
- AO at half resolution, or a pixel ratio cap of 1.5, would cut the largest GPU cost and soften the picture slightly; both are look changes, left to the owner (no setting exists).
- Idle clips still run on a paused replay when the recording carries no game animation; they now draw at about 30 a second instead of 60.
