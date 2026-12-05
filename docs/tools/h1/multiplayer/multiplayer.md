# Halo 1 multiplayer maps in the Halo 2 engine (design)

Status: **Partly built.** The owner has confirmed converted maps in the game. Each section marks what is **Built** and what is design only. `h2 import halo1` converts each map's assets and level into the tag store; the game builds the level for the sandbox in force when it loads ([asset-store.md](../asset-store.md)). The rules are those of [campaign.md](../campaign/campaign.md): Halo 2's engine runs physics, AI, rendering and game types; Halo 1's health bar and shield model come with Halo 1's sandbox. Both sandboxes keep Halo 1's health packs, overshields and active camouflage.

The import reads the user's own disc (`disc/halo1.iso`). No map bytes, tag dumps or extracted assets are in the repository; tests use invented data, or read real maps at run time in `#[ignore]` tests (`H1_MAP_DIR`, a folder of maps as stored on the disc).

## Goal

- Halo 1's multiplayer maps appear in Halo 2's multiplayer map list and
  play with Halo 2's game types.
- **Setting `game.sandbox`: Native (the map's own, Halo 1) / Halo 1 /
  Halo 2** ([asset-store.md](../asset-store.md), "Settings").
  - **Halo 2:** Halo 2's weapons, vehicles, bipeds, health and shields.
    Halo 1's weapon and vehicle spawns take their roles' Halo 2 rows
    (`content/core/sandboxes/halo2.sandbox.yaml`).
  - **Halo 1:** Halo 1's weapons, vehicles and biped, converted to Halo 2
    tags and running on Halo 2's physics, with a health bar and health
    packs from the health subsystem ([campaign.md](../campaign/campaign.md) §6).
- It is chosen per game, on the pregame screen next to the map and game
  type options, and applies at the map's next load with no restart.

## Pipeline

```
disc/halo1.iso ─▶ <mp map>.map (cache v5, zlib)
                    │  h1map: header, index, scenario MP parts, sbsp
                    ▼
            Halo 1 data (in memory)
                    │  h1convert, h1objects, h1-assets: per part, Halo 1 → Halo 2 tags
                    ▼
   tag store: halo1\ assets + the level's scenario and BSPs, <store>/halo1/levels/<map>.toml
                    │  on load: closure through the sandbox table, build (level_sandbox)
                    ▼
   image for (level, sandbox) ─▶ the vfs level backend ─▶ guest content offer
```

## Halo 1 data read (**Built**)

`crates/tools/h1map`, verified on beavercreek and carousel
([map-format.md](../assets/map-format.md) has every layout and its
evidence): the scenario's skies, player starting locations, netgame flags,
netgame equipment, vehicle placements and palette; item collections; each
BSP region's header and `sbsp` root; the collision BSP; and the render
geometry (lightmaps, materials, compressed vertices, triangles).

## Collision (**Built**)

`h1convert::collision::convert` turns the Halo 1 structure collision BSP
into Halo 2's (`tags::collision::Bsp`). Both are the same tree; Halo 1
stores every index as an `i32` with bit 31 as the flag, Halo 2 packs 3D
children into 24 bits and the rest into `u16` with bit 15 as the flag. The
conversion copies planes and vertices bit for bit and re-encodes every
index, refusing any that doesn't fit (no Halo 1 multiplayer map seen comes
close: beavercreek has 5,033 nodes and 2,476 surfaces). It also refuses by name a surface
ring over 64 edges or a 3D tree deeper than 256 nodes, the Rust collision walk's
bounds (`collision::check_bounds`, `Error::CollisionBound`; scenery pieces and
the merged level are checked too). Nothing is split or trimmed. The per-map
maxima over the disc are not measured yet.

Halo 2 keeps a structure BSP's collision at `sbsp+0x14`: one `0x40`-byte
element, the eight blocks of an object collision BSP without its leading
word, with collision materials at `sbsp+0x0c`. **V** on all 12 multiplayer
maps of the Halo 2 disc by `h1convert/tests/h2_sbsp.rs`. Surfaces with no
material hold `0xffff` in both games.

**Proof** (`h1convert/tests/real_maps.rs`, on both maps): the conversion is
encoded with Halo 2's layout and decoded back with `crates/formats/tags`'s decoder,
passes its validator, and agrees with the Halo 1 source on every surface's
polygon, on 50,000 random points (open or solid, and which leaf), on 20,000
random segments and 20,000 segments from open space (where each first
enters solid, compared exactly), and on a ray down from every spawn point.

**Placed scenery joins it** (`h1convert::scenery_collision`). For each scenery placement there from the
start, its object's collision (`h1objects::coll::object_bsps`: each
collision node's BSP for permutation 0 of its region, the one a converted
placement draws, placed by the render model's default pose) is moved to
the placement (position, then yaw, pitch and roll as `Rz(yaw) ·
Ry(−pitch) · Rx(roll)`, the record's `+0x14` as it is drawn) and merged:

- **Moving a BSP.** Vertices and planes move rigidly. A 2D tree is written
  in its reference plane's projection (the dominant normal axis dropped,
  [collision.md](../../../formats/tags/collision.md), "What the engine does with a
  BSP"), which a rotation changes; each 2D line is carried over exactly
  (new 2D point, lifted onto the moved plane, moved back, projected the old
  way: an affine map), so every 2D walk finds what it found before.
- **Merging.** The piece's planes, 2D nodes, surfaces, edges, vertices and
  references are appended (surfaces take collision material 0, every
  converted collision material being the base's one template; no
  breakable surface), and one copy of the piece's 3D tree. Then each of
  the level's open leaves the piece's solid reaches (inside its bounding
  box, its vertices' box 0.05 out) is replaced by six nodes testing that
  box, whose outside keeps the level's leaf and whose inside is the
  copy. Inside that leaf's cell the piece decides solid or open,
  everywhere else the level does: the union. The box keeps a piece whose
  tree calls unbounded space solid (an open mesh) inside it. Each open
  leaf of the copy carries, before its own references, those of every
  level leaf it stands in whose planes its cell there touches (cells are
  the box clipped by the level's path planes and the piece's, convex
  polyhedra in `f64`): a ray that leaves the piece's open space into the
  level's solid looks the surface up in the leaf it leaves, and the
  matcher tries each reference on the crossed plane, keeping a surface
  only when the point is on its polygon, so a reference a cell doesn't
  border costs a lookup and gives no false hit. A copied leaf is in the
  cluster of the first level leaf it stands in (`sbsp +0x2c`, the sound
  and visibility cluster). The level's own blocks keep their indices;
  nothing is renumbered. So a merge grows the level by one tree and six
  nodes per level leaf. Copying the whole tree into every level leaf the
  box reaches is not done: it grows Blood Gulch's collision BSP past what
  the pinned build's BSP space holds.
- **Room.** What the merge adds is the pieces themselves: Boarding
  Action's 21 placements with collision take its collision BSP from
  311,492 bytes to 537,388, and its structure region past Beaver Creek's
  BSP space (its `sbsp` and `ltmp` are 655,344 bytes on the disc). A pinned map can't grow that space: every region loads
  at one base right under the metadata, and pinned metadata keeps its
  addresses. The fresh build doesn't need it to: it takes the converted
  BSP from the set, not from the pinned intermediate's bytes, and lays
  every tag out anew with a BSP space sized to its own region. So the
  intermediate it builds is built with `check_bsp_space` off
  (`Prepared::assemble`; [map-builder.md](../../../formats/map/map-builder.md),
  "Pinned maps"), and a `--pinned` Boarding Action is refused with
  "BSP space outgrew the pinned metadata base".
- **Havok.** The structure's MOPP code is built over every structure
  surface after the merge (`structure_mopp`), so the rocks' surfaces are
  keyed with the level's.
- **Limits.** A merge that would pass what the packed fields hold (32,768
  planes and 2D nodes, 32,767 surfaces, 65,535 references, edges and
  vertices, 255 references a leaf) is refused whole, the level left as it
  was, and listed with the unresolved placements; that object stays
  walk-through.

Proof:

| Test | Checks |
|---|---|
| `h1convert/src/scenery_collision_tests.rs` (invented data) | A moved box is hit on every face (2D-split face included) after turns about all three axes. A box merged into a floor-and-wall level is solid, its top hit from above, floor and wall still hit from inside its gate box but off it, rays away from it unchanged, the structure MOPP returning it. Two overlapping boxes; a box in solid ground adds nothing; a merge that doesn't fit changes nothing |
| `h1objects/tests/scenery_collision_disc.rs` | Blood Gulch on Coagulation: a point inside `boulder_doublewide` is solid that the level alone leaves open; a ray from above stops on the rock's top; the MOPP returns that surface; the ground is found as before; a 121 by 121 grid of vertical rays away from every placed object meets the level as before. Every multiplayer map merges every placement, validates (level surfaces may hold material `0xffff`, as retail does) and keys every surface in its MOPP; node growth and collision BSP bytes are printed. Boarding Action merged piece by piece grows by each piece's own blocks once, six gate planes a piece, six gate nodes per level leaf, and the references its copied leaves carry |

## Halo 2 sandbox rows (`content/core/sandboxes/halo2.sandbox.yaml`)

A Halo 1 placement takes its role's row in the Halo 2 sandbox file
([asset-store.md](../asset-store.md), "The sandbox table"):

| Halo 1 | Halo 2 | Why |
|---|---|---|
| Assault rifle | SMG; the battle rifle in precision variants | The user's rule, below |
| Pistol | Magnum | Same slot; the user's choice |
| Plasma pistol | Plasma pistol | |
| Plasma rifle | Plasma rifle | |
| Needler | Needler | |
| Sniper rifle | Sniper rifle | |
| Rocket launcher | Rocket launcher | |
| Fuel rod gun (plasma cannon) | Rocket launcher | Halo 2's multiplayer has no fuel rod |
| Shotgun | Shotgun | |
| Flamethrower | Shotgun | Close-range role; Halo 2 has none |
| Frag grenade, plasma grenade | Same | |
| Overshield, active camouflage | Halo 1's, converted | Native Halo 2 powerup types |
| Warthog, Ghost, Scorpion, Banshee | Same | ([Vehicles](#vehicles)) |
| Rocket warthog | Gauss warthog | The user's decision |
| Health pack | Halo 1's, converted | The engine has a native health pickup (type 5) |
| Ammo pickups | Dropped | Halo 2 has no ammo pickups |
| Double speed, full-spectrum vision | Dropped | Unused on Xbox maps |

**Precision variants (the user's rule).** A Halo 1 assault rifle spawn is
the SMG by default and the battle rifle when the game variant is a
precision one: its primary starting weapon is the battle rifle, carbine or
sniper rifle. The sandbox file holds it as a `when: precision` row.

`boot::precision` swaps the items at game start (before `0x18f000`, the
game's activation; no item has spawned then, since the netgame equipment
spawner `0x15aad0` runs only from the per-tick update): in a precision
variant every netgame item naming `from` names `to`, in any other `to`
goes back to `from`, in guest memory only. Its table is read from the
package manifests under `<data>/maps` (`precision = [{ from, to }]`); a
level built from the store does not fill it yet
([asset-store.md](../asset-store.md), slice 7, "Not in it").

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
[Bots](../../../live/bots/bots.md#multiplayer-round-start-built).

## Placements plan (**Built** as `h1convert::placements`)

`plan_map` turns a Halo 1 map's multiplayer parts into Halo 2 sandbox
records, and lists everything it leaves out:

| Halo 1 | Halo 2 |
|---|---|
| Player starting location | Starting location: position, facing, team. Halo 1's per-spawn game types are dropped (Halo 2 has no field for them; decided) |
| CTF flag (per team) | CTF flag spawn and CTF flag return at the same place (Halo 1 uses one point for both) |
| Oddball | Oddball spawn |
| Teleporter from / to | Teleporter source / destination, channel in the team field |
| Hill flag | Hill marker (hill number in the team field) |
| Race track, race and CTF vehicle points, Vegas bank | Dropped: Halo 2 has no race |
| Netgame equipment | Item spawn of the item collection's first item's Halo 2 role (table above), with its respawn time and its game types as Halo 2 slots ([Game-type slots](multiplayer-vehicles.md#vehicles)) |
| Vehicle placement | Vehicle spawn by its palette entry's role, in the game types its map places it ([Game-type slots](multiplayer-vehicles.md#vehicles)) |

`resolve` picks the base map's item collection (`itmc`) or vehicle
collection (`vehc`) for a role by the words in its name. **V:** on
beavercreek and carousel every spawn is placed and every item spawn is
either placed or one of the known gaps (health packs, ammo,
`the_halo_2_sandbox_plan_of_each_map`).

## Placements onto the base (**Built** as `h1convert::apply`)

`apply` writes a plan into a base map's scenario through `scenario-edit`
(without its egui panel): it removes the base level's object placements
(scenery, vehicles, equipment, weapons, machines, sound scenery, crates),
replaces every starting location, netgame flag and netgame equipment entry
with the plan's (each a copy of the base's first entry, so unset fields
keep retail values), and reports item roles the base has no collection
for. `scenario_edit::save::write_patched` then writes the map; blocks that
grow go to the end of the metadata. **Proof:** a synthetic test on the
editor's fixture reads every written field back, and
`the_plan_applies_to_a_retail_base` writes beavercreek's plan into the
Halo 2 disc's `beavercreek` (70 spawns, 88 flags, 28 items, 56 base
placements removed; the 3 camouflage spawns were reported by the base-only conversion, the base has
none) and reads the scenario back.

The names of Halo 2's netgame flag kind values (`H2Flag::raw`) are
unverified; the disc's values fit them (`h1convert/tests/h2_scenario.rs`:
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
See [objects.md](../objects/objects.md#light-fixture-placements-built).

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

## The converted structure BSP (**Built** as `h1convert::structure`)

Moved to [Halo 1 multiplayer: the converted structure BSP](multiplayer-structure.md#the-converted-structure-bsp-built-as-h1convertstructure).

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
  ([mopp.md](../../../formats/mopp/mopp.md), proven on all 78 retail BSPs).
- `+0x204/+0x208` (a second MOPP, breakable surfaces, Guess) is optional:
  E `jle` at `0x001c293a`. `+0x1ec..+0x200` is the world box (min, max)
  for the Havok broadphase, always read (E `0x001c2da8..0x001c2e0b`).

### Everything else: minimal content for one cluster

| Field | Minimal content | Evidence |
|---|---|---|
| `+0x0c` collision materials (0x14) | One per Halo 1 material: `+0x08` i16 a valid globals material index, `+0x0a` -1 | Indexed by surface material unchecked (E `0x1840d1`, `0x1844b4`); `+0x10` datum dereferenced (E `0x355e0`) |
| `+0x14` collision BSP | The converted BSP (one element) | Element 0 used without a count (E `0x11c331`) |
| `+0x1c`, `+0x20`, `+0x1c0` f32 | 0.0 (vehicle height clamps and a radius, off at 0) | E `0xf020c`, `0xf0254`, `0xf0288` |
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

## Converting a map (**Built**: `h1convert::convert`, `h2 h1 convert`)

Moved to [Halo 1 multiplayer: converting a map](multiplayer-convert.md#converting-a-map-built-h1convertconvert-h2-h1-convert).

## Halo 1 options (**Built**, tests only: `boot::h1_options`, `boot::h1_options_row`)

The "Sandbox" row and `game.sandbox`: [asset-store.md](../asset-store.md), "Settings".

## Vehicles

Moved to [Halo 1 multiplayer: vehicles and what is not placed](multiplayer-vehicles.md#vehicles).

## What isn't placed, and why

Moved to [Halo 1 multiplayer: vehicles and what is not placed](multiplayer-vehicles.md#what-isnt-placed-and-why).

## Open items

- **Root blocks the engine read doesn't settle.** Disc survey (`structure_bsp_root_blocks_on_the_disc`, all 12 multiplayer maps; element sizes are upper bounds from block spacing, not engine-backed): every map uses the root blocks at `+0x0c` (collision materials, 20), `+0x14` (collision BSP), `+0x2c` (8 bytes, one per collision leaf: V), `+0x4c` (8), `+0x54` (1), `+0x5c`, `+0x94` (36), `+0x9c` (clusters, `0xb0`), `+0xa4` (materials, 32), `+0xac` (2), `+0xd4` (100), `+0xdc` (72), `+0x138`/`+0x140` (instanced geometry, `0xc8`/`0x58`), `+0x148`, `+0x150`, `+0x1d0` (one element), `+0x1e0` (up to 160 KB: a Havok MOPP block), `+0x21c`, `+0x224`, `+0x234` (one element each); others only on some maps. The converter writes `+0x4c` and `+0x1d0` empty without an engine reading that allows it.
- **Precision variants.** A game run should show the battle rifle on Blood
  Gulch's assault rifle spawns in a BR-start variant and the SMG in Slayer.
- **Predicted resources on converted object models.** Prediction only prefetches: a model's geometry loads when drawn (`0x0012de70` -> `0x00223c70`) and a bitmap when sampled with no cache handle (`0x0012c9fb` -> `0x0012d5a0`); the lists (`obje +0xb4`, read at `0x000bbe00`..`0x000bbeb6` -> `0x0016e5e0`, type 2 a render model at `0x0016e950`) start those loads early. A converted object keeps its template's list; the cost is a possible first-frame hitch, not a missing model.

## Importing (**Built**: `h2 import halo1`)

Every Halo 1 multiplayer map on the disc goes into the tag store through
`h2 import halo1`, and through `h2 play` itself when the disc is there
([asset-store.md](../asset-store.md), "Import CLI"):

1. Put your Halo: Combat Evolved disc image next to the Halo 2 one as
   `halo1.iso` (`disc/halo1.iso` beside `disc/halo2.iso`).
2. `cargo h2 play disc/halo2.iso`. The first start imports the disc:
   assets once, then each level's entry under `<data>/tags/halo1/levels/`.
3. Each multiplayer level is one map in the list, named by its scenario
   (`bloodgulch`). `game.sandbox` picks the sandbox it is built for; the
   pregame screen changes it per game, from the map's next load.

`--no-halo1` and `H2_HALO1=0` skip the import before boot.

## On the stats site and in the viewers (**Built**: `cli::live_halo1`)

`h2 live assets extract` (and `h2 play --live-local`) draws every converted
map, multiplayer and campaign, like a Halo 2 map: geometry, sky, the five
views and a preview, keyed by the name the game reports (`h1_<map>`, or
the campaign level's), so live games and recordings on them plot on their
map ([live-art.md](../../../live/live-server/art/live-art-viewer-packs.md#halo-1-maps)). The manifest marks
them `"game": "halo1"`; the site labels them Halo 1, names them from the
manifest, and does not call a converted map "modded" or its geometry
changed.

## The setting and the map list (**Built**)

- **Row:** `game.sandbox` (`native` / `halo1` / `halo2`), one
  `settings::Def` in `game_core::setting_defs`, on the "Sandbox" page the
  Game Setup dialog opens ([asset-store.md](../asset-store.md), "Settings").
- **Packaging:** `game_core::new_maps` registers one content offer per
  multiplayer level of the store with a `patch.lvl` record for 1.0, and
  its path with the vfs level backend (`sandbox::level_paths`).
- **Where the choice happens:** the setting selects the sandbox at boot;
  the pregame screen can change it, and the level backend builds for it on
  the map's next open.
- **Names:** a level's map is its scenario's basename (`bloodgulch`), listed
  under that name. A name a disc map has (Halo 1's
  `beavercreek`, Halo 2's Beaver Creek) stays the disc's: that level is
  left out of the list.
- **In the map select:** a store level's offer is listed under **Halo: CE**
  ([map-select.md](../../../extensions/game/map-select.md)).
- **Identity:** one list ID per level, from its stem; the image's
  `LevelId` differs per sandbox.

## Halo 1 sandbox (**Built**: `convert::halo1`, `h1objects::sandbox`)

Moved to [Halo 1 multiplayer: sandbox and converted structure](multiplayer-sandbox.md#halo-1-sandbox-built-converthalo1-h1objectssandbox).

## What only a game run can prove

- that the engine loads a converted `sbsp`/`ltmp` and the player stands on
  the converted collision;
- that spawn points, flags and weapons land where the Halo 1 map had them;
- that the map is listed and starts from the multiplayer lobby.

## What's left

| Item | State | Where |
|---|---|---|
| Per-map collision maxima | Not measured over the disc | `collision::check_bounds` |
| Netgame flag kind names (`H2Flag::raw`) | Fit the disc, not confirmed from engine code | `h1convert/tests/h2_scenario.rs` |
| Root blocks `+0x4c`, `+0x1d0` | Written empty; no engine reader found | `structure.rs` |
| Precision variants | BR on assault-rifle spawns in BR-start variants, SMG in Slayer: needs a game run | `boot::precision` |
| Game-run proof | Converted `sbsp`/`ltmp` loads, spawns land, map listed and starts from the lobby | game run |
| Live Blood Gulch gaps | Scorpion/Ghost view-angle draw, Ghost boarding, island solve, detached weapons | [multiplayer-vehicles.md](multiplayer-vehicles.md) |
