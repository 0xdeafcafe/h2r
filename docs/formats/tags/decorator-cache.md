# The decorator cache: a level's plants

Status: Built. The whole block is read, added to and written back; what the
game does with some of its words is open (below).
Code: `crates/formats/tags/src/decorators.rs` (`PlantGrid`). Tests: `decorators_tests.rs`.
Switch: none.

```text
sbsp +0x234   one element: origin, cells an axis, and four arrays
  +0x20 cells    an octree, 0x18 a cell, the root first
     leaf ------> one record, and a run of groups
  +0x18 groups   0x18 each: one set, class, variant and cluster,
     |           with ranges of the record's three arrays
  +0x10 records  0x2c each: a geometry block info and its raw block
     raw block ->   instances | decal quads | standing quads
```

A structure BSP holds every plant of its level laid out by place: which
plants stand in each 8-unit cell, and the quads they draw with. The rule
`PlantGrid` keeps is that a cell nobody adds to is written back as it was,
its raw block still the shipped one.

## The arrays

| Array | Bytes | Fields |
|---|---|---|
| Element | `0x30` | origin `f32[3]`; cells an axis `+0xc`, a power of two; records `+0x10`, groups `+0x18`, cells `+0x20`; a fourth array `+0x28`, always empty |
| Cell | `0x18` | eight child indices `u16` (`0xffff` none); record `i16` `+0x10`; group count `i16` `+0x12`; first group `+0x14` |
| Group | `0x18` | palette entry `i8`, class, variant, radius (8/255 of a unit); cluster `i16` `+4`; record `+6`; first and count of instances `+8`, vertices `+0xc`, indices `+0x10`; centre `+0x14`, packed as a position |
| Record | `0x2c` | a geometry block info (`tags::geometry::GeometryBlockInfo`) and eight zero bytes |

- The root spans the grid about the origin. A child's bit 4 is towards +x,
  2 +y, 1 +z. A leaf is 8 units a side and always at the last level.
- A cell above the leaves holds -1, 0 and `0xffffffff`.
- Every group of a leaf names the leaf's own record. A group is in one leaf.
- The centre is the middle of the box round the group's plants. The radius is
  the furthest plant from it and one unit more.
- A group whose cluster is -1 does not draw.

## The raw block

The section is `0x88` bytes and has only the arrays its plants need.

| Field | Array | Element |
|---|---|---|
| `0` | Instances | `0x18` |
| `8`, `0x10`, `0x18` | Decals: wide vertices, indices, drawn vertices | 32, 2, 20 (type `0x35`) |
| `0x48`, `0x50`, `0x58` | Standing quads: the same three | 48, 2, 28 (type `0x37`) |

An instance:

| At | Holds |
|---|---|
| `+0` | Class 3 bits, variant 6, turn 4 (of a full turn), tint 3, size 4, up axis 4 each |
| `+4` | Position in the cell: x and y 10 bits, z 12 |
| `+8`, `+0xc` | The colour of the ground and of the light there, `0x00RRGGBB` |
| `+0x10` | The surface's normal, 11, 11 and 10 bits |
| `+0x14` | An `f32` from 0.4 to 1 that the draw reads |

## A quad

| Class kind | Drawn as | Corners in order |
|---|---|---|
| 0 | A model from the set: nothing baked | |
| 1 | A quad in the surface's plane | right top, right bottom, left bottom, left top |
| 4 | A quad that turns about +z to the camera | left bottom, left top, right top, right bottom |

- A quad's size is its sprite's, one world unit to 256 pixels, times a size
  between the variant's two. The class's scale is not applied. The sprite's
  registration point is where the plant stands.
- An upright decal (variant flag 4) keeps the picture's top towards +z.
- A corner's colour, a channel at a time, for ground weight `g` and light
  weight `l` clamped to 0 to 1:
  `(ground * g + 1 - g) * tint * (light * l + (1 - l) / 2)`.
- Indices count from the record's first vertex of that kind: 0, 2, 1, 2, 0, 3.
- A decal's vertex program is its shader's classification 0, a standing
  quad's 8 and a model's 1. Quads draw in layers 3 and 15, models in 3.

`PlantGrid::drawn` gives a structure's groups with their quads, and
`decorators::baked` those of plants no structure has yet, for a renderer with
no game ([native-plants-host.md](../../engine/native-render/objects/native-plants-host.md)).

## Adding plants

`PlantGrid::add` puts plants in new groups after a leaf's own, one for each
class, variant and cluster. The leaf's raw block is written anew with what it
held in front, so the old groups' ranges hold.

- A grid too small doubles about its origin, which moves no leaf. Past 256
  cells an axis it refuses: no shipped level has more.
- Ground colour, light and the fade are the plant's own (`Plant::lit`, which
  the Halo 3 import gives), or those of the shipped plant nearest, in the
  cell or one beside it. With none near, both colours are middle grey.
- A plant's variant follows the set's weights, by a hash of where it stands,
  so one place always gets one plant.
- Kinds 2, 3 and 5 are refused. No shipped level draws 3 or 5 this way.
- A cell holds as many as its signed 16-bit ranges reach: about 5,400 quads.

## In a built map

A BSP's region of the file cannot grow, so a changed cache goes in the map's
ordinary metadata, which is loaded with every BSP. Only the count and address
at `+0x234` are written over (`map::build::TagSet::bsp_arrays`). A reader
that has only the BSP's bytes must take the block from the metadata when its
address is past them.

## Evidence

The layout, the quads and the colours were measured over the shipped levels:
[notes/2026-12-26-decorator-cache.md](notes/2026-12-26-decorator-cache.md).

## Not verified

- What the game does with the instance's last word past reading it.
- A plant whose light comes from a neighbour, against what the original tools
  would have baked.
- About one decal in twelve on the disc is cut to its surface. Decals made
  here are not cut.
- How many plants in one cell the running game draws. The shipped levels stop
  at 689.
