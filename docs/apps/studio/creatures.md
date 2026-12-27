# Creatures: flocks and herds in a level

Status: Built. No level with flocks made here has been played.
Code: `crates/apps/studio/src/app/creatures.rs` (`App::creature_apply`), `app/creatures/life.rs` and `steer.rs` (the preview), `app/creatures/file.rs` (the package and the play copy), `app/browser/flocks.rs` (what a page keeps), `viewport/creatures.rs` (the picture), `ui/screens/world/creatures/` (the bar and the panes), `api/creatures.rs` (the calls). The document is [creatures-document.md](../../tools/scenario-edit/creatures-document.md). Tests: beside each, and `api/tests/creatures_tests.rs`.
Switch: none.

A flock is a group of one creature that comes, goes about and leaves: birds, fish,
a herd, a swarm. The Creature tool (E) puts them in the open level, shows them
going about, and has what they do as a graph. It adds no behaviour to the game:
every number is one the game's own flock step reads.

```text
 Creature tool, its panes, creature.*
          |  CreatureAction
          v
 App::creature_apply --> the level's flocks --> Save: levels/<map>.creatures.toml
          ^                    |                Play: the play copy has them
          |                    v
     what is picked      steer.rs, 30 steps a second --> level.life --> the World
```

## The tool

```text
 [flock][comes from][goes to][area] | [move][turn][size] | snap | [going about]
 +--------------------------------------+  +-- Flock ------------------+
 | the World                            |  | Name, Creature [picture]  |
 |        +- - - - - - - - +            |  | How many                  |
 |        :  o->    ~ ~    :            |  | Where they stay           |
 |        :      ~ ~    (o):            |  | Come from, Go to          |
 |        +- - - - - - - - +            |  | What they do              |
 +--------------------------------------+  | In the game               |
 | What they do (the graph)  | Flocks   |  +---------------------------+
 +--------------------------------------+
```

| In the bar | A press on the level then |
|---|---|
| New flock | a drag draws the area of a new one. A press gives it a small one. On a flock, picks it |
| Comes from | adds a place the picked flock comes in |
| Goes to | adds a place it goes to, and turns its **Go to an end** on |
| Where they stay | a drag draws its area again |
| none (pressed again) | only picks |

A new flock comes in at the middle of its area. One that passes through comes in
at one side and has an end at the other.

### On the picture

| Drawn | Is |
|---|---|
| a box, with the flock's name | where it stays: a trigger volume of the level |
| a dot with an arrow | where some come in, and the way they start off |
| a ring | where they go, and are gone |
| the creature's model | one of them. A mark stands for one whose model the open level does not have |

| Hand | Does |
|---|---|
| Drag a dot or a ring | carries it over the ground. Escape puts it back |
| Move, Turn, Size | the gizmo on the area; Move on a place, Turn on one they come from |
| F, Delete, Cmd+D | goes to it, takes it out, puts one like it beside it |
| Escape | drops what is picked, then puts the tool away |

They go about while the tool is in hand and **Going about** is on. With another
tool in hand they stand as they are after 10 seconds, so a picture taken twice is
the same. A number dragged while they move is seen at work at once.

### The behaviour graph

```text
 +-- Neighbours --+      +-- Stay together --+      +-- Turn --------+
 | As far as    4 |--+-->| Strength      0.6 |----->| Stay together  |     +-- Deer --+
 | To each side   |  |   | Not within      1 |      | Go the same way|---->| [picture]|
 +----------------+  |   +-------------------+   .->| Wander         |  .->|          |
                     |   +-- Wander ---------+   |  +----------------+  |  +----------+
                     '..>| Strength      0.3 |---'  +-- Speed -------+--'
                         +-------------------+      +----------------+
```

| Do this | And the flock |
|---|---|
| Drag a number | goes about by it. One undo step for one drag |
| Take a line off a rule, or **Stop it** | stops doing that. The node stays, and joined again it is as strong as it was |
| Pull a line out of a place on **Turn**, or **Add a rule** | starts doing that, with the numbers of a way of going about that has it |
| Delete a node | is without the rule |
| Press a number | shows its field in the Flock pane |
| Press the creature | opens its own tag |
| **Like** | takes all the numbers of one way of going about |

| Rule | They |
|---|---|
| Keep going | keep to the way they go |
| Stay together, Go the same way, Keep apart | go by the others they see |
| Wander | drift off now and then |
| Fly level | stop climbing and diving. Only what flies |
| Flee | turn away from players and loud noises, and hurry |
| Go to an end | make for one of the flock's ends |

What each does in the game, and in which order, is in
[the document's page](../../tools/scenario-edit/creatures-document.md#what-the-game-does-with-a-flock).

### The Flock pane

The same flock as rows: its name (what a script calls it), its creature, how
many, its area, its places, and its rules as ticks with the numbers of the one
picked in the graph. What is wrong is said at the top, and as a count in the
status bar: no place to come from, an end no rule makes for, an area that is
gone. With no flock picked the pane has what the next one is.

The Flocks pane lists every flock of the level, with a search.

### What they are

The creature is picked by its picture: those of the open level, then those of the
other levels on the player's disc. One of another level is brought in as any
object is ([level-palettes.md](level-palettes.md)), and a level with no creatures
of its own can take them that way.

**Open its model** opens the creature's tag, where the Model and Material screens
change its shape and its look. That is a change of the creature, for every flock
of it.

## Kept and played

| When | What happens |
|---|---|
| Save | the flocks go into the edit target as a `creatures` item, once they differ from the map's own. Its areas are the [level document's](../../tools/scenario-edit/level-document.md) |
| Open | the document in the package takes the place of the map's flocks. One that does not open is left alone, and the tool says why it can change nothing |
| Play | the play copy has the flocks as they are, saved or not. The game reads them as the level loads, so a change needs a new copy |
| A map saved as a file of its own | has no flocks of ours: the tool is refused there |
| Forge | the tool is off: a map variant holds no creatures |

## In a browser

The tool, its panes and the preview are the ones here. What differs:

| Part | In a page |
|---|---|
| Kept | the flocks are written as they change (`app/browser/flocks.rs`), to the documents Save writes here: `levels/<map>.creatures.toml` in the package that has some for the map, else in the one saves go to, and `levels/<map>.level.toml` with the level's volumes and no other edit (`Scenario::volumes_doc`). Both are over the level again when it opens. A package whose level document has more than volumes in it is refused, as a page would lose the rest |
| A patched copy | has the boxes the flocks stay in and not the flocks. Saving one says so |
| The level opened from such a copy | keeps its own flocks: the documents are for the disc's level, so the tool is off there and says why |
| Creatures of other levels | not offered: a package brings one in |
| The picture | a creature is a mark, and its card has the tool's icon |
| The structure a new flock is in | by the bounds of the structures' collision (`app/browser/structures.rs`) |

## Interfaces

| Call | Does |
|---|---|
| `creature.list` | every flock with its box, places, rules, numbers and problems |
| `creature.kinds` | the level's creatures, the ways of going about, the rules and the numbers with their units |
| `creature.select {flock?, source?, sink?, show?}` | picks one, or nothing |
| `creature.edit {op, ...}` | `add`, `set`, `source`, `sink`, `remove`, `copy`, each one undo step |
| `creature.tool {placing?, creature?, manner?, moving?}` | what the next press puts down |
| `check.run {what: "creatures"}` | what keeps a flock from doing in the game what it says |

`creature.edit` says a box by the middle of its floor, its size along, across and
up, and its yaw. Every yaw is in radians, and a number is in the unit
`creature.kinds` gives it: `angle` in degrees. A `set` that is refused changes
nothing. One that gives a box to a flock that stays in none adds a trigger
volume, which is an undo step of its own.

```json
{"op": "add", "manner": "herd", "box": {"at": [0, 0, 0], "size": [12, 10, 4]}}
{"op": "set", "flock": 0, "rules": {"danger": true}, "numbers": {"wander": 0.3}}
```

## Limits

The game has none of these, so the tool does not offer them:

| Not in the game | What there is |
|---|---|
| a path to follow | places to come from and to go to |
| chasing, perching, feeding, resting | the eight rules |
| behaviour that changes with time or place | a script starts and stops a whole flock |
| more than 10 flocks in one structure at once | an eleventh is refused |

The preview is not the game:

| In the preview | In the game |
|---|---|
| each stands in its model's rest pose | it is animated |
| nothing frightens them | players and loud noises do |
| all flocks go about | only in parts of the level that are active, and one that waits for a script waits |
| they go through walls and each other | the game's own physics moves them |
| what walks and has no speed in its tag goes 0.6 units a second | its speed is from elsewhere |
| one of another level is a mark until the level's copy has it | it is there |

The tool:

- Where nodes were dragged to is kept while the screen is open, not in the
  document.
- End does not drop a flock's places to the ground.
- Every step of the preview has the picture's process place all the level's
  objects again (`level.life`, [level-view.md](level-view.md#interfaces)).
- In a browser, see [In a browser](#in-a-browser).

## Not verified

- A flock made here, in the running game, and in a multiplayer level: the disc's
  flocks are all in the campaign.
- The preview beside the game's own flocks.
- What `level.life` costs on a full level.

## Related

- [creatures-document.md](../../tools/scenario-edit/creatures-document.md): the file, and what the game does with a flock.
- [encounters.md](encounters.md): squads, which fight. A flock's creatures have no AI.
- [design/world.md](design/world.md): the World's other tools.
