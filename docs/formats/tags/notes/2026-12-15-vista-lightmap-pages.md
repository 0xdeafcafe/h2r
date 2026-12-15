# Vista lightmap pages against their palettes

Date: 2026-12-15. Commit: `ccea5efafe`. Files, read only: the two Halo 2
Vista multiplayer maps of `disc/h2pc/` and the two Xbox maps of
`disc/h2x/`.

Method: a stand-alone Go probe (not kept). It reads each map's tag index,
follows the `ltmp` (Vista: an ordinary tag; Xbox: the BSP region the
scenario's descriptor names) to its lightmap groups (`+0x80`, `0x68`
bytes): the palettes (`+0x8`, `0x400` bytes), the bitmap reference
(`+0x18`) and the cluster and instance render infos (`+0x28`, `+0x48`:
page `i16`, palette `i8`).

For each image of the lightmap `bitm` it reads
the element (format `+0xc`, flags `+0xe`, levels `+0x14`) and, on Vista,
inflates LOD 0 and compares every texel with the palette the render infos
pair the page with. Each texel's nearest entry is the least squared
distance over red, green and blue. These results support
[vista-mcc-bitmaps.md](../vista-mcc-bitmaps.md#lightmap-pages).

`the_owners_lightmap_pages_become_p8` (`crates/formats/vista-mcc-tags/src/disc_tests.rs`,
`H2_VISTA_MAPS`) runs the import's conversion of the same pages.

## What each `ltmp` holds

| | Vista map 1 | Vista map 2 | Xbox map 1 | Xbox map 2 |
|---|---|---|---|---|
| Lightmap groups | 1 | 1 | 1 | 1 |
| Palettes in the group | 31 | 31 | 6 | 31 |
| Pages (images) | 162 | 186 | 28 | 72 |
| Page format | A8R8G8B8 | A8R8G8B8 | P8 | P8 |
| Page flags | `0x201` | `0x201` | `0x1209` | `0x1209` |
| Levels per page | 1 | 1 | 1 | 1 |
| Every page power of two | yes | yes | yes | yes |
| Render infos naming a page, palette `>= 0` | 162 | 186 | 28 | 72 |
| Render infos naming a page, palette `-1` | 0 | 0 | 0 | 0 |
| Unlit render infos (page `-1`) | 1 | 178 | 0 | 0 |
| Pages no render info names | 0 | 0 | 0 | 0 |
| Pages named with two palettes | 0 | 0 | 0 | 0 |
| Render infos with page index = palette index | 3 | 1 | 3 | 2 |

Palettes pair with pages through the render infos only: one palette
serves many pages, and its index is not the page's. Every palette entry
has alpha 255 on all four maps.

## Vista texels against the palette

| | Vista map 1 | Vista map 2 |
|---|---|---|
| Texels | 1,016,064 | 1,372,288 |
| Pages with more than 256 colours | 134 of 162 | 138 of 186 |
| Texels equal to a palette entry (all four bytes) | 22,781 (2.2%) | 73,086 (5.3%) |
| Alpha 255 (lit) | 465,975 | 754,380 |
| Alpha 0 | 415,057 | 502,360 |
| Alpha 128 | 135,032 | 115,548 |
| Colours of the alpha 0 and 128 texels | two | two |

Lit texels, largest channel difference to the nearest entry:

| Difference | Vista map 1 | Vista map 2 |
|---|---|---|
| 0 | 4.9% | 9.7% |
| 2 or less | 82.1% | 92.9% |
| 4 or less | 96.9% | 99.2% |
| Largest | 41 | 36 |

The alpha 0 and 128 texels hold two fixed colours, away from every
palette (difference 10 to 56): they fill the page outside its charts.

## Reading

Vista keeps the palettes and the page-to-palette pairing of the Xbox
build, and stores each page as the unquantised colours the Xbox indices
were chosen from, with fill outside the charts. No Vista page is P8, so
the Xbox form is a quantisation: each texel to its nearest entry, exact on
2 to 5% of texels and within 4 per channel on 97 to 99% of the lit ones.
The Xbox pages hold no chart mask, so the fill colours and the alpha
cannot come back on the way to Vista.
