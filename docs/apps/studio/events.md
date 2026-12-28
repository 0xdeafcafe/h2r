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
| `no_script` | no game type script is open | start one: the level's own when it has one saved, else a blank one named after it. The level stays in front |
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
- A list of names, and the name a new row starts with, has the things
  somebody named first and the netgame flags' labels after them
  (`EventsNow::names`).

### From the level

`EventAction::Here` puts what is picked in the level into the picked event,
or into a new one. `EventAction::Aim` says as what (`make::Put`):

| As | Takes | Does |
|---|---|---|
| Area | a trigger volume | the event happens when a player enters it. One that waits for somebody to leave keeps that |
| Squad | a squad of the level's own | adds its spawn, or makes it the squad of the picked order |
| Squad | an area or an object | adds a spawn of the Firefight kit there |
| Place | an area or an object | the picked Do row happens there: a spawn, a move, a sound |
| Door | an object | the picked door row takes it, or a new one opens it |

`EventAction::Squad` puts one of the level's squads in by its place in the
scenario.

A trigger volume with no name gets one from the event (`ambush_area`), for a
script finds it by its name. An object with none is refused.

### The tool

```text
 [area][squad][place][door] | [Play][Restore] Try this event
 +---------------------------------------+  +-- Event -----------------+
 | the picture                           |  | Name                     |
 |                                       |  | When       happens, area |
 |                                       |  | Only if    + conditions  |
 +-- Events -----------------------------+  | Do 3       + rows        |
 | + copy delete  Try   | List  Script   |  | Open gate  its values    |
 | Name  When  If  After  How often  Do  |  | In a match gold, red     |
 +---------------------------------------+  +--------------------------+
```

| Part | Does |
|---|---|
| The four at the left of the bar | what a press on the picture puts in, below |
| **Skill** | how many of each squad the picture says come out: Easy and Normal the squad's normal count, Legendary its legendary one, Heroic half of the two together, as the game's `squad_create` has them. A try keeps the game's own skill, which a script cannot set |
| Try this event, Put the script back | [Try](#try) restarts the match with one event or restores the script |
| Only this BSP | A located trigger puts an event in its BSP. Level-wide events and unresolved triggers stay visible. The status count follows the current BSP |
| **Happens**, **Does** | the kind. One the level has nothing for is grey and says what is missing |
| The square at the right of a value | filled when the value is not as it was when the script was saved. A press puts it back |
| A row under **Only if** or **Do** | shows its values in the band under the two. The cross, or Delete, takes it out |
| A row under **Do** | dragged, or ⌥ and an arrow, runs earlier or later |
| **In a match** | gold: what a match makes of it. Red: what is wrong with it |
| **Events**, a heading | sorts. A third press gives back the script's order, which is the order the events run in |
| **Events**, a row or the **Name** field | F2 on a row opens its name. Return keeps the name, Escape puts it back. A blank or taken name shows why beside the field and keeps the draft (`events/list.rs`, `events/form.rs`) |
| **Events**, the last line | a name and Return add an event at the end |
| **Script** | the open script's text, at the picked event. It is the script page's own text, cursor and undo |

**Spawn a squad** lists every squad that can come out, and the one picked
says what the row holds (`make::settle`):

| Squad | Its rows |
|---|---|
| the level's own | **Arrives by**, already there; **Then**, one of the level's orders or the squad's own |
| `ff_slot_00` to `ff_slot_15` | **Arrives by**, with a drop ship; **Who**, **How many**, **Where**; another squad at once |

**Give a squad an order** tells one that is out already.

One event leads to another by **Start another event**, which takes the ones
that happen when **Another event starts it**, and a time. **Wait** holds the
rows under it that long. An event nothing starts says so in gold.

A number that is dragged is one step until it is let go. Other lines of
text are taken when left. Each value's row is made by `sheet.rs` from one
function that finds the value in a trigger, a condition or an action, so a
kind's rows are a list and no kind has a pane of its own.

With no script to hold events both panes say why and start one. A script
with unsaved edits is asked about first.

### On the picture

With the Event tool in hand (`viewport/event_tool.rs`) the area the picked
event happens in shows alone, in gold. For an event with none every area
shows. What is pressed goes into the event as what the options bar says:

| Press | Does |
|---|---|
| A press on an area or a thing | picks it and puts it in |
| A drag, from 4 points on | draws an area from the ground up and puts it in. Off the level it stays as it was last |
| A press on a squad's member, with **Squad** in the options bar | puts its squad in. Every member shows as a dot |
| A press on nothing | clears the selection. The event stays as it is |
| ⌘ and a press | adds to the selection, as in every tool |
| Escape during a drag | nothing is added |

The picked event's area and the level's squads it uses (`Event::squads`:
what it waits for, asks about, sends, orders or removes) say their names where
they stand, a squad with its count at **Skill**. A kit squad stands nowhere
until it is placed, and with **Only this BSP** on a squad elsewhere is left
out (`EventInput::names`).

With **Door** in the options bar a drag draws nothing. With **Area** a press
takes the area under the pointer, whatever stands in it.

### Undo

An edit is a step of the map's one timeline
([click-to-edit.md](click-to-edit.md), "Undo, save and live apply"), next
to the placements and the tags. A step is taken only while the script's
text is as the step left it: what was typed on the script's page since is
that page's to undo.

### Save

Save on the level writes its events with it, in the same press
(`App::save_events`): the script goes into the package the level goes to,
`rules/<level>.rules` the first time and its own file after that. A
level whose events are not saved has the mark on its tab. What was typed in
the script beside its events is the script page's to save.

A script that cannot be written, as when its file was changed outside ick,
is named after **Not saved** with the reason, and comes to the front with its
edits. The level's other edits are saved all the same.

A level opens with the events saved under its name in that package
(`App::open_saved_events`), when no other script is open, and **Start a
script** opens those before it makes a new one.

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
| `events.list {search?}` | the state, the events as values and in words, the findings, and the names and orders an event can use |
| `events.select {event?, action?, skill?}` | picks an event and a thing it does, or the skill; answers the squads the event uses, counted at it |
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
- In a browser a level's events are saved with it, and open from **Start a
  script**.
- In a browser no event is tried: the page has no game.
- A squad of the level's own comes out where the level has it. Only the
  Firefight kit's sixteen, `ff_slot_00` to `ff_slot_15`, are put at a place
  or come by drop ship.
- A cinematic is offered when the level's scripts read and it has a script
  that ends it. One that changes the world is refused by the game as the
  match starts.
- 200 steps are kept, and none for a level that was closed.

## Not verified

- A try in a running game, and one of the level's own squads coming out in it.
- The time `App::events_now` takes on a retail level with many names.

## Related

- [rules-events.md](../../formats/rules/rules-events.md): the document, its source form and its checks
- [design/world.md](design/world.md): the World screen and its Event tool
- [encounters.md](encounters.md): the level's own squads
