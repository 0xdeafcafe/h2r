# Bots and training

Status: Built, in the desktop window. A clanker (a bot of ours) is trained on
this machine, its runs are looked over and compared, and the open level is
played by bots.
Code: `crates/live/sim-bench/src/clanker.rs` (the search), `crates/apps/studio/src/app/training.rs` and `crates/apps/studio/src/app/training/` (runs, rounds, clankers kept), `crates/apps/studio/src/ui/screens/training/` (`Training`), `crates/apps/studio/src/ui/screens/world/round.rs` and `crates/apps/studio/src/viewport/round_marks.rs` (a round watched), `crates/apps/studio/src/ui/kit/plot.rs` (`Plot`), `crates/apps/studio/src/api/training.rs` (`train.*`), `crates/apps/studio/src/app/playtest_ask.rs`, `crates/apps/studio/src/app/simulation/said.rs`.
Tests: `sim_bench::clanker`, `app::training`, `app::playtest_ask`, `app::playtest_words`, `app::simulation::said`, `ui::kit::plot`, `ui::screens::training`, `ui::screens::world`, `viewport::round_marks`, `headless::training_screen_shots`.
Switch: none.

```text
 pause stop new | watch v  keep | test match  put in a game v  undo   [Training|Playtest|Superbounce]
+------------+------------------------------------------------+------------------+
| Runs       | i Step 13 of 40: 21 of 96 rounds played, 2 ... | Numbers | Setup  |
|  Lockout 2 | ============                                   |  Match           |
|  Midship   |  [Reward|Wins]       Step 12: +0.31, 3 beat it |   Maps, type     |
| Kept bots  |   0.4|               .  .  __.--*              |  Who plays       |
|  Rusty     |   0.0|---.--*--*--.-'---------------- Even     |   Learns, side   |
|            |  -0.2| *--'   .                                |  Rewards         |
|            |  Step  Reward  Either way  Won  Tries that ... |   Winning  1.00  |
|            |   12   +0.31      0.09     64 %      3 of 7    |   Deaths  -0.25  |
|            +------------------------------------------------+                  |
|            | Test match   Step 12  against  Rusty   Play     |  Run length      |
+------------+------------------------------------------------+------------------+
```

The page has three views, a switch at the right of its bar.

| View | Is |
|---|---|
| Training | A clanker learning, step by step |
| Playtest | Matches of the game's own bots on the open level, and what they came to ([playtest.md](../playtest.md)) |
| Superbounce | Spartans trying the level's superbounces one by one ([playtest.md](../playtest.md#the-superbounce-simulation)) |

Opening the page, or changing its view, plays nothing. No test starts a game:
they give the run written rounds (`Rounds`).

## What training is

A clanker is a skill and 13 numbers over it: how it decides (awareness,
aggression, caution, teamwork, objective, grenades) and how it aims (reaction,
error, lead, turning, burst). Training is a **search over those numbers**. It
is not a neural net: the bot's code is the same, and what a run finds can be
read as a short table.

One **step**:

1. The clanker as it stands, and a few **tries** that are it with each number
   moved a little.
2. Every try plays the same maps and seeds against the same rival, from each
   side when both learn. What differs between tries is the numbers, not luck.
3. A try's **reward** is what the clanker did less what its rival did, each
   measure times its weight. 0 is even.
4. The clanker moves towards the tries that beat it, each by how much. When
   none did it stays, and the next tries stand closer to it.

The numbers that keep a bot to a person's hands (how often it sees and moves,
how steady its thumb is) are never changed. A run is drawn from its seed, so
one read back from disk goes on as it would have.

## Setup

Setup is for the next run. Opening a run leaves this draft alone.
On the first visit, **Choose maps** opens the picker in Setup. If no
multiplayer levels are available, **Open Games** leads to the disc and
folder list. **Start training** appears once the settings are ready.
With saved runs, the centre offers **Open the last run** instead.
The **Compare** tab opens **Test match** below the graph and steps in a
resizable pane that starts at 204 points tall. **Numbers** opens on the right
for a finished step at 300 points wide, with its settings and scores
expanded. **Keep this bot** shows the run and which step
the bot came from, then offers to name and keep that bot.
Runs lists the original maps, rules and rewards below the kept bots, with
a 220 × 116 level picture when the library has one. A value that is not what a new run starts with has a mark that puts it
back.

| Part | Holds |
|---|---|
| Match | Name, maps (up to 12), game type, minutes, bots per side |
| Who plays | Who learns, against whom (a skill, a clanker kept, or **itself, a step back**), and the side that learns |
| Rewards | Nine measures, each with a weight from -10 to 10. Drag or type a value. 0 leaves it out |
| What may change | The 13 numbers, a switch each |
| Run length | Tries, rounds and steps, how many rounds at once, and what that comes to in rounds and hours |

Rounds are always in teams. A free for all ends at its first tick in the sim,
so Juggernaut is not offered (Limits).

## A run

| Tool | Key | Does |
|---|---|---|
| Start, Pause, Go on | P | Starts what Setup asks for; stops the rounds and keeps those that ended; goes on from them |
| Stop | X | Ends the run at its last finished step |
| New run | N | Starts another |
| Watch a round | W | A round of the step in the World |
| Keep this bot | K, Return | Focus Name in Numbers, then keep the selected step under that name |
| Test match | C | Put the selected step in the first slot |
| Play or stop a test | B | Start the chosen match or stop its rounds |
| Undo | Y | Restore the previous Setup or move a newly kept bot aside |
| | Up, Down | Pick the adjacent row in the sorted table |
| Put in a game | G | Seats the clanker picked in the game that is running |
| | Left, Right, Home, End | Along the steps |
| | Escape | The newest step, followed again |

The rounds are a job of their own: `h2 sim batch` children with no window, at
the lowest priority, at most four at once.

- They stop at once when **any game is played on this machine**, and go on by
  themselves 20 seconds after it has gone. The page says it is waiting.
- `run.json` is written after each try and each round leaves its report, so a
  pause, a hold or a Studio that was closed lose only the rounds under way.
- Studio does not go on with a run by itself when it opens. **Go on** does.

The plot takes up to 284 points above the Steps table. It shows the reward
of the clanker as each step began, with how far either
way it may be off as a band, and the step's tries as dots. **Wins** draws how
many rounds in 100 it won. **Numbers** has what the step's clanker plays by
beside what the run began with. The start of step table describes its
earlier rounds. **Train on from here** starts the next setup with the
updated numbers. Drag across the plot or select a table row to pin a step.
A step's menu offers Test, Keep and Watch a round.

Names in Numbers belong to one run and step. Keeping always takes the
updated numbers. Undo moves its folder to a hidden `.undone-` name
in the same directory and preserves the files.

## Watching a round

A finished step keeps the first four rounds of its best try. Watching one
opens its map in the World with a **Round** pane under the picture. A round is
read from the trace it left, not played again: a stand of each bot five times a
second, and who was killed when.

| In the picture | Is |
|---|---|
| A post in the team's colour | A bot, with a line the way it looks |
| A ring at its feet | It is one of those that learn |
| The line behind it | The last two seconds of its way |
| A cross | Where one was killed, for three seconds |

| Key | Does |
|---|---|
| Space | Plays, holds |
| Left, Right | Five seconds |
| Comma, Period | A second before the last kill, or the next |
| End | The newest there is of a match that is still played |
| Escape | Puts the round and its marks away |

A match of a playtest is watched the same way, with a row for each bot in
place of the two sides. One that left a film has its bots, weapons and vehicles
as they were, with their own models, and the ring, the way and the cross stay
([playtest.md](../playtest.md#watching-a-match)). A round of training leaves no
film.

## Two against each other

Drag a step or a kept bot into either slot in **Test match**, or choose it
from the slot. With more than six choices, search by name, move with
the arrows and press Return or **Choose**. A double click also chooses.
Choosing a bot leaves the match stopped until **Play**.
A step plays with its resulting numbers and the skill of
the original learner. The match takes maps, rules and reward weights from
that run. Two kept or built-in bots use Setup. Each seed plays from both
sides, with 12 seeds per map by default.

Pause training to test. The match waits while a local game is active.
It keeps both players, settings and seeds with the result as the selection
changes. A lead needs a reward difference greater than its uncertainty.
The rounds in Numbers are recordings from the step's best try.

## In a game

**Put in a game** asks the game Studio is paired with to seat one, two or four
of a clanker (`bots.add` with its numbers and its name,
[agent-api-sim.md](../../../extensions/agent/agent-api-sim.md)). The game takes
bots in a multiplayer match it hosts, and says why when it does not.

## The level: Playtest and Superbounce

| View | Tools | Panes |
|---|---|---|
| Playtest | Run (P), Stop (X), Show in the World (W) | Setup: game type, each one the level is ready for or the script in the rules editor, matches, minutes, bots, which matches leave a film |
| Superbounce | Run (P), Stop (X), Save (K) | Setup: the test, which spots, how many at a time, Spartans, pace. Spartans: what each is at |

A Playtest's page is what its matches came to, in words and with how fast they
went, then those being played that can be watched, each match that ended, and
those that failed and why. A press of a match goes over it in the World. Superbounce shows the best flight as height against time, with
a dot where the floor launched it; Space flies it again, here and in the
World, and a press of a spot frames it there.

Whether the level is ready to be played, Map Review and the marks that matches
left are the **Playtest** pane of the World, beside the level they are about.

## Where things are kept

Nothing leaves this machine.

| Under `~/Library/Caches/h2recomp` | Holds |
|---|---|
| `models/clanker-<name>/` | A clanker kept: `clanker.json`, `clanker.toml` (a tuning file `h2 sim` reads) and a `README.md` |
| `studio/training/<run>/` | A run: `run.json`, and the rounds its steps keep |

Clankers are kept until you delete them. A run nothing has been written to for
two weeks may be tidied away with the rest of the cache
([storage.md](../../../runtime/vfs/storage.md)).

## Calls

`train.setup`, `start`, `pause`, `stop`, `resume`, `status`, `step`, `runs`,
`open`, `watch`, `save`, `undo`, `models`, `compare` and `play` work on the same state
as the page ([agent-api-extensions.md](../agent-api/agent-api-extensions.md#clanker-training)).
`playtest.*` and `playtest.simulation` do so for the other two views.

## Limits

What the engine or the game would have to give, as Studio cannot:

| Missing | Would need |
|---|---|
| A clanker in the match from its start | `h2 play --editor --bots` to take a tuning file. A clanker joins a game that is running |
| Training without teams, and Juggernaut | A sim match with no teams that does not end at its first tick |
| A round that shows shots, shields and weapons | Those in the spatial trace. It has places, looks and kills |
| Behaviour that is new, not tuned | A bot whose choices are learned. The numbers only weigh those it has |
