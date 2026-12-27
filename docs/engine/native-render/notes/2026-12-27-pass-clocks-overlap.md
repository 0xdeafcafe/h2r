# 2026-12-27: the clocks of passes in a row overlap

M1 Max, 2560x1440, the machine at a load of 130 to 185, `air-view` at
`6201995ac6` over a working copy of the cloud and mist shaders. GPU
milliseconds, least and median over 24 frames.

| Clouds, closed deck | every pass each frame | the march on the first frame only |
|---|---|---|
| march | 2.50, 2.58 | 2.55 (one frame) |
| resolve | 2.39, 2.67 | 0.18, 0.20 |
| shaft source | 2.25, 2.68 | 0.12, 0.22 |
| shafts | 2.13, 2.69 | 0.07, 0.20 |
| composite | 2.01, 2.58 | 0.11, 0.27 |
| all added up | 11.28, 13.19 | |

| Mist, night | the stand-in scene each frame | the scene once |
|---|---|---|
| the three compute passes | 0.24, 0.41 | 0.19, 0.20 |
| composite | 2.13, 3.46 | 0.14, 0.26 |

The mist's composite with its shader cut to a constant read 2.73, 3.34, so
nearly all of its 3.46 was the wait for the scene.

To reproduce: a run file for each shader from the bench, then the same with
`"once": true` on the march or the scene. The run files are not in the
repository. How the game's own timers read has not been compared.
