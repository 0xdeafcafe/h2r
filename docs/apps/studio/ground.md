# The ground tool: one height sheet, shaped and sent live

Status: Partly built. The core is written: the sheet, brushes, copies, cuts, water, joins, triangles and climb checks. Paint, erosion and making ground from a seed are not, nor are the Studio screen and the calls to the running game.
Code: `crates/tools/ground-edit/src/lib.rs` (`Ground`, `Op`). Tests: `crates/tools/ground-edit/src/tests/`.
Switch: none.

A level's ground is one sheet of heights over the whole map. The crate
holds the sheet, does every change to it as one operation, and gives the
game and the level build what they need from it. It opens no file, starts
no thread and builds for the browser. The rule: an operation happens whole
or not at all, and its undo gives back the same ground to the bit.

## How it works

```
 Op ──► draft: new values, read from the ground as it is
          │
          ▼
        commit: drop what is locked or the same, check each block's range
          │
          ├──► Change.blocks ──► Ground::patch ──► world.patch.set (running game)
          ├──► Change.edit   ──► History (undo, redo)
          └──► the sheet
                 ├──► Ground::triangles(budget) ──► drawing, collision
                 ├──► Ground::lakes             ──► water sheets
                 └──► Ground::climb, .relief    ──► what the brush says
```

### The sheet

| Part | Is |
|---|---|
| Block | one live patch of the game ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md), "Live terrain patches"): 32 units, 64 x 64 cells, at a whole lattice cell |
| Sample | a height at a cell's corner, in whole 1/512 of a unit; neighbouring blocks share the samples on their edge |
| Hole, lock | a bit a cell, a bit a sample. Nothing but `lock` changes a locked sample |
| Size | up to 256 blocks, the most patches the game keeps. A 160 x 160 level is 25 |
| Range | a block's lowest and highest are at most 128 units apart, as the patch holds. An operation past that is refused, naming the block |

Heights are whole numbers and the sums are plain arithmetic, so the same
operation gives the same bits on every machine.

### Operations

| `Op` | Does |
|---|---|
| `stroke` | a brush along a path: `raise` (below 0 digs), `smooth`, `flatten`, `cut_out`, `noise`, `cliff`, `hole` |
| `ramp` | ground laid along a path with heights, with banks; can only cut or only fill |
| `stamp` | copies a circle or an outline onto another place: turn, scale, soft edge, holes too |
| `mirror` | copies the left of a line onto the right, mirrored or turned half round. In the seam's band both halves blend, so they still match |
| `slice` | cuts along a line and moves its left up or down, the whole side or fading over a reach |
| `extrude` | pulls an outlined area up or down on walls, keeping its shape or level |
| `lock` | locks an area, or frees it |
| `water` | sets the level everything under is water. The ground stays |
| `join`, `unjoin` | meets a mesh piece's open rim, or lets go |

A stroke's weight comes from the distance to its path, so it does not
depend on how often the mouse was read. `Drag` uses that: each step works
out only what the newest part of the path reaches, and the drag ends as the
ground the whole stroke would give (**Test**
`a_drag_ends_as_the_whole_stroke_would`). A 6 unit dab looks at 625 of a
160 x 160 level's 103,041 samples and changes one to four blocks (**Test**
`a_six_unit_stroke_touches_only_its_blocks`).

A height sheet has no upright wall and no overhang. The steepest wall is
one cell wide, and a cave is a mesh piece with a join.

### Triangles

Each block is two right-angled triangles, halved at the middle of the long
side as often as the ground needs. A sample is kept when it is off that
side by more than the tolerance, or when a finer kept sample needs it. The
two triangles at a side share the sample, in one block or two, so blocks
meet exactly at any detail.

| Budget | Value |
|---|---|
| Default | 16,000 triangles, 0.03 units |
| Most | 32,767, a level's collision surfaces (`collision_build::Limits::HALO2`) |
| Over it | the tolerance rises to the smallest that fits; `Built.tolerance` and `Built.worst` say what was lost |
| Refused | when the edges of holes and joins, which are exact, need more on their own; the costliest blocks are named |

Drawing and collision read the same triangles (`Built::polygons`). The
live patches are always at full detail, so the running game and the built
level differ by up to `Built.worst`.

### Joins

A join is the open rim of a cave or a building. The cells it covers or
crosses leave the sheet, the ground round it eases to the rim's height, and
a strip of triangles fills the gap between the sheet's own samples and the
rim's own corners. The strip is worked out when it is asked for, so it
follows later strokes.

### Lakes

`Ground::lakes` gives each separate body of water: its outer shore and its
islands' shores where the level cuts the game's triangles, the greatest
depth and where, the area, and whether it runs off the map.
`Lake::simple` gives the shore with few corners, for dragging.

### Who can climb it

`Ground::climb` floods from the ground round the brush to its highest and
lowest places, over cells within a climber's slope or step, keeping half
its width clear. The numbers come from `blockout_build::Gauges::climbers`:
the player's from the base map's tags, a vehicle's slope only from a
measurement (`measured.climb`). Without one the answer is "not known",
with what is missing.

## Not verified

- No stroke has gone to a running game, and no level has been built from a sheet.
- How many surfaces the collision compiler splits on real ground, so how much of the 32,767 the default budget should leave.
- The steepest slope a Warthog climbs (**S**: drive one up ramps in a game).
