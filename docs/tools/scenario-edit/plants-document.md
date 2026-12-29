# The plants document

Status: Built. Studio lays, saves and opens them ([editor-scenario.md](../../apps/studio/editor-scenario.md#plants)).
Code: `crates/formats/content/src/plants_doc.rs` (`PlantsDoc`), `crates/tools/workspace/src/plants_item.rs` (the build), `crates/formats/tags/src/decorators.rs` (`PlantGrid`), `crates/formats/tags/src/decorators/look.rs` (`read_look`). Tests: beside each.
Switch: none.

The grass, ferns and small stones a level's author laid, as a file of ours
in a package. The package build bakes them into the level's own
[decorator cache](../../formats/tags/decorator-cache.md), so the game draws
them as it draws its own plants.

```
 package                         build                          game's map
 -------                         -----                          ----------
 levels/<map>.plants.toml  -->   find each plant's cluster -->  scnr +0x378  the sets
 (kind = "plants")               bake its cell                  sbsp +0x234  the cache
```

They are not in the [level document](level-document.md): a plant is no row
of the scenario, a level has thousands of them, and nothing in the
simulation reads one.

## The file

```toml
version = 1
map = "example"
scenario = 'scnr:scenarios\test\example'

[[set]]
tag = 'DECR:scenarios\decorators\reeds'
plants = [
  [1.5, 2.0, 0.25, 0.0, 0.0, 1.0, 3.14, 0.5, 0.0],
]
```

| Numbers | What they say |
|---|---|
| 1 to 3 | where it stands, in world units, kept to a thousandth |
| 4 to 6 | the surface's normal there, a unit vector |
| 7 | its turn about the normal, in radians |
| 8 | its size: 0 the least its set gives it, 1 the greatest |
| 9 | its tint: 0 the first of its set's two, 1 the second |

`whole = true` after `scenario` says these are all the plants the map has: its
build takes the map's others out. Without it they join the map's own.

A plant to a line, so two versions of a level compare plant by plant. Which
of the set's pictures a plant shows is worked out by the build, from where it
stands, and is the same every time.

## In the build

| Step | How |
|---|---|
| The sets | each is looked for in the scenario's list at `+0x378` and added when it is not there, 128 at most |
| Its pictures | the sprites of the variant's sequence in the first bitmap of its shader that has any (`read_look`), the same for a set the map has and one taken from another map. A set whose decals or grass have none is refused by name |
| The place | a plant is laid in every BSP whose collision has it in a cluster, looked for a little way off its surface |
| One that is there | a plant is not laid where the level has one of its set, within the 1/128 of a unit a cache keeps a place to (`PlantGrid::places`). A package built again over a map it built lays only what is new |
| The cache | the plants join the ones the level has. The map's own plants are kept, unless the document is `whole` |
| A disc map's BSP | its bytes stay where they are, and the changed cache goes in the ordinary metadata (`TagSet::bsp_arrays`) |
| A BSP the build makes | takes the cache as any array of its own. One that already has plants is refused |

| Refused or left out | What is said |
|---|---|
| a second plants document for the map | the package that has the first |
| a set the map does not have | the set's name. An item that adds it can be in the same package |
| a plant in no cluster of any BSP | how many were left out. The rest are laid |
| more than 100,000 plants, a normal of no length, a size or tint outside 0 to 1 | the plant's number and its set |

Plants items are built after every other item, and after the level document
(`crates/tools/workspace/src/build.rs`), so a set an earlier item adds can be
named.

## A built map in Studio

A map built with the document has its plants twice over: in the cache, and in
the package. Opened while the package is on, each is drawn once.

```text
 document as it opened ──► level.plants {built: true} ──► the map's own there are not drawn
 document as it is     ──► level.plants               ──► drawn, and taken off as on any level
```

- The two are matched by set and place (`tags::decorators::Places`), so a map
  that was not built with the document loses nothing.
- A plant taken off is gone from the picture and from the document. The built
  file still has it until the level is built from its own map again.
- A plant the file has and the document lacks, as one taken off since that
  build, is the map's own.

## On a map made here

Such a map is its own file, not a disc level under a package, so its plants
are laid in the map (`starter_map::plants`).

```text
 Save  --> the map, with them in its structure's cache, and sources/<map>/plants.toml
 build --> a new structure, which has none --> laid again from plants.toml
```

- The document is `whole`: one taken off leaves the map with the next Save.
- The sets of other levels come into the map with the Save that first lays them.
- A plant whose ground is gone after a build is left out, and the build says how
  many were.
- Making the map anew from another template clears the document.
- A map shared for others to build goes without them, and Share says so.

## Not verified

- A map built with one of these, in the running game.
- The build on a disc map: the tests use an invented level
  (`plants_are_laid_over_a_maps_own_file`).
