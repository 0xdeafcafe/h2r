# Rules events: "when this, do that" as a list and as source

Status: Partly built. The document, its source form and its checks are built; no editor shows the list, no level answers its names, and two actions have no words in the language.
Code: `crates/formats/rules/src/events/` (`EventList`, `write`, `read`, `check`, `build`, `Resolver`). Tests: `rules::events::tests`, `crates/extensions/game-rules/src/rules/runtime/tests/events.rs`.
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
| Trigger | enters or leaves an area (any player, a team, anything, one object); squad down; squad below n; switch pressed (by a team); object destroyed; timer; objective set; round start |
| Conditions, all must hold | squad below or at least n; players in an area; object still standing; another event has or has not happened; a chance in a hundred; a test in the rules language |
| Delay | a time; the trigger is not heard again while it runs |
| How often | once, once a round, each time |
| Actions, in order | see the next table |

### What runs where

`support()` on `Trigger`, `Condition` and `Action` answers this. "In a
test" is `h2 rules run`; "in a game" is the host in
`crates/extensions/game-rules`.

| Part | In a test | In a game | Written as |
| --- | --- | --- | --- |
| areas, timer, round start | yes | yes | `on enter`, `on leave`, `on timer`, `on round_start` |
| object destroyed | yes | yes | a poll of `object_health` in `on tick` |
| objective set | yes | yes | a one-tick timer the setting action starts |
| switch pressed | yes | yes | `on press` |
| squad down, squad below, squad counts | yes | yes, on a map with a Firefight kit | `on squad_dead`, a poll of `squad_alive` |
| open or close a door | yes | yes: the map's own door by its machine, any other object by putting it out of the way | `set_open` |
| lock a door, take its lock off | yes | yes | `set_open`, `set_locked` and a flag each opening event reads |
| send a lift part of the way, 0 to 100 in a hundred | yes | yes: the map's own machines | `set_position` |
| move an object to another thing's place | yes | yes | `move_to` |
| message, objective | yes | yes | `message`, `objective` |
| music, a sound | yes | yes, when the map has the tag | `music`, `music_stop`, `sound_to_all`, `sound_at` |
| set the time of day | yes | yes | `set_time_of_day`, `reset_time_of_day` |
| remove an object | yes | yes | `delete` |
| spawn a squad or a wave, remove a squad | yes | yes, on a map with a Firefight kit | `place_squad`, `erase_squad` |
| script lines | yes | what they call | themselves |
| drop ship | no | no: only Firefight's director flies them | `// not yet: drop_ship` |
| title | yes | yes | `title` |
| checkpoint | yes | yes: each player's own spawns, and nothing else is saved | `set_checkpoint` |
| damage an object | yes | yes | `damage` |
| cinematic | no | no | `// not yet: cinematic` |

A part a game refuses is a `NotInGame` finding and no error, so a scenario
can test it. A part with no words is a `Missing` finding: the list and the
source keep it, and `build` refuses the script while it is there.

### The block

```text
// ---- events ----
requires hud.message, objects.move
label yard: zone = "yard" // area yard "Yard"
label main_gate: object = "main_gate" // object main_gate "Main gate"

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
- `requires` lists only what the script does not ask for already, and a
  thing the script has its own label for uses that label.
- Several events answer one trigger with a handler each, which run in the
  list's order
  ([rules-language-types.md](rules-language-types.md), "Handlers by label").
- Script lines that would read as something else stand between
  `// script` and `// script end`. Indentation inside them is the
  writer's; line breaks and comments are kept.

### Names of the level

A list says "Main gate" and never a label. `Resolver::find` answers with a
`Thing`: its `Kind` (object, area, squad place, squad slot) and the label the
map gives it. `write` asks it for every name, so a renamed label needs no
change to the list. A `BTreeMap<String, Thing>` is a resolver.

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

| When | The doors and lifts | The locks |
| --- | --- | --- |
| the round ends | go back to where the map starts them | come off |
| a player joins | are sent as they stand | hold: only the host opens a door |
| the host leaves | stay as they stand | come off, as the script ends with its host |
| the script is reloaded | stay as they stand | hold when the script still locks, else come off |
| the script stops | stay as they stand, and automatic ones close | come off |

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
- Squads come from the map's Firefight kit: its classes, its 16 slots. A
  map with no kit, or without a class the list names, does not start the
  script and says which. A match holds 32 actors at once, so a wave is at
  most 32 and one past what is alive is refused in the game's log.
- A spawned squad guards where it stands and fights what it sees. A script
  line `hunt(squad(w))` sends it at the players.

## Not verified

- No list has been played in a running game.
- A list of more than a few dozen events against the tick budget: each poll
  runs every tick.

## Related

- [rules-language-types.md](rules-language-types.md): the types and handlers the block uses
- [rules-world-api.md](rules-world-api.md): doors, movers, music and the time of day
- [match-time-of-day.md](../../extensions/game/match-time-of-day.md): the sun an event sets
