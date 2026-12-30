# Buildings from single pieces

Status: Built.
Code: `crates/tools/building-rooms/src/doc.rs` (`Building`), `crates/tools/building-rooms/src/stood.rs` (`Stood`), `crates/tools/building-rooms/src/offer.rs` (`Search`), `crates/tools/building-rooms/src/clash.rs`, `crates/tools/building-rooms/src/put.rs`, `crates/tools/building-rooms/src/fill.rs` (`Filling`), `crates/tools/building-rooms/src/check.rs`, `crates/tools/building-rooms/src/body.rs` (`Body`), `crates/tools/level-read/src/rooms.rs` (`Pieces`). Tests: each module's own.
Switch: none.

`building-rooms` puts a building together from the single pieces of one style
round named rooms. It reads no files: the caller hands in the pieces as a
`building_kit::Library`, whose `fit` says what closes an edge
([pieces and modules](../building-kit/building-pieces.md)). The Building tool
is its page ([from single pieces](../../apps/studio/building-tool.md#from-single-pieces)).

## How it works

```text
 Building (the file) + Library ─> Stood: pieces where they stand, and the edges left open
                                    │ pick one
                                    ├─> Search: pieces that fit ─> put ─> Building
                                    ├─> Filling: every open edge, by a seed ─> Building
                                    └─> Body: its faces ─> checks, picture, level
```

### The file

`<name>.building.yaml` begins with `made: pieces`, which a building of whole
structures does not have (`Building::is_one`). It holds the style, the shape,
the floors, the rooms and the pieces: each by the name of its module, where
it stands and which room it belongs to. It holds no geometry. A module's
name is made of its own faces, so the same disc gives the same building
again. A piece the disc does not have is an error that names it.

A room is a box with a name. The box says where a new piece belongs and how
far filling goes; it builds nothing.

### Open edges

An edge of a piece is open where no neighbour's edge lies along it
(`Stood::open`). Each has a key, `piece.join`, and a name by room and side,
such as `great_hall, east`. +y is north.

### What fits

`Search` goes through the library a few pieces a step, so a window can show
the first at once. The piece the level itself had at that edge is tried
first. An offer is one kind of piece with every way it goes there. Three
things keep a piece out:

| | |
|---|---|
| Its edge does not meet the open one | `building_kit::fit` refuses it, and the nearest reason is what an empty list says |
| It would run through what stands there | `clash::is_blocked` |
| It is a lamp | Filling puts none. A person may |

`offer::begin` lists what can begin an empty room: its floors first.

### Filling

`Filling` closes the lowest open edge, then the next, until none is left that
something fits. A seed draws which of the good fits is taken. What it puts is
marked `filled`: another seed replaces those and keeps what a person put.
A room's `ways_in` and the building's `broken` share weigh doorways and
broken pieces. A piece stays inside its room's box, and an edge nothing fits
stays open: no cap is made up.

At the end `tidy` takes back what did not help. A piece and all that was put
on from it go together, unless the open edges are longer without them. The
tops of walls round a room under the sky do not count as open.

With `sides: mirrored` a piece put on one side is put on the other too, when
its module may be mirrored. It holds for pieces put from then on.

### Checks

| Check | Is worked out from |
|---|---|
| Open edges | `Stood::open` |
| Every room can be reached | a walk over the building's own faces from the ground outside to a floor of the room, or to a place under its roof (`building_chunks::walk::reached`). A room with neither is its bare ground |
| A Warthog fits the entrance | the clear width and height of its doorways against the Warthog's |
| One style | each piece's level against the style's |
| Triangles | shown over the 32,767 a level holds |

Whether bots can walk a building is not checked here: that needs the level it
stands in.

## Related

[The Building tool](../../apps/studio/building-tool.md),
[buildings from whole structures](../building-chunks/building-chunks.md),
[structures](../../apps/studio/structure-pack.md).
