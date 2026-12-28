# Pieces and modules of a level

Status: Built.
Code: `crates/tools/building-kit/src/pieces.rs` (`Library::read`), `crates/tools/building-kit/src/cut.rs`, `crates/tools/building-kit/src/profile.rs`, `crates/tools/building-kit/src/role.rs`, `crates/tools/building-kit/src/group.rs`, `crates/tools/building-kit/src/modules.rs`, `crates/tools/building-kit/src/fit.rs` (`fit`, `fits`), `crates/tools/building-kit/src/edge.rs`, `crates/tools/building-kit/src/style.rs`, `crates/tools/building-kit/src/plan.rs` (`Plan`), `crates/tools/building-kit/src/keep.rs` (`Kept`: one level's modules as a file), `crates/tools/building-kit/src/report.rs`, `crates/tools/building-kit/src/picture.rs`, `crates/tools/level-read/src/building.rs` (`level`), `crates/apps/h2-tools/src/building_cmd.rs`, `crates/apps/h2-tools/src/building_sheet.rs`. Tests: `building_kit::pieces::tests`, `building_kit::modules::tests`, `building_kit::fit::tests`, `building_kit::edge::tests`, `building_kit::plan::tests`, `building_kit::report::tests`, and each module's own.
Switch: none.

`building-kit` cuts a level into single things, such as a stretch of wall
with its trim and its back, and finds which of them close an open edge.
[Structures](../../apps/studio/structure-pack.md) closes the holes of a cut
with them. [Whole buildings](../building-chunks/building-chunks.md) are made
another way, of whole structures.

## How it works

```
disc map ─► the caller decodes it ─► Structure: triangles, materials, rooms, door openings
                                       │  Library::read(style, structures, settings)
   cut ─► fragments ─► rim ─► open edges ─► role ─► Piece (a surface)
                                       │
   flat patches ─► joined into one thing ─► cut at bays ─► Module, with its Joins
                                       │
   a join where it stands (Target) ─► fits ─► ranked: module, place, grade
                                          └─► refused: counts, and the nearest reason
```

### Cutting

Triangles are joined over shared edges, corners welded by exact position.

| Step | What | Setting (default) |
|---|---|---|
| Creases | A fold into a valley of more than about 35 degrees cuts. A ridge never does, so a pillar or a wall with its doorway's jambs stays one | `crease_cos` (0.82) |
| Materials | A change of material cuts | |
| Rooms | An edge between two clusters cuts | |
| Objects | An instanced geometry definition is the artists' own piece and stays whole | |
| Three faces on an edge | Only a smooth pair joins | |
| Flights | Three or more steps, each 0.04 to 0.45 up from the last, join | `step_rise`, `steps` (3) |
| Niches | An upright patch with 70% of its rim on one wall joins that wall | `enclosed` (0.7) |
| Small patches | Under 0.35 square units, or 0.6 long, joins the neighbour in its room it shares the most edge with, stone to stone before stone to rock | `min_area`, `min_span` |

Left out and counted in `Skipped`: glass, water and sky, plants, cracks and
`invalid`, faces with no area, small patches with no neighbour, terrain (rock longer than 16 units,
or that meets no stonework) and pieces of another builder's materials.

### Materials

A shader's name says what it is, by the words in it and the folders it is
in: stone, metal, rock and ground, light, dressing (plants, cracks and
`invalid`) or clear. Dirty metal is metal. A name with no word for any, or
with words for both rock and stonework, is a guess, and the report lists
the guesses.

### Pieces

A piece's space has +z up and its origin under the middle of its bounds.
Most of its upright faces are square to the axes, so quarter turns line
pieces up. `Piece::placed` is where it stood.

`PieceId` is the level's name and a hash of the corners as the disc has
them. It does not change with the order of the faces or with the rest of
the level.

### Roles

The first that holds:

| Role | Measured as |
|---|---|
| Ground join | over half natural material (by the shader's name) |
| Stairs | over half in a flight, or sloping 15 to 45 degrees up |
| Doorway | an open edge goes round a door opening |
| Broken | a quarter of its rim zigzags, or the material says so |
| Trim | under 0.75 units in two directions |
| Bridge | seen from above and below, 4 units or longer, three times its width |
| Roof | over half faces down |
| Floor | over half faces up |
| Buttress | shows three sides, 2 units or taller, half as tall again as it is wide |
| Wall | the rest |

### Measuring edges

The rim is walked with the piece on the left and split where it turns a
corner, judged over a unit of rim on both sides. A broken or stepped run
keeps its shape and stays one edge. The way round a doorway (jamb, head,
jamb) is one edge too, and only ever meets another doorway.

An `OpenEdge` holds its points, texture coordinates, length, height,
facing, normal and material, and `beyond`: what stood across it in the
level, and where.

### Modules

A surface is split into flat patches. A wide one is something itself; one
under 0.45 wide, or under 2 square units, is trim. They join in this order:

| Step | What joins |
|---|---|
| Objects | an instanced object is one module, however often it is placed (`Module::times`) |
| Piers | upright patches that show three or four sides, up to 6 wide: a pier, a buttress or a block stays whole |
| Smooth runs | wide patches that go on without a fold, round a curve too |
| Backs | a wall and the nearest face looking the other way within 2 units; a floor and its underside within 1.5 |
| Trim and ends | a narrow patch joins what it shares the most edge with; a wall takes its cap and an end shorter than 2, a flight its sides |
| Strips | whatever is still a strip joins what it touches most, or is left out and counted |

A straight wall is then cut beside its doorways, and where a bay repeats:
the longest run of like stretches with some relief to them (pilasters,
niches). It is only cut along edges the level has, right through from front
to back, so no triangle is split. Two walls that meet at a corner, a wall
and its floor, and two styles are never one module.

`Module::surfaces` keeps the pieces inside it. `Module::solid` says
whether it has a body, and why not:

| `Solid` | Meaning |
|---|---|
| `Closed` | closes on itself |
| `Thick` | shows a front and a back, or three sides |
| `BackElsewhere` | one side; its back is in another module |
| `BackTooFar` | one side; the nearest face behind is over 2 units away |
| `Shell` | one side; the level has nothing behind it, as in a room cut into rock |

A `Join` is every edge between a module and one other, so a wall's end is
its whole section: front, back and trim. A join with ground, with something
left out or with nothing is one for each run of edges that hangs together.

A module's role is measured as a piece's is. Trim, broken and ground join
are not roles of a module, and a small thing that is mostly light is a
lamp.

A glowing strip on a module is built in the unlit material it touches
most (`Module::unlit`, `Module::material`), and a person can turn it back
on for one placed module. A small lamp stays lit. When more glows than a
trim (a strip over 0.45 wide, a lamp over 2 square units, or a lamp that is
the whole module) `Module::light` is `Panel` and `fit` refuses it.

`Library::kinds` groups the modules that are the same shape in the same
materials, turned or mirrored. A good cut finds the artists' own repeats.

### Fitting

Two joins close when the edges of one run back along the edges of the
other. A module is tried at the angles the style's own levels use
(`Library::turns`): square, and every other angle that three or more
neighbours stand at, up to 12. Each is tried at the four quarter turns and
mirrored, and a mirror is refused for a module with writing or symbols
(`Module::mirrors`).

| Grade | Mean distance | Largest | What it takes |
|---|---|---|---|
| Exact | 0.005 | 0.01 | nothing |
| Close | 0.03 | 0.08 | the corners drawn together |
| Needs trim | 0.1 | 0.25 | a trim piece over the joint |
| Refused | more | more | |

Distances are in world units, about 3 m each. A shorter join may close
part of a longer one, from either end; `Fit::covers` is how much of it.
`Fits::choices` gives the best place of each kind, which is what a person
chooses from.

The score, lowest first, adds up:

| Part | Weight | 0 | 1 |
|---|---|---|---|
| Shape | 1 | the same line | the last limit |
| Texture | 0.6 | runs on, or as the level had it | another material |
| Lie | 0.5 | as the level's own neighbour lay | the other way up |
| Left open | 0.3 | closes all of it | closes none |
| Mirrored | 0.05 | no | yes |
| Untried | 0.02 | the level's own neighbour in its place | anything else |

Equal scores go by name, join and place, so the order is always the same.

### Single edges

`building_kit::edge` answers a smaller question: which piece closes one
open edge. [Structures](../../apps/studio/structure-pack.md) uses it for the holes a cut
leaves, where the cut went through a surface and no whole join is left. It
has the same grades, tries quarter turns only, and refuses a piece with a
glowing strip.

### The plan

`building.yaml` is what a person draws (`Plan::parse`, `Plan::to_yaml`):

```yaml
version: 1
style: delta-stone
seed: 4117
floors:
  - name: Ground floor
    height: 4            # to the next floor
    rooms:
      - name: Entrance
        outline: [[0, 0], [6, 0], [6, 5], [0, 5]]
      - name: Great hall
        outline: [[6, 0], [18, 0], [18, 10], [6, 10]]
        roof: gap        # closed, open or gap
doorways:
  - {floor: 0, between: [Entrance, Great hall], at: [6, 2.5], width: 2, height: 2.5}
  - {floor: 0, between: [Entrance, outside], at: [3, 0], width: 2, height: 2.5}
```

| Key | Means |
|---|---|
| `grid` (0.5) | corners lie on multiples of it |
| `at` (0, 0, 0) | where the plan's own 0, 0 stands in the level |
| `slab` (0.5) | from a ceiling to the floor over it |
| `outside` (true) | the building is seen from outside; off for rooms cut into rock |
| `roof` | `gap` leaves the middle 40% of the width and depth open for light |
| `stairs` | `floor`, `from`, `to`, the middle of the foot `at`, and the way `toward` they climb |

A plan that cannot be built is refused in a sentence: "Entrance and Great
hall overlap."

`Plan::move_wall` moves a wall of a room with what is on the same line: the
walls of the rooms behind it and the doorways in it.

### The disc report

`h2 building report --out DIR` cuts every level of the disc, many at once,
and writes four files a style. `--style delta-stone`, or a level's name,
does one.

| File | Holds |
|---|---|
| `<style>.txt`, `<style>.json` | the numbers below |
| `<style>.png` | 24 modules, no two alike, spread over the roles and sizes |
| `<style>-repeats.png` | the 24 most repeated modules |

| Number | Read it as |
|---|---|
| Modules by role, with sizes and the size half the area is in | walls cut too small show here first |
| Unlit strip; refused, glows | how many walls lose a strip, and how many modules are lost to a panel |
| Modules with a body, by count and by area, and why the others have none | how much can stand free |
| Repeats: different modules, how many come more than once, the most repeated | whether the cut found the artists' own repeats |
| What was put together: backs, piers, cuts at doorways and bays, strips | which rule did the work |
| Joins with another module, ground, something left out, nothing | what fitting has to go by |
| Angles between neighbours past quarter turns | what `fits` tries |
| The level's own neighbour: first, second to fifth, worse, refused and why | whether `fits` finds what the artists did, over 100 joins spread through the level (`--edges`) |
| Joins something else fits too, and how many different modules | how much choice a builder has |
| T-junctions, among how many edges with one face | how much a cut that split long edges would join |
| Materials whose stone, metal or rock was a guess | names with no word for any, or words for both |

On a sheet each module is drawn twice from the same side: alone, with
lines a unit apart and its joins coloured, and in orange where it stood.
The folder must be outside the Git checkout, since the sheets are the
disc's geometry.

A level with no named style is a style of its own name with all of its
materials (`Style::of_level`).

## Interfaces

| Call | Gives |
|---|---|
| `Library::read(style, structures, settings)` | the style's pieces and modules, or an error for a level of another style |
| `Library::read_pieces(style, structures, settings)` | the same pieces with no modules, for closing edges with |
| `Target::of(module, join, at)` | a join of a standing module |
| `fit(target, module, style, turns, ask)` | every way that module closes it, or a `Refusal` |
| `fits(target, library, ask)` | the library ranked, the refusals counted, the nearest reason |
| `Plan::parse(yaml)`, `to_yaml`, `check` | the plan, its text, or what is wrong with it in a sentence |
| `Plan::move_wall(floor, room, wall, by)` | the plan with a wall moved, or why it cannot be |
| `Report::new(library, tries)` | the disc report's numbers; `try_joins` gives the `Tries` |

The caller turns a disc map into a `Structure`, as `level_read::building::level` does.
`Structure::openings` takes only door-size upright portals
(`pathfind::interior::socket`), and `Structure::times` is how often each
object is placed.

`Refusal` prints as a sentence for the window: "Its edge is 2.00 units too
long."

## Rules and limits

- The crate builds for wasm32: no file access, threads or native libraries.
  Nothing it decides uses trigonometry, so the Mac and the browser agree.
- A change that cuts or fits the same recipe differently raises
  `starter_map::VERSION` ([why](../../apps/studio/building-tool.md#shared-maps)).
- A module stands upright. Only its turn about +z changes.
- Whether a module runs into others already standing is not checked by a
  fit.
- A plan is upright: every wall is square to the floor, and rooms on one
  storey share one floor height.
- A wall is not cut where that would split a triangle, so a bay whose
  faces run on into the next stays with it.
- T-junctions cut patches apart in `03a_oldmombasa` and
  `03b_newmombasa` only. Edges are compared at their place in the level,
  within 0.005 units, across rooms.

## Not verified

- The settings, the limits in `group.rs`, the roles' limits and the words
  that tell materials apart are set by reasoning. The disc report is there
  to judge them by.

## Related

[The Building tool](../../apps/studio/building-tool.md),
[structures](../../apps/studio/structure-pack.md),
[retail interiors](../../apps/studio-director/retail-interiors.md) (the same
levels cut into rooms).
