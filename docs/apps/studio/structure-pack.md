# Ready-made structures

Status: Partly built. The recipe file, the finder, the cut and the picture sheets are built; closing holes, collision, the things that come along (doors, lifts, ladders, lights), the split into pieces and the pack itself are not.
Code: `crates/tools/structure-pack/src/recipe.rs` (`Recipes`), `crates/tools/structure-pack/src/find.rs` (`find`, `choose`, `number`), `crates/tools/structure-pack/src/take.rs` (`take`), `crates/tools/structure-pack/src/volume.rs`, `crates/tools/structure-pack/src/matter.rs`, `crates/apps/h2-tools/src/structures_cmd.rs`, `crates/apps/h2-tools/src/structures_sheet.rs`. Tests: each module's own, and `crates/tools/structure-pack/src/find_tests.rs`.
Switch: none.

A base, a tower or a bridge is cut whole out of one of the game's levels, to
be placed in another map. Four rules hold everywhere:

- The repository holds words and numbers only: which level, which volume, what
  it is called. The geometry is read from the owner's disc each time.
- Only the game's own faces. Nothing is cut down to a box or made up.
- A person judges and names each structure. The finder only proposes.
- Every edge the cut makes is recorded, so none is taken for one that was
  open already.

```
disc map ─► h2-tools decodes it ─► Level: faces, rooms, portals, every placed object
                                     │
             find ─► proposed.toml and picture sheets ─► a person keeps, names, corrects
                                     │
     recipes/structures.toml ─► take ─► Taken: faces, cut edges, placed objects
```

## The recipe file

`crates/tools/structure-pack/recipes/structures.toml` is compiled in. It has a
`[[level]]` row for each level and a `[[structure]]` row for each structure.

```toml
[[structure]]
key = "example-1"
name = "Watchtower"
level = "example"
style = "forerunner"
kind = "tower"
state = "named"
ground = 2.5
front = 90
placements = [14, 15]
cut = [{ prism = [[0, 0], [8, 0], [8, 6], [0, 6]], from = 2.4, to = 14 }]
leave = { materials = ["banner"] }
```

| Field | What |
|---|---|
| `key` | Lower-case letters, digits and `-`. It never changes once a map uses the structure |
| `name` | What the library shows |
| `level`, `bsp` | Where it is; `bsp` is the structure BSP, 0 when left out |
| `style` | `human`, `covenant`, `forerunner` or `flood` |
| `kind` | `base`, `building`, `tower`, `bridge`, `platform`, `wall`, `room` or `props` |
| `state` | `proposed` (the finder's) or `named` (a person kept it) |
| `ground` | The height the ground met it at |
| `front` | The way its front faces, in degrees from +x towards +y |
| `keep_ground` | Ground inside the volume comes along |
| `placements` | The placed objects that come along. Without it, those mostly inside the volume do |
| `cut` | The volume: everything inside any of its parts |
| `leave` | What stays behind though it is inside: `placements`, words in `materials`, `volumes` |
| `note` | Anything a person should know |

Lengths are world units (3.048 m), +z up. A part of a volume is one of:

| Part | Fields |
|---|---|
| Prism | `prism`: a convex outline, counter-clockwise from above; `from`, `to`: heights |
| Box | `centre`, `size`, `turn` in degrees about its upright axis |
| Rooms | `rooms`: whole clusters, by number |

A level's row has a `title`, its usual `style`, and two optional word lists:
`ground` for material names that are terrain there, `built` for names that are
not. `Recipes::problems` says what is wrong with a file, a line each.

## Finding structures

```sh
h2 structures find [LEVEL...] --out <DIR> [--most <N>] [--disc <ISO>]
h2 structures show [LEVEL...] --out <DIR> [--recipes <FILE>] [--disc <ISO>]
```

`find` looks at each structure BSP three ways:

| Look | How | Kinds |
|---|---|---|
| Standing | Seen from above in cells of 0.25: built faces that rise a unit or more. Cells a small gap apart are one mass, parted where it is narrow; a long neck between two parts is a bridge | building, tower, bridge, platform, wall |
| Rooms | `pathfind::interior::cut`: roofed rooms, cut at their doorways | room |
| Props | Placed objects in a room that stand close together | props |

A mass with several parts is proposed whole as well as in parts, up to 48
units wide. Two that are nearly the same height, area and materials are one
proposal, with the others counted. The largest are kept, 24 a level unless
`--most` says otherwise. The lengths are in `find::Settings`.

`matter` tells terrain, plants, water and sky from what someone made, by the
material's name.

The folder must be outside the Git checkout: the pictures are the game's
geometry.

| File | What |
|---|---|
| `proposed.toml` | The proposals as recipe rows, to copy into the committed file (`find`) |
| `<level>-<bsp>.png` | The level from above with every volume outlined and numbered, then each structure from its front, a little to one side |
| `each/<key>.png` | One structure, larger |
| `report.txt` | Each level's proposals, how many were left out, too small or too wide, and sizes |
| `materials.txt` | What each material was taken for, by area (`find`) |

`show` draws the rows of a recipe file the same way, to check a volume that
was changed by hand.

## The cut

`take` keeps what is inside the volume and says what it did.

| Face | What happens |
|---|---|
| In a room, across a side of the volume | Split there. Position, normal, texture and lightmap coordinates are interpolated |
| Of a placed object | The object comes whole or not at all. One partly inside is listed in `straddling` |
| Ground, plants, water, sky | Left behind. Ground is counted, and comes along with `keep_ground` |

Two faces that share an edge are split at the same point to the bit, so the
cut opens no seam. Each edge a split made is a `CutEdge` with the volume and
the side of it that cut. An edge with the structure on both sides, where two
volumes meet, is not a cut edge.

## Rules and limits

- The crate reads no file and starts no thread, and builds for wasm32.
- A prism is upright, so a structure under an overhang of another needs its
  own `to` height or a `leave` volume.
- A structure that hangs together with its neighbours is found as one mass
  when nothing narrow parts them. A person cuts it by hand in the file.
- A material whose name says nothing is taken as built. The level's `ground`
  and `built` words correct it.

## Not verified

- How well the default lengths fit the disc's levels.
- That each level's materials are told apart rightly.

## Related

[Buildings from the game's own pieces](building-tool.md),
[Retail interiors](../studio-director/retail-interiors.md),
[Retail ground](../studio-director/retail-ground.md).
