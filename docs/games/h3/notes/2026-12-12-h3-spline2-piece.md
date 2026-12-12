# Halo 3 curve piece type 0xa (spline 2)

Evidence for [weapons.md](../weapons.md) ("Particles"). Nothing here states what the code does; the design pages do.

Method: read-only, `python3 -I`, a script outside the repo built on `scripts/h3-water-ripple-dump.py`'s `Disc` and `Map`: scan `guardian.map`'s tag memory for type 8 functions (`08 34 00 00` or `08 35 00 00`, a piece count at `+0x20`, the byte count at `+0x1c` matching the pieces), keep those with a type `0xa` piece, print each piece's words. 63 curves in Guardian.

| Reading | Evidence | Label |
|---|---|---|
| a type `0xa` piece is a header word, the age it holds up to, seven floats: the cubic `c3 c2 c1 c0`, then start, span, exponent | on all 68 pieces of the one-set curves (0 mismatches) start is the previous piece's end (0 for a first piece) and start + span is the piece's end, or 1 for the last; examples: a first piece (`0.11` and `0.11`, `0.1875` and `0.1875`); a later piece has start equal to the previous piece's end and start + span 1 (`0.61`/`0.39`, `0.4025`/`0.5975`, `0.1875`/`0.8125`, `0.11`/`0.89`); a lone piece is `0`/`1` | **D** |
| the exponent is Halo 2's spline 2 `e` | 0.077 to 3.63 on 68 pieces (4 under 0.2, 5 over 1.3); Halo 2's evaluator is `cubic(pow(x, e))` with `e` the ratio of two control segments' lengths (`engine::function_eval`, `tags::effects::function`) | **S**: the cubic is of the piece's own age raised to `e`, clamped to 0..1 (`particles::piece_value`) |
| the cubic ends near its curve's next value at its own age 1 | `-1.32452 + 0.760141 - 0.435625 + 1 = 0` closing a fade; `-2 + 3 = 1` on a size | **D** |

Reproduce: the scan above on `guardian`, 63 curves with a type `0xa` piece, 25 printed first.
