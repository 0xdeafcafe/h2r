# The Director

Status: Partly built. Studio watches a paired Firefight game, applies a room plan's local rules and judges a brain's answers through a gate. The Haiku source (a Claude model call) is not built; `director.start {source: "haiku"}` is refused.
Code: `crates/apps/studio/src/director/` (the run), `crates/apps/studio/src/api/director.rs` (the methods), `crates/apps/studio/src/ui/console/director.rs` (the Console view). Tests: `director/tests.rs`, `director/run/tests.rs`, `ui/console/director.rs`.
Switch: none.

The Director reads the paired game once a second, keeps a pace line against a room plan's target, and nudges the game with a small set of verbs sent as `firefight.command`. Every action goes through one gate and is written to a trace file. The game's own director is never held; the script stays the floor.

```
 paired game ──firefight.state──► Builder ──► Obs (obs/1) ──► Policy (plan rules)
      ▲                                           │                 │
      │                                           └──► Triggers ──► Brain (scripted today)
      │                                                             │
      └──── firefight.command ◄── apply ◄── Gate.judge ◄────────────┘
                                                  │
                                                  └──► trace file (director-trace/1)
```

## Start a run

Pair a game first (`game.list`, `game.connect`), with Firefight running and the game the host.

| Source | Does | Starts from |
|---|---|---|
| Watch (`off`) | Reads the game and draws the pace; sends nothing | Console, Director, **Start Watch**; or `director.start {"source":"off"}` |
| Policy (`policy`) | Also applies the plan's rules through the gate | **Start Policy**; or `director.start {"source":"policy","plan":"<id>"}` |
| Scripted (`scripted`) | Policy, plus a brain that answers from a `script` list; for tests | `director.start` only |
| Haiku (`haiku`) | A Claude model call | Not built. The button is off and says so; the method refuses |

`director.start` takes `usd_cap` (0.01 to 2, default 0.25), `cadence_s` (3 to 30, default 8) and `dry_run` (judge and trace, send nothing). It refuses when no game is paired, the game lists no `firefight.state`, Firefight is not running, the game is not the host, or a run is on. `director.plans` lists the room plans; a run with no `plan` uses the first.

`start`, `act` and `rate` are owner only (`scope::OWNER_ONLY`): the Chat's session is refused them with `owner_only`, since `start` can spend the owner's key, `act` changes the owner's game and `rate` is the owner's verdict. A coding agent on the ordinary socket leaves them to the owner too ([Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md), section 4).

## Read the panel

The Console's third tab, **Director** (`ui/console/director.rs`), is drawn from `director.status`, the run's shared state; it makes no call to the game.

| Part | Shows |
|---|---|
| Header | State (Idle, Watching, Running, Stopping), source, plan, run clock (`m:ss`); the game paired or not and whether the `anthropic` Keychain key is there |
| Buttons | Start Watch, Start Policy, Start Haiku (always off, "not built"), Stop. A start is off with its reason while a run is on or no game is paired |
| Pace | Now against the plan's target over the last 120 s: the accent line is now, the dim line is the target |
| Players and zones | The first player's zone, distance, vehicle, shield and hp; one row a zone with distance in world units, seconds to reach, actors and whether it was looked at or visited |
| Decisions | The last eight, newest first: verb, the gate's worst verdict (`ok`, `clipped`, `stale`, `refused`; `(dry)` in a dry run), the reason and the decision's one-sentence `why` |
| Meter | Calls, dollars against the cap, cache read share of input tokens, latency p50 and p95, and stale, refused and fallback counts. Dollars at or over the cap turn red |
| Rate | After a stop, **Too easy**, **Right**, **Too hard** (the feel, optional) and **Good** or **Not good**, which call `director.rate` for the last run |

A run that ended by itself (ten failed samples in a row) shows `Ended: <why>` in the header.

## Read a trace

Each run writes `director/runs/<run>.jsonl` under the data root, one JSON row a line (`director-trace/1`, `director/trace.rs`). A run id is `YYYYMMDD-HHMMSS-xxxx` (UTC).

| Row `kind` | Holds |
|---|---|
| `run` | Run id, start time, source, model, cap, cadence, tuning, players |
| `obs` | One `obs/1` observation |
| `plan` | The plan in force and why (`start`, `round 2`, `named`) |
| `decision` | Source, trigger (`cadence`, `death`, `wave`, `idle`, `pace`, `rule:<n>`, `manual`), latency, tokens, dollars, the reply (actions and `why`) |
| `gate` | The verdicts of a decision |
| `apply` | The game call sent, with the command's tick and `seq` |
| `outcome` | Pace, vitals, deaths and kills 5, 15 and 60 s after an applied action |
| `reaction` | What the player did after a spawn: looked, moved toward or away, died, idled |
| `fallback` | Why the brain's answer was not used (`timeout`, `refusal`, `no_key`, `over_cap`, `bad_reply`) |
| `score` | `flow`, `close_calls`, `deaths`, `cheap_deaths`, `idle_s`, counts, dollars, `total`, `rating?` |

`director.decisions {since?, limit?}` reads the live run's decisions with their gate rows, applies and outcomes. `director.runs {limit?}` lists the files, newest first. `director.obs` answers the latest observation, or `REFUSED` when idle.

## The gate

`Gate::judge` (`director/gate.rs`) never calls the game. Each action gets one verdict.

| Verdict | Meaning |
|---|---|
| `ok` | Applied as asked |
| `clipped` | Applied with a smaller count, tier or length |
| `stale` | The reply answered an older observation or plan |
| `refused` | Not applied, with a reason of at most 120 bytes |

The check that decided is one of `shape`, `ids`, `stale`, `engine_budget`, `director_budget`, `reach` or `confirm`. A model reply carries at most three actions and a `why` of at most 160 bytes. A reply that does not arrive within 20 s becomes a `fallback: timeout` row and the plan's rules carry on.

## Rate a run

`director.rate {run?, good, feel?, note?}` appends a `score` row with the rating (`feel` is `easy`, `right` or `hard`); earlier rows stay as written. With no `run` it rates the last one. The score's `total` is 0 with any cheap death (a death within 2 s of an applied action), else `0.5 * flow + 0.3 * min(close_calls, 6) / 6 + 0.2 * (1 - min(idle_s, 120) / 120)`. The Console's buttons call the same function.

## Methods

| Method | Owner only | Answers |
|---|---|---|
| `director.status` | no | State, source, run, `t`, plan, the game (`paired`, `firefight`), `key_present`, and in a run `obs`, `pace`, `decisions` (8), `meter`, `trace`; `ended` after a self-ended run |
| `director.plans` | no | `{plans: [{id, note, pace_target, threat_points, verbs, skulls, rules}]}` |
| `director.start` | yes | `{run, trace, source, plan, catalogue}` |
| `director.stop` | no | `{run, seconds, decisions, applied, usd, score}` |
| `director.obs` | no | The latest `obs/1` |
| `director.decisions` | no | `{rows, next}` |
| `director.act` | yes | `{decision, verdicts}`: actions through the same gate as source `manual`; needs a run that is on |
| `director.rate` | yes | `{run, score}` |
| `director.runs` | no | `{runs: [{run, started_unix, source, model, rows, score}]}` |

Params and examples: `h2 studio methods`, and [the methods page](agent-api/agent-api-methods.md).

## Not verified

- A run against a real paired game (the loop is tested on a scripted game link).
- The Console view's layout at both densities.
- The Haiku source and the key's use in a call.

## Related

[Console](studio-console.md), [Chat](studio-chat.md), [agent API](agent-api/agent-api.md).
