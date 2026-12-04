# Co-op over Live: the first campaign start, the options check, and a restart at the cinematic's end

Evidence for [live-coop-crate.md](../live-coop-crate.md#91-what-it-changes)
(the options check's rule, the zone revert and the lines),
[live-coop-join.md](../live-coop-join.md#131-where-the-game-assumes-two) (the
second limit of two) and
[level-boot.md](../../../apps/app/level-boot.md) (the session game start asks
the check). Three harness runs on 2026-12-04 with one human at the host and
the menus driven through the agent API: run 4 at commit `6ff303905c`, run 5
on the working tree after it, both under `h2 coop test --players 2 --auto`.
Before them no campaign had been started on the retail synchronous path: the
probe and the solo start were built on tests only.

## Run 4: the start is refused

| In the lobby | After Start Game |
|---|---|
| one human and two Clankers (`bots.add`), the start check lifted for 3 consoles | the countdown ends, `session start returned 0 (refused)`, the lobby comes back and counts down again |
| one human alone (`coop.join_in_progress` on) | the same |

## Why: the options check

**Code.** The session start `0x6ec80` builds the game options and asks the
options check `0x138180` (`0x6f007`); a false answer ends the start
(`0x6f00c`) before any map is loaded. For a campaign (`0x1383fb`) the check
counts the listed players (16 options players at `+0x2d4`, `0xe4` each,
listed when the entry's first byte is not 0) and wants exactly what the
co-op byte at `+0x12c` promises: one player with the byte clear, two with it
set. The start sets that byte from the session's player count (`0x6ef61`),
which the probe shows as two until `OPTIONS_NEW`; so three players are
refused, and so is a console alone with the byte set and one player listed.
The probe's window lifts the limit at `0x6ee9b` and `0x6eea5`; this is a
second one, after it.

**Code.** `coop_probe::hide_players` (`crates/extensions/game/src/coop_probe.rs`)
with a `before` and an `after` on `OPTIONS_CHECK` (`points::OPTIONS_CHECK`):
inside an armed session start a campaign's options are shown their first
two listed players, or, for one listed player with the byte set, the byte
clear; everything goes back when the check has answered. The rest of what
the check reads is left to it.
**Test.** `coop_probe::tests::the_options_check_is_shown_the_players_its_rule_wants`.

## Run 5: the campaign starts, and restarts at the cinematic's end

**Run.** One human and two Clankers (Zinc Valve, Ratchet Nozzle):

```
coop-live: lobby start state 7 (co-op wants one console) answered 10 for 3 consoles
coop-probe: session start: campaign with 3 peers: showing the start 1 peer until OPTIONS_NEW
coop-probe: session start: 3 players: showing the start 2 until OPTIONS_NEW
coop-probe: options check: mode 1, campaign 1, map 105, 3 listed, co-op byte 1: scenarios\solo\01b_spacestation\01b_spacestation
coop-probe: options check: 3 players: showing the first two until it answers
coop-probe: options check: answered 1
coop-probe: session start returned 1 (the game starts)
bots: phantoms: the game's start waits for real consoles only (machines 0x0007 -> 0x0001)
coop-probe: game start: options mode 1, simulation mode sync-server (2), scenarios\solo\01b_spacestation\01b_spacestation
coop-probe: simulation mode sync-server (2) at tick 1
coop-probe: checkpoint save at tick 1
...
coop-probe: checkpoint revert at tick 6416
```

The host is the synchronous server, the opening cinematic of Cairo Station
draws, and both Clankers are bound to players (`bots.stats`: `player.1` and
`player.2`). At tick 6416 the game reverts to its checkpoint and the
cinematic begins again, for as long as the window stays open. Two Clankers
taken off the session during later loops changed nothing, which proves
little: a revert restarts the map with the options it first started with,
so their players were still in every loop.

What each Clanker's slot gets (`bots.stats`, in the cinematic):

| Clanker | player | `gather.outcome` |
|---|---|---|
| Zinc Valve | `player.1` | `round_closed` (the cinematic takes no input), once `no_unit` |
| Ratchet Nozzle | `player.2` | `no_unit` on every tick: no starting location is free, and `coop-players`, which makes one, is off (below) |

**Code.** A campaign reverts through `GAME_STATE_REVERT`, which the main
loop asks for once the engine's revert-now flag (`0x547f6f`) is set. A
script's `game_revert` (`0x2a9a10`) sets it with both kind bytes
(`0x547f74`, `0x547f75`); the lost-game check (`0x138e40`) sets it alone
once its countdown (`game globals +0x1124`) has run, going by the players'
dead bytes (`players_globals +4`, `+5`) and the co-op byte's rule. Each
campaign map's cinematics end in the first: `cinematic_skip_stop` calls
`game_revert`, and `game_reverted` then sends the startup script past the
cutscene ([hs_vm.md](../../../formats/hs/hs_vm.md)).

So a revert at a cinematic's end is retail's, and the question is why the
cutscene then plays again. An observer adds `coop_probe::revert_line` under
each `checkpoint revert`: the flags, the lost countdown and the dead bytes.
**Test.** `coop_probe::tests::a_checkpoint_revert_says_what_asked_for_it`.

## Run 6: the host alone

**Run.** A fresh lobby, no Clankers, Start Game. The options check is shown
the co-op byte clear for its one listed player and answers 1; the game
starts as the synchronous server. Then:

| `checkpoint revert at tick` | 197 | 384 | 3208 |
|---|---|---|---|

The game restarted each time from its tick 1 checkpoint and the opening
cinematic played again. The owner, watching the window, saw the player's
unit out of the map, dying: the reverts are the lost game's, on a unit that
should not be there. Run 5's reverts came at tick 6416 each time, the end
of the cinematic by the script, and the cinematic then played again.

**Not known yet.** Why the unit is out of the map (the stash a cinematic
puts players in, a start location, or the synchronous server's handling of
the local player), and why the restarted game does not skip the cutscene.
The owner's direction: rebase onto origin/master first, then the co-op
spawn points (more of them, none blocked), then boot as a campaign again.

## Also seen

- `feature plan: coop-players: off: PLAYER_UPDATE has no generated original`.
  The feature that gives a third player a starting spot hooks the player
  update `0x14d3a0`, and the image has no original for it, so the feature
  is off in every game: a third player never gets a unit. Open.
- The checklist's merged log read `coop-live15 campaign levels`: the
  harness's spelling fix had lost its `: ` for lines the game logs under
  `coop_live`, `coop_probe` and `coop_players`. Fixed
  (`coop_verdict::as_step_spelled`); run 5's logs carry the misprint.

## To reproduce

Section 12.3's dry run prints each game's command. Run the harness, walk the
host in (Xbox Live, Co-op Campaign), `bots.add` for two in the lobby, Start
Game, and read the host's log for `options check` and `checkpoint revert`.
