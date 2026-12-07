# Coagulation's bounce alone: faceted cliffs, black ground

Supports [live-bounce.md](../lighting/live-bounce.md), "Gathers". The
owner: rogue triangles on the cliffs under `gi.bounce.view 1`, the ground
and the base's walls black under a bright cliff.

## 2026-12-07

Bake: lab job 0099 (`434c6d876b`, bake version 11, Standard): 105 pages,
all 105 with taps; 135,840 surfels, 2,419,660 surfel links (17.8 a surfel).
Frames: the lab's `coagulation-bounceonly-v11.jpg` sheet, Dynamic at sun
yaw 5 (the baked sun) and 95, pitch 35; columns Dynamic, `gi.bounce.view 1`
("bounce only"), and that with `lightmap.view 5` ("alone").

Patches of the sheet, sRGB decoded to linear luminance (method: the JPEG to
raw RGB with ffmpeg, the means in Python; panels 1280 by 831):

| Patch | Dynamic | bounce only | alone | alone / bounce only |
|---|---|---|---|---|
| field 95, bright cliff facet | 0.1165 | 0.0460 | 0.0460 | 1.00 |
| field 95, dark cliff facet | 0.0324 | 0.0089 | 0.0089 | 1.00 |
| field 95, sunlit ground | 0.0448 | 0.0169 | 0.0008 | 0.05 |
| field 5, cliff top | 0.2521 | 0.1232 | 0.1232 | 1.00 |
| base A 5, deck (faces up) | 0.1398 | 0.0435 | 0.0382 | 0.88 |
| base A 5, ground (faces up) | 0.0089 | 0.0002 | 0.0002 | 1.01 |
| base A 95, sunlit ground | 0.0799 | 0.0344 | 0.0001 | 0.00 |

| Finding | Evidence |
|---|---|
| The cliff facets are the live bounce itself, not the sun term | `lightmap.view 5` leaves the cliffs unchanged (alone over bounce only 1.00), so no sun term is drawn there |
| Neighbouring facets differ about fivefold | the bright and dark facets above; each read its facet's surfels, which gather about the face normal: a facet tilted up sees more sky (left out of the sun's bounce) than one tilted down to the lit ground |
| The ground's bounce is about zero, not small | the deck and the ground both face up under the same sky and cliffs; the deck draws 0.038, the ground 0.0002 (190 times less) |
| Surfels gather nothing when their cell's mean is under the surface | 03a BSP 0's transport (`transport.h2gi`, cache version 8, cell 0.69): of 141,491 surfels, 8% of the upward, 9% of the sideways and 10% of the downward ones meet a sender with under an eighth of their rays, the rest over seven eighths; the dead ones lie in cells that hold another facing more often (80% against 59%) |

Reproduce the 03a figures: read the cache with the layout in
`light_bake::cache::write` (surfels, then their links; a link's sender in
its low 20 bits, `units - 1` in the next 8) and count, per surfel, the
units of its links over 256.

Not measured: Coagulation's transport (on the lab Mac only), so which of
the dead surfels, the taps' cluster or the facets' normals made each black
ground texel is not known. A texel's own receiver's gather is free of all
three; the bake's log line counts the gathers that meet no surfel.
