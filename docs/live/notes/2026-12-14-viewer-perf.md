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

## Second pass: the playing frame (commit after `4b07f8d226`)

Same Mac, same three games plus bloodgulch (a Halo 1 map, `3cd1636491837a7e08fbf34eb261f918`), still under heavy load from other jobs, so the CPU and GPU milliseconds carry a second or more of noise; the draw-call and triangle counts are exact. Before is `4b07f8d226`; screenshots and pixel diffs are from `bench:viewer --shots DIR` and `bench/pngdiff.py` (paused 30% in, 1920x993, AO on and off); two runs of the same build differ by up to 0.35% of pixels over 2 levels (rain on lockout, ambient sampling), which is the noise floor.

| (AO on, playing) | draw calls before | after | triangles before | after | draw ms before / after | GPU ms before / after |
|---|---|---|---|---|---|---|
| lockout | 358 | 285 | 109.6k | 84.5k | 2.6 / 2.4 | 2.4 / 2.0 |
| zanzibar | 681 | 545 | 202k | 151k | 3.6 / 3.0 | 3.6 / 2.5 |
| ascension | 329 | 264 | 95k | 68.7k | 2.4 / 2.1 | 2.5 / 1.5 to 2.1 |
| bloodgulch (Halo 1) | 358 | 297 | 65.4k | 46.3k | 2.7 / 2.2 | 1.8 / 1.8 |

Pixel diff before vs after, share of pixels over 2 levels (AO on / off): lockout 0.5 / 0.3% (the same rain noise as two runs of the old build), zanzibar 0.13 / 0.01%, ascension 0.15 / 0.06%, bloodgulch 0.06 / 0.01%. Pictures: `$RUSH_KEEP/viewer-perf-2/shots-base`, `shots-s2` (the first pass's AO on), `fb`, `fs` (final before and after, four games) and `diff-final-*` (differences times 8).

What changed:

- **Static shadow map (`shadowcache.ts`).** The sun's map is the level's casters (structure, and the scenario's instanced batches) drawn once into a target of their own, and a depth blit of that into the sun's map each frame, then the renderer's own pass draws only the moving casters, with its clear of the map skipped. The static part is drawn again when its key changes: the sun's box, the zones shown, the scenario batches (`ScenarioObjects`' `changed`), a picture arriving or the Textures switch, the height cut, the opening sweep (`CutawayMaterials.revealKey`). The renderer's pass is kept, not replaced, because the shadow materials' clipping state (the height cut and the sweep patch) lives in the renderer. The static pass is a render of the scene with the camera on an empty layer into a 1x1 target. Static casters are on layer 1 as well as 0. The map is identical to one pass over everything (diff at the noise floor), and a cut or sweep change redraws it, so the camera-reading materials are no reason to skip. Works for any map the viewer loads: Halo 1 and Halo 3 keys (`halo1_*`, `halo3_*`) take the same path, as bloodgulch shows (nothing in `web/src/viewer` names a game).
- **Occlusion at half size each way (`aopass.ts`, `AO_SCALE`).** The occlusion and its denoise run at a quarter of the pixels and are upsampled where applied; GPU about 0.4 to 0.7 ms less at 884x497, more at larger sizes.

Not done:

- **Merging the level's meshes by material.** Merging within a zone's node (zones show and hide nodes, the cutaway and the sweep act on materials and world position, so those survive) would cut the structure's main-pass draws from 110 to 77 (lockout), 254 to 196 (zanzibar) and 106 to 76 (ascension), about 10% of the frame's calls and 0.3 ms of CPU, for a re-pairing of every textured/flat material swap (`textures3d.ts`) and the floor probe's geometry. Merging across zones is not possible. Left as not worth its risk now that the shadow pass no longer draws the level.
- **Temporal AO reuse.** AO is only recomputed on frames that draw, and any frame that draws has moved depth (a moving camera or player), so there is no still-camera frame to reuse; a reprojected history would change the picture.
