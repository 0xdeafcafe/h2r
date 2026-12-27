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
