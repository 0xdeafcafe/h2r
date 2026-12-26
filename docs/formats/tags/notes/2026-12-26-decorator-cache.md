# The decorator cache measured on the disc

Date: 2026-12-26. Commit: `1694923d73`. Read only, from the owner's image.

Method: for every structure BSP with a block at `+0x234`, walk the octree from
the root with the element's origin and size; decode each leaf's groups and its
record's raw block; read the set's classes and variants from its `DECR` tag and
the sprites from the first sprite bitmap of the variant's shader; work out each
quad and colour and compare it with the stored vertices.

| Claim | Result |
|---|---|
| Groups of a leaf name the leaf's record; no group in two leaves or none | Every group |
| Section layout: the seven fields, `35 14` and `37 1c` descriptors, absent arrays absent | Every record read (4 levels listed whole) |
| A record with no plants still has a raw block, of an empty section | Every such record |
| Raw blocks start on a multiple of 512 | Every record read |
| Standing quads: corners within 0.012 units | Every instance (about 16 levels) |
| Baked colour within 3 of 255 a channel | Every instance |
| Decal size and registration point within 0.02 units | About 92%; the rest are smaller, cut to the surface |
| Class scale applied to a quad's size | Never |

| Greatest | |
|---|---|
| Cells an axis | 256 |
| Groups in a cell | 16 |
| Instances in a group | 194 |
| Instances in a record | 689 |

To reproduce: `PlantGrid::read` over a level's BSP, `PlantGrid::positions` for
the points, and `h2 tag` for the set.
