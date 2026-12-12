# Contact AO speed: apply and mask (2026-12-12)

Status: written without a build or a measurement; the saving is an estimate to check on the lab Mac.

Measured before (M1 Max, Coagulation, large resolution): `contact occlusion` 1.75 ms, `contact apply` 5.4 to 5.9 ms.

## Why apply was slow

`fs_apply` ran over the whole view and, for every non-sky pixel, read the full-resolution depth four more times (one per half-resolution tap, at `t * 2`, a strided read), did four `exp`s and a divide, then blended over the colour. Almost every pixel is outside every sphere's mask, where all four taps are exactly 1.0 and the result is a multiply by 1.

## What changed (`contact_ao.wgsl`, `contact_ao.rs`)

| Change | Output |
|---|---|
| `fs_apply` loads its four half texels first; when all are 1.0 it `discard`s: no depth reads, no `exp`, no blend read-back or write | the colour is untouched, as a multiply by 1 left it (the old weighted mean of four 1.0s could differ from 1 by a rounding step) |
| Sky also `discard`s instead of writing 1 | same |
| The four weights are one `vec4` `exp` and one dot | same maths |
| `ContactView::screen_bounds`: the union of each sphere's reach (two radii, the mask's limit) projected, conservative in depth | none: the mask is 0 outside |
| `contact_ao::scissors`: both passes' scissors cut to those bounds plus 4 texels (the apply's taps reach 3 pixels), inside the view rectangle | outside the cut every half texel is the cleared 1.0 |
| The mask loop skips a sphere when `dot(d, d) >= 4 r^2`, before the square root | the mask there is 0 and cannot win; differs only at the exact boundary by a rounding step |

A sphere that reaches the eye's plane, or no sphere, bounds nothing: the whole view, as before.

## Estimated saving

Apply: the scissor leaves the spheres' neighbourhoods (a minority of a typical frame); inside it the discard still skips every pixel whose taps are all 1. Guess 3 to 4 ms of the 5.4 to 5.9. Occlusion: guess 0.2 to 0.5 ms.

## Measure

```
h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'
```

Compare `contact occlusion` and `contact apply` before and after, same map, resolution and camera path. Capture a frame with a sphere near the screen edge against the previous commit and look for a cut line.

Tests: `cargo xtask test -p native-render contact`.
