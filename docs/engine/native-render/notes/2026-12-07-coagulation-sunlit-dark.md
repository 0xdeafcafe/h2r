# Coagulation rebaked: the sunlit ground under retail

Supports [gpu-lightmaps.md](../lighting/gpu-lightmaps.md), "Units" (the
fill row). The owner: "coag lightmap was not bright enough in the light".

## 2026-12-07, with the fill (bake version 10)

The lab's `coagulation-fill-v10-lightmaps.jpg` sheet (same spot and yaws,
Retail against Rebaked, after `0701c3387b` put the fill in the pages).
Patches 80 by 48 at 2560-wide, sRGB to linear, luminance ours over
retail. Patch places are not the first entry's, so compare ranges.

| Patch | Ours over retail |
|---|---|
| sunlit grass, yaw 3pi/2 (two) / pi/2 / pi | 1.01, 0.96 / 0.87 / 0.99 |
| shaded grass, yaw pi/2 / 3pi/2 | 0.99 / 1.02 |
| sunlit cliff, yaw pi / 3pi/2 / pi/2 | 0.86 / 0.79 / 0.85 |

Sunlit grass is at retail; cliffs the sun crosses are still 15 to 20%
under. Reproduce: `ffmpeg -i <sheet> -f rawvideo -pix_fmt rgb24`, then the
mean linear luminance of each patch in Python.

## 2026-12-07

Bake: lab job 0085 (`d9b7171cd5`, Standard), drawn on master
`546f6ac718` (bake version 8), Lighting Retail, the Lightmaps row Retail
against Rebaked, four yaws at one spot (the lab's `coagulation-v8-lightmaps.jpg`
sheet). Whole-frame luma, retail against rebaked:

| View | mean | p75 | p95 |
|---|---|---|---|
| yaw 0 | 33 / 23 | 38 / 28 | 59 / 43 |
| yaw pi/2 | 43 / 33 | 51 / 39 | 92 / 65 |
| yaw pi | 77 / 69 | 102 / 90 | 152 / 146 |
| yaw 3pi/2 | 72 / 58 | 88 / 71 | 129 / 103 |

Patches of the same sheet, 80 by 48 pixels at the same place in both
halves, sRGB decoded to linear, luminance rebaked over retail (method: the
JPEG to raw RGB with ffmpeg, the means in Python):

| Patch | Ours over retail |
|---|---|
| shaded grass, yaw 3pi/2 / pi/2 / pi | 0.99 / 0.96 / 1.04 |
| sunlit grass, yaw 3pi/2 (two) / pi/2 / pi | 0.69, 0.66 / 0.59 / 0.74 |
| sunlit cliff lit across, yaw 3pi/2 / pi/2 | 0.50 / 0.47 |
| sunlit cliff facing the sun, yaw pi | 0.95 |

| Finding | Evidence |
|---|---|
| The shade is retail's; the deficit is where retail is sunlit | the table above. Ambient alone (sky and bounce) matches, so the paths' units are right |
| The sun term is under, and it is not one factor: 0.95 on a cliff facing the sun, 0.5 on cliffs it crosses, 0.6 to 0.75 on grass | a scale error (a `pi`, a 255, the transfer, a halving) would move every sunlit surface by the same ratio |
| Retail's pages hold shadows the bake's geometry does not (trees over the ground at yaw 3pi/2), and its sun falls off on steep faces unlike the cosine | the sheet |
| The fit is built to sit under retail there and leave the rest to the fill: light over retail costs 1, 2 or 4 times light under it, residuals are Huber-weighted, and the fill is retail less the fitted light, wherever positive (`fit.rs`, `fit`, `scales_channel`) | code at `546f6ac718` |
| The bake never drew the fill: the cache kept it only inside `Baseline::receivers`, which no step of `bake_bsp` reads, and the recipe's `fill` was in the hash and not read | `cache.rs`, `bsp.rs`; gpu-lightmaps.md said so at `546f6ac718` |

The invented-room proof is `light_bake::tests::the_bake_draws_the_fill_that_closes_the_fit_to_retail`:
retail's floor has shadows the geometry lacks on a quarter of its sunlit
texels, the fit (over-cost 4) puts the sun under retail's, and the floor
baked on the CPU draws the sunlit texels under retail by the fill's share
until the fill joins `ambient`. Not measured on coagulation yet: the
fit's report (`h2 lighting bake coagulation --bsp 0 --out DIR` writes
`fit.json` with the over-cost, gain, explained share and the sun's scale
against the split's `k`) and the rebake at bake version 9 against the
same sheet.
