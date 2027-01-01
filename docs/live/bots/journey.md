# A Clanker plays a campaign level by itself

Status: Built, not seen in a running game.
Code: `crates/live/bot-journey/src/lib.rs` (what to do next), `crates/extensions/game-superbounce/src/player_bot/journey.rs` (what it reads, and the seat).
Tests: `crates/live/bot-journey/src/tests.rs`.
Switch: `player.bot {"goal":"campaign","hints":false}` hides where the scripts wait.

`player.bot {"goal":"campaign"}` is the whole instruction. Each tick
`Journey::step` takes what the level offers a player and answers where to
walk, whether to plan the way afresh and whether to hold the action button.
The Clanker's own brain ([bots.md](bots.md)) walks, fights and drives.

```text
 what it sees ──▶ got anywhere? ──▶ keep the aim ──▶ no nearer ──▶ plan afresh ──▶ rest the aim
                                        │                                              │
                                        └── none ──▶ weigh what there is to do ◀───────┘
                                                      nothing left ──▶ search again ──▶ stuck
```

## What it weighs

It walks to the ground nearest the middle of a script's place, of the ground
inside it, not to the place's own floor, which can lie under the level's. A
script that begins to wait at a place is answered at once: a door or a search
is dropped for it, and an earlier failure to get there no longer counts.

An aim is worth less a quarter for each unit of walking, or a twentieth to a
marker or a script's place, and less 30 for each time it was tried. A script's
place loses 10 for each time it was reached, since a script that waits there
again wants it again, and 12 for each time the way there failed from the structure it is in.

| Aim | Worth | From |
|---|---|---|
| Marker on the screen | 120 | the scripts' nav point calls |
| Where a script waits for the player | 80 | `campaign.waits`, only with hints on |
| Switch | 60 | control objects in the level |
| New ground | 55 | the nearest cell of the nav mesh it has not been on |
| Ground across a gap, while driving | 40 | cells feet can't reach |
| Get in a vehicle | 10 | the nearest upright one with a free driver's seat |

A script's place that comes before the last one passed, in the order the
scripts tell the level (`campaign_route::derive`), is worth 30: less than new
ground. A script the player went round may wait there to the end.

It stays out of a place whose name says it kills (`kill`, `bounds`), and of
one it died on the way to three times.

A level in several structures has a walking map for each. When the level
moves to another, the bots take that one's map, and the Clanker starts on its
ground with what it remembers of it (`bots::autonav::structure`,
`Journey::new_ground`).

With none of these worth anything it goes for the nearest enemy, gets out of
its vehicle, or stands by a shut door for 40 seconds. On a lift that moves
it stands still.

## What a script asks for

Some waits want the controls and not a place: Pillar of Autumn holds the
player until they look left and right, then at each lit panel. With hints on,
the hands do what the waits name, one thing at a time over whatever the brain
holds (`crates/extensions/game-superbounce/src/player_bot/asks.rs`).

| In the wait | The hands |
|---|---|
| `player_action_test_look_relative_*` | the right stick, that way |
| `player_action_test_move_relative_all_directions` | the left stick, forward and back |
| `player_action_test_jump`, `_accept`, `_cancel`, `_action`, `_zoom`, `_primary_trigger`, `_grenade_trigger` | that button |
| `objects_can_see_object`, `objects_can_see_flag` | turn to it |

It touches nothing while a film plays, since any button skips it.

A test under a `not` is left alone. While something is asked and the player
is inside a place a script waits at, it stands there, for up to 40 seconds:
the tutorial's looking test starts over when its red square is left.

## When it is stuck

Getting somewhere means new ground, a save, a wait never seen before, a door
open for the first time, another structure or fewer enemies. A door that
opens and shuts, or two scripts that take turns, don't count.

Its legs take the shortest way and know nothing of doors. While a door that
stopped it, or one without power, is shut anywhere, it gives them a point on
its own way round and not the aim itself (`Journey::guide`).

An aim that gets no nearer for 8 seconds has its way planned again, and 8
seconds later it rests for 30 seconds or more. A shut door beside it then
counts as a wall until it opens. With nothing left it searches the same
ground twice more, then says it is stuck, and goes on trying.

| Cause | Meaning |
|---|---|
| `no_way` | nothing it knows of can be walked to |
| `blocked` | a shut door stands in the way |
| `script` | it has been everywhere and a script still waits |
| `fell` | there is no ground under it |

The report says which steps it found itself (`by_itself`) and which came
from a script's wait (`by_hint`), and `tried` lists what it did.

## Not verified

Everything in a running game: the readers of doors, switches, markers and
vehicles, the press that boards a vehicle, and driving across a gap.

## Related

[Unattended level checks](../../apps/cli/play-check.md) and
[`player.bot`](../../extensions/agent/agent-api-sim.md#playerbot-a-clanker-plays-the-players-seat).
