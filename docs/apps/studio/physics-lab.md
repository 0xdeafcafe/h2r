# Physics inspector

The physics inspector reads the paired game's live Havok world and follows one
body or projectile in it. Studio simulates nothing: every value is what the
game answered.

It is the Simulation tab of the Physics panel, beside Shapes, opened from
**Engine > Physics** or **Playtest > Physics**.

| Part | Code |
|---|---|
| State, samples, events | `crates/apps/studio/src/app/physics_lab.rs` (`App::physics_lab`) |
| Game calls | `crates/apps/studio/src/play/physics_lab.rs` |
| Simulation tab | `crates/apps/studio/src/ui/physics_lab.rs` (`draw`; the panel shows while `physics_lab.open`) |
| Agent method | `crates/apps/studio/src/api/physics_lab.rs` (`physics.inspect`) |

## Editing shapes

In **Shapes**, search by physics model path and select a shape. Check the selected shape above the fields and use **Apply** or **Revert**.

Each field keeps its draft as you switch models or shapes on the same
map. If the field changes elsewhere, **Revert** loads the current value
before you edit it again. Changing maps clears unapplied drafts.

The full `phmo` name stays visible while you edit. The panel shares the
shape controls and undo path with Modeling (`ui/modeling/physics.rs`).
Simulation reads the running game, so a tag edit that needs a reload
will first appear there after the game loads it.

**Nearby only** centres the search on the selected object, or the
player if the selection has no object. Choose **Around selection** to
move an active search to a different object.

## What is read

A cycle starts at most every 100 ms, one at a time, through the Play pump. It
runs only while the panel draws or a `physics.inspect` call is less than 10 s
old, in a paired game that is not loading a level. Once neither has held for
500 ms (`HIDDEN_AFTER`), the selection, samples and events are dropped; a load,
another pairing, map or game start drops them too.

| Call | When | Gives |
|---|---|---|
| [`havok.bodies`](../../extensions/agent/agent-api-world.md#havok-the-physics-world) | every cycle | up to 128 rigid bodies, within `radius` of `focus` (default 10 of `player.0`), or all |
| `world.query {kind: ["projectile"]}` | every cycle | up to 64 projectiles, which have no rigid body |
| `world.object` | following an object | its tick, position, velocity, facing and tag name |
| `havok.contacts` | following | the followed body's contact partners, points added per partner |

## Samples and events

A sample is one reading of the followed body: tick, position, velocity, spin,
speed, facing, body state and contacts. The tick is `world.object`'s, or the
last session status's for a body with no object. A second reading of one tick
replaces the first, so a paused game adds nothing. The last 600 are kept.

The calls of a cycle can be answered on different ticks while the game runs.
Paused or stepped readings agree. A contact shorter than the time between two
cycles is not seen.

Events (the last 200) say what differed between two readings, never why.

| `kind` | Meaning |
|---|---|
| `contact`, `contact_end` | a partner (an object id, `level` or `body <entity>`) entered or left the listed contacts |
| `state` | the body went between `active`, `inactive` and `fixed` |
| `gone`, `back` | the followed object stopped answering, or answers again |
| `appeared`, `disappeared` | a projectile entered or left a whole listing |
| `rewound` | the tick went back (a revert); earlier samples are dropped |

A body with no object is `gone` only when a whole, unfocused listing no longer
holds it.

## Timeline

The timeline is the kept samples (at most 600). Scrubbing, **Previous** and
**Next** pin one; recording goes on behind it, and a pinned sample that leaves
the history gives way to the oldest. **Latest** follows the newest again. None
of this moves the game's time.

**Focus** points the World's camera at the shown sample (`frame_cursor`),
switching the view to the editor camera. It needs the game's level open in
Studio.

## Trail

While the panel draws and the game's level is open, the World marks the
recorded path (`physics_trail` in `viewport/world_marks.rs`, one of the
overlays' [world marks](game-view.md)): a straight line between each sample and
the one read straight after it, and a diamond on the shown sample. A sample
read after the subject was not there starts a new line. Nothing is drawn past
the samples.

## Simulation tab

**Play** starts the held editor game. **Pause**, **Resume** and
**Step 1 tick** use the Play controls’ requests. A step goes the way `play::step`
routes it: the own game at rest (Edit) steps with `cinematic.step` and needs no
pause, a game paused with `session.pause` steps with `session.step`. The list
holds bodies and projectiles; a row follows it. Below are the followed body's
shown sample, its speed over the kept samples and the events, newest first.

## `physics.inspect`

`physics.inspect {object?, entity?, deselect?, focus?, radius?, history?, clear?, stop?, sample?, index?, frame?}`

| Param | Effect |
|---|---|
| `object`, `entity` | follow an object id or a body's address; a new one drops the history |
| `deselect` | follow nothing |
| `focus`, `radius` | list bodies within `radius` (above 0, at most 1000) of `focus`; `""` lists all |
| `history` | samples to answer, default 30, at most 600 |
| `clear` | drop samples and events |
| `sample`, `index` | pin the shown sample: `previous`, `next`, `latest`, or an index from the oldest |
| `frame` | point the World's camera at the shown sample |
| `stop` | end this caller's lease |

The result has `live`, `map`, `open`, `selected {object, entity, name, gone}`,
`focus`, `radius`, `total_bodies`, `more`, `bodies`, `projectiles`, `samples`,
`sample_count`, `cursor {index, following, sample}`, `events`, `pending`, `note` and `lease_s`. The calls go out at
the next frame, so read again for their answers.

A selection with no game in a
level is `REFUSED`, as are `sample`, `index` and `frame` with no sample, and
`frame` with another level open. Those three do not go with a new selection,
`deselect` or `clear`. Stepping is `game.control {action: "step", ticks: 1}`.

```sh
h2 studio physics.inspect '{"focus":"player.0","radius":5}'
h2 studio physics.inspect '{"object":"crate.e1230045","history":100}'
```
