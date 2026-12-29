# Parts and materials per Halo 3 cluster (2026-12-29)

What a cluster holds once instances are baked in, for the choice in [geometry.md](../geometry.md#joined-parts): join parts, or give a cluster more sections.

Measured over the 177 structure tags (composed openings included) of the 33 levels in a Halo 3 store imported on 2026-12-15, before the wide form (no `wgeo` tag), at `cf8ceb5f6c`. Each `sbsp`'s part records were read from its raw blocks. A full cluster's extra clusters, found by their link portals, were counted with their parent. The part counts match those the converter names from the disc (318, 937, 1,038 and 1,185 below).

| Structure | Cluster | Parts | Materials | See-through parts | Decal parts |
|---|---|---|---|---|---|
| `030_bsp_040` | 11 | 937 | 169 | 19 | 88 |
| `040_bsp_040` | 1 | 1,038 | 163 | 14 | 90 |
| `050_bsp_020` | 7 | 910 | 149 | 11 | 91 |
| `040_bsp_020` | 0 | 1,185 | 144 | 28 | 132 |
| `050_bsp_000` | 24 | 1,160 | 127 | 70 | 24 |
| `020_bsp_060` | 23 | 1,381 | 120 | 96 | 87 |
| `040_bsp_000` | 3 | 318 | 102 | 15 | 62 |

- The most materials in one cluster is 169, so joining always reaches 256 on these levels.
- Every structure with a section of more than 256 parts also has a cluster past one section, so it is written wide.
- Not measured: `130_epilogue`, which the store does not hold. The converter counts 1,585 parts in `130_epilogue_space` cluster 0 and 776 in `130_epilogue_bridge` cluster 0.

To reproduce, import the levels with a converter before `ad47212dd4` and count each raw block's part records (`0x48` bytes after the first resource marker: kind at 0, material at 4).
