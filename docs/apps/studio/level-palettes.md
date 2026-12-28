# Palettes for filling a level

Status: Partly built. The catalogue, its sorting, `h2 palettes list`, and the editor's calls (finding, favourites, last placed, "more like this", the brush) are built, and the World's Paint lists it ([ground.md](ground.md#paints-two-sides)); the full panel is not.
Code: `crates/tools/level-palettes/src/sort.rs` (`sort`), `crates/tools/level-palettes/src/loose.rs` (`loose`), `crates/tools/level-palettes/src/catalogue.rs` (`Catalogue`), `crates/tools/level-palettes/src/maker.rs`, `crates/tools/level-palettes/src/browse.rs` (`Filter`, `Route`, `Catalogue::similar`), `crates/tools/level-palettes/src/shelf.rs` (`Shelf`), `crates/apps/studio/src/app/palettes.rs`, `crates/apps/studio/src/app/object_pictures.rs`, `crates/apps/studio/src/api/palettes.rs`, `crates/tools/level-read/src/palettes.rs` (`read`), `crates/apps/h2-tools/src/palettes_cmd.rs`. Tests: each module's own, on invented tags and meshes.
Switch: none.

A palette holds the things a level is filled with: rocks, trees, animals,
crates and lamps, from every map on the owner's disc. The catalogue is made
on the owner's machine; the repository holds the rules and none of the list.

```
disc maps ─► each placeable tag ─► Evidence ─► sort ─────┐
                                                         ├─► Catalogue ─► text, JSON
disc levels ─► their own geometry ─► Structure ─► loose ─┘
```

## The palettes

| Palette | Word | What is in it |
|---|---|---|
| Rocks | `rocks` | Boulders and stalagmites, and loose rocks from the levels' geometry |
| Trees and plants | `plants` | Trees, bushes, vines, and plants from the levels' geometry |
| Grass and ground cover | `cover` | Decorator sets: the grass, pebbles and litter the game strews over the ground as sprites. Nothing stands on them |
| Animals | `animals` | Wild creatures |
| Human, Covenant, Forerunner, Flood | `human`, `covenant`, `forerunner`, `flood` | Everything else someone made, by who made it |
| Vehicles | `vehicles` | Every vehicle and fixed gun |
| Weapons | `weapons` | Weapons, grenades, ammunition, power-ups |
| Lights and effects | `lights` | Lamps, and fires, smoke, sparks, waterfalls and sounds with a place |
| Game | `game` | What a game is played with: flags and their bases, balls, bombs, teleporters |
| Wreckage | `wreckage` | Crashed, burned and broken things, whoever made them |
| Decals and stains | `decals` | Decals, and decorator sets that paint marks: scorches, blood, stains, tracks |

Each thing is in one palette. Its style (`Look`) is kept apart, so a vehicle
is in Vehicles and still Covenant.

A living character (`bipd`) is not in the catalogue: a squad places it.

## What decides

`sort` asks in this order and stops at the first answer. Each entry keeps the
reason (`Entry::why`).

1. **What the tag is.** A vehicle, a weapon, a pickup, a creature, a sound or
   a decal goes by its tag group. A creature goes by its own side, so an
   infection form is Flood and a Sentinel is Forerunner. A decorator set with
   a mark among its materials (tracks, scorches, blood, stains, decals) is a
   decal, and any other is ground cover, whatever it is a picture of.
2. **Whether it draws anything.** A model with only hidden materials is what it
   carries: a light, an effect or a sound.
3. **What it is for.** The game's folders for its flags, balls and teleporters
   are Game. A name or a folder that says wrecked, crashed or destroyed is
   Wreckage.
4. **Its materials.** Each is read as rock, plant, lamp or someone's work
   (`structure_pack::matter`, then `maker`), and the most common wins. When
   two are level, the path chooses between them. A thing is a light when it is
   named as one, or when it carries a light and half its materials are lamps.
5. **Its path**, for a thing whose materials say nothing.

A thing nothing speaks for is unsorted, and the reason names its materials.
A material named for a street is ground under a building and no rock: a road
cone is Human, and a length of street in a level's geometry is left out.

`maker` reads a path in three steps: a folder that names who made it, then a
word in a name, then the level the folder is named after.

### Set aside

These could be placed and nobody would want to. They stay in the catalogue,
out of every palette.

| Reason (`Aside`) | How it is known |
|---|---|
| `broken` | Its folder is for the pieces something breaks into |
| `film` | Its folder is for cutscenes or the menu |
| `helper` | It draws and carries nothing, or its folder is for stand-ins |
| `fired` | A weapon with no model: a vehicle or a creature fires it |
| `part` | A variant of another vehicle's model carries it, as a hull does its turret |
| `ground` | Rock in a level's geometry that is not a loose thing (below) |

## Loose rocks and plants in a level

Most of a level's rocks and many of its trees are instanced objects in the
structure, and no tag places them. `loose` reads each object once, with how
often it stands there and whether it has collision.

An object is a plant when half its drawn area is plant. It is rock when nine
tenths of it is, and loose when none of these holds:

| Ruled out | Test |
|---|---|
| A piece of hillside | Longer than 25 units |
| A scrap | Shorter than 0.1 units all round |
| A patch of ground | Its shortest side is under 0.15 of its longest |
| A face of rock | Open at the back: its faces' directions, weighted by area, add up to more than 0.6 of its area. A closed lump adds up to 0, a flat sheet to 1 |

The same rock in two structures or two levels is one entry with every spot it
is at. Two are the same when their triangle count, materials and area for
their size agree, so a turned or scaled copy matches.

### How one is placed

A loose rock or plant is a structure of one piece. Its entry carries a recipe
([structure-pack.md](structure-pack.md)) that names the level, the structure
and the number of the placement it is read from, and the height of the ground
there. The structure pack builds it from the player's own disc like any
other structure, so there is one way to put a level's geometry in another
level. The recipe's key goes by the object's number on the disc
(`lockout-rock-0-12`) and stays the same when the limits above move. Its
style is that of the level it is from, as a recipe has no style for nature.

### How it stands

A level's makers sank their rocks and trees into the ground, and what is under
it is a point, a hole or the cut end of a stem. `footing` finds the height the
ground came to, which is the recipe's `ground`, so as much of the thing is
under the ground wherever it is put down.

```text
 in its level          on level ground       down a slope
      ____                  ____                 ____
     /    \                /    \               /    \  ___
 ___/______\___        ___/______\___       ___/______\/
    \      /              \      /      ___/   \      /
     \____/                \____/               \____/
   ground = here        the same height      by the lowest ground under its edge
```

| | The height of the ground |
|---|---|
| The level's ground goes into it | Nine tenths of that line, by its length, are at or under it. On a slope that is the uphill side. Ground is what faces up, of ground or of something built, in a room or a hillside; another loose rock is not |
| Ground over 0.8 of a rock's height, or 0.35 of a plant's | A cliff beside it, and left out |
| No ground meets a rock | Where it is first 0.8 as wide as it is anywhere in its lower half: at least a tenth of its height, at most half |
| No ground meets a plant | A twentieth of its height |

What the thing is like at that height, and how much of it is above, goes along
as the entry's `footing`. A tree's is its stem, which need not be under its
middle. The brush follows a slope with it
([editor-scenario.md](editor-scenario.md#rocks)).

## An entry

| Field | What it is |
|---|---|
| `name` | The Forge items browser's name (`forge::palette::labels`), with abbreviations written out. A level's rock is "Rock 3 (Lockout)", the largest first |
| `kind` | Scenery, crate, machine, control, vehicle, weapon, equipment, creature, sound, decorator or level geometry |
| `source` | The tag, or every level, structure and object number |
| `recipe` | For a level's rock or plant, how the structure pack builds it |
| `footing` | And how it stands: the height of the ground, how much shows above it, its least and most x and y there from its middle, and whether its level's ground met it (`met`) or it goes by its shape |
| `extents`, `radius` | The model's own bounds. With no model, only the radius its tag gives |
| `maps` | Every map that has it. `Catalogue::from` says it for a person: "Waterworks and 3 more" |
| `moves` | Still, animated, works (a machine), can be pushed, driven or alive |
| `collision`, `physics` | Whether it has a collision model, and a physics body |
| `materials` | Its shaders' tag paths |
| `needs` | What its tag, model, variants and attachments name. Bringing it into another map takes everything these reach (`App::bring_preview` counts it) |

A thing in many maps is described by the first one read. The levels are read
before the menu and the shared maps.

## Finding a thing

An entry has an id, which is what a call names it by and what a favourite
keeps: `tag:<group>:<path>`, or `level:<level>:<structure>:<object>` for a
level's rock. A rock that stands in several places goes by any of them.

`Filter` narrows a list by palette (or what is unsorted), who made it, a map
it is in, and words. Every word must be in its name, path, kind or materials.

**More like this** (`Catalogue::similar`) looks in the entry's own palette
and says how each is like it ("same materials, larger").

| Counts for | Share |
|---|---|
| Materials in common | 0.35 |
| Words of the name in common | 0.25 |
| The same size | 0.15 |
| The same proportions | 0.15 |
| The same maker | 0.10 |

A thing with neither a material nor a word in common is left out, however
close its size.

`Shelf` keeps one person's favourites and the last 32 things they placed, by
id. An id the disc's catalogue lacks is named, not dropped.

### Placing one

`Entry::route` says what it takes to put an entry in the open level.

| Route | When |
|---|---|
| `here` | The level holds the tag |
| `bring` | Another map holds it: it comes in with everything it reaches |
| `structure` | A level's own rock: it is built into the ground from its recipe ([editor-scenario.md](editor-scenario.md#rocks)) |
| `no` | A piece of a level's ground |

A decorator set is laid as [plants](editor-scenario.md#plants).

## In the editor

The editor makes the catalogue itself (`App::palettes_stand`). The first call
that wants it reads the disc on a thread of its own, and so does a window a
moment after it has a disc. Up to eight maps are read together, as many as
[the background work](home.md#in-the-background) has room for. Each map's read
is kept in `<cache>/studio/palettes/<disc>.parts` until all are done, so a read
that was cut short goes on where it stopped, and the whole is kept in
`<cache>/studio/palettes/<disc>.json`. Every window reads that file, and reads
it again when it changes; two that want it together read the disc once. The
disc's name there goes by its maps' names, sizes and headers, so a disc is read
once wherever it is moved to, and another disc has a file of its own.

| While | The calls |
|---|---|
| There is no catalogue yet | A list is empty, and its `reading` says how many reads are done of how many. A call that needs an entry is refused with the same. The footer shows it too ([activity.md](activity.md)) |
| The disc is read again (`palettes.read`) | They answer with the catalogue there is |
| The file is another version's, or sorted by older rules (`Catalogue`'s `rules`) | As with no catalogue: a new one is made |
| No Halo 2 disc is at hand | They are refused, asking for one |

The disc is the open source, or the one kept for a level that has none, or
the default disc: the first with the shared map on it. A map on its own, or a
folder of someone's maps, is not read. What does not decode is named in the
Console, and the rest is kept.

### Pictures

The Library's Pieces and Place use the same picture as Paint.
In [Objects](design/tags.md#objects), the model's cut-out uses Auto brightness
and fills a 20 point square. Hover enlarges it. Missing models use a kind icon.
Paint shows the things of a palette as tiles: a picture, the name, and the
level it is from. Its second view is a list of the same words. A thing with no
picture (a sound, or a tag that does not read) has its palette's icon.

| Thing | Its picture |
|---|---|
| An object tag | Its model and the attachments of its default variant, at rest. The picture fits their visible outline. Leaves use their alpha cut-outs |
| A level's own rock or plant | Its faces where it first stands (`level_read::sight`) |
| A ground cover or a decal | The bitmap it is drawn with, whole |
| A material of the ground ([ground.md](ground.md#paints-two-sides)) | A quarter of the square the game repeats |

`App::object_picture` and `App::material_picture` ask for one
(`crates/apps/studio/src/app/object_pictures.rs`). A worker reads it off the
disc, draws it on the CPU and keeps it in `<cache>/studio/object-pictures`,
under a name made from the disc and the thing, so each is made once. Six wait
at most, and only what is on screen is asked for. The worker keeps the map and
the level it read last. `App::tag_picture` asks for any tag's, twice as large,
for the command pane
([component-kit.md](component-kit.md#command-pane)). Tests draw invented triangles and a model with a child attached at a marker
(`app::object_pictures`, `app::attach::tests`).

### The calls

| Agent call | What it does |
|---|---|
| `palettes.list` `{palette?, look?, map?, text?, offset?, limit?}` | A page of entries, and how many every palette has under the same look, map and words. `unsorted` is asked for as a palette |
| `palettes.similar` `{id, limit?}` | More like one entry, with a score and why |
| `palettes.favourite` `{id, on?}` | Keeps a favourite, or takes it away |
| `palettes.saved` | Favourites and the last placed, and the ids this disc lacks |
| `palettes.read` | Reads the disc again, for another disc or another version's catalogue |

Each entry has what a tile shows (name, kind, size, who made it, whether it
moves and collides, its maps and the level it is from) and its `route`. Its
`id` is what `place.scatter` takes as an item's `tag`
([editor-scenario.md](editor-scenario.md), "The brush", "From another map" and
"Rocks").

Favourites and the last placed belong to the person, for every level, in
`<data>/studio/palette-shelf.json`. Every scatter, brush stroke and settled
stroke counts as placed.

Tests: `api::tests::palettes_tests`, on an invented catalogue and an invented
read. No test reads the owner's disc.

## The command

```
h2 palettes list                            every palette, and what could not be sorted
h2 palettes list --palette rocks --full     one palette, with sources, reasons and needs
h2 palettes list --unsorted                 only what could not be sorted
h2 palettes list --aside                    what is set aside as well
h2 palettes list --no-geometry              tags only
h2 palettes list zanzibar --json FILE       the whole catalogue as JSON
```

The JSON file must be outside the Git checkout. The command writes no
geometry. A tag or a level that does not decode is named at the end, and the
command then fails after printing the rest.

## Not verified

- An animal is placed as any object is, and no map on the disc does it: they
  come from flocks and squads. What one does on its own, with no flock, has
  not been seen in the game. One that goes about is a flock
  ([creatures.md](creatures.md)).
- The limits for a loose rock are chosen, not measured over the disc.
- A crate with a physics body is said to move when pushed. A tag that fixes
  its body in place is not told apart.
- A decorator set is one entry under what most of its shaders are, though its
  variants can differ.
- No picture has been drawn off a real disc yet: how the things look small, and
  how long the first tiles of a level take, have not been seen.
