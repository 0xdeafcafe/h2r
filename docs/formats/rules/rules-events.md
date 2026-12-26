# Rules events: "when this, do that" as a list and as source

Status: Partly built. The document, its source form, its checks and a level's names are built, and Studio edits the list ([events.md](../../apps/studio/events.md)); no list has been played in a running game.
Code: `crates/formats/rules/src/events/` (`EventList`, `write`, `read`, `check`, `build`, `Resolver`), `crates/tools/scenario-edit/src/event_names.rs` (`LevelNames`). Tests: `rules::events::tests`, `scenario_edit::event_names::tests`, `crates/extensions/game-rules/src/rules/runtime/tests/events.rs`, `volumes.rs` beside it.
Switch: none.

An event is a trigger, conditions, a delay, how often it happens and its
actions. A list of them is one block at the end of a game type script, and
the block reads back as the same list. The rule that must hold: neither
way loses anything, so a line the list has no row for stays as script and a
change the list cannot show is refused.

```text
 EventList            write(base, list, level)            the .rules file
+--------------+     ------------------------->     +------------------------+
| Gate opens   |                                    | rules "Arena" 1        |
|  when ...    |                                    | ...           the base |
|  if ...      |                                    | // ---- events ----    |
|  after 5 s   |                                    | on enter(yard, o) {    |
|  once        |     <-------------------------     | ...                    |
|  do ...      |            read(source)            | // ---- end of events  |
+--------------+                                    +------------------------+
        ^ Finding: event, part, problem <-- check: the compiler's errors
```

## How it works

### What an event holds

| Part | Choices |
| --- | --- |
| Trigger | enters or leaves an area (any player, a team, anything, one object); squad down; squad below n; switch pressed (by a team); object destroyed; timer; objective set; round start; another event starts it |
| Conditions, all must hold | squad below or at least n; players in an area; object still standing; another event has or has not happened; a chance in a hundred; a test in the rules language |
| Delay | a time; the trigger is not heard again while it runs |
| How often | once, once a round, each time |
| Actions, in order | see the next table |

### What runs where

"In a test" is `h2 rules run`; "in a game" is the host in
`crates/extensions/game-rules`.

| Part | In a test | In a game | Written as |
| --- | --- | --- | --- |
| areas, timer, round start | yes | yes | `on enter`, `on leave`, `on timer`, `on round_start` |
| object destroyed | yes | yes | a poll of `object_health` in `on tick` |
| objective set | yes | yes | a one-tick timer the setting action starts |
| switch pressed | yes | yes | `on press` |
| squad down, squad below, squad counts | yes | yes, for the level's own squads and a Firefight kit's | `on squad_dead`, a poll of `squad_alive` |
| open or close a door | yes | yes: the map's own door by its machine, any other object by putting it out of the way | `set_open` |
| lock a door, take its lock off | yes | yes | `set_open`, `set_locked` and a flag each opening event reads |
| send a lift part of the way, 0 to 100 in a hundred | yes | yes: the map's own machines | `set_position` |
| move any other object to another thing's place | yes | yes | `move_to` |
| message, objective | yes | yes | `message`, `objective` |
| music, a sound | yes | yes, when the map has the tag | `music`, `music_stop`, `sound_to_all`, `sound_at` |
| set the time of day | yes | yes | `set_time_of_day`, `reset_time_of_day` |
| remove an object | yes | yes | `delete` |
| spawn a squad of the level's own, with an order or without | yes | yes, when the level has the squad and the order | `spawn_squad`, `order_squad` |
| give a squad an order of the level's | yes | yes, when the level has it | `order_squad` |
| spawn a squad or a wave of the Firefight kit | yes | yes, on a map with a kit | `place_squad` |
| remove a squad | yes | yes | `erase_squad` |
| script lines | yes | what they call | themselves |
| a squad by drop ship | yes | yes, on a map whose Firefight kit parks the class's ship | `drop_squad` |
| title | yes | yes | `title` |
| checkpoint | yes | yes: each player's own spawns, and nothing else is saved | `set_checkpoint` |
| damage an object | yes | yes | `damage` |
| cinematic | yes | yes, when the map has it and it changes only the picture | `play_cinematic` |
| start another event, at once or later | yes | yes | a timer of the started event, `gate_opens_start = 5s` |
| wait, between two actions | yes | yes | a timer of the event, and a handler that goes on |

Everything a list can hold runs in a match:
`crates/extensions/game-rules/src/rules/runtime/tests/events.rs` holds the
host to it. What the loaded map lacks is said at the script's start, or as an
error of the action in `rules.state`.

### The block

```text
// ---- events ----
requires hud.message, objects.move
label yard: zone = "yard" // area yard "Yard"
label main_gate: object = "main_gate" // machine main_gate "Main gate"

// event gate_opens "Gate opens"
global var gate_opens_done: bool = false
global var gate_opens_wait: timer
on round_start { gate_opens_wait = 0s }
on enter(yard, o) {
    if let p = player_of(o) and p.team == team 1 and not gate_opens_done and gate_opens_wait == 0s and
        random(100) < 40 {
        gate_opens_wait = 5s
    }
}
on timer(gate_opens_wait) {
    gate_opens_done = true
    set_open(main_gate, true)
    message(all, "Go")
}

// ---- end of events ----
```

- Names stay in comments: the kind, the word and the name the level or the
  list has. A word is the name's letters and digits, with a number when the
  script round the block has that word (`Words`).
- A squad of the level's own has a comment alone,
  `// own_squad hall_elites "hall_elites"`: each line that uses it has its
  name, `level_squad("hall_elites")`.
- `requires` lists only what the script does not ask for already, and a
  thing the script has its own label for uses that label.
- Several events answer one trigger with a handler each, which run in the
  list's order
  ([rules-language-types.md](rules-language-types.md), "Handlers by label").
- Script lines that would read as something else stand between
  `// script` and `// script end`. Indentation inside them is the
  writer's; line breaks and comments are kept.

### One thing after another

| To have | Use | Written as |
| --- | --- | --- |
| the actions under a point come later | `Wait` | `gate_opens_then1 = 3s`, and the rest in `on timer(gate_opens_then1)` |
| another event happen next, with its own conditions and how often | `Start`, to an event whose trigger is `Started` | `reward_start = 5s`, heard by `on timer(reward_start)`; `1t` for at once |

- An event is not heard again between its start and the last of its actions.
- A `Start` of an event that is about to start waits from the later time.
- An event starts itself again only with a time to wait.
- The player who set an event off is known after its waits, and the rest of
  the event does not happen when that player has left. A started event has
  no player.
- A new round forgets what is waiting. A started event's timer is declared
  and reset over every event, so one that starts it as the round starts does
  so after the reset.

### Names of the level

A list holds the level's own name for a thing and never a label.
`Resolver::find` answers with a `Thing`: its `Kind` and the label the map
gives it. `write` asks it for every name, so a changed label needs no change
to the list. A `BTreeMap<String, Thing>` is a resolver, and `LevelNames` is
the one of an open scenario, below.

| `Kind` | What it is | An event may |
| --- | --- | --- |
| `Machine` | a door or a lift of the map | open, close, lock and send it part of the way; and what it may do with an object, but for Move |
| `Object` | a switch, a crate, a vehicle | move, damage and remove it, and use it as a barrier with a door's actions |
| `Area` | a trigger volume, or a netgame flag's area | hear who enters and leaves, and move or sound something there |
| `LevelSquad` | a squad the level's maker placed, by its name | spawn it as the level has it, give it an order, count and remove it |
| `Squad` | a squad of the Firefight kit, by its slot | spawn a class of the kit in it at a place, give it an order, count and remove it |
| `SquadPlace` | many things of one label | place a squad at them, in turn by its slot |

A squad of the kit is placed at an object, a machine or an area too. One of
the level's own stands at its own starting locations, so a list says neither
who comes nor where:

```text
{"spawn_squad": {"squad": "hall_elites", "order": "hold_hall"}}
  spawn_squad(level_squad("hall_elites")); order_squad(level_squad("hall_elites"), "hold_hall")
```

With no order it goes by the one the squad has in the level. An order is
found by its name too, and `Resolver::has_order` says whether the level has
it. How the host brings the squad out is
[rules-engine-host.md](rules-engine-host.md), "The host runtime", "Squads".

A person picks "move" and names the thing. `Action::moving` then gives Go to
for a machine, to the end of its way, and Move for the rest. A Move of a
machine is refused:

```text
event "Gate opens", action 1: "Lift" is a door or a lift, and it goes along its own way: use Go to and not Move
```

**An open scenario.** `LevelNames::of(&scenario)` reads the names as they are,
edits not saved yet among them, by the census the game's host reads a map
with (`forge_doc::labelled`):

| In the scenario | Its name in a list | `Kind` |
| --- | --- | --- |
| a machine on a position group | its object name | `Machine` |
| any other named object, a machine on no group among them | its object name | `Object` |
| a netgame flag that some setting of its game type uses | its type's label, such as `ctf_flag_spawn` | `Area` |
| a trigger volume with a name | its name | `Area` |
| two things or more of one label | the same | `SquadPlace` |
| a squad `ff_slot_00` to `ff_slot_15` of the Firefight kit | `ff_slot_00` | `Squad(0)` |
| a trigger volume that moves with an object, switches the level's parts, has no size or has the name of another thing | not offered | none: `Resolver::why_not` says why |
| any other squad with a starting location | its name | `LevelSquad` |
| a squad with no starting location, one the kit keeps for itself (`ff_class_`), one with the name of a squad before it | not offered | `Resolver::why_not` says why |
| a squad group, a device group, a name with a character no label has | not offered | the same |

A thing with no name is not in the list. A name that is not offered is a
finding that says what it is:

```text
event "In", trigger: "lift_top" is a trigger volume that moves with an object, and an area of an event stands still
```

### Findings

`check` gives every problem as a `Finding`: the event's place and name, the
part (trigger, condition n, action n) and the problem. The compiler's
errors are put at the part whose line has them.

```text
event "Gate opens", action 2: the level has nothing named "main gate". Did you mean "Main gate"?
```

### Reading a changed block

| Change by hand | What `read` does |
| --- | --- |
| a number, a time, a text, a name comment | the list has the new value |
| an action line the list has no row for | an `Action::Script` |
| a remark on an action's line | the line is an `Action::Script`, remark and all |
| a condition added with `and` | a `Condition::Script` |
| an event's state, header or an `or` in its test | `Changed`, at the event |
| a line outside every event | `Stray` |
| the end line gone | `NoEnd`, and `write` refuses too |

`read` writes each event again from what it read and compares the two
token by token, times and numbers by value. The first difference is the
`Changed` line.

## Rules and limits

- `write` replaces the block that is there. Read it first to keep changes
  made by hand.
- A script with `uses` holds no events: its handlers are the built-in
  game's.
- The map's own doors and lifts go by their machines, at their own speed and
  along their own way, as a switch sends them. Machines on one device group
  go, and are locked, together.
- A lock closes the door first. Then no switch, no player who walks up to it
  and no event opens it, until an event takes the lock off or the round ends.
- A door an event opened stays open until an event closes it. The map's
  automatic doors then open for whoever is near again.
- An object that is no machine is a barrier to a door's events: it is put 64
  units below its place, and back. It has no way of its own, so sending it
  part of the way is refused in the game's log.


What stays, and what a player who comes in sees. The script runs on the
host alone, so it ends when the host leaves:

| | The host leaves | A player joins | The script is reloaded | The round ends |
| --- | --- | --- | --- | --- |
| Doors, lifts | stay as they stand | are sent as they stand | stay as they stand | go back to where the map starts them |
| Locks | come off | hold: only the host opens a door | hold when the script still locks, else come off | come off |
| Squads | end with the script | are sent | stay when the script still uses squads | are removed |
| Drop ship | one that is out stays where it was | is sent where it is | finishes its trip when the script still uses squads, else is parked | is parked, and the squads that wait for it are forgotten |
| Objective | ends with the script | is sent | carries on | is cleared |
| Title | ends with the script | one that is over is not shown | has nothing to keep | has nothing to keep |
| Cinematic | plays to its end on each machine | one that is on is not shown | plays on when the script still plays cinematics, else is ended | is ended as the next one starts |
| Checkpoint | ends with the script | the player starts near a team-mate's place | carries on | ends |

- When a script stops in the middle of a match its locks come off, its squads
  are removed and the map's automatic doors close.
- "Object destroyed" needs the object's health to have been seen above 0
  first, and is at most a tick late.
- `Happened` holds until the asked event's own reset: the round for once a
  round, the match for the others.
- A script line may use a word of the block. Renaming the thing changes the
  word, and the compiler then reports that action.
- A sound that has started cannot be stopped; music can.
- A checkpoint is where each living player stood. They spawn near it until
  the round ends or another one is made; the doors, the squads and the score
  stay as they are.
- Damage is a part of a full body, 1 to 100 in a hundred, and leaves the
  shield. A player's health starts to come back, as after any wound. An
  object with no health is refused in the game's log.
- A squad `ff_slot_` is of the map's Firefight kit, with its classes and its
  16 slots. A map with no kit, or without a class the list names, does not
  start the script and says which. A match holds 32 actors at once, so a wave
  is at most 32 and one past what is alive is refused in the game's log.
- A list names at most 16 of the level's own squads. One comes out with its
  Normal count. A drop ship brings only the kit's.
- A cinematic is named by its script: 1 to 31 letters, digits, `_` and `-`,
  a letter first. The match goes on under it. Players cannot move while it
  plays and can be hurt, and every shot in the air is gone as it starts.
- A cinematic that makes, moves or animates something is refused in a match:
  each player's game would do it on its own.
- A drop ship is a Phantom for the Covenant's classes and a Pelican for the
  marines'. The Flood has none. A class with no ship on the map does not start
  the script. The trip in takes 8 seconds, and those the ship has no seat for
  land on foot as it unloads. The ship is gone 10 seconds later, and a squad
  sent for while it is out waits its turn.
- A trigger volume is the map's own box, tilted or not, and a player is in it
  when the middle of its body is, as in the game's scripts. A squad or a thing
  sent to one goes to its middle, or 3 world units over its bottom in a taller
  one.
- The game holds no names of trigger volumes, so the host reads them from the
  map's file. A list that names one does not start where the file cannot be
  read.
- A squad of the kit guards where it stands and fights what it sees. A script
  line `hunt(squad(w))` sends it at the players.

## Not verified

- `LevelNames` on a retail level: its tests use an invented one.
- No list has been played in a running game.
- A list of more than a few dozen events against the tick budget: each poll
  runs every tick.

## Related

- [rules-language-types.md](rules-language-types.md): the types and handlers the block uses
- [rules-world-api.md](rules-world-api.md): doors, movers, music and the time of day
- [match-time-of-day.md](../../extensions/game/match-time-of-day.md): the sun an event sets
