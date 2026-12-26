# Ready-made structures

Status: Partly built. The recipe file, the finder, the cut, the ground line, closing holes, collision, the things that come along, the split into pieces, the picture sheets, the pack and the refusals that keep it on the player's machine are built; placing a structure in a level by its key and marking a map built with one are not.
Code: `crates/tools/structure-pack/src/recipe.rs` (`Recipes`), `crates/formats/content/src/disc_mark.rs`, `crates/apps/studio/src/app/disc_mark.rs`, `crates/tools/structure-pack/src/find.rs` (`find`, `choose`, `number`), `crates/tools/structure-pack/src/shell.rs`, `crates/tools/structure-pack/src/settle.rs` (`moved`, `settle`), `crates/tools/structure-pack/src/take.rs` (`take`), `crates/tools/structure-pack/src/rim.rs` (`rim`), `crates/tools/structure-pack/src/foot.rs` (`foot`), `crates/tools/structure-pack/src/close.rs` (`close`), `crates/tools/structure-pack/src/snap.rs` (`snap`), `crates/tools/structure-pack/src/collide.rs` (`collide`), `crates/tools/structure-pack/src/along.rs` (`along`), `crates/tools/structure-pack/src/pieces.rs` (`pieces`), `crates/tools/structure-pack/src/pack.rs` (`Packed`, `Index`), `crates/apps/h2-tools/src/structures_pack.rs`, `crates/tools/structure-pack/src/volume.rs`, `crates/tools/structure-pack/src/matter.rs`, `crates/tools/level-read/src/building.rs` (`level`, `lit`), `crates/tools/level-read/src/structures.rs` (`level`), `crates/apps/h2-tools/src/structures_cmd.rs`, `crates/apps/h2-tools/src/structures_sheet.rs`, `crates/apps/h2-tools/src/structures_look.rs`. Tests: each module's own, and `crates/tools/structure-pack/src/find_tests.rs`.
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
disc map ─► level-read decodes it ─► Level: faces, rooms, collision, everything placed
                                     │
             find ─► proposed.toml and picture sheets ─► a person keeps, names, corrects
                                     │
     recipes/structures.toml ─► take ─► faces, cut edges, placed objects
                                  │
                      rim, foot, close ─► open edges, ground line, holes closed and left
                                  │
                collide, along, pieces ─► what is solid, what comes with it, its walls and roofs
                                  │
             h2 structures pack ─► <data>/packages/disc-structures, marked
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
| `part_of` | The `key` of the structure it is a part of, on the same level |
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
| Standing | Seen from above in cells of 0.25: built faces that rise a unit or more. Cells a small gap apart are one mass | building, tower, bridge, platform, wall |
| Rooms | `pathfind::interior::cut`: roofed rooms, cut at their doorways | room |
| Props | Placed objects in a room that stand close together | props |

Every mass is proposed whole, however wide, and again in its parts:

```
zanzibar-3          the whole mass
├─ zanzibar-3-1     neighbours made of the same things, together
│  ├─ zanzibar-3-1-1
│  └─ zanzibar-3-1-2
└─ zanzibar-3-2     a part on its own
```

| A mass is parted | How |
|---|---|
| Where it is narrow | Less than `neck` across. A long narrow stretch between two parts is a part itself |
| At a doorway | A portal of a door's size is a line nothing crosses |
| Where it narrows between two wide places | To less than `saddle` of the narrower one |
| Into its rooms | When it is wider than `wide` and mostly roofed |

A drop between walkways is not part of the mass. A yard walled all round is,
when its floor is near the foot of the walls. A part that is nearly all of its
whole is not proposed again.

A part's volume is cut straight across where its neighbour begins, and each
side that cuts anything is then moved to a corner, a doorway or a change of
material close by, when that leaves less open (`snap`).

| Kind | What makes it one |
|---|---|
| bridge | It joins two parts, can be walked on, and has room or nothing under it |
| wall | Long and thin |
| tower | Taller than it is long |
| platform | Low and flat |

Backdrop is what players only look at. It is numbered apart, after the rest,
and only whole:

| Backdrop | When |
|---|---|
| A shell | No start, item, vehicle or control is in it, and seen level from eight ways round, `backs` of what shows is the back of a face |
| Far off | It is more than `far` from every one of those |

A mass that is mostly roofed rooms is never backdrop: rooms are seen from
inside. Two proposals that are nearly the same height, area and materials are
one, with the others counted. `--most` is how many of a level are kept, 24
unless it is given, as many parts of each, and a third as many of its
backdrop. The largest are kept, and `report.txt` lists the rest. The lengths
are in `find::Settings`.

`matter` tells terrain, plants, water and sky from what someone made, by the
material's name.

The folder must be outside the Git checkout: the pictures are the game's
geometry.

| File | What |
|---|---|
| `proposed.toml` | The proposals as recipe rows, to copy into the committed file (`find`) |
| `<level>-<bsp>.png` | The level from above with every volume outlined and numbered, then two pictures of each structure |
| `each/<key>.png` | The same two pictures, larger |
| `report.txt` | Each level's proposals with their sizes, holes, collision, pieces and what comes along, and each one left out |
| `holes.txt` | Each hole left open: where, how long, what was there and why nothing closes it |
| `materials.txt` | What each material was taken for, by area (`find`) |

| Picture | What it shows |
|---|---|
| From the front | What someone standing there sees, each material in its own texture's average colour, with the ground just round it |
| From higher up | Green where ground met it, red round each hole still open, blue the level's own pieces that close one |

`show` draws the rows of a recipe file the same way, just as they are, to
check a volume that was changed by hand.

## The cut

`take` keeps what is inside the volume and says what it did.

| Face | What happens |
|---|---|
| In a room, across a side of the volume | Split there. Position, normal, texture and lightmap coordinates are interpolated (`Taken::lightmap`, for a level read with `building::lit`) |
| Of a placed object | The object comes whole or not at all. One partly inside is listed in `straddling` |
| Ground, plants, water, sky | Left behind. Ground is counted, and comes along with `keep_ground` |

Two faces that share an edge are split at the same point to the bit, so the
cut opens no seam. Each edge a split made is a `CutEdge` with the volume and
the side of it that cut. An edge with the structure on both sides, where two
volumes meet, is not a cut edge.

## The ground line

`foot` measures where the level's ground went into the structure, and where
the two shared an edge. It is never drawn round the outline.

| Result | What |
|---|---|
| `line` | Every stretch ground met. Empty for what hangs in the air |
| `rims` | The stretches that close into a way round: the join for new ground |
| `loose` | Those that do not, with where and why |
| `bare` | Floor inside that was the ground itself and stayed behind |

A proposal's `ground` is the middle height of the line.

## Holes

`rim` finds every edge with no face of the structure on its other side.

| Edge | What becomes of it |
|---|---|
| Ground meets or hides it | Nothing: new ground does the same |
| Round a doorway | It stays open, for another room to join |
| Open in the level too | Nothing |
| The cut made it, or something left behind was there | A hole |

`close` closes a hole with whole pieces of the same level, as `building_kit`
fits them. A hole counts as closed only when nothing is open round it. Any
other is left and listed, with what was there and why nothing fits.

## Collision

A structure keeps the level's own collision, not one made from its picture,
so the ramp over a stair, the ladder and the low rail stay as they are.

| Solid face of the level | What happens |
|---|---|
| Of a placed object that comes along | It comes whole |
| Inside the volume, near a face of the structure | Kept, split at the volume's sides |
| Of ground, plants or water | Left behind and counted, unless `keep_ground` |
| Inside the volume, near nothing of the structure | Left behind and listed in `apart`: most are the walls that keep players in the level |

Each keeps its shader and its flags (two-sided, invisible, ladder, breakable).
A piece that closes a hole is solid as it is drawn: a piece has no collision
of its own.

| Problem | What |
|---|---|
| `open` | How much of what is drawn has nothing solid behind it |
| `open_objects` | The placed objects that are not solid at all |

## What comes along

Something placed in the level comes along when it is inside the volume, or
just past a side of it, and near a face of the structure.

| Comes along | Stays |
|---|---|
| Doors, lifts and switches | Where players start, flags, hills and bomb places |
| Teleporters | Weapons, equipment and vehicles |
| Scenery, crates, sounds and lights | Trees, bushes and rocks, listed in `nature`, unless `keep_ground` |
| Decals on a face of the structure | Decals on anything else |

Ladders are in the collision. Each thing keeps its tag, place, turn, size and
the other fields of its row. Two problems are listed: a teleporter whose
other end is somewhere else (`one_ended`), and a door, lift or switch in a
device group with one that is left behind (`parted`).

## Pieces

`pieces` splits a structure into walls, floors, roofs, stairs and the rest,
each with its role and its open edges, as
[the building tool](building-tool.md) reads a whole level. Each piece says
which faces of the structure it is made of, and `loose` counts those in none.

## The pack

```sh
h2 structures pack [LEVEL...] [--only <KEY>] [--data <DIR>] [--disc <ISO>]
```

`pack` cuts every structure of the recipe file, proposed or named, and writes
them as one package of the data directory. Studio lists it with the player's
other packages.

| File of `<data>/packages/disc-structures/` | What |
|---|---|
| `package.toml`, `package.lock` | The package, with `built_from_disc = true` |
| `structures.h2s` | The list: each structure's recipe, size, triangles, holes, collision and what comes along (`Index`) |
| `structures/<key>.h2s` | One structure: faces, materials, collision, things and ground line (`Packed`) |
| `pictures/<key>.png` | What someone standing before it sees |
| `textures/<hash>.png` | The materials' own pictures, each once however many levels use it |

A structure is kept on its own: its middle at the origin, the ground at height
0 and its front facing +x. `Packed::structure` gives its faces to
[the building tool](building-tool.md), for its walls, floors and roofs.

| Run | What it does |
|---|---|
| With no level or key | Builds the whole pack, and removes what the recipe file no longer has |
| With levels, or `--only` | Builds those and leaves the rest as it is |

A structure that a level of the player's own uses is built too, when it is not
in the recipe file: the level brings its recipe. The same disc and recipes
give the same bytes, and the list is in the recipe file's order whichever way
the pack was built. The command prints each structure's size, triangles, holes
closed and left, materials with no picture, and what is wrong with its
collision. A folder inside a Git checkout is refused.

## Built from your disc

A pack of structures is the disc's own geometry, so it stays with the player
who built it. Each file of it with geometry or a list in it begins with a
mark, 48 bytes that no other file has (`content::disc_mark::MARK`). A picture
has the mark in a chunk of its own and still opens as a picture. The package's
manifest says `built_from_disc = true`. The mark is in the bytes, so a copy, a new name or
another package keeps it: a package with one marked file in it is refused as
the pack itself is. A map built with a structure in it holds the mark too.

| Way out | A marked file or map | Code |
|---|---|---|
| Live: publish a package or a map | Refused by the client before anything is sent, and by the server | `live_proto::packages`, `cmd-live/src/live_maps.rs` |
| Live: any file sent to its store | Refused by the server as it arrives | `live-server/src/content.rs` |
| A lobby: the mods a joining player downloads | Left out of the list, and the host is told | `cmd-live/src/live_mods.rs` |
| Cloud saves | Left out, and the player is told; the server refuses it too | `cloud-saves`, `live-server/src/cloud_saves.rs` |
| Studio: export a package | Refused | `package_doc::exportable`, `package_doc/archive.rs` |
| Studio: Export map, `structure.export`, `tag.export` | Refused for the whole map | `studio/src/app/disc_mark.rs` |
| Studio: Extract | Structures and models are refused; sounds, bitmaps and text are written | `App::extract_stays` |
| Studio: live edits to a game on another machine | Refused, over the lab and over `tcp://` | `Play::map_refusal` |
| `h2 lab put` | Refused | `h2-lab/src/client.rs` |
| `h2 lab sync` | Refused when a file in any commit it would send is marked | `transfer::check_marks` |
| The player's own headset or Xbox | Allowed, with the mark | `Way::OwnDevice` |
| Save and Save as on this machine | Allowed, with the mark | `App::save_map_as` |

A `tcp://` game counts as the player's own when it is on this machine (a
headset over USB is) or at the address in `H2_XBOX`. A map that can't be read
to look for the mark is not sent. The mark is found in the middle of a file,
and in a PPF or IPS patch that cuts it into records.

**What a player can share** is the recipe: which structure, and where it
stands. A level stores a placed structure by its `key` and its place, never as
a copy, so the level can be published as it is. Whoever opens it builds the
structure from their own disc.

**What the mark does not stop.** It stops accidents and normal use. It does
not stop someone who edits the bytes on purpose, packs a file into a zip first
or sends one by a program of their own. A `git push` is not looked at.

## Rules and limits

- The crate reads no file and starts no thread, and builds for wasm32.
- A prism is upright, so a structure under an overhang of another needs its
  own `to` height or a `leave` volume.
- A mass is parted as seen from above, so two floors of one building are one
  part. A person cuts those by hand in the file.
- A material whose name says nothing is taken as built. The level's `ground`
  and `built` words correct it.

## Not verified

- How well the default lengths fit the disc's levels.
- That each level's materials are told apart rightly.
- How near a solid face must be to be the structure's (`collide::ITS_OWN`).

## Related

[Buildings from the game's own pieces](building-tool.md),
[Retail interiors](../studio-director/retail-interiors.md),
[Retail ground](../studio-director/retail-ground.md).
