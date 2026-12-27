# 2026-12-27: the cloud march, a third cheaper

M1 Max, 2560x1440 (history 1280x720), the machine at a load of 64 to 130 and more,
`air-view` over a working copy of the shader on top of `09cf0f914d`. The
march's own GPU milliseconds, least and median over 24 frames; the four
passes after it take 0.5 least and 0.9 median together
([how passes are timed](2026-12-27-pass-clocks-overlap.md)).

| View | `c98d5d5aa0` | with the changes |
|---|---|---|
| overhead, noon | 1.58, 1.68 | 1.08, 1.40 |
| towards the sun, dusk | 1.61, 1.79 | 1.23, 1.31 |
| closed deck, noon | 2.58, 2.66 | 1.72, 1.81 |
| wide, noon | 1.86, 2.14 | 1.36, 1.46 |

What changed: fine steps grow by 3.5% of the distance, not 2%
(`DT_GROWTH`); a marched texel takes 0.18 of its march, not 0.4
(`HISTORY_WEIGHT`), which hides the grain of the longer steps; the weather is
looked up aside by the shape (`CELL_PUSH`), which costs a fetch and breaks
the straight upright sides of its cells. At a turn of one degree a frame no
ghost is seen; cloud that has just come into view is grainy at the picture's
edge for a few frames.

## Towers with no upright columns

On top of `973afa0c72`, the same bench at Coagulation's eye with its own layer
(the wind 185 seconds on, the picture 70 degrees wide), the machine in use. The
march's GPU milliseconds, least, over two or three runs in turn.

| View | `973afa0c72` | the shape and its light | and steps growing by 4.5% |
|---|---|---|---|
| yaw 185, pitch 20, noon | 2.03 to 2.07 | 2.44 to 2.50 | 2.05 to 2.06 |
| yaw 5, pitch 15, dusk | 1.67 to 1.70 | 1.72 to 1.76 | 1.47 to 1.50 |
| yaw 5, pitch 60, noon | 1.31 to 1.32 | 1.54 to 1.59 | 1.37 to 1.42 |
| yaw 95, pitch 25, noon | 1.53 to 1.57 | 1.80 to 1.85 | 1.58 to 1.59 |
| closed deck, noon | 1.73 to 1.78 | 1.90 to 1.98 | 1.64 to 1.65 |

What changed: a tower's shape goes by faster upwards (`UPRIGHT`), which leaves
more broken cloud for a ray to cross; `DT_GROWTH` went from 0.035 to 0.045 to
pay for it. Still, the pictures with both step lengths look alike; at a turn of a
quarter of a degree a frame the longer one has a little more grain.

A layer of banks keeps the shape it had and steps that grow by 3.5%
(`towering`, `BANK_GROWTH`); a closed deck has the longer ones. Its extra is the
dither of the steps that start at the layer's base. Least, three runs in turn:

| View | `973afa0c72` | with the changes |
|---|---|---|
| Coagulation, yaw 185, pitch 20, noon | 2.03 to 2.05 | 2.04 to 2.05 |
| Delta Halo | 1.52 to 1.54 | 1.66 to 1.67 |
| Burial Mounds | 1.61 to 1.64 | 1.73 |
| Containment | 1.49 to 1.50 | 1.52 to 1.54 |
| closed deck, noon | 1.75 to 1.77 | 1.67 to 1.70 |

## The Fast setting

On top of `0960a48524`, the same bench: a history of a third of the picture
each way (854x480) against a half. The march's GPU milliseconds, least and
median, the range over five runs in turn.

| View | a half | a third |
|---|---|---|
| overhead, noon | 1.06 to 1.09, 1.16 to 1.26 | 0.57 to 0.60, 0.63 to 0.68 |
| closed deck, noon | 1.70 to 1.72, 1.78 to 1.83 | 0.97 to 1.00, 1.06 to 1.16 |
| wide, noon | 1.38 to 1.43, 1.43 to 1.56 | 0.96 to 0.98, 1.04 to 1.07 |

The mist's three compute passes at 2560x1440, the sun's shadow lookups left
out, least added up: 0.24 with 160x90x64 cells, 0.14 with 107x60x48. The
composite is a pass over the picture and costs the same with both. The
pictures differ by slightly softer shafts.

## Soft rims

On top of `9174a5f910`, the same bench. The rims of a cloud were stippled. Of
the march's steps, the history's clamp, the upsample and the detail, only the
steps did it: with fine steps of 0.8% of the distance in place of 3.5% the
stipple is gone and the lit faces are paler, at eight times the cost; without
the clamp nothing changes. A step of 70 units at a density of 0.04 is 2.8 of
optical depth, so a rim is hit or missed, and a lit face takes its light half a
step in.

| March, least, ms | overhead | closed deck | wide |
|---|---|---|---|
| before | 1.08 | 1.72 | 1.40 |
| short steps all through a cloud, light taken now and then | 2.5 to 2.7 | 3.5 to 3.8 | 2.8 |
| the face by halvings, in a loop of their own | 2.2 | 3.6 | 3.3 |
| the same in the march's own loop | 1.41 | 2.32 | 1.86 |
| and no going back over searched ground | 1.31 | 1.94 | 1.67 |
| and longer steps in the clear (adopted) | 1.21 | 1.67 | 1.38 |

The grey of a cloud at noon was the haze: at 2500 units it took 14% of the
cloud's colour and 14% of its cover. By the square of the distance it takes 2%
of each. The top tenth of a cumulus across from the sun goes from 0.77 of
display luma to 0.92.

The four passes after the march, timed behind a march of no steps so that no
clock overlaps it: 0.04, 0.05, 0.07 and 0.10. The shaft source could go into
another pass for 0.05 at most, with the clear sky from the march in place of
the resolved one; it stays.

## Thin layers, and the shipped ones

On top of `a39e4f83bb`, the same bench. Fine steps of 3.5% of the distance
cross a thin slab at a low angle in two or three samples, which shows as
hatching. With the step held to a share of the ray's way through the slab
(`ACROSS`) the hatching is gone; 14 looks like 24. The march, least, ms:

| View | no limit | 24 steps | 14 steps (adopted) |
|---|---|---|---|
| Burial Mounds' layer, 450 deep | 1.20 | 2.63 | 1.61 |
| Outskirts' layer, 450 deep | 0.85 | 2.51 | 1.78 |

The thick layers cost the same with and without it. The shipped tags at 14:
Coagulation 1.63, Zanzibar 1.58, Containment 1.53, Headlong 1.65, Burial Mounds
1.64, Delta Halo 1.52, Outskirts 1.76.

## Light through towers

Over `027c4f6cf6`, the least of three runs, ms. The towers' own light costs 0.09
on the a3 view; `DT_GROWTH` from 0.045 to 0.048 pays for it, with no grain that
shows.

| View | `027c4f6cf6` | the light | and steps growing by 4.8% |
|---|---|---|---|
| Coagulation, away from the sun (a3) | 2.03 | 2.12 | 2.03 |
| Coagulation, dusk (b3) | 1.46 | 1.50 | 1.43 |
| Coagulation, overhead | 1.38 | 1.44 | 1.37 |
| Closed deck | 1.68 | 1.69 | 1.64 |

Working the towers' constants out once a ray, not at each step, gains nothing.

## Tried and left out

| Idea | Why |
|---|---|
| finding the cloud's face by halving the step | dearer, more grain |
| coarse steps that grow with distance | three times dearer: the ray falls back and forth between the two steps |
| one weather fetch held over several steps | dearer |
| fewer light samples deep in cloud, or three in all; ending the ray sooner; one probe of the cloud above | no gain |
| a push read at half the shape's scale | smooth domes overhead |
| a push the same at every height | the straight sides stay |

To reproduce: `air-view` with a run file for each shader, every pass each
frame, reading the march's line alone. The run files are not in the
repository. The game's frame has not been timed.

## Cirrus

The same bench and size, the march's least GPU ms over 24 frames, the two
shaders in turn, twice each. The fourth fetch costs nothing that shows.

| View | Three fetches | Four fetches, bent strands |
|---|---|---|
| Cirrus alone | 0.31, 0.31 | 0.29, 0.28 |
| Towers overhead | 1.21, 1.21 | 1.21, 1.19 |
| Wide | 1.38, 1.39 | 1.33, 1.35 |
