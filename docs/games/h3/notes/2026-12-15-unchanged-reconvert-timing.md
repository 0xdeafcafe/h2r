# 2026-12-15: where an unchanged map's reconvert goes

A converter bump with no tag changed ("new 0, reused 3333") still took
12 to 20 s per multiplayer map and 70 to 150 s per campaign level on the
owner's start import. This is one measured reconvert of a map whose tags
were all stored, and what [Converter parts](../import.md#converter-parts)
does about it.

## Run

| | |
|---|---|
| binary | the installed `h2` of 2026-12-15 04:43 (master between 409472c5d1, CONVERTER 262, and 9f8ed6d2b2, the sound memo): no sound or bitmap memo, no cast receipts, serial sound and bitmap workers |
| store | a scratch data root holding riverworld, salvation and 020_base under `h3.262` |
| stale | `tags/halo3/converter` set to `h3.261`: the import sees a converter bump, as after CONVERTER 262 |
| command | `h2 import halo3 disc/halo3.iso --data <scratch> --map riverworld --verbose` |
| machine | M1 Max, load average 16 to 23 from other builds: absolute times are about twice an idle run's; the shares hold |

## Result

riverworld: `243.0 s, new 0, reused 3419, 0 error(s)`; run total 647 s.

| Step | s | Share of the map |
|---|---|---|
| sounds | 98.8 | 41% |
| level (objects, shaders, scenario) | 82.5 | 34% |
| bitmaps | 37.1 | 15% |
| structure BSPs | 10.8 | 4% |
| hud | 1.3 | 0.5% |
| strings | 0.1 | |
| shared campaign characters (once per run) | 399.8 | |
| lightmap bundles + texture packs (wall) | 25.1 | |

## What cuts it

| Cost | Cut by |
|---|---|
| sounds, bitmaps | the sound and bitmap memos (9f8ed6d2b2, 6ef0bf4ee5): served from receipts, not decoded, under any other part's bump |
| shared cast, once per run | cast receipts (b6dd2b1f6b), and with the parts current while `h3`, `level`, `bitmaps`, `sounds` and `cast` match: a HUD or strings bump exports no character |
| level step, structures, bundles, packs | not run for a HUD or strings bump: the map runs that step alone and rewrites its entry (`h3_store_import::refresh`) |

A HUD bump (five of the last nineteen converter bumps changed
`h3_convert::hud` alone; two more changed it with `arsenal`, which raises
`level` too) costs each map its map
read and SHA-256, the resource index and the HUD step (1.3 s here) in
place of the whole map. A `level` bump still converts every map whole; its
cost is the level step and the structures, the memos serving the rest.

Not measured: the same run on current master or on this branch. Lanes do
not build `h2`; reproduce with the command above on a store under the
previous version text, once with `hud.<n-1>` and once with `level.<n-1>`
in `tags/halo3/converter` and `tags/halo3/parts`.
