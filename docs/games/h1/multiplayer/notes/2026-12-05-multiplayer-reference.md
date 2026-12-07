# Halo 1 multiplayer maps: reference

Reference for [multiplayer](../multiplayer.md). Commit 6cfb99a77e.

## Collision (**Built**)

`h1_convert::collision::convert` turns the Halo 1 structure collision BSP
into Halo 2's (`tags::collision::Bsp`). Both are the same tree; Halo 1
stores every index as an `i32` with bit 31 as the flag, Halo 2 packs 3D
children into 24 bits and the rest into `u16` with bit 15 as the flag. The
conversion copies planes and vertices bit for bit and re-encodes every
index, refusing any that doesn't fit (no Halo 1 multiplayer map seen comes
close: beavercreek has 5,033 nodes and 2,476 surfaces). It also refuses by name a surface
ring over 64 edges (the Rust collision walk's bound), a 3D tree deeper than
128 nodes, or a 3D node with two parents (`collision::check_bounds`,
`Error::CollisionBound`; scenery pieces and the merged level are checked
too). Nothing is split or trimmed. The per-map maxima over the disc are
not measured yet.

The depth is the engine's: `0x001dde10` holds the sphere walk's
context on its frame (`sub esp, 228h`) and `0x001ddea0` records a plane for
every node the sphere straddles at context `+0x1c + 4 * count`, unbounded,
so entry 128 lands on the context's projection and stop bytes (`+0x21c`,
`+0x21f`) and entry 131 on `0x001dde10`'s return address. A node with two
parents is walked once per path by every engine walk, none of which marks
what it has visited; a compiled BSP is a tree.

Halo 2 keeps a structure BSP's collision at `sbsp+0x14`: one `0x40`-byte
element, the eight blocks of an object collision BSP without its leading
word, with collision materials at `sbsp+0x0c`. **V** on all 12 multiplayer
maps of the Halo 2 disc by `h1-convert/tests/h2_sbsp.rs`. Surfaces with no
material hold `0xffff` in both games.

**Proof** (`h1-convert/tests/real_maps.rs`, on both maps): the conversion is
encoded with Halo 2's layout and decoded back with `crates/formats/tags`'s decoder,
passes its validator, and agrees with the Halo 1 source on every surface's
polygon, on 50,000 random points (open or solid, and which leaf), on 20,000
random segments and 20,000 segments from open space (where each first
enters solid, compared exactly), and on a ray down from every spawn point.

**Placed scenery joins it** (`h1_convert::scenery_collision`). For each scenery placement there from the
start, its object's collision (`h1_objects::coll::object_bsps`: each
collision node's BSP for permutation 0 of its region, the one a converted
placement draws, placed by the render model's default pose) is moved to
the placement (position, then yaw, pitch and roll as `Rz(yaw) ·
Ry(−pitch) · Rx(roll)`, the record's `+0x14` as it is drawn) and merged:

- **Moving a BSP.** Vertices and planes move rigidly. A 2D tree is written
  in its reference plane's projection (the dominant normal axis dropped,
  [collision.md](../../../../formats/tags/collision.md), "What the engine does with a
  BSP"), which a rotation changes; each 2D line is carried over exactly
  (new 2D point, lifted onto the moved plane, moved back, projected the old
  way: an affine map), so every 2D walk finds what it found before.
- **Merging.** The piece's planes, 2D nodes, surfaces, edges and
  vertices are appended once, its references going in with its leaves
  ("The reference block" below) (surfaces take collision material 0,
  every converted collision material being the base's one template; no
  breakable surface). Then each of the level's open leaves the piece's
  solid reaches (inside its bounding box, its vertices' box 0.05 out) is
  replaced by the box planes the leaf's region crosses, whose outside
  keeps the level's leaf and whose inside is a copy of the piece's tree
  cut to that leaf's cell (the box clipped by the leaf's path planes): a
  piece node whose plane leaves the cell on one side is not copied, only
  that side is (`scenery_collision::Cut`). Inside the cell the piece
  decides solid or open, everywhere else the level does: the union. The
  box keeps a piece whose tree calls unbounded space solid (an open mesh)
  inside it; a side of the box the region doesn't reach past gets no
  node. Each open leaf of a copy carries, with its own references, those
  of its level leaf whose planes its cell touches (cells are convex
  polyhedra in `f64`): a ray that leaves the piece's open space into the
  level's solid looks the surface up in the leaf it leaves, and the
  matcher tries each reference on the crossed plane, keeping a surface
  only when the point is on its polygon, so a reference a cell doesn't
  border costs a lookup and gives no false hit. A copied leaf is in its
  level leaf's cluster (`sbsp +0x2c`, the sound and visibility cluster).
  The level's own blocks keep their indices; nothing is renumbered. The
  merged level is a tree, as a compiled BSP is. One copy of the
  piece's tree shared by every level leaf (the design before) made the
  level a graph the engine walked once per path: Halo PC's wooded levels
  hung the game thread in the volume query
  ([notes](../../notes/multiplayer.md), "2026-12-06"). Copying
  the whole tree into every level leaf is not done either: it grows Blood
  Gulch's collision BSP past what the pinned build's BSP space holds.
- **Room.** What the merge adds is the pieces themselves: Boarding
  Action's 21 placements with collision take its collision BSP from
  311,492 bytes to 537,388, and its structure region past Beaver Creek's
  BSP space (its `sbsp` and `ltmp` are 655,344 bytes on the disc). A pinned map can't grow that space: every region loads
  at one base right under the metadata, and pinned metadata keeps its
  addresses. The fresh build doesn't need it to: it takes the converted
  BSP from the set, not from the pinned intermediate's bytes, and lays
  every tag out anew with a BSP space sized to its own region. So the
  intermediate it builds is built with `check_bsp_space` off
  (`Prepared::assemble`; [map-builder.md](../../../../formats/map/map-builder.md),
  "Pinned maps"), and a `--pinned` Boarding Action is refused with
  "BSP space outgrew the pinned metadata base".
- **Havok.** The structure's MOPP code is built over every structure
  surface after the merge (`structure_mopp`), so the rocks' surfaces are
  keyed with the level's.
- **Limits.** A merge that would pass what the packed fields hold (32,768
  planes and 2D nodes, 32,767 surfaces, 65,535 edges and vertices, a
  leaf's first reference below 2^23, 255 references a leaf) is refused
  whole, the level left as it
  was, and the map's conversion fails naming the object and its
  placement.
- **The reference block.** Halo 2's leaf names its first reference with
  a `u16` at `+0x2` and, past 65,535, bits 16 to 22 in its flags byte
  ([collision.md](../../../../formats/tags/collision.md), "Wide leaves";
  every engine reader of it, `0x001ddea0` and `0x001de6d0`, runs
  natively and reads the whole value). A leaf reads only its run, so the
  merge writes runs, not blocks (`scenery_collision::Runs`): each copied
  leaf's references (carried and its own) are one run, taken from the
  block when a run there already holds them (a level leaf's, or an
  earlier copied leaf's), else appended after the longest tail of the
  block that starts it. The carried and own groups lie on different
  planes and the matcher keeps only references on the crossed plane, so
  either group may come first; the order that shares more is written.
  The piece's own block is not appended whole: a reference no copied
  leaf names is not written, and none is written twice for one leaf.
  Infinity's boulders take its block past 65,535; its leaves past that
  are wide.

Proof:

| Test | Checks |
|---|---|
| `h1-convert/src/scenery_collision_tests.rs` (invented data) | A moved box is hit on every face (2D-split face included) after turns about all three axes. A box merged into a floor-and-wall level is solid, its top hit from above, floor and wall still hit from inside its gate box but off it, rays away from it unchanged, the structure MOPP returning it. Two overlapping boxes; a box in solid ground adds nothing; a merge that doesn't fit changes nothing. A leaf's run already in the reference block is shared, a new one overlaps the block's tail, a run starting past 0xffff is wide and one at 2^23 refused; a merge writes fewer references than the piece's block plus a copy per carrying leaf; a merge into a block already 65,536 long writes wide leaves that encode and decode whole and are hit. A box across four level leaves gets a copy cut to each behind only the box planes each crosses, the level stays a tree, a sphere over it arrives at each copied leaf once, each open copied leaf stands in its own quarter; a second box over the first keeps the tree |
| `h1-objects/tests/scenery_collision_disc.rs` | Blood Gulch on Coagulation: a point inside `boulder_doublewide` is solid that the level alone leaves open; a ray from above stops on the rock's top; the MOPP returns that surface; the ground is found as before; a 121 by 121 grid of vertical rays away from every placed object meets the level as before. Every multiplayer map merges every placement, validates (level surfaces may hold material `0xffff`, as retail does) and keys every surface in its MOPP; node growth and collision BSP bytes are printed. Boarding Action merged piece by piece grows by each piece's own blocks once, six gate planes a piece, cut copies and their gates (never past a whole tree and six gates a level leaf; the level stays a tree), and at most the references its copied leaves hold |

## Precision swap at game start

`boot::precision` swaps the items at game start (before `0x18f000`, the
game's activation; no item has spawned then, since the netgame equipment
spawner `0x15aad0` runs only from the per-tick update): in a precision
variant every netgame item naming `from` names `to`, in any other `to`
goes back to `from`, in guest memory only. Its table is read from the
package manifests under `<data>/maps` (`precision = [{ from, to }]`); a
level built from the store does not fill it yet
([asset-store.md](../../asset-store.md), slice 7, "Not in it").

## Bot shotgun range (Built)

The Halo 1 sandbox carries over the first barrel's projectile damage
range. Blood Gulch's shotgun has a 3-unit air damage endpoint, 15-unit aim
assist and 40-unit projectile travel. The bot uses the 3-unit endpoint to
limit its shots. The Halo 2 sandbox uses Coagulation's shotgun, with an
8-unit endpoint. Blood Gulch's assault rifle has a 15-unit air damage
endpoint. The ignored `weapon_range_disc` test reads both discs and both
installed sandboxes through the live bot's weapon profile reader.

The same round gate applies to both sandboxes and retail Halo 2 maps:
phantoms clear their queued input while the round is closed. The gate
and retail XBE addresses are in
[Bots](../../../../live/bots/bots.md#multiplayer-round-start-built).

## Applying the plan: proof, flags, triggers, lights, decals

**Proof:** a synthetic test on the
editor's fixture reads every written field back, and
`the_plan_applies_to_a_retail_base` writes beavercreek's plan into the
Halo 2 disc's `beavercreek` (70 spawns, 88 flags, 28 items, 56 base
placements removed; the 3 camouflage spawns were reported by the base-only conversion, the base has
none) and reads the scenario back.

The names of Halo 2's netgame flag kind values (`H2Flag::raw`) are
unverified; the disc's values fit them (`h1-convert/tests/h2_scenario.rs`:
0 and 1 once per team on all 12 maps, 4 always neutral, 7 and 8 in equal
numbers, 10 to 16 runs of boundary points); not yet confirmed from engine
code.

**Trigger volumes (Built, `convert::park_trigger_volumes`).** The base's
trigger volumes (`scnr+0x108`, stride `0x44`, E `0x0011c383`..
`0x0011c392`; the engine builds each volume's frame from the directions at
`+0x0c` and `+0x18` and the origin at `+0x24`, E `0x0011c40c`..
`0x0011c417`) are its kill zones and script triggers, shaped for its own
geometry. They aren't removed, since scripts, the kill list and BSP
switches (`scnr+0x130`, `0xe` entries, E `0x0014b6d6`) hold their
indices; each origin moves to `(0, 0, -1e6)`, where nothing ever is.

**Halo 1 light fixtures (Built).** Both sandbox variants rebuild the
source fixtures as machines with their marker lights. Carousel,
Damnation and Rat Race have 46 placements between them. The fresh
scenario writes their machine blocks directly. The pinned builder appends
them to the metadata and updates the scenario descriptors. The source
placement's light values use the same rule as campaign fixtures.
See [objects.md](../../objects/objects.md#light-fixture-placements-built).

**Lights (emptied, `convert::BASE_BLOCKS`).** `scnr+0xe8` is the light
fixture placements, `0x6c` each: `+0x00` an index into the light
palette at `+0xf0` (`0x28` each, its tag reference at `+0`), `+0x02` a
name (-1), `+0x08` the position. Coagulation has 21, Beaver Creek 10, all
placed for the base's geometry; the block is emptied with the
decorators, background sounds and sound environments.

**Decals.** The base has no placed decals: no scenario block on
Coagulation or Beaver Creek names a `deca`. Their 51 `deca` tags come
from effects (bullet holes, scorch marks), which Halo 1's objects use too,
so nothing is emptied for decals.

## What the engine reads

Read from the retail XBE's code (static reading only; **E** cites the
instruction, **Guess** is inference). The scan followed every load of the
active BSP pointer `[0x4e0348]` and active lightmap `[0x4e0344]`, and the
cluster pointers derived from them. The sections below were written for a
one-cluster conversion with no portals and no instanced geometry; the
converter keeps Halo 1's clusters and portals (above).

### Blocker: the structure's Havok MOPP (`sbsp+0x1e0`)

- At every BSP activation the new-BSP callback `0x001c2910` calls
  `0x001c3b70` unconditionally (E `0x001c2928`). That builds the
  structure's collision shape over the collision BSP (`0x001eed40`), then
  `0x001c3b20` reads `[sbsp+0x1e4]` (E `0x001c3b3e`) and passes it to the
  `hkMoppBvTreeShape` constructor `0x002df760`, which increments a
  reference count inside the code block (`0x003009b0`, `inc [code+0x24]`).
  The count at `+0x1e0` is never read. **An empty block faults at BSP
  activation.**
- Nothing builds MOPP code at run time: the XBE names `hkMoppBvTreeShape`
  but no MOPP compiler (absence of evidence, not proof).
- Code layout (E, `0x003008d0`, `0x00301720`): `+0x00` f32×3 offset,
  `+0x0c` f32 scale, `+0x20` u32 size including the 0x30-byte header (V),
  `+0x24` runtime reference count, bytecode from `+0x30`. Opcodes above `0x6b` assert; `0x00`
  returns at once; terminals `0x30..0x4f` emit key `op - 0x30` plus a
  running offset; a key of type 1 (`key >> 29`) is structure collision
  surface `key & 0xffff` (E `0x001ef3e0`).
- A one-byte program (`00`) would load, but no Havok body (vehicles,
  dropped weapons, grenades, crates) would ever touch the level: they
  fall through the floor. Bipeds use Halo's own collision BSP (Guess). That
  is a hack, so it isn't done. **A converted map needs MOPP code that
  emits every structure surface a query box overlaps**: an offline MOPP
  writer, built from the interpreter's opcodes (`0x00300740`,
  `0x00301610`, `0x003027b0`), whose output is checked by running the
  engine's own interpreter semantics in a test against the collision BSP.
  **Done:** `mopp::build_structure(&bsp)` returns the block's bytes
  ([mopp.md](../../../../formats/mopp/mopp.md), proven on all 78 retail BSPs).
- `+0x204/+0x208` (a second MOPP, breakable surfaces, Guess) is optional:
  E `jle` at `0x001c293a`. `+0x1ec..+0x200` is the world box (min, max)
  for the Havok broadphase, always read (E `0x001c2da8..0x001c2e0b`).

### Everything else: minimal content for one cluster

| Field | Minimal content | Evidence |
|---|---|---|
| `+0x0c` collision materials (0x14) | One per Halo 1 material: `+0x08` i16 a valid globals material index, `+0x0a` -1 | Indexed by surface material unchecked (E `0x1840d1`, `0x1844b4`); `+0x10` datum dereferenced (E `0x355e0`) |
| `+0x14` collision BSP | The converted BSP (one element) | Element 0 used without a count (E `0x11c331`) |
| `+0x1c`, `+0x20`, `+0x1c0` f32 | The vehicle floor and ceiling, Halo 1's own (its `sbsp+0x10`, `+0x14`, 0 none: `+0x1c` pushes a vehicle below it up, `+0x20` one above it down), and 0.0 for the radius (off at 0) | E `0xf020c`, `0xf0254`, `0xf0288` |
| `+0x2c` leaves (8) | One per collision leaf: its Halo 1 cluster, no surface references | Indexed by leaf unchecked (E `0x11be9d` and 25 more) |
| `+0x34` world bounds | Real bounds | E `0xa5ed3` |
| `+0x54` visibility | One u32, bit 0 set | Bit matrix indexed unchecked (E `0x11c015..0x11c044`) |
| `+0x5c` portals (0x24) | Halo 1's (see **Clusters and portals**), at most 512 | Count checked (E `0x210e27`); the open-portal mask is 16 words (E `0x210df7`) |
| `+0x64` (0x18) | Empty, with cluster `+0x70` = `+0x71` = 0xff | Seven sites check only 0xff (E `0xf8526`, ...) |
| `+0x84`, `+0x8c` weather | Empty; cluster `+0x76` = -1 | E `0x36cb8`, `0x385a3` |
| `+0x94` (0x24) | One zeroed element | Every retail map has exactly this; no reader found, written to match |
| `+0x148` ambience, `+0x150` reverb sound clusters (0x14) | One each: `+0x00` -1 (no palette entry), `+0x04` no portals, `+0x0c` every cluster (i16); every cluster's `+0x78` and `+0x7a` = 0 | `[sbsp+0x14c] + 0x14 * cluster[+0x78]` read unchecked every tick (E `0x18d7b4..0x18d7c0`; reverb `0x18dd10..0x18dd20`): empty faults at address 4 |
| `+0x9c` clusters (0xb0) | One: geometry header and raw block, bounds, `+0x6e` = `+0x6f` = -1, `+0x70` = `+0x71` = 0xff, `+0x72` = `+0x74` = `+0x76` = -1, `+0x7c` = -1 and `+0x7e` = 0, its blocks empty | E, see the reading notes |
| `+0xa4` materials (0x20) | One per part material: shader reference at `+0x08`/`+0x0c`, `+0x1c` = 0xff | Indexed unchecked (E `0x45dee..0x45e08`) |
| `+0xac`, `+0xb4`, `+0xc4` (pathfinding), `+0xd4`, `+0xdc`, `+0xf4`, `+0x138`, `+0x140`, `+0x154`, `+0x20c`, `+0x214`, `+0x22c` | Empty | Each count-checked (E `0x3eb4e`, `0x181ddd`, every `+0xc8` site, `0x11bf56`, `0x18ddf4`, `0x23aa7d`, `0x183f6a`, `0x1e1dd`, `0x184214`, `0x3bec6`, `0xbfd63`) |
| `+0x224` audibility (0x34) | One element: no doors, `+0x04`/`+0x08` distance range, `+0x1c` a deafening bit per cluster pair `i < j` (all clear), `+0x24` a distance byte per pair (all 0: near) | Count-checked only at E `0x221ac7`; the pair readers (E `0x249d60`, called every tick from `0x18cb77`, and `0x249c20`) fall back without it to the sound PAS data at `+0xe4`, empty in every retail map, and read its null pointer (E `0x249f03`) as soon as there are two clusters. Every retail MP map has the element, 0 doors, `n(n-1)/2` distance bytes |
| `+0x21c` | One zeroed element | Element 0 dereferenced unchecked (E `0x210f0f`) |
| `+0x234` | One zeroed element (size Guess `0x30`) | Read every frame, `[elem+0x20]` unchecked (E `0x3f927`) |
| `+0x1e0` | MOPP code (above) | |

**Lightmap (`ltmp`):** it must exist. The loader accepts a null one, but
the structure renderer reads `[ltmp+0x84]`, then `[group+0x2c][cluster*4]`,
with no check (E `0x4d3e7..0x4d406`). Minimal: one group whose render
info has one entry `{-1, -1}` for the cluster, a null bitmap reference
(the renderer falls back to a default texture, E `0x18d1f`), the group's
checksum `+0x04` equal to `sbsp+0x08`, `ltmp+0x34` = 0.0, every other
group block empty (the converter writes Halo 1's lightmap pages instead,
above). The load itself validates only the region's `sbsp` FourCC (E `0x122b6d`); a
checksum mismatch only leaves the lightmap unused.

## Open items: root blocks the engine read does not settle

- **Root blocks the engine read doesn't settle.** Disc survey (`structure_bsp_root_blocks_on_the_disc`, all 12 multiplayer maps; element sizes are upper bounds from block spacing, not engine-backed): every map uses the root blocks at `+0x0c` (collision materials, 20), `+0x14` (collision BSP), `+0x2c` (8 bytes, one per collision leaf: V), `+0x4c` (8), `+0x54` (1), `+0x5c`, `+0x94` (36), `+0x9c` (clusters, `0xb0`), `+0xa4` (materials, 32), `+0xac` (2), `+0xd4` (100), `+0xdc` (72), `+0x138`/`+0x140` (instanced geometry, `0xc8`/`0x58`), `+0x148`, `+0x150`, `+0x1d0` (one element), `+0x1e0` (up to 160 KB: a Havok MOPP block), `+0x21c`, `+0x224`, `+0x234` (one element each); others only on some maps. The converter writes `+0x4c` and `+0x1d0` empty without an engine reading that allows it.

## Open items: predicted resources on converted object models

- **Predicted resources on converted object models.** Prediction only prefetches: a model's geometry loads when drawn (`0x0012de70` -> `0x00223c70`) and a bitmap when sampled with no cache handle (`0x0012c9fb` -> `0x0012d5a0`); the lists (`obje +0xb4`, read at `0x000bbe00`..`0x000bbeb6` -> `0x0016e5e0`, type 2 a render model at `0x0016e950`) start those loads early. A converted object keeps its template's list; the cost is a possible first-frame hitch, not a missing model.
