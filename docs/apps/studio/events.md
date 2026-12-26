# A level's events

Status: Partly built. The events, their undo, the try in a paired game, the socket's calls, the Event tool and its panes are built. No event has been tried in a running game.
Code: `crates/apps/studio/src/app/events.rs` (`App::events_now`, `App::event_apply`), `app/events/make.rs` (a new row of each kind), `app/events/words.rs` (an event in words), `app/map_undo.rs`, `viewport/event_tool.rs`, `ui/screens/world/events/` (the tool), `api/events.rs`; the document is `rules::events` ([rules-events.md](../../formats/rules/rules-events.md)). Tests: `app/events/tests.rs`, `viewport/event_tool.rs`, `ui/screens/world/events/tests.rs`, `api/tests/events_tests.rs`.
Switch: none.

An event is "when this, do that" in a match on the open level. Studio
holds no list of its own: the events are a block of the open game type
script, the list is read from its text and an edit writes its text. The
rule that must hold: the list and the script never say two things.

```text
 Event tool, Events pane, events.*
              |  EventAction
              v
 App::event_apply --- write ---> the open script's text ---> Save, Problems
              ^                          |
              |                        read
              +------ EventsNow <--------+----- LevelNames (the open level)
                      list, findings, names
```

## How it works

| `events.list` state | When | What can be done |
|---|---|---|
| `no_script` | no game type script is open | start one: blank, named after the level. The level stays in front |
| `built_in` | the script plays a built-in game (`uses`) | start one |
| `unread` | a line of the block was changed in a way the list cannot show | fix the line in the script; nothing is written over it |
| `ready` | any other script | every edit |

### Edits

| Edit | What it does |
|---|---|
| Add | After the picked event. A new one says its name when a round starts, until it is told what to do |
| Set | A new name is taken by the events that ask whether it has happened |
| Drag of a number | One step until it ends. The findings wait for the end |
| Duplicate, Remove, Move | One event |

- An edit the script cannot hold is refused with the reason and changes
  nothing: a name the level does not have, a second event of one name, an
  event that asks about one that is not there.
- An event may name a thing the level has lost since. The finding says so,
  and the event and the others can still be edited (`rules::events::Known`).
- A new row is filled in with what the level has (`make::trigger`,
  `condition`, `action`). A kind the level has nothing for says what is
  missing.

### From the level

`EventAction::Here` puts what is picked in the level into the picked event,
or into a new one. `EventAction::Aim` says as what (`make::Put`):

| As | Takes | Does |
|---|---|---|
| Area | a trigger volume | the event happens when a player enters it. One that waits for somebody to leave keeps that |
| Squad | an area or an object | adds a spawn there |
| Place | an area or an object | the picked Do row happens there: a spawn, a move, a sound |
| Door | an object | the picked door row takes it, or a new one opens it |

A trigger volume with no name gets one from the event (`ambush_area`), for a
script finds it by its name. An object with none is refused.

### The tool

```text
 [area][squad][place][door] | [play][put back] Try this event
 +---------------------------------------+  +-- Event -----------------+
 | the picture                           |  | Name                     |
 |                                       |  | When       happens, area |
 |                                       |  | Only if    + conditions  |
 +-- Events -----------------------------+  | Do 3       + rows        |
 | + copy delete | play | List  Script   |  | Open gate  its values    |
 | Name  When  If  After  How often  Do  |  | In a match gold, red     |
 +---------------------------------------+  +--------------------------+
```

| Part | Does |
|---|---|
| The four at the left of the bar | what a press on the picture puts in, below |
| Play, Put back | [Try](#try). What the game waits for stands beside them |
| **Happens**, **Does** | the kind. One the level has nothing for is grey and says what is missing |
| The square at the right of a value | filled when the value is not as it was when the script was saved. A press puts it back |
| A row under **Only if** or **Do** | shows its values in the band under the two. The cross, or Delete, takes it out |
| A row under **Do** | dragged, or ⌥ and an arrow, runs earlier or later |
| **In a match** | gold: what a match makes of it. Red: what is wrong with it |
| **Events**, a heading | sorts. A third press gives back the script's order, which is the order the events run in |
| **Events**, the last line | a name and Return add an event at the end |
| **Script** | the open script's text, at the picked event. It is the script page's own text, cursor and undo |

One event leads to another by **Start another event**, which takes the ones
that happen when **Another event starts it**, and a time. **Wait** holds the
rows under it that long. An event nothing starts says so in gold.

A number that is dragged is one step until it is let go. A line of text is
taken when it is left. Each value's row is made by `sheet.rs` from one
function that finds the value in a trigger, a condition or an action, so a
kind's rows are a list and no kind has a pane of its own.

With no script to hold events both panes say why and start one. A script
with unsaved edits is asked about first.

### On the picture

With the Event tool in hand (`viewport/event_tool.rs`) every area shows, and
what is pressed goes into the event as what the options bar says:

| Press | Does |
|---|---|
| A press on an area or a thing | picks it and puts it in |
| A drag, from 4 points on | draws an area from the ground up and puts it in. Off the level it stays as it was last |
| A press on nothing | clears the selection. The event stays as it is |
| ⌘ and a press | adds to the selection, as in every tool |
| Escape during a drag | nothing is added |

With **Door** in the options bar a drag draws nothing. With **Area** a press
takes the area under the pointer, whatever stands in it.

### Undo

An edit is a step of the map's one timeline
([click-to-edit.md](click-to-edit.md), "Undo, save and live apply"), next
to the placements and the tags. A step is taken only while the script's
text is as the step left it: what was typed on the script's page since is
that page's to undo.

### Try

`EventAction::Try` sends the paired game the open script with one event and
those it starts alone, and starts the match again. The script open in Studio
does not change.

| Part of the event | In the try |
|---|---|
| Trigger | a second into the round. An event that speaks to the player who set it off keeps its own, and the answer says what to wait for |
| Conditions, delay | none |
| How often | once |
| Actions | all, with their waits |
| The events it starts | as they are, with no conditions. None starts the tried one again |

`EventAction::PutBack` sends the whole script again, and so does any reload
of the script.

## Interfaces

| Call | What it does |
|---|---|
| `events.list {search?}` | the state, the events as values and in words, the findings, and the names an event can use |
| `events.select {event, action?}` | picks an event and a thing it does |
| `events.edit {op, event?, name?, value?, to?}` | `start`, `add`, `set`, `duplicate`, `remove`, `move`: one step |
| `events.try {event?, back?}` | tries one, or puts the script back. `REFUSED` with no paired game |

A `value` is `rules::events::Event` as JSON:

```json
{"name": "ambush", "when": {"enters": {"area": "yard", "who": "players"}},
 "delay": 60, "repeat": "once",
 "actions": [{"spawn": {"squads": [{"squad": "ff_slot_00", "class": "elite", "count": 4, "at": "yard"}]}}, "checkpoint"]}
```

## Rules and limits

- One script is open at a time, so a level's events are those of the script
  that is open, and opening another level keeps the script.
- Squads are the Firefight kit's sixteen, `ff_slot_00` to `ff_slot_15`. The
  level's own squads cannot be spawned by an event.
- A cinematic is offered when the level's scripts read and it has a script
  that ends it. One that changes the world is refused by the game as the
  match starts.
- 200 steps are kept, and none for a level that was closed.

## Not verified

- A try in a running game.
- The time `App::events_now` takes on a retail level with many names.

## Related

- [rules-events.md](../../formats/rules/rules-events.md): the document, its source form and its checks
- [design/world.md](design/world.md): the World screen and its Event tool
- [encounters.md](encounters.md): the level's own squads
