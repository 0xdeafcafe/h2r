# Buildings from whole structures

Status: Built.
Code: `crates/tools/building-chunks/src/source.rs` (`Source`), `crates/tools/structure-pack/src/cap/plinth.rs` (`plinth`), `crates/tools/building-chunks/src/section.rs` (`Section`), `crates/tools/building-chunks/src/wing.rs` (`Cuts`, `Place`), `crates/tools/building-chunks/src/chunk.rs` (`chunks`), `crates/tools/building-chunks/src/stairs.rs` (`stairs`), `crates/tools/building-chunks/src/step.rs` (`apply`, `unmet`), `crates/tools/building-chunks/src/judge.rs` (`judge`), `crates/tools/building-chunks/src/walk.rs` (`inside`, `WayIn`), `crates/tools/structure-pack/src/cap/shut.rs` (`shut`), `crates/tools/building-chunks/src/grow.rs` (`Styled`), `crates/tools/building-chunks/src/form.rs` (`Form`), `crates/tools/building-chunks/src/body.rs` (`bodies`), `crates/tools/building-chunks/src/glow.rs` (`unlit`), `crates/tools/building-chunks/src/stock.rs` (`Stock`), `crates/tools/building-chunks/src/hold.rs` (`Held`, `Handle`), `crates/tools/building-chunks/src/parts.rs` (`Part`, `storeys`), `crates/tools/building-chunks/src/patch.rs` (`Block`), `crates/tools/building-chunks/src/shape.rs` (`Shape`), `crates/tools/building-chunks/src/card.rs` (`Card`), `crates/tools/building-chunks/src/outline.rs` (`outline`), `crates/tools/building-chunks/src/stand.rs` (`footing`, `Frame`), `crates/tools/level-read/src/chunks.rs` (`Ready`, `Filling`, `styles`, `cut`), `crates/apps/h2-tools/src/building_make.rs`, `crates/apps/h2-tools/src/building_hand.rs`, `crates/apps/h2-tools/src/building_stand.rs`. Tests: each module's own, and `level_read::chunks::tests`.
Switch: none.

How [the Building tool](../../apps/studio/building-tool.md) makes a
building: a whole structure of the game, its bays, storeys, wings, ends and
tops repeated, left out, mirrored or swapped. A closed building stays closed
at every step, and every face is the game's own.

## How it works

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
go under with them, its foot climbs a cliff: it is set down where the lowest
of its foot is. A foot above the ground counts as open, unless a plinth
carries it down.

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
| `Swap` | a block of the building is the same block of another structure, or of its own wall further along. Only a person asks for one |

A chunk keeps its thickness, trim, base and top, since the cut goes through
all of it. A placed object under 2 units along the cut is not cut, and goes
to the side its middle is on.

### The plinth

A structure that stood on a slope or a cliff was closed below by the ground.
`structure_pack::plinth` carries it down to level ground, before anything is
cut, repeated or joined:

```
   ┌──────┐              ┌──────┐
   │      │              │      │
   │    ／ ground   ─►   │    ／│
   │  ／                 │  ／░░│   ░ walls straight down from
   └／                   └／░░░░│     every edge the ground met
  ─────────────         ─────────────  level ground
```

| Edge the ground met or hid | What becomes of it |
|---|---|
| The foot of a wall, the end of a floor or a roof | A wall goes straight down from it |
| An upright one | Closed by the wall that comes down from its upper end |
| The top of an upright wall | It stays open, and counts as hanging |

Edges that share a corner go down along one line, so a structure the ground
closed all round is closed again: where a hall ran into a cliff, the wall
under the end of its roof is the back it never had.

The walls are a flat upright side of the same structure, in level courses,
cropped along the edge. It is of the stone most of those edges have, then of
any stone it has, then of anything built. They go 0.25 units into the
ground.

On a cliff the ground is tried where 0, 10, 25 and 50% of the foot lies
lower, and the first is taken whose plinth measures no more than half of what
stands on it. With none, or with no flat side to cut one from, the structure
is left hanging and is only used for the parts of it that stand.

### One wing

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

### Joints

A structure cut out of something larger is open where it was parted
([Structures](../../apps/studio/structure-pack.md), "Joints"). That counts as open until
another structure with a joint of the same kind and size, within 0.03
units, stands against it edge to edge. Away from the joint the two may not
stand on the same ground.

### Closed off

Most parts of a large structure lead on into the next at a doorway or a
walkway, and nothing else fits there. Such a part is there twice: as it was
cut, and as a structure of its own (`<key>-shut`) with each of those joints
closed off (`Source::shut`). `structure_pack::shut` lays a flat side of the
level over the joint's widest outline, in the stone most of its edges have.

| Joint | Closed off |
|---|---|
| Doorway, up to 2 x 1.7 units | Yes |
| The end of a walkway or corridor, up to 5 x 5 | Yes |
| Wider, or a storey | No: a whole side of the building would be blank |
| Any, where the structure has another hole or an edge off the joint's plane | No |

It takes its turns with the structure's other parts, does not count towards
the style's numbers, and none of its ends goes on another structure.

### A front

A building needs a way in that a player can walk to, and depth on at least
half of its outside. `walk` looks for the first on the faces themselves, in
squares of 0.25 units:

```
              ┌────────────────────┐
   sky        │ roof               │
              │                    │
  ──────►─────┤   ► 1 unit ►►►►►►  │   ► walked to   ►► counted
  ground   doorway                 │
              └────────────────────┘
```

| A player goes from one square to the next when | |
|---|---|
| The step is | no higher than 0.45 units |
| Over the floor there are | 0.75 units clear |
| Nothing stands between | 0.5 to 0.7 units above the higher floor, over two squares side by side |

`Judged::inside` is the floor under a roof, a unit or more in from any that
is open to the sky, that is reached so from the ground outside. A building
needs 1 square unit of it, about 9 square metres. A building with an open edge
is refused before this counts, since one could walk in through the hole.

| Not a way in | Why |
|---|---|
| A hole right through one wall | Nowhere in it is a unit from the open |
| A niche, or a doorway with a wall behind it | The same |
| A doorway up high | No step, stair or ramp leads to it |

A style none of whose structures has a front is of solid blocks, and its
buildings need none (`Styled::wants_a_front`); the report says so. Spires
need none.

### Stairs

`stairs` finds level faces up to 1 unit deep that climb one after the other
by 0.04 to 0.45 units, three or more. A flight is measured by its climb, by
its least step over its greatest, and by whether something level lies at its
foot and its head. A ramp is a slope of 1.5 square units or more, between
about one in one and a half and one in six, from the ground or something
level to something level.

### Buildings and spires

`Judged::class` says what a structure is good for. Nothing is begun from one
that is good for nothing, no end comes off it, and it does not count towards
the style's numbers. `<style>-made.txt` gives the reason beside each.

| Class | Is |
|---|---|
| Building | anything that is not one of the others |
| Spire | at least 1.5 times as high as it is long, and either with no door or window or with less than a triangle to 20 square units of the box round it |
| neither | depth on under 15% of its walls; or no spire, and less than a triangle to 20 square units; or no door or window, and less than a triangle to 5 |

A doorway that leads on into another structure counts as a door. What comes
of the steps has to be of the class it began as. Buildings are made unless
spires are asked for (`Styled::attempt_of`, `make --spires`).

### One body

`bodies` joins what touches: faces that share a corner, and faces that run
through one cube of half a unit. A post on a floor is of the building, and
two halls a street apart are two bodies.

### Glowing strips

`unlit` finds lit patches up to 0.45 units wide and a unit or more long,
and gives each the stone or metal it shares the most edge with. Lamps and
lit panels stay. It runs on each structure as it comes off the level, so the
pictures of the game's own show their strips unlit too.

### What is refused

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
- it is flat or has too little to it ([class](#buildings-and-spires))
- it is a building without [a front](#a-front)
- it is within 3% in area and 0.4 units in every side of a structure the
  game has

### Numbers

`judge` measures the game's structures and the made ones the same way, seen
from eight ways round. A `Band` holds the numbers of the style's whole
structures: closed, one body, on the ground, with at most 15% backs. The
best buildings are nearest to any one of those in depth, corners, ways,
leaning and openings, each by how far apart the style's own lie, with the
fewest jumps in texture.

The structures that are whole have their turns one after the other, each
with its parts (`Styled::begins`), so one with little that fits is tried as
often as one that always closes. Among the parts of one, those that are whole
and closed are begun from four times as often as the others.

`Styled::pick` keeps fewer than it is asked for rather than fill up with
more of the same:

- at most two begin as one structure or as parts of it
- no two are near twins, whichever way round or mirrored: a `Shape` within
  25% of another's, or within 8% in area and every side
- none is a near twin (12%) of a structure it is made from
- up to half are the best of those that join different structures; the rest
  are the best of all

An end or a top put on is another structure's wherever one fits, and its own
only where none does.

| Number | Is |
|---|---|
| Depth | the share of upright outside with something 0.08 to 4 units before or behind it within a unit |
| Corners | corners of the skyline in 10 m |
| Ways | how many directions its outside faces |
| Leaning | the share of its walls that lean |
| Doors, windows | openings on its four sides, 0.5 to 9 units wide and 0.75 to 7 high: 0.4 units or more behind the wall on both sides and above, lit, or glazed. Doors have their sill within 0.6 units of the ground |
| Inside | the floor a player can walk to [inside](#a-front) |
| Evenly | how evenly the longest row of them is spaced |
| Stairs, ramps | its flights with the climb of the highest, and its ramps |
| Backs | the share of what shows that is the back of a face |
| Open, hanging | the length of its holes, and of its foot over the ground |
| Sunk, apart | the share of its area under the ground, and outside its largest body |

### In a person's hand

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

### By hand

`Styled::parts` lists what else a person changes by itself. Each change is
one step, and one that would open a seam, part the building or break its
stairs is not offered.

| Part | What it is | Changed by |
|---|---|---|
| `storey-1` and on | from one floor to the next, or to the roof. A floor is a height where 15% of the box round the building is level | `raise`: more or less of the longest stretch of it whose cuts are all the same, down to none of it and up to five times over. Its `ends` say how low and how high that is |
| `roof` | what is over the wall of the last storey | `fits_for`: another structure's, joined on in that wall as far under its top as here, within half a unit |
| `opening-1` and on | a doorway, window or arch, as `doors` finds them | `fits_for`: another in its place. `close`: wall |
| `stairs-1` and on | a flight or a ramp, as `flights` finds them | `close`: wall |

An opening or a flight goes in with the wall round it, as one `Block`:

```
   ┌──────────────┐  the block: 0.25 to 0.9 units of wall round the opening,
   │ ▒▒▒▒▒▒▒▒▒▒▒▒ │  from 0.6 before the wall to behind its niche
   │ ▒▒┌──────┐▒▒ │
   │ ▒▒│      │▒▒ │  every edge the block cuts here has to go on in what is
   │ ▒▒│      │▒▒ │  put in, and every edge of that has to go on here
   └───┴──────┴───┘
```

`Styled::wall_at` gives the wall nearest a place and the floor it is on.
`Styled::fits_on` tries every opening or flight of the style's structures
there, up to half a unit to each side. No more than 0.05 units of the edges
round the block may be left alone, and material may change along as much of
them as at a `Join`. So a doorway goes in where the two walls are as thick
and cut the same, and a flight only where it climbs just as high as the
floor it leads to.

`Styled::close` looks for the building's own wall up to 12 units to each
side, clear of every other opening and flight. Where none meets the block
all the way round, the opening stays.

`Shape` is how high a building reaches over each place, seen from above.
`Styled::nearest` keeps the buildings most like one, whatever style they
are of, each with the quarter turn that lays the one over the other.

## Making from the disc

`h2 building make --style KEY --out DIR` finds and closes the style's
structures as `h2 structures` does, tries 4,000 buildings (`--tries`) and
keeps up to 12 (`--count`), and says so when fewer are worth showing.
`--spires` makes spires, in files named `<style>-spires`. Of two structures
with the same geometry one is kept, and backdrops are left out.

`level_read::chunks::Ready` reads them, for this command and for Studio, and
keeps them in the cache folder once they are cut out
(`~/Library/Caches/h2recomp/buildings/<style>.<key>.chunks`), so a second
run does not find them again. The key is made of the style's map headers,
the recipes and `stock::CUTTER`; raise `CUTTER` when a structure would be
found, cut out, closed or set down differently. `--fresh` reads the disc
again. The file is the game's own geometry and stays in that folder.

Only what a building uses is worked out for a structure
(`structure_pack::Extent::Drawn`): its faces, holes, joints and the line
ground met it in. The level's collision is not read, and the things placed
on a structure, the ways round its foot and the kit's modules
(`Library::read_pieces`) are not looked for.

Studio in the browser cuts a level at a time (`chunks::cut`) and builds from
the first while the rest are cut (`chunks::Filling`;
[in the browser](../../apps/studio/building-tool.md#in-the-browser)).

`--by-hand` also tries every change of [By hand](#by-hand) on each structure
buildings are begun from.

| File | Holds |
|---|---|
| `<style>-made.txt` | how long each part took; each structure with its numbers, bays, storeys, wings and joints; why tries came to nothing, for all together and for each structure they were begun from; each building under the numbers of the structure it began as |
| `<style>-game.png` | the game's own structures on level ground |
| `<style>-made.png` | the buildings, drawn the same way |
| `<style>-by-hand.png` | with `--by-hand`: up to six structures for each kind of change, after it. The table in `<style>-made.txt` says of how many it could be done |
| `each/<style>-<seed>.png` | one building, large |
| `each/<style>-<seed>.yaml` | its `Form`: the structures' recipes and the steps, with no geometry |

Each is drawn from its front as someone stands before it, in its materials'
average colours, and from higher up with lines a unit apart. Yellow is a
seam and red is an open edge. The folder must be outside the Git checkout.

`--plan FILE` takes a drawn `building.yaml` and prefers buildings near its
size, height and number of ways out. It does not follow the plan's rooms.

## In the game's own picture

`h2 building stand FILE|DIR... --out DIR` shows buildings of `make` as the
game draws them: their own materials and light, on real ground, with a
Spartan for size. It takes `each/*.yaml` files, or the folder of them.

```
each/*.yaml ─► Form ─► stood on the `ground` template, ─► <out>/data: a map ─► level-view ─► pictures
                       its door to the sun, the ground
                       raised or cut to meet it
```

| Picture | From |
|---|---|
| `<name>-whole.png` | the air, half a side on |
| `<name>-near.png` | a player's height, as far off as shows all of it |
| `<name>-door.png` | a player's height, 2.75 units before the door |
| `<name>-inside.png` | a player's height, in the doorway |

A building with no way in has the first two only, and the Spartan stands
before its front. `starter_map::placed::meet` works out how the ground meets
it, as it does for Studio.

1. The first run builds the maps and takes the pictures. The shade in them
   is flat, since nothing is baked, and it prints the
   `h2 lighting lightmaps` command that bakes them.
2. The same command after the bake uses the maps that are there and draws
   them with their baked light. A map an older build made is built again, as
   all are with `--again`, and its bake is then out of date.

`level-view` draws, on its [socket](../../apps/studio/level-view.md). It is
the program beside `h2-tools`, or the one `--viewer` names. What it says goes
to `<out>/level-view.log`, and what it could not draw is printed.

The maps hold the disc's own geometry, so the folder must be outside the Git
checkout, and they carry [the mark](../../apps/studio/structure-pack.md) that
keeps them from being shared.

## Interfaces

| Call | Gives |
|---|---|
| `Source::new(level, proposal, words, palette)` | a structure ready to build from |
| `Source::shut(level, proposal, words, palette)` | the same with its doorways and walkways [closed off](#closed-off) |
| `Source::both(level, proposal, words, palette)` | the two together, with the plinth they share laid once |
| `structure_pack::plinth(level, taken, settled, words, to)` | the walls that carry it down to level ground at `to`, and the edges that stay open |
| `Cuts::new(mass)`, `chunks(cuts)` | every cut of a building, right across and through single wings, and what lies between two that are the same |
| `apply(mass, step, sources)` | the building after a step, with its seams measured |
| `Styled::new(sources, materials)` | a style's structures cut and measured; `studied` takes that work done side by side |
| `Styled::attempt(seed, wish)` | the `Made` building of a seed, or the `Miss` |
| `Styled::attempt_of(class, seed, wish)` | the same, of buildings or of spires |
| `Styled::pick(made, count)` | the best, nearest the game's own numbers first, and how many were left out as twins or as too many of one structure; `best` gives them alone |
| `Styled::hold(base, steps)`, `take(held, step)` | a building in hand, and it after one more step |
| `Styled::handles(held)`, `pull`, `fits` | its ends and wings, and what is done at one |
| `Styled::parts(held)`, `raise`, `close`, `fits_for`, `fits_on` | its storeys, roof, openings and stairs, and what is done to one |
| `Styled::way_in(held)` | the `WayIn` of a building: its door, the way through it, the path there and a place beside it |
| `Styled::nearest(made, shape, count)` | those most like a `Shape` |
| `Stock::to_bytes()`, `from_bytes(bytes)` | a style's structures for a cache, or `None` for another version's |
| `Form::parse(yaml)`, `to_yaml`, `build(sources)` | a building's file, and the building from it |

## Rules and limits

- The crate builds for wasm32: no file access, threads or native libraries.
  Nothing it decides uses trigonometry, so the Mac and the browser agree.
- A change that builds the same file differently raises
  `starter_map::VERSION` ([why](../../apps/studio/building-tool.md#shared-maps)).
- A wing is what is apart seen from above. A bridge over a floor is not
  apart from it.
- Cuts are square to the axes. A wing that stands askew is not cut on its
  own.
- Stairs that stand askew are not seen.
- A way in is looked for on what is drawn. A door that is a machine of the
  level, or an invisible wall, does not count as closed.
- A ladder, a lift and a jump are no way up to a doorway.
- Writing on a mirrored end reads backwards.
- A strip whose shader is drawn see-through is not known as a light, and
  keeps its glow.
- An opening is only seen from the four sides the walls are square to.
- An opening is put in or taken away in a straight wall square to the axes,
  and stairs lean on one. A flight between two floors inside a building is
  only found where a wall is behind it.
- A niche over 4 units deep goes in as far as 2 units behind its wall, and
  only where what is behind the two walls is the same there.
- A plinth goes straight down, through anything of the structure below it.
- A structure whose recipe keeps its ground gets no plinth.
- `h2 building stand` draws a material the template's map lacks with its own
  picture, not its whole shader, so its shine and glow are missing.
- The Spartan there stands in the pose his model is made in.
- The sheets of `h2 building make` have no pictures on the materials, so a
  grating or leaves are drawn whole there. `h2 building stand` cuts them out.

## Not verified

- The limits at the top of `section.rs`, `wing.rs`, `chunk.rs`,
  `stairs.rs`, `walk.rs`, `judge.rs`, `grow.rs`, `parts.rs` and `patch.rs` are set by
  reasoning. `<style>-made.txt` is there to judge them by.

## Related

[The Building tool](../../apps/studio/building-tool.md),
[structures](../../apps/studio/structure-pack.md) (how one is found and cut
out), [pieces of a level](../building-kit/building-pieces.md).
