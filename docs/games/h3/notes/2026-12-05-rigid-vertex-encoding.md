# Guardian's rigid vertex encoding

Dated measurement of how Halo 3's compressed (rigid, declaration 2) vertices store their positions and texture coordinates, against the instance definitions' collision.

## 2026-12-05, commit 77f3d9208e

Method: a read-only script port of `h3-map`'s reader (disc partition, header, tag index, `zone`/`play`, resource fixups) read `maps/guardian.map` on the owner's `halo3.iso`: the lighting tag's buffers, meshes and `compression_info`, and the structure resource's instance definitions with their collision BSPs. Each definition's render mesh was decoded both ways and compared with its own collision. Reproduce with the disc tests in `crates/games/h3-convert/src/render_geometry_tests.rs` (`cargo xtask test --disc -p h3-convert`) and the images with `crates/games/h3-convert/examples/h3_geometry_view.rs`.

| Raw `u16` value | Position values (x, y, z of every rigid vertex) | Texture coordinate values |
|---|---|---|
| `0x0000` | 5,738 | 4,204 |
| `0xffff` | 2,716 | 3,369 |
| `0x7fff` | 581 | 647 |
| `0x8000` | 15 | 50 |
| `0x8001` | 5 | 13 |
| total | 171,078 | 114,052 |

| Reading | Render bounds against collision bounds, median / 90th percentile / max | Mean vertex distance from the collision surfaces, median / 90th percentile / max / mean | Definitions with an edge longer than ¾ of the collision box diagonal |
|---|---|---|---|
| signed, `(s / 32767 + 1) / 2` | 0.302 / 2.209 / 32.183 | 0.235 / 2.357 / 6.393 / 0.874 | 63 of 185 |
| unsigned, `u / 65535` | 0.000 / 0.012 / 1.178 | 0.000 / 0.001 / 0.068 / 0.002 | 4 of 185 |

Over 185 definitions with a render mesh and collision; 40 vertices sampled per definition. Guardian draws 15,491 world (`f32`, unaffected) triangles in its cluster meshes and 99,759 rigid triangles in its 479 placements, so the signed reading broke most of the level.

Definition 169 (mesh 169, compression 169, 1,340 triangles): unsigned, its definition-space render bounds equal its collision bounds to 0.0001 (`[-0.5003, 0.5005, -0.6674, 0.0645, -0.015, 0.3283]`); signed, they are off by 0.045 and its vertices are 0.05 units off the collision on average.
