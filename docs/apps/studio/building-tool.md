# Buildings from the game's own pieces

Status: Partly built. Pieces, modules, fitting, the disc report, chunks and making buildings of them are built. Filling a plan's rooms is a library call no command runs, and Studio's page is not built.
Code: `crates/tools/building-kit/src/pieces.rs` (`Library::read`), `crates/tools/building-kit/src/cut.rs`, `crates/tools/building-kit/src/profile.rs`, `crates/tools/building-kit/src/role.rs`, `crates/tools/building-kit/src/group.rs`, `crates/tools/building-kit/src/modules.rs`, `crates/tools/building-kit/src/fit.rs` (`fit`, `fits`), `crates/tools/building-kit/src/edge.rs`, `crates/tools/building-kit/src/style.rs`, `crates/tools/building-kit/src/plan.rs` (`Plan`), `crates/tools/building-kit/src/need.rs`, `crates/tools/building-kit/src/form.rs`, `crates/tools/building-kit/src/make.rs` (`generate`, `vary`), `crates/tools/building-kit/src/check.rs` (`check`), `crates/tools/building-kit/src/walk.rs`, `crates/tools/building-kit/src/crowd.rs`, `crates/tools/building-kit/src/open.rs` (`gaps`, `choices`), `crates/tools/building-kit/src/report.rs`, `crates/tools/building-chunks/src/source.rs` (`Source`), `crates/tools/building-chunks/src/section.rs` (`Section`), `crates/tools/building-chunks/src/chunk.rs` (`chunks`), `crates/tools/building-chunks/src/step.rs` (`apply`, `unmet`), `crates/tools/building-chunks/src/judge.rs` (`judge`), `crates/tools/building-chunks/src/grow.rs` (`Styled`), `crates/tools/building-chunks/src/form.rs` (`Form`), `crates/apps/h2-tools/src/building_cmd.rs`, `crates/apps/h2-tools/src/building_make.rs`, `crates/tools/level-read/src/building.rs` (`level`), `crates/apps/h2-tools/src/building_sheet.rs`. Tests: `building_kit::pieces::tests`, `building_kit::modules::tests`, `building_kit::fit::tests`, `building_kit::edge::tests`, `building_kit::plan::tests`, `building_kit::make::tests`, `building_kit::check::tests`, `building_kit::walk::tests`, `building_kit::crowd::tests`, `building_kit::open::tests`, `building_kit::report::tests`, `building_chunks::grow::tests`, `building_chunks::step::tests`, and each module's own.
Switch: none.

There are two ways to build. Chunks start from a whole structure of the game
and repeat, drop, mirror or swap its bays, storeys, ends and tops
("Chunks"). Modules are single things, such as a stretch of wall with its
trim and its back, and close what is open in a room or at a joint
("Modules"). Four rules hold for both:

- Only the game's own faces. No box, slab or cap is ever made up; a join
  nothing fits stays marked as a gap.
- One style a building, from one level or levels built by the same hands.
- Light comes through openings, roof gaps and real lamps. A glowing strip
  is built unlit.
- The geometry is read from the owner's disc each time. Nothing of it is
  stored or committed, and the tests use invented meshes.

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
                                       │
   building.yaml ─► needs (sheets of cells) ─► generate ─► Building: placed, gaps, seams
```

### Chunks

`building-chunks` makes a building out of whole ones. A real structure is
cut right across, and is only ever put together where two cuts are the same,
so a closed building stays closed at every step.

```
disc map ─► structure-pack: find, cut out, close ─► Source: square to the axes, ground at 0
                                                      │ cut across x, y and up (Section)
              ┌───────────────────────┬───────────────┴────────┐
   the same cut further on     its own mirror image    another structure's same cut
     a bay or storey (Chunk)          │                        │
              ▼                       ▼                        ▼
     Repeat, or Drop                Mirror                    Join
              └───────────────────────┴────────────┬───────────┘
                                 1 to 4 steps ─► judged ─► kept, or thrown away
```

A `Section` is the line each face makes in the cut, with its normal,
material and texture place. Two are the same when no more than 0.05 units of
either has nothing of the other along it (`Section::meets`). What is under
the ground does not count.

| Chunk | Between two cuts that are the same | Size in units |
|---|---|---|
| Bay | along x or y, the cut changing in between | 0.5 to 14 |
| Storey | upright, the cut changing in between | 1 to 5 |
| Plain stretch | the cut stays the same all the way | up to 4 |

| Step | Does |
|---|---|
| `Repeat` | a chunk comes once or twice more, and what was beyond moves on |
| `Drop` | a bay or storey is left out |
| `Mirror` | one end is the other's mirror image, where nearly nothing leans into the cut |
| `Join` | an end, a wing or a top is another structure's of the style, turned by quarters or mirrored |

A chunk keeps its thickness, trim, base and top, since the cut goes through
all of it. A placed object under 2 units along the cut is not cut, and goes
to the side its middle is on.

`step::unmet` measures each seam on the faces themselves, whatever the
sections said. A try is thrown away when:

- a seam has over 0.05 units open, or an edge is open above the ground
- some of its foot is over 0.3 units above the ground
- more of what shows is the back of a face than on any closed structure of
  the style: a wall with no body
- it has over 32,767 triangles, is under 3 units wide, or is over 1.6 times
  the style's largest
- it is within 3% in area and 0.4 units in every side of a structure the
  game has

`judge` measures the game's structures and the made ones the same way, seen
from eight ways round. The best are those inside the style's own range
(`Band`), with the fewest jumps in texture.

| Number | Is |
|---|---|
| Depth | the share of upright outside with something 0.08 to 4 units before or behind it within a unit |
| Corners | corners of the skyline in 10 m |
| Ways | how many directions its outside faces |
| Leaning | the share of its walls that lean |
| Doors, evenly | openings at eye height on its four sides, and how evenly they are spaced |
| Backs | the share of what shows that is the back of a face |
| Open, hanging | the length of its holes, and of its foot over the ground |

### Making from the disc

`h2 building make --style KEY --out DIR` finds and closes the style's
structures as `h2 structures` does, tries 1,500 buildings (`--tries`) and
keeps 12 (`--count`).

| File | Holds |
|---|---|
| `<style>-made.txt` | each structure with its numbers, bays and storeys; why tries came to nothing; each building under the numbers of the structure it began as |
| `<style>-game.png` | the game's own structures on level ground |
| `<style>-made.png` | the buildings, drawn the same way |
| `each/<style>-<seed>.png` | one building, large |
| `each/<style>-<seed>.yaml` | its `Form`: the structures' recipes and the steps, with no geometry |

Each is drawn from its front as someone stands before it, in its materials'
average colours, and from higher up with lines a unit apart. Yellow is a
seam and red is an open edge. The folder must be outside the Git checkout.

`--plan FILE` takes a drawn `building.yaml` and prefers buildings near its
size, height and number of ways out. It does not follow the plan's rooms.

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
open edge. [Structures](structure-pack.md) uses it for the holes a cut
leaves, where the cut went through a surface and no whole join is left. It
has the same grades, tries quarter turns only, and refuses a piece with a
glowing strip.

### The plan

`building.yaml` is what a person draws and what the maker fills
(`Plan::parse`, `Plan::to_yaml`):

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
weathering: {weathered: 0.65, collapsed: 0.2}
```

| Key | Means |
|---|---|
| `grid` (0.5) | corners lie on multiples of it |
| `at` (0, 0, 0) | where the plan's own 0, 0 stands in the level |
| `slab` (0.5) | from a ceiling to the floor over it |
| `outside` (true) | the building is seen from outside; off for rooms cut into rock |
| `roof` | `gap` leaves the middle 40% of the width and depth open for light |
| `stairs` | `floor`, `from`, `to`, the middle of the foot `at`, and the way `toward` they climb |
| `weathering` | which pieces are liked, 0 to 1: mossy and dirty ones, and ones with broken edges. Nothing is broken or dirtied |
| `pieces` | what stands there: `module` by name, `at`, what it `closes`, `locked`, `lit` |

A plan that cannot be built is refused in a sentence: "Entrance and Great
hall overlap." A locked piece stays when the building is made again, and
`lit` turns a piece's glowing strips back on.

### Filling

`generate` turns the plan into flat sheets of cells a quarter of a unit
wide: each wall from the room it belongs to and, where no room is behind
it, from outside; each floor; each ceiling; each top. A face closes the
cells it covers when it looks out of the sheet from nearby, whatever it was
put there for. So a wall's back closes the next room's wall, and a slab's
underside the ceiling below.

| Order | What | How |
|---|---|---|
| 1 | Locked pieces | as they stand |
| 2 | Doorways | the doorway module nearest the size asked for, never smaller |
| 3 | Stairs | up to 3 flights in a row that climb the storey within 0.25; no floor is needed under them, and nothing is laid within 1 unit over the treads |
| 4 | Walls, inside before outside, largest first | the cheapest row of modules for the largest open block |
| 5 | Floors, then ceilings | the module that closes the most of the largest open block, a corner in its corner |
| 6 | Piers | stood over what is still open in a wall |

A row goes on with the modules `fit` finds for the last one's own joins,
or with a wall set beside it that has nothing in common with it. The second
costs more, and is reported as a `Seam`, as is a joint that needs trim. A
large piece costs less than two small ones, and the same piece twice running
costs extra.

No piece is stood in front of a doorway in another wall. One that runs into
what stands out of another wall is a last choice: it costs three units, and
a unit of wall left open costs four. A pier over an opening is not stood
there at all.

When the rooms are full each is walked, as the checks do. A piece that cuts
one up is barred from its place, and the building is begun again without it,
up to six times. Locked pieces and stairs are never barred.

What no module closes is a `Gap`: where, how large, and why ("This is 2.0
by 3.0, and the narrowest wall of Delta stone is 2.5."). Nothing is
stretched, cut or made up to close it.

The seed decides between modules that do about as well. The same plan, seed
and library give the same building, and `vary` gives others, each with the
seed that makes it.

Modules are too small to give a building its architecture: walls filled this
way are plain boxes. So no command fills a plan, and whole buildings come
from chunks.

### Open edges

`gaps` gives what is open in a building as it stands, so a piece taken away
by hand leaves one. `choices` gives the pieces for one of them: those `fits`
finds for the joins that run along the gap, up to six, and those that only
stand in it, at either end and in the middle. Each is held against the gap's
cells, and one that closes less than a tenth of it, or lies more over what
stands than in the gap, is left out.

The best comes first: the share of the gap it closes, how it lies to what
stands beside it, and whether it runs into the next wall. A piece that joins
nothing there needs trim. The nearest piece that does not join says why
("Its edge is 2.00 units too long.").

`Plan::move_wall` moves a wall of a room with what is on the same line: the
walls of the rooms behind it and the doorways in it.

### Checks

`check` judges the pieces that stand, however they came to, so a building a
person moved a piece of is checked the same way. A `Finding` has a place, a
kind (`Trouble`) and a sentence.

| Finding | When |
|---|---|
| Gap | nothing closes a place of two cells or more |
| Doorway | no piece with a way through stands there, or the way measured through everything standing within 1 unit of the wall is less than a person needs, or than the plan asks for |
| Stairs | none start where the plan has them, they end over 0.3 from the storey or outside its room, or something is less than a person's height over a step |
| Blocked | something stands between a way in and the most of its room, or cuts a room into parts of which none is half of it; the piece that would open it is named |
| Crowded | what two pieces stand out of two walls of a room share more than 0.5 units both ways |
| Unreachable | no clear doorway or stairs lead to a room from outside, or from the first room when no doorway leads out |
| Other style | a piece is not in the style's library |
| Faces | the building has more triangles than `Limits::faces` |

`Limits` holds the sizes: a person 0.6 wide and 0.95 high, as a site's
doors ([director.md](director.md)), who gets onto what is 0.6 high, and
32,767 faces, the most a level's collision numbers
(`Limits::STRUCTURE`, `crates/tools/collision-build`). A caller with a base
map open gives the player's own size instead ([Block-out](blockout.md),
"Gauges").

A room is walked on cells an eighth of a unit wide. A cell is taken when
anything from 0.6 up to a person's height is within half a person's width of
its middle, and none is over a stairwell. The parts that hang together are
the places a person gets to (`walk.rs`).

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
| `Target::of(module, join, at)` | a join of a standing module |
| `fit(target, module, style, turns, ask)` | every way that module closes it, or a `Refusal` |
| `fits(target, library, ask)` | the library ranked, the refusals counted, the nearest reason |
| `Plan::parse(yaml)`, `to_yaml`, `check` | the plan, its text, or what is wrong with it in a sentence |
| `generate(plan, library)` | a `Building`: `placed`, `gaps` and `seams` |
| `vary(plan, library, count)` | up to `count` other buildings, no two alike, each with its seed |
| `check(plan, library, limits)` | every `Finding`, sorted by kind |
| `gaps(plan, library)`, `choices(plan, library, gap, ask)` | what is open as the pieces stand, and what closes one of them, ranked |
| `counts(plan, library)` | its pieces and their faces |
| `Plan::move_wall(floor, room, wall, by)` | the plan with a wall moved, or why it cannot be |
| `Source::new(level, proposal, words, palette)` | a structure ready to build from |
| `Styled::new(sources, materials)` | a style's structures cut and measured; `studied` takes that work done side by side |
| `Styled::attempt(seed, wish)` | the `Made` building of a seed, or the `Miss` |
| `Styled::best(made, count)` | the best, no two alike, spread over what they began as |
| `Form::parse(yaml)`, `to_yaml`, `build(sources)` | a building's file, and the building from it |
| `Report::new(library, tries)` | the disc report's numbers; `try_joins` gives the `Tries` |

The caller turns a disc map into a `Structure`, as `level_read::building::level` does.
`Structure::openings` takes only door-size upright portals
(`pathfind::interior::socket`), and `Structure::times` is how often each
object is placed.

`Refusal` prints as a sentence for the window: "Its edge is 2.00 units too
long."

## Rules and limits

- Both crates build for wasm32: no file access, threads or native
  libraries. Nothing they decide uses trigonometry, so the Mac and the
  browser agree.
- A module stands upright. Only its turn about +z changes.
- Whether a module runs into others already standing is not checked by a
  fit.
- A room is walked level: what a person climbs onto to get further is not
  followed, and what hangs over the way is seen only up to a person's height
  from the floor.
- A niche that reaches back into the next room is not seen as running into
  what stands there.
- A row is chosen from one module of each kind, the one that met the most
  others in the level.
- Buildings are upright: every wall is square to the floor, and rooms on one
  storey share one floor height.
- A wall is not cut where that would split a triangle, so a bay whose
  faces run on into the next stays with it.
- Two styles have a name. Delta stone is `05a_deltaapproach` and
  `05b_deltatowers`, the two levels built from the Delta temple's materials;
  `08a_deltacliffs` and `08b_deltacontrol` use a handful of them. Forerunner
  halls is `lockout`, `ascension` and `beavercreek`.
- A cut goes across the whole building. A wing cannot change alone where the
  rest differs at the same place.
- Whether a person can walk through a made building, and climb its stairs,
  is not checked.
- Writing on a mirrored end reads backwards.
- T-junctions cut patches apart in `03a_oldmombasa` and
  `03b_newmombasa` only. Edges are compared at their place in the level,
  within 0.005 units, across rooms.

## Not verified

- The settings, the limits in `group.rs`, the roles' limits and the words
  that tell materials apart are set by reasoning. The disc report is there
  to judge them by.
- The limits at the top of `section.rs`, `chunk.rs`, `judge.rs` and
  `grow.rs` are set by reasoning. `<style>-made.txt` is there to judge them
  by.
- The costs and limits at the top of `make.rs` and `check.rs` are set by
  reasoning too, and tested on invented meshes only.

## Related

[Structures](structure-pack.md) (how a structure is found and cut out),
[Block-out](blockout.md), [BSP surgery](bsp-surgery.md),
[BSP editing](bsp-editing.md),
[retail interiors](../studio-director/retail-interiors.md) (the same levels
cut into rooms), [space generator](../studio-director/space-generator.md).
