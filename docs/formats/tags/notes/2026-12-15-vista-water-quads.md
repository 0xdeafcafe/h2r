# Structure parts and water indices, Vista against Xbox

Date: 2026-12-15. Commit: `518b806069` (before the water conversion).
Files, read only: the three Halo 2 Vista maps of `disc/h2pc/`, the two
Xbox maps of `disc/h2x/`, and one imported map built from a Vista map by
`h2-tools cache import` at that commit. The page these results support is
[vista-mcc-geometry.md](../vista-mcc-geometry.md#water-section).

Method: a stand-alone Go probe (not kept) scans each file for `blkh`
blocks whose struct is `0x44` (structure) or `0x70` (model) bytes, with
`rsrc` right after the struct and `blkf` at the end the header's area
size gives; reads the part records (`0x48` bytes: kind `+0`, flags `+2`,
first index `+6`, count `+8`) and the index block (count at `+0x20`); and
for each part tests list shape (count a multiple of 3, triangles that
share two corners with the next). A second probe finds the water
definition by the block's raw pointer.

## Structure and model parts

| File | Structure parts (all list flag `0x8`) | counts a multiple of 3 | indices | Model parts (strips) |
|---|---|---|---|---|
| Vista map | 484 | 484 | 88,713 | 5 |
| the same map imported | 484 | 484 | 88,713 | 8 |
| Xbox map | 284 | 284 | 74,739 | 40 |

Structure parts are triangle lists with the list flag on both sides, and
the import carries them byte for byte: they are not the missing
triangles.

## Water section

One section per file has no parts and an index block: the water
definition's (`sbsp +0x214`, info at `+0x10`). One Vista map and one Xbox
map have one; the other maps have none.

| | Vista | Xbox |
|---|---|---|
| Indices | 8,064 | 5,376 |
| Grid quads | 1,344 | 1,344 |
| Shape | 1,344 of 1,344 six-index groups are `a b d d b c` | 1,344 of 1,344 four-index groups are grid quads `a b c d` with `d = a + 1`, `c = b + 1` |
| Highest index | 1,420 | 1,420 |
| Stream | `0x01` / 12, 5,000 vertices | `0x01` / 12, 5,000 vertices |
| Definition fields besides the block info | no index or triangle count | the same |

The Xbox draws the block as a quad list (`0x0003c598`, primitive 8), and
the native load reads four indices a quad
(`native_render::load::ocean_geometry`). The imported map carried the
Vista block unchanged, so 8,064 indices read as 2,016 quads of
triangle-list corners: every second triangle degenerate or reversed, the
checker seen in game on the water grid.

## Not settled

The definition's geometry block info byte `+0x1f` is 1 on the Xbox map
and 9 on the Vista map and the import; what it means is not known.
