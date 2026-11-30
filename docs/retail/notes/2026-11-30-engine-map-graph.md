# Engine map graph measurements

Evidence for [the engine map](../engine-map/README.md): the group sizes, the
call and data matrices and the per-group counts on its pages.

## 2026-11-30

| | |
|---|---|
| Graph database | `~/Library/Caches/h2recomp/graph/h2.db`, schema 3, built 2026-11-30 07:19 from the retail ISO; master was at `60d64ce0b1` (the database's `meta` holds no commit) |
| Owner map | `scripts/sim-attribution/owner_map.py` at `47a6f42a8a` |
| Rows | 18,647 functions; 39,005 direct call pairs (`call`, `tail`, `branch`); 51,752 access rows over 6,659 absolute globals; 3,753 indirect call sites |
| Lifecycle table | read from `disc/default.xbe` at `0x440dd8`: 68 rows of nine words; addresses only |

Reproduce:

```sh
python3 scripts/sim-attribution/engine_map.py groups
python3 scripts/sim-attribution/engine_map.py calls
python3 scripts/sim-attribution/engine_map.py data
python3 scripts/sim-attribution/engine_map.py group "Objects/units/weapons/vehicles"
python3 scripts/sim-attribution/engine_map.py order 0x137fe0
```

Results, by group (functions, KB, direct pairs inside the group, out, in):

| Group | Functions | KB | Inside | Out | In |
|---|---:|---:|---:|---:|---:|
| AI | 1,435 | 454 | 2,573 | 1,008 | 285 |
| HaloScript | 709 | 66 | 1,166 | 544 | 36 |
| Physics/Havok | 1,856 | 405 | 1,760 | 597 | 840 |
| Animation | 233 | 111 | 243 | 58 | 312 |
| Objects/units/weapons/vehicles | 1,261 | 428 | 2,239 | 1,275 | 1,611 |
| Collision | 94 | 30 | 64 | 95 | 267 |
| Effects | 295 | 94 | 319 | 390 | 248 |
| Players/input/camera/FP | 538 | 148 | 428 | 749 | 615 |
| Game engine | 294 | 81 | 231 | 343 | 835 |
| Network | 1,726 | 346 | 2,446 | 1,324 | 960 |
| UI/HUD | 2,533 | 360 | 4,309 | 2,253 | 369 |
| Render front-end | 769 | 300 | 1,162 | 1,221 | 784 |
| Sound | 370 | 94 | 520 | 326 | 176 |
| Cache/tags/IO/pools/shell | 447 | 70 | 476 | 585 | 1,187 |
| Maths/CRT/XDK | 6,087 | 977 | 9,487 | 814 | 3,057 |
| **All** | 18,647 | 3,963 | 27,423 | 11,582 | 11,582 |
