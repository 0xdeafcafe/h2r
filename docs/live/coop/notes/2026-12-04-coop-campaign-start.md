# Co-op over Live: the first campaign start, the options check, and a restart at the cinematic's end

Evidence for [live-coop-crate.md](../live-coop-crate.md#91-what-it-changes)
(the options check's rule, the revert's line and the lines),
[live-coop-join.md](../live-coop-join.md#131-where-the-game-assumes-two) (the
second limit of two) and
[level-boot.md](../../../apps/app/level-boot.md) (the session game start asks
the check). Runs 4 to 11 on 2026-12-04, one human at the host and the menus
driven through the agent API: runs 4 to 6 on the lane's first base, run 4
with the lobby fix (this lane's `80dbb5a79b`), and runs 7 to 11 after the
lane moved onto origin/master (`3503b513f3`).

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

**Code.** `coop_probe::hide_players` (`crates/extensions/game-core/src/coop_probe.rs`)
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

## After the rebase: the unit lives, and the cutscene replays

**Run 8** (the fast tier, the host alone, `sim.view` sampled twice a
second): the unit lands at tick 10 on `(60.49, -9.18, 7.01)` and stands
there with health and shield full through the cinematic. At the cinematic's
end:

```
coop-probe: checkpoint revert at tick 6416
coop-probe: checkpoint revert: flags now 1, kinds 11, pending 0; lost 0, its countdown 0; players dead: all 0, some 0
```

Kinds 11 is the script's `game_revert` and nobody is dead: the reverts are
retail's own, and run 6's death is gone. The cinematic then played again,
four times before the window was closed.

**Run.** A campaign started from the Campaign menu on the guest window of
the same build (The Heretic, Normal): its opening cinematic ended and the
game was in gameplay from tick 3186 on. The skip works for a campaign that
did not come from a co-op session.

**Run 11** (the host alone, A pressed at tick 41 to skip the cinematic; the
revert came at tick 44):

```
coop-probe: tick 1: scripts: tick 1, reverted tick -1; save level 0, save tick 0
coop-probe: checkpoint save at tick 1
coop-probe: checkpoint revert at tick 44
coop-probe: checkpoint revert: flags now 1, kinds 10, pending 0; lost 0, its countdown 0; players dead: all 0, some 0
coop-probe: tick 1: scripts: tick 1, reverted tick -1; save level 0, save tick 0
coop-probe: checkpoint save at tick 1
```

**Run.** `hs.calls` on the restarted game lists its startup script from the
first call: `cinematic_skip_start_internal` and `game_save_cinematic_skip`
at tick 0, then `game_saving` false and `game_reverted` false at tick 1.
After the revert the map's scripts run again from their start, they save
again, and `game_reverted` answers false.

**Code.** `game_reverted` (`0x2a9d40`, `sim_script::natives::game::reverted`)
is true while `0x4e6090` equals the scripts' tick (`[0x510c54] + 8`). Retail
writes the scripts' tick to `0x4e6090` in the callback at `0x124620`, which
a table of callbacks at `0x47a1f8` holds (its neighbours `0x155360`,
`0x24c829`, `0x1c3590`); the save at tick 1 leaves the word at -1.

**S.** In a campaign from a co-op session that callback does not run after
the revert, or what it writes is replaced after it; from the menu it does.
Two readings would settle it: the same `tick N: scripts:` lines from a
menu-started campaign (the probe forced with `H2_COOP_PROBE=1`), and `h2
disasm 0x123f60` for the walk over the table and what the `ECX` argument
selects (`0x12ba68` passes the kinds, `0x12420f` passes 0).

## Settled: the slot's own options check refuses the revert

**Trace.** The callback `0x124620` is one of the twenty revert-done
callbacks (the run of table entries at `0x47a1c8..0x47a214`, initial values
of the runtime tables under `0x46e334`): `GAME_STATE_REVERT` (`0x123f60`)
calls five of them (`0x199520`) with the kinds' flags before the restore and
the twenty (`0x199540`) after it. Before any of that it validates the slot
(`0x124520`): the slot's saved options are passed to the options check
(`0x138180`), and a false answer ends the revert at `0x1240a0` with the
refused byte `0x547f6e` set and nothing restored or stamped; the game then
starts its map over, which is the replay seen above. The same check guards
the re-save path (`0x1240b0`, from `0x18f0a0`).

A co-op session's saved options are exactly the ones the start was shown
around: the co-op byte set with one listed player, or three listed. The
probe hid them only inside the session start (`State.starting`), so the
start's own check passed and the revert's did not. A campaign from the
Campaign menu holds one listed player and the byte clear: retail's own
case, which the check passes.

**Fix.** The check is shown the same view whenever the hooks are armed, not
only inside the start (`coop_probe`'s `OPTIONS_CHECK` hooks;
`hide_players` decides from the options, so a valid campaign still passes
untouched). The probe also says the answer with the caller (`answered 1
(from 0x…)`), and an observer after `GAME_STATE_REVERT` adds the
`revert aftermath` line: the reverted tick, the refused byte and the
re-save path's byte (`coop_probe::aftermath_line`).
**Test.** `coop_probe::tests::a_reverts_aftermath_says_whether_the_slot_was_taken`.

**Run.** One human alone, `h2 coop test --players 2 --auto --solo-start`
on the fast tier, the cinematic skipped about 20 ticks in (kinds 10, the
engine's). The revert's validation asked the check twice (the wait loop
re-validates), answered 1 both times:

```
coop-probe: checkpoint revert at tick 23
coop-probe: options check: answered 1 (from 0x4e6078)
coop-probe: revert aftermath: reverted tick 1, refused 0, resaved 0
coop-probe: tick 2: scripts: tick 2, reverted tick 1; save level 0, save tick 0
```

One revert, and no second `checkpoint save at tick 1`: the startup script
did not begin again, so its `game_reverted` answered true at the restored
tick 1 and it skipped the cutscene. (The probe's tick-1 line is not
repeated after the revert, since the logger says each of a game's first
ticks once; and the return address the check's line names is a lifted
frame's, not a retail address. The answer and where it lands in the log
are what carry the point.)

**Run.** One human and two Clankers (`bots.add` in the lobby, the host's
`coop.max_players` at 3: the lobby's start check counts consoles, and the
phantom peers count), the same build. The start's check was shown the
first two listed players, the campaign started as the synchronous server,
the skip's revert was taken (`reverted tick 1, refused 0`), and the game
ran in gameplay to tick 1000 and on: both Clankers bound (`player.1`,
`player.2`), each pad gathered every tick (`gather.tick` advancing). No
Clanker has a unit: `gather.outcome` stays `round_closed`, with `no_unit`
counting. That is `coop-players` being off (above), not the revert: the
players exist, the starting spots do not.

## Also seen

- `feature plan: coop-players: off: PLAYER_UPDATE has no generated original`.
  The feature that gives a third player a starting spot hooks the player
  update `0x14d3a0`, and the tick driver runs that phase in Rust
  ([sim-rewrite-tick.md](../../../rewrites/sim-bridge/sim-rewrite-tick.md),
  phase 1), so there is no original to hook and the feature is off in every
  game: a third player never gets a unit. It has to be expressed on the
  Rust phase. Open.
- Run 7, the clang tier (what `.claude/settings.json` sets on master):
  with three other builds on the machine, the main menu ran at 2 to 4 fps
  on both windows and the lobby's countdown did not finish in nine minutes.
  The fast tier ran the same screens at 30 to 60 fps. Not measured again
  with the machine quiet.
- The checklist's merged log read `coop-live15 campaign levels`: the
  harness's spelling fix had lost its `: ` for lines the game logs under
  `coop_live`, `coop_probe` and `coop_players`. Fixed
  (`coop_verdict::as_step_spelled`); run 5's logs carry the misprint.

## To reproduce

Section 12.3's dry run prints each game's command. Run the harness muted
(a trailing `-- --no-audio`), walk the host in (Xbox Live, Co-op Campaign),
`bots.add` for two in the lobby, Start Game, and read the host's log for
`options check`, `checkpoint revert` and the `tick N: scripts:` lines. A
pressed about 40 ticks into the cinematic skips it, and the same revert
ends it in seconds. Close the windows once the lines are in: the cinematic
replays until then.
