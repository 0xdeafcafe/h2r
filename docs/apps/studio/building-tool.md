# Buildings from the game's own pieces

Status: Built.
Code: `crates/tools/building-kit/src/pieces.rs` (`Library::read`), `crates/tools/building-kit/src/cut.rs`, `crates/tools/building-kit/src/profile.rs`, `crates/tools/building-kit/src/role.rs`, `crates/tools/building-kit/src/group.rs`, `crates/tools/building-kit/src/modules.rs`, `crates/tools/building-kit/src/fit.rs` (`fit`, `fits`), `crates/tools/building-kit/src/edge.rs`, `crates/tools/building-kit/src/style.rs`, `crates/tools/building-kit/src/plan.rs` (`Plan`), `crates/tools/building-kit/src/report.rs`, `crates/tools/building-chunks/src/source.rs` (`Source`), `crates/tools/building-chunks/src/section.rs` (`Section`), `crates/tools/building-chunks/src/wing.rs` (`Cuts`, `Place`), `crates/tools/building-chunks/src/chunk.rs` (`chunks`), `crates/tools/building-chunks/src/stairs.rs` (`stairs`), `crates/tools/building-chunks/src/step.rs` (`apply`, `unmet`), `crates/tools/building-chunks/src/judge.rs` (`judge`), `crates/tools/building-chunks/src/grow.rs` (`Styled`), `crates/tools/building-chunks/src/form.rs` (`Form`), `crates/tools/building-chunks/src/body.rs` (`bodies`), `crates/tools/building-chunks/src/glow.rs` (`unlit`), `crates/tools/building-chunks/src/stock.rs` (`Stock`), `crates/tools/building-chunks/src/hold.rs` (`Held`, `Handle`), `crates/tools/building-chunks/src/card.rs` (`Card`), `crates/tools/building-kit/src/picture.rs`, `crates/tools/building-chunks/src/outline.rs` (`outline`), `crates/tools/building-chunks/src/stand.rs` (`footing`, `Frame`), `crates/tools/level-read/src/chunks.rs` (`Ready`, `styles`), `crates/apps/studio/src/app/building.rs`, `crates/apps/studio/src/app/building/stand.rs`, `crates/apps/studio/src/api/building.rs`, `crates/apps/studio/src/ui/screens/world/building/` (`Building`), `crates/apps/studio/src/viewport/building_tool.rs` (`BuildingInput`), `crates/apps/h2-tools/src/building_cmd.rs`, `crates/apps/h2-tools/src/building_make.rs`, `crates/tools/level-read/src/building.rs` (`level`), `crates/apps/h2-tools/src/building_sheet.rs`. Tests: `building_kit::pieces::tests`, `building_kit::modules::tests`, `building_kit::fit::tests`, `building_kit::edge::tests`, `building_kit::plan::tests`, `building_kit::report::tests`, `building_chunks::grow::tests`, `building_chunks::step::tests`, `building_chunks::wing::tests`, `building_chunks::stairs::tests`, `building_chunks::hold::tests`, `level_read::chunks::tests`, `crates/apps/studio/src/app/building/tests.rs`, `crates/apps/studio/src/api/tests/building_tests.rs`, `crates/apps/studio/src/ui/screens/world/building/tests.rs`, and each module's own.
Switch: none.

Buildings are made of chunks: a whole structure of the game, its bays,
storeys, wings, ends and tops repeated, left out, mirrored or swapped
("Chunks"). A level is cut into modules as well: single things, such as a
stretch of wall with its trim and its back ("Modules"). Four rules hold for
both:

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

The ground is at the height 90% of a structure's foot lies under, so that
foundations stay in it. Where more than half of the structure's area would
go under with them, its foot climbs a cliff: it is set down on its lowest
point, and the foot above that counts as open.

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
| `Join` | an end, a wing or a top is another structure's, turned by quarters or mirrored. Up to 20% of the cut may change material between structures of one level, and 1% between levels |
| `Attach` | another structure of the same level stands against this one where both are open at a joint |

A chunk keeps its thickness, trim, base and top, since the cut goes through
all of it. A placed object under 2 units along the cut is not cut, and goes
to the side its middle is on.

#### One wing

A cut can go through one wing or one tower and leave the rest alone. The
building is seen from above in squares of 0.25 units, each with how high it
reaches (`Plots`). What hangs together beyond a cut is one wing, so there
are two or more wherever the outline narrows.

```
  above, cut across y            above, cut level
  ┌──┐                           ┌──────────────┐
  │ A│   ┌──┐                    │ ┌─┐      ┌─┐ │
 ─┼──┼───┼──┼─ cut               │ │A│      │B│ │  A and B reach higher
  │  └───┘ B│                    │ └─┘      └─┘ │  than the cut
  └─────────┘                    └──────────────┘
```

A `Place` is one side of a cut: all of it, or the wing over a point. Every
step but `Mirror` and `Attach` takes one, and only faces of that wing are
cut. A wing reaches 1 unit out of its cut or more, with 3 units of line in
it. A step that runs it into another wing is refused (`Error::Crowded`).

#### Joints

A structure cut out of something larger is open where it was parted
([Structures](structure-pack.md), "Joints"). That counts as open until
another structure with a joint of the same kind and size, within 0.03
units, stands against it edge to edge. Away from the joint the two may not
stand on the same ground.

#### Stairs

`stairs` finds level faces up to 1 unit deep that climb one after the other
by 0.04 to 0.45 units, three or more. A flight is measured by its climb, by
its least step over its greatest, and by whether something level lies at its
foot and its head. A ramp is a slope of 1.5 square units or more, between
about one in one and a half and one in six, from the ground or something
level to something level.

#### One body

`bodies` joins what touches: faces that share a corner, and faces that run
through one cube of half a unit. A post on a floor is of the building, and
two halls a street apart are two bodies.

#### Glowing strips

`unlit` finds lit patches up to 0.45 units wide and a unit or more long,
and gives each the stone or metal it shares the most edge with. Lamps and
lit panels stay. It runs on each structure as it comes off the level, so the
pictures of the game's own show their strips unlit too.

#### What is refused

`step::unmet` measures each seam on the faces themselves, whatever the
sections said. A try is thrown away when:

- a seam has over 0.05 units open, or an edge is open above the ground
- some of its foot is over 0.3 units above the ground
- over 1% of its area is in bodies that stand on nothing
- more of it stands apart from its largest body than in the structure it
  began as, by over 2%, or any over 2% where it is over 39.4 units long
  (about 120 m): a stretch of a level
- more than half of its area is under the ground
- more of what shows is the back of a face than on any whole structure of
  the style: a wall with no body
- a flight of stairs climbs higher than the style's highest, or 5 units
  where it has none; is further out of step than the style's worst; or leads
  nowhere where no structure of the style has as many that do
- it has over 32,767 triangles, is under 3 units wide, or is over 1.6 times
  the style's largest
- it is within 3% in area and 0.4 units in every side of a structure the
  game has

#### Numbers

`judge` measures the game's structures and the made ones the same way, seen
from eight ways round. A `Band` holds the numbers of the style's whole
structures: closed, one body, on the ground, with at most 15% backs. The
best buildings are nearest to any one of those in depth, corners, ways,
leaning and openings, each by how far apart the style's own lie, with the
fewest jumps in texture. At most three begin as the same structure while
others are left, and two within 8% in area and every side are the same one,
whatever they began as.

| Number | Is |
|---|---|
| Depth | the share of upright outside with something 0.08 to 4 units before or behind it within a unit |
| Corners | corners of the skyline in 10 m |
| Ways | how many directions its outside faces |
| Leaning | the share of its walls that lean |
| Doors, windows | openings on its four sides, 0.5 to 9 units wide and 0.75 to 7 high: 0.4 units or more behind the wall on both sides and above, lit, or glazed. Doors have their sill within 0.6 units of the ground |
| Evenly | how evenly the longest row of them is spaced |
| Stairs, ramps | its flights with the climb of the highest, and its ramps |
| Backs | the share of what shows that is the back of a face |
| Open, hanging | the length of its holes, and of its foot over the ground |
| Sunk, apart | the share of its area under the ground, and outside its largest body |

#### In a person's hand

`Styled::hold` opens a building as a `Held`: the structure it began as, its
steps, and what came of them. Every change is one more `Step`, so whatever
a person does goes in the building's `Form`.

`Styled::handles` lists what can be pulled. A handle has a name that stays
the same as the building changes, a place on its outside, the way out, and
a notch: how far one more or one less moves it.

| Handle | Pulls |
|---|---|
| `x-low`, `x-high`, `y-low`, `y-high` | one whole bay, the nearest to that end: the shortest stretch whose cuts come round again beside it. Where none does, the shortest that ends as it begins, and plain wall where there is no bay |
| `up` | a storey |
| `wing-1` to `wing-8` | a bay of one wing |
| `joint-1` and on | nothing: it is open there, and another structure can close it |

`Styled::pull` repeats or drops that stretch. The other end stays where it
is. `Styled::fits` finds what else goes at a handle: another structure's
end, top or wing whose cut is the same, this one's own far end mirrored, or
a structure for a joint. `Styled::take` does any one step, or gives the
reason it cannot be done as a sentence. `Styled::checks` says in words
whether the building is closed, on the ground, one body, walls with bodies,
sound stairs, and within the 32,767 triangles a level can hold.

`Styled::attempt_from` tries buildings that go on from one, for "more like
this". `Card` draws a building in its materials' average colours, from its
front or from higher up. `outline` gives its longest folds and ends as
lines, and `Styled::frame` where its own space lies once it stands.

### In Studio

`App::building` (`app/building.rs`) holds one building in hand, the cards
offered last and the steps for Undo. Reading a style, making an offer,
changing the building and looking for what fits all run on a thread of their
own, one at a time (`building/work.rs`), so the window goes on. The status
bar shows how far it is.

| Call | Does |
|---|---|
| `building.styles` | the styles of the disc at hand (`level_read::chunks::styles`) |
| `building.offer {style?, seed?, count?, wish?, like?}` | tries 1,500 seeds and keeps the best as cards; `like` goes on from a card, or from the building in `hand`; `stop` ends it |
| `building.open {card}` or `{file}` | puts one in hand |
| `building.handles` | what can be pulled, which way and how far |
| `building.step {handle, times}` or `{handle, with}` | repeats or leaves out, or takes what fits; `{undo}` and `{redo}` step back and forth |
| `building.fits {handle}` | what else goes there, with pictures |
| `building.checks` | what is right and wrong with it, in sentences |
| `building.place {at, turn?, id?}` | stands it in the open map |
| `building.save {name?}` | writes its file |
| `building.get {file?}` | the tool as it stands, and a file's document |

A call that starts work waits up to five seconds for it. While it goes on,
the answer has `working`, and `building.get` gives what came of it.

A building's file is `sources/<map>/<name>.building.yaml` in the open
package. It names the structures and the steps, and holds no geometry.

#### The tool

The Building tool (H) of [the World](design/world.md#tools) makes the same
calls.

| Where | What |
|---|---|
| Buildings, under the picture | The style, how long and how high, **Make buildings**, how far that is, and the cards. A press on a card takes it in hand |
| Building, at the right | Its picture, its size and triangles, its name, and what is done with it |
| Parts | A row for each side, wing and opening: one less, one more, and **What fits** |
| Checks | Each check in a sentence, right or wrong |
| In this map | The buildings the package has a file of. One that stands in the map comes in hand where it stands |
| The bar over the picture | Carry, the way it faces, and snap |

**Place** builds it into the map. Once it stands there the button is
**Update**, and **Place another** gives one more to put down. **More like
this** makes an offer that goes on from the building as it is.

Undo and Redo are the tool's while it is in hand: a card taken, a change or a
placing is one step. Escape stops the work that runs, then puts the tool
away.

#### On the picture

A building in hand is drawn as lines where it would stand, and goes with the
pointer until a press puts it down. The lines are yellow while a check fails.
The orange line is its foot on the ground. One that the level has just as it is
shows its foot and its arrows alone.

| Press or drag | Does |
|---|---|
| An arrow, dragged | Adds bays, storeys or stretches of wall, or takes them away, when it is let go. The label says how many |
| An arrow, pressed | Shows what else fits there |
| The building, dragged | Moves it |
| Elsewhere on the ground | Puts it there. A building of the map stays where it is |

#### Standing one in a map

`building.place` is refused while any check fails. It then does the
following as one undo step:

1. writes the building's file
2. makes the ground sheet level round the building, and joins the two
3. builds the map again with the building in it, and opens it as it was seen

`building_chunks::footing` says how the ground meets a building. Round a
part with a floor of its own the ground stops, at a join
([ground](ground.md#joins)). Where the ground is the floor, it is made level
and runs through.

The ground eases to the foot over 3 units. A map with no ground sheet keeps
its own floor, and the call says so in `ground`.

The building stands as a structure of the pack does
([in a level](structure-pack.md#in-a-level)): `placed.toml` has its place and
a `[[building]]` row, `structure.placed` lists it, and `structure.place`
moves it or takes it away, with its joins. Its geometry is kept in
`studio/buildings` of the data directory, marked as made from the disc.
Another machine makes it again from the building's file.

With `id` the building in hand takes the place of one that stands there.
Others of the same file follow. The far end stays where it is while an end
is pulled.

### Making from the disc

`h2 building make --style KEY --out DIR` finds and closes the style's
structures as `h2 structures` does, tries 1,500 buildings (`--tries`) and
keeps 12 (`--count`). Of two structures with the same geometry one is kept,
and backdrops are left out.

`level_read::chunks::Ready` reads them, for this command and for Studio, and
keeps them in the cache folder once they are cut out
(`~/Library/Caches/h2recomp/buildings/<style>.<key>.chunks`), so a second
run does not find them again. The key is made of the style's map headers,
the recipes and `stock::CUTTER`; raise `CUTTER` when a structure would be
found, cut out, closed or set down differently. `--fresh` reads the disc
again. The file is the game's own geometry and stays in that folder.

| File | Holds |
|---|---|
| `<style>-made.txt` | how long each part took; each structure with its numbers, bays, storeys, wings and joints; why tries came to nothing; each building under the numbers of the structure it began as |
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
| `Target::of(module, join, at)` | a join of a standing module |
| `fit(target, module, style, turns, ask)` | every way that module closes it, or a `Refusal` |
| `fits(target, library, ask)` | the library ranked, the refusals counted, the nearest reason |
| `Plan::parse(yaml)`, `to_yaml`, `check` | the plan, its text, or what is wrong with it in a sentence |
| `Plan::move_wall(floor, room, wall, by)` | the plan with a wall moved, or why it cannot be |
| `Source::new(level, proposal, words, palette)` | a structure ready to build from |
| `Cuts::new(mass)`, `chunks(cuts)` | every cut of a building, right across and through single wings, and what lies between two that are the same |
| `apply(mass, step, sources)` | the building after a step, with its seams measured |
| `Styled::new(sources, materials)` | a style's structures cut and measured; `studied` takes that work done side by side |
| `Styled::attempt(seed, wish)` | the `Made` building of a seed, or the `Miss` |
| `Styled::best(made, count)` | the best, nearest the game's own numbers first, no two alike |
| `Stock::to_bytes()`, `from_bytes(bytes)` | a style's structures for a cache, or `None` for another version's |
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
- A plan is upright: every wall is square to the floor, and rooms on one
  storey share one floor height.
- A wall is not cut where that would split a triangle, so a bay whose
  faces run on into the next stays with it.
- Two styles have a name. Delta stone is `05a_deltaapproach` and
  `05b_deltatowers`, the two levels built from the Delta temple's materials;
  `08a_deltacliffs` and `08b_deltacontrol` use a handful of them. Forerunner
  halls is `lockout`, `ascension` and `beavercreek`.
- A wing is what is apart seen from above. A bridge over a floor is not
  apart from it.
- Cuts are square to the axes. A wing that stands askew is not cut on its
  own.
- Stairs that stand askew are not seen. Whether a person can walk through a
  made building is not checked.
- Writing on a mirrored end reads backwards.
- A strip whose shader is drawn see-through is not known as a light, and
  keeps its glow.
- An opening is only seen from the four sides the walls are square to.
- T-junctions cut patches apart in `03a_oldmombasa` and
  `03b_newmombasa` only. Edges are compared at their place in the level,
  within 0.005 units, across rooms.

## Not verified

- The settings, the limits in `group.rs`, the roles' limits and the words
  that tell materials apart are set by reasoning. The disc report is there
  to judge them by.
- The limits at the top of `section.rs`, `wing.rs`, `chunk.rs`,
  `stairs.rs`, `judge.rs` and `grow.rs` are set by reasoning. `<style>-made.txt` is there to judge them
  by.

## Related

[Structures](structure-pack.md) (how a structure is found and cut out),
[Block-out](blockout.md), [BSP surgery](bsp-surgery.md),
[BSP editing](bsp-editing.md),
[retail interiors](../studio-director/retail-interiors.md) (the same levels
cut into rooms), [space generator](../studio-director/space-generator.md).
