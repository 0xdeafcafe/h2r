# The creatures document

Status: Built: a level's flocks are read, edited as undo steps, kept in a document and built into the map. Studio's tool for them is [creatures.md](../../apps/studio/creatures.md).
Code: `crates/formats/content/src/creatures_doc.rs` (`CreaturesDoc`, `Flock`, `NUMBERS`, `Rule`, `MANNERS`), `crates/tools/scenario-core/src/scenario/flocks.rs` (`FlockState`), `crates/tools/scenario-edit/src/session/flocks.rs` (`Session::edit_flocks`), `crates/tools/workspace/src/creatures_item.rs` (the build). Tests: beside each.
Switch: none.

A flock is a group of creatures the game makes come, go about and leave: birds
over a beach, fish in a pool, a herd in a field. The document holds the flocks
of one level as a file of ours in a package, and the package build puts them in
the map's scenario.

```
 package                            build                             game's map
 -------                            -----                             ----------
 levels/<map>.creatures.toml  -->   name each creature's tag    -->   scnr +0x350  the flocks
 (kind = "creatures")               write sources, sinks, names        in place of the map's own
```

They are not in the [level document](level-document.md), which a flock depends
on: the area it stays in is one of the level's trigger volumes, and those are
the level document's. Where there is no other edit to keep, a level document of
the volumes alone goes beside it (`Scenario::volumes_doc`, the browser's Studio).

## The file

```toml
version = 1
map = "example"
scenario = 'scnr:scenarios\test\example'

[[flock]]
name = "gulls"
creature = 'crea:objects\test\gull'
bsp = 0
area = 2
flags = 2
count = [4, 9]
from = [
  [1.5, 2.0, 0.25, 0.0, 0.0, 1.0, 1.0],
]
to = [
  [9.0, 0.0, 1.0, 2.0],
]
numbers = { rate = 1.0, forward = 0.5, throttle = 0.75, max_throttle = 1.0 }
```

It holds **every** flock of the level, the map's own as well. While they are
the map's own there is no document. One with no `[[flock]]` leaves the level
with none.

| Key | What it says | Left out |
|---|---|---|
| `name` | what scripts call it, up to 31 letters, digits and underscores | needed; may be `""` |
| `creature` | the creature's tag, `crea:<path>` | none, and the game makes no flock |
| `bsp` | the structure it is in, by its number | 0 |
| `area` | the trigger volume it stays in, by its number | it stays in none |
| `flags` | 1: held inside the area's walls. 2: none come until a script starts it | 0 |
| `count` | the least and the most there are | needed |
| `from` | where they come in: x, y, z, yaw, pitch, radius, weight (radians) | they come from nowhere |
| `to` | where they go: x, y, z, radius | no end |
| `numbers` | how they go about, by the names below | each is 0 |

| Refused | Limit |
|---|---|
| flocks in one structure | 10, the most the game runs at once |
| creatures in one flock | 128 (the disc's largest has 60) |
| places one flock comes from, or goes to | 64 each |

## What the game does with a flock

Read from the retail executable. **E**: from its code.

| Step | What happens | Where |
|---|---|---|
| Load | a pool of ten flocks is filled as a structure loads. One with no creature is left out. One with flag 2 waits for `flock_start` | E `0x2930c0`, `0x2a6200` |
| Coming in | up to `rate` a second until `count`'s most is reached, only from a source in a part of the level that is active. By `weight`, or evenly when all are 0 | E `0x293130`, `0x293b30`, `0x2938c0` |
| Where | anywhere in a cube of `radius` about the source, facing its yaw. What walks keeps the source's height | E `0x293b30` |
| Going about | each tick the rules below pull at each creature, in their order | E `0x294380` |
| Leaving | within an end's `radius` (0 counts as 1), or 3 s after its part of the level stops being active | E `0x294380`, `0x293130` |

A creature has a budget of 3 to spend on its rules each tick. A rule late in the
order gets what is left. It turns once enough was spent (`turns_over`; while it
is turning, 0.7 of that), and else goes straight on.

| Order | Rule | Numbers | At |
|---|---|---|---|
| 1 | keeps the way it goes | `forward` | `0x3c` |
| 2 | wanders | `wander`, changed after `wander_low` to `wander_high` seconds | `0x74`, `0x78` |
| 3 | turns back from the area's walls, over all the rest near them | `margin` (0 counts as 1) | `0x08` |
| 3 | flies level, when no wall turns it | `level`; what walks has no such rule | `0x48` |
| 4 | flees players and loud noises, and hurries | `danger`, `danger_within` (0 counts as 3; none at twice that) | `0x70`, `0x6c` |
| 5 | keeps apart from a neighbour that is too near | `apart`, `apart_within` | `0x44`, `0x38` |
| 6 | goes the way its neighbours go | `align` | `0x40` |
| 7 | makes for the middle of its neighbours | `middle`, `middle_near`, `middle_far` | `0x5c`, `0x60`, `0x64` |
| 8 | makes for the end it was given when it came | `sink` | `0x4c` |

| Other numbers | What they do | At |
|---|---|---|
| `sees`, `angle` | a neighbour is one nearer than `sees` and within `angle` (radians) of straight ahead | `0x34`, `0x50` |
| `throttle`, `max_throttle` | the part of the creature's own speed it goes at, at ease and in a hurry: frightened, or left behind by the others | `0x54`, `0x58` |
| `rate` | how many come each second. 0 counts as 1 | `0x1c` |
| `size_low`, `size_high` | the sizes they come in; used only when both are above 0 | `0x20`, `0x24` |

Speed and turning are the creature's own, in its `crea` tag: whether it flies
(`+0xd4`, bit `0x10`), its flying speed (`+0x14c`) and its turn (`+0x15c`).

`Rule` groups the numbers by rule, its strength first: a flock without a rule
has that strength at 0. `MANNERS` are five sets of numbers to start from (birds,
fish, herd, swarm, passing through). They are this project's own.

### What it does not do

| Not in the game | What there is instead |
|---|---|
| A path to follow | places to come from and places to go. A creature is given one end, at random, as it comes |
| Chasing, perching, resting, feeding | none of it |
| A behaviour that changes with time or place | a script can start and stop a whole flock, and nothing else |
| A pitch for a source | the number is there and is not read |

## Editing

| Part | How |
|---|---|
| One step | an edit makes a whole new list of flocks (`Op::Flocks`), so undo puts all of them back. A drag's edits merge into one step by their key |
| The area | `Session::flock_area` moves the flock's trigger volume, or gives it one. `Session::add_flock` adds both as one step |
| A volume that goes | refused while it is a flock's area. The flocks follow when another volume takes its number |
| A save of the whole map | does not write flocks: `Session::edits_beyond_lines` names them `creatures` |

## In the build

| Step | How |
|---|---|
| Order | after every other item and the level document, so a creature an earlier item adds and a volume the level adds can be named |
| The flocks | the whole block at `+0x350` is replaced, with its sources, sinks and names |

| Refused | What is said |
|---|---|
| a second creatures document for the map | the package that has the first |
| a creature the map does not have | the flock and the creature's tag |
| an area the map does not have | the flock, its area and how many the map has |

## Not verified

- A map built with one of these, in the running game.
- Whether the game runs flocks in a multiplayer level: the disc's flocks are
  all in the campaign.
- `count`'s least: nothing was found that reads it.
- The build on a disc map: the tests use an invented level
  (`the_flocks_of_a_document_are_the_built_maps`).

## Related

- [creatures.md](../../apps/studio/creatures.md): the Creature tool, its graph, the preview, the play copy and the calls.
- [level-document.md](level-document.md): the placements and trigger volumes.
- [plants-document.md](plants-document.md): the other document beside it.
- [Halo 3's creatures and flocks](../../games/h3/scenario.md#creatures-and-flocks): what the importer makes of a Halo 3 flock.
