# Lightmap page coverage on the disc, and what the bundle measure adds

Supports [lighting-tiers.md](../lighting/lighting-tiers.md) ("Why the tiers
look alike", "Budget"; slice 0) and
[2026-12-06-bundle-sizes.md](2026-12-06-bundle-sizes.md).

## 2026-12-06

How: the census of `h2 lighting lightmaps <map> --all --census`, which
reads the owner's disc and boots nothing (`gi/receivers_mesh.rs`). A page's
covered texels are the texels its triangles' UV area covers. No game ran.
The binary was the main checkout's release `h2` of 2026-12-06 20:52; the
counts are the census's own lines, summed by a script over the printed
pages. To reproduce:

```sh
h2 lighting lightmaps 05a_deltaapproach 08a_deltacliffs --all --census > census.txt
```

### Coverage a BSP

Page texels are width times height of each page at 1x. Bytes at Standard
are the bundle's own (2026-12-06-bundle-sizes.md), 20 bytes a texel (four
layers of 4, one sun layer of 4) and a third more for the mips.

| BSP | Pages | Page texels | Covered | Covered share | Uncovered | Median page | Page range | Page texels x 20 x 4/3 | Bundle on the lab |
|---|---:|---:|---:|---:|---:|---:|---|---:|---:|
| 05a_deltaapproach 0 | 149 | 4,398,848 | 1,062,289 | 24.1% | 75.9% | 20.2% | 2.3 to 51.0% | 117.3 MB | 118.0 MB |
| 05a_deltaapproach 1 | 74 | 1,771,520 | 320,663 | 18.1% | 81.9% | 10.3% | 1.5 to 28.6% | 47.2 MB | 47.6 MB |
| 08a_deltacliffs 0 | 617 | 3,682,624 | 315,270 | 8.6% | 91.4% | 2.5% | 1.3 to 34.6% | 98.2 MB | 100.9 MB |
| 08a_deltacliffs 1 | 110 | 2,545,664 | 388,415 | 15.3% | 84.7% | 8.7% | 2.1 to 34.1% | 67.9 MB | 68.4 MB |

The page texels give the bundle's bytes to within 3%, and the covered
texels equal the lab's bake counts to within 2.4% (05a BSP 0: 1,062,289
against 1,062,246). So the bundle-size note's "implied coverage" holds, and
the supposition that 76 to 92% of texels are uncovered is a count, not an
inference: 75.9% to 91.4% of the four BSPs' texels are not under any
triangle. 05a BSP 2 is one 32-texel page of 84 covered texels.

Share of a BSP's page texels in pages of each covered share:

| BSP | under 10% | 10 to 25% | 25 to 50% | 50% and over |
|---|---:|---:|---:|---:|
| 05a 0 | 3% (18 pages) | 67% (91) | 29% (39) | 1% (1) |
| 05a 1 | 14% (37) | 56% (33) | 30% (4) | 0 |
| 08a 0 | 66% (527) | 32% (85) | 2% (5) | 0 |
| 08a 1 | 24% (65) | 70% (42) | 6% (3) | 0 |

No page of the four is over 51% covered, so a crop to a rectangle can save
at most the uncovered share; how much of it a rectangle saves needs the
covered rectangle, which the census prints since this branch (below).

### What a layer at a scale costs, from the page texels

Arithmetic over the table, not a run: texels grow with the square of the
scale, layer bytes are the Standard bundle's 20 bytes a texel and a third
for the mips, `shade` is `Rg8Unorm` (2 bytes a texel and the mips).

| 05a BSP 0 | MB |
|---|---:|
| 1x, all layers (the lab's bundle) | 118 |
| 2x, all layers | 470 |
| 4x, all layers | 1,877 |
| 1x base, `shade` 4x on every page, no crop | 305 |
| 1x base cropped to twice the covered texels, `shade` 4x on half the pages, cropped the same | 102 |
| 1x base on the covered texels alone (a floor no rectangle reaches) | 28 |

The last two rows take twice the covered texels (2.12 M) as the cropped
area, since the rectangles are not measured yet; the rectangle sum replaces
it ("Not yet run").

### The sun's `k` against the ambient

The census prints the sun's authored colour times power, which is not the
bundle's `k` (the fit's scale for the sun in the units of `ambient`), so
the disc cannot answer. 05a's sky 0 light is yaw -50, pitch 35 degrees,
colour times power [55.1, 43.1, 6.0], cutoff 2 degrees, over 74 clusters;
its sky 1 light has the same direction and colour over 26; BSP 2's sky 6
light is a different one [47.8, 43.7, 40.0] over 1 cluster. 08a's is yaw
-144, pitch 37, [55.5, 51.5, 3.0], cutoff 5 degrees.

## What this branch adds, and what is not yet run

| Tool | Prints | Reads |
|---|---|---|
| `h2 lighting lightmaps <map> --all --census` | per page: the covered rectangle in texels, its share of the page, the texel's side in world units; a `totals:` line with the rectangles' total and the mean texel | the disc |
| `h2 lighting measure [PATH...] [--pages] [--tsv FILE]` | per bundle: populated texels, the rectangle that holds them, mean `ambient` `I`, the sun's `D = k * max(0, sun.z) * V`, `D / (D + I)`, `k` against `I`, and the share of facing texels whose `V` is 0, 1 or between | the `.h2lm` files |

Not yet run (needs a build of this branch; the lab for the second):

```sh
# anywhere with the disc: crop saving, texel size in world units
h2 lighting lightmaps 05a_deltaapproach 08a_deltacliffs --all --census > census.txt
# on the lab Mac, over the data root's bundles (PATH defaults to <data root>/lightmaps):
# sun share, k against ambient, V's edge texels
h2 lighting measure --pages --tsv measure.tsv
```

and the lab's `profile.gpu` of Retail, Vibey and Dynamic, `host.memory`,
which slice 0 lists and which need a running game.
