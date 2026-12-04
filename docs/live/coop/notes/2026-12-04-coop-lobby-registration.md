# Co-op over Live: the run's lobby is the registration that knows the disc

Evidence for [live-coop-crate.md](../live-coop-crate.md#112-what-the-hooks-do)
(what `coop_live::lobby` answers) and for
[live-coop-test.md](../live-coop-test.md#123-the-checklist) (which lines the
checklist reads). Read from the code at origin/master `3503b513f3` (which
holds the `OnceLock`) and from the host's log of one run on 2026-12-03.

## 2026-12-03: a co-op lobby that hosts nobody

**Run.** `h2 coop test --players 2` on an agent's shell, so with
`H2_TIER=fast` (`.claude/settings.json`), Alpha's menus driven through the
agent API. Alpha signed in, opened Xbox Live and picked Co-op Campaign, and
the lobby opened. Nothing after that worked:

| Symptom | The log |
|---|---|
| The lobby's level was never advertised | no `the lobby holds ... ; advertised` line |
| Start Game did nothing | no `coop-live: lobby start state` line, no `session start` |
| Bravo could not join ("unable to join"; by the Friends list, "party required") | no line under `coop-probe` at all |
| The checklist stopped at step 2 | "Alpha's co-op hooks never started", which the host's log contradicts |

## Why: two registrations, and the first owned the lobby

**Code.** `coop_live::install` (`crates/extensions/game-core/src/coop_live.rs`)
kept the lobby it built in a `OnceLock`, so the first registration to run
owned it for the process. On the fast tier that first registration is not
the hosted run's:

| Order | Who registers | Disc path | Lobby |
|---|---|---|---|
| 1 | The lift's own plan: `boot::register_image_entries` calls `recomp::register_lift_replaced` (`crates/apps/boot/src/lib.rs`), which builds boot's three profile plans (`registration/profiles.rs`, `profile_cases`); the windowed profile has `coop_live` on and a Live HLE | none (`nowhere`) | built, no levels, takes the slot |
| 2 | The hosted run: `register_late_for_profile` with `disc: &opts.disc` | the disc | built with the disc's levels, `LOBBY.set` refuses it |

The fast tier cuts its module in the play process, so order 1 runs there;
the clang tier's module is cut elsewhere, so an owner's run has order 2
alone, which is why the recorded runs
(`crates/apps/cmd-drive/src/coop_drive/run-023244.log`) pass.

The row and the tabs reach the lobby through `coop_live::lobby()`, so the
Co-op Campaign row hosted the first lobby: it armed the first
registration's `Arm` and set its role to host. The hosted plan's hooks
answer their own `Arm`, never armed, and its own lobby never learned that
it hosts. Each hook is gated by `arm.active()` and the pinger's tick
returns unless the role is host, so nothing the probe says was said, the
advertisement never carried the campaign, and the joinable and start-state
lifts stayed down.

**Run.** The host's log (`Alpha.log` of the run) shows the order:

```
game_variants: no data root: the store is in memory and no saves are ported
agent: no XAPI input; the input methods are off
game_variants: no data root: the store is in memory and no saves are ported
game variants: a store was already open; this one is not used
agent: no XAPI input; the input methods are off
game_variants: no data root: the store is in memory and no saves are ported
agent: no XAPI input; the input methods are off
live: signing in to http://127.0.0.1:8075
...
tier: running the fast module .../h2boot/fast/libh2game.dylib
...
coop-live: co-op takes up to 4 players (coop.max_players)
coop_live: 15 campaign levels (15 named)
```

Three registrations run before the game signs in, each without a data
root (the profile plans); the hosted registration reads the disc's levels
after the module is cut. A `sample` of the host in the same session showed
two `h2-coop-ping` and two `h2-coop-watch` threads, one pair started
before the `play-session` thread and one after it (the sample is not kept).
At the row:

```
coop_live: hosting a co-op campaign in the game's own lobby
coop_live: Live menu row 3 opens the custom game lobby (row 2) in co-op mode
```

and no line under `coop-probe` follows. The older host log the tests keep
(`crates/apps/cmd-drive/src/coop_verdict/host-at-menu.log`) has one registration
before its `live: signing in`.

## The checklist was blind to it

**Code.** The same log has `coop_live: ...` where the checklist waits for
`coop-live: ...`. The game logs its co-op lines with
`logging::info!(target: "coop_live", ..)`, which prints the target as it is
written; a few lines are still printed by hand with `coop-live: `. The
merged log kept the second kind only (`coop_verdict::wanted`), and the
driver's `starts_with("coop-live: ")` never matched the first, so step 2
and every step after it that waits on a logged line reported "not seen",
and `--drive` would wait for lines that never came.

**Code.** `Supervisor::pump` (`crates/apps/cmd-drive/src/coop_test_cmd.rs`)
writes each game line as `coop_verdict::as_step_spelled(without_level(..))`:
the level dropped, and `coop_live: ` written `coop-live: `. The merged log,
the driver and the checklist read one spelling.
**Test.** `a_co_op_line_under_its_log_target_is_kept_as_the_steps_name_it`
(`coop_test_cmd`), `a_line_under_the_log_target_is_written_as_the_steps_name_it`
and `step_6_says_why_the_lobby_has_no_level_to_advertise`
(`coop_verdict`).

## The fix

**Code.** The slot is a `Mutex<Option<Arc<Lobby>>>` and `take_lobby` decides
whose it is: a registration that knows the disc takes it, one that does not
fills it only while it is empty. Only the run's lobby starts the pinger and
the guest watcher. `Lobby::sync_retail` says why a host has no level to
advertise, once per reason (`the lobby's level is not advertised: ...`), and
the checklist's step 6 quotes it.
**Test.** `the_registration_that_knows_the_disc_owns_the_lobby` and
`a_retail_host_with_no_level_says_why_once_per_reason`
(`crates/extensions/game-core/src/coop_live/tests.rs`).

## The fix in a game

**Run.** The same harness on the branch with the fix (2026-12-04, run 4:
`h2 coop test --players 2 --auto`, the host's menus driven through the agent
API). At the Co-op Campaign row, in the host's log:

```
coop-live: hosting a co-op campaign in the game's own lobby
coop-live: Live menu row 3 opens the custom game lobby (row 2) in co-op mode
live: session 89cd45d4510419a8 advertised for 10.2.0.2:31000
coop-probe: session 0x52e0f8: state 5, peers 1 (max 16), players 1 (max 16), host (host peer 0, local 0/0), protocol 1 (synchronous), difficulty 1, campaign 1 map 105, privacy 0, class 1
coop-probe: joinable: true (retail false; players 1 of 16, difficulty 0x1)
coop-live: lobby start state 7 (co-op wants one console) answered 9 for 1 console (alone; friends join in progress)
coop-live: the lobby holds Cairo Station on Normal; advertised
```

The lobby's panel reads `Cairo Station on Normal` with its description
(`render.capture`), and `bots.add` for two seated two Clankers as peers 1
and 2. The checklist read steps 1 to 6 from the merged log, spelled as the
harness writes them now. The run stopped at the campaign start, which is
[the next note's](2026-12-04-coop-campaign-start.md).

## To reproduce

Walk the host to the co-op lobby on the fast tier and read its log:

```sh
h2 coop test --players 2 --root <dir> --dry-run
```

prints each game's `h2 play` line, variables included. Run the host's, pick
Xbox Live and Co-op Campaign, and look for `the lobby holds ... ;
advertised`. At origin/master `3503b513f3` the line never comes and nothing
is said under `coop-probe`; with the fix both come.
