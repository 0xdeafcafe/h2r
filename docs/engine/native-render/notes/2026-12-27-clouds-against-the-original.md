# Clouds with depth against the painted skies

Date: 2026-12-27. Machine: M1 Max, busy with other work. Commit: the one that adds this note.

Every stock sky with a cloud layer, drawn on the viewer painted and with depth from the same places at 960x540, and scored ([clouds.md](../post/clouds.md), "Against the original"). `up` looks 75 degrees up over the sun's side, `to the sun` and `from the sun` 22 degrees up, and `horizon` 10 degrees up, across the sun.

```sh
cd scripts/sky-compare
go run . -disc halo2.iso -addons mappack.iso -viewer <air-view> -out <dir>
```

17 skies on 9 maps, 68 views, 2 minutes 34 seconds. A map alone takes about 8 seconds. A sky two maps share is listed once.

| Sky | View | Cover | Worst region | Colour (of 255) | Contrast | Edges | March, ms |
|---|---|---|---|---|---|---|---|
| Ascension, Warlock | to the sun | 2% | 47% | 9 | 1.05x | 0.95x | 0.65 |
| | up | 2% | 28% | 10 | 1.23x | 0.95x | 0.52 |
| | horizon | 4% | 24% | 5 | 1.08x | 1.04x | 0.68 |
| | from the sun | 1% | 18% | 5 | 1.17x | 1.02x | 0.62 |
| Sacred Icon, Quarantine Zone: `sentinelhq` | up | 3% | 36% | 6 | 1.14x | 1.10x | 0.51 |
| | to the sun | 2% | 19% | 5 | 1.03x | 1.10x | 0.65 |
| `firstwall` | up | 2% | 35% | 6 | 1.13x | 1.09x | 0.53 |
| `sentinelhq_bsp3` | up | 2% | 31% | 6 | 1.12x | 1.08x | 0.54 |
| `mtdoom` | up | 1% | 18% | 6 | 1.09x | 1.05x | 0.53 |
| `jungle` | to the sun | 2% | 15% | 10 | 0.97x | 1.25x | 0.72 |
| `sentinelhq_bsp2` | from the sun | 1% | 14% | 8 | 0.95x | 1.24x | 0.67 |
| Containment | from the sun | 2% | 17% | 3 | 0.98x | 1.41x | 0.55 |
| | up | 1% | 13% | 7 | 1.11x | 1.33x | 0.52 |
| | to the sun | 1% | 13% | 5 | 0.98x | 1.20x | 0.73 |
| Coagulation, Beaver Creek | up | 0% | 2% | 14 | 1.01x | 1.03x | 0.49 |
| | from the sun | 0% | 3% | 8 | 1.06x | 1.12x | 0.66 |
| | horizon | 1% | 7% | 3 | 0.98x | 1.09x | 0.59 |
| Uprising | up | 0% | 7% | 12 | 1.10x | 0.99x | 0.52 |
| | to the sun | 0% | 5% | 9 | 1.03x | 1.26x | 0.66 |
| The Great Journey | up | 0% | 4% | 8 | 1.12x | 1.00x | 0.54 |

Every other view is within 2% of cover, 13% in its worst region, 7 of 255 in colour, 1.00 to 1.16x in contrast and 1.02 to 1.32x at the edges; Coagulation towards the sun has the least contrast, 0.91x.

What the pictures show:

- The clouds stand where the painting has them, with its glow, its holes, the ring and the stars through them.
- The worst regions are a dark cloud on a dark sky, where the measure (how far a pixel is from the clear sky) turns on a few levels of 255. Side by side they read alike.
- Coagulation gains the most: the flat smear away from the sun is a field of small lit lumps. On an overcast map the gain is modest.
- Sentinel Headquarters' painted clouds end in a hard line where the dome's card ends. With depth the line is still there, softer.
- Overhead on Ascension the lumps are rounder than the painted wisps.

The eye is at the origin in all of them, so parallax is not scored. The paint cube's own cost and the game's frame are not timed.
