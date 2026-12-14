# The Director

Status: Adaptive Incursion has a solo Rush pilot. Its [local neural Director](#incursion-design-target) is a design target. Studio also directs Firefight and runs the fixed Falls Road driving test. See [Not verified](#not-verified) for coverage.
Code: `crates/apps/studio/src/director/` contains `live.rs` (adaptive Incursion), `run.rs` (Firefight), `expedition.rs` (Falls Road) and `brain/rush.rs` (shared session transport). The methods are in `crates/apps/studio/src/api/director.rs` and controls in `crates/apps/studio/src/ui/console/director.rs`.
Tests: `director/live/tests.rs`, `director/live/brain.rs`, `director/run/tests.rs`, `director/brain/tests.rs`, `api/tests/director_scope_tests.rs`, `ui/console/director.rs`.
Switch: none.

Studio's Director watches a paired game. In the [Incursion pilot](#incursion-pilot) it plans new ground, defenders and objectives as the player moves. [Falls Road](#falls-road) tests a fixed route without a model or combat.

In [Firefight](#start-a-run), the Director reads the game once a second
and compares the pace with a room plan. The game's script runs the waves.
Studio sends any adjustments through `firefight.command`. Both modes use
the owner's Rush login for model decisions.

```
 paired game ──firefight.state──► Builder ──► Obs (obs/1) ──► Policy (plan rules)
      ▲                                           │                 │
      │                                           └──► Triggers ──► Brain (Rush | scripted)
      │                                                             │
      └──── firefight.command ◄── apply ◄── Gate.judge ◄────────────┘
                                                  │
                                                  └──► trace file (director-trace/1)
```

## Adaptive Incursion

### Incursion design target

**The player shapes the plan and gets a new choice in return.** One trained, non-language neural network runs locally as the silent Director, without Studio or a runtime language model. Choosing to linger at an overlook or return to it might inspire a similar vantage point in the next valley, or the Director may leave things quiet. A squad needs local evidence to rush the player, who can see the patrol leave the yard, hear boots on the stairs and slip out through the opening.

The network should invent and revise unseen routes, encounters and objectives while preserving visible ground, promised goals and earned advantages. Build lived-in human bases into monumental Forerunner architecture, mixing purposeful vehicle routes and tight interiors in any order. Every connection must fit one continuous 3D world, with real slopes, clearance and a way back through each pass or tunnel, without teleports or loading screens. Native game AI should supply most inhabitants and all opposition, with Clankers as optional teammates.

### Incursion pilot

The Rush pilot offers fixed [layout and encounter options](#incursion-api). **Traversal** plays objectives and gates with zero Clankers. **Opposing bot pilot** is the default historical combat experiment. Neither supplies native squads.

Pair Studio with a writable Incursion game and open **Console → Director → Incursion · Adaptive Director**. **Start Incursion** and **Observe** each open one silent session through the owner's Codex account in Rush.

| Mode | What to expect |
|---|---|
| Start Incursion | Start alive on the pad of a fresh [private host](editor-scenario.md#new-maps). Resume play first. The host must report `incursion.status` ready and inactive, with no live patches or instances. Studio publishes the canyon and prepares the next place. |
| Traversal (owner API) | Start on the same pad with `{"action":"start","source":"rush","traversal":true}`. Studio checks `incursion.status.traversal_ready` before publishing the canyon. Use `source: "scripted"` to exercise the route without a model. |
| Observe | Record observations and build proposed places offline. No host encounter or fresh map is required. Nothing is published to the game. |
| Stop Incursion | Stop taking decisions, retire the active encounter and close the Rush session. The ground stays in place. Reload Incursion before another live run. |

The pilot supports one human and up to four destinations after the canyon. The Director places human bases beside split Forerunner spires and sheltered galleries. The shore has a rocky beach and solid pier without rendered water.

| Stage | What happens |
|---|---|
| Canyon | Drive to the exit to reveal the first destination. The Director can revise the next unseen place until the crossing. A failed revision or slow session leaves the last checked plan in reserve. |
| Arrival | In the opposing bot pilot the HUD names the patrol's destination three seconds before arrival. A redirect also gives three seconds of warning. |
| Control | Hold each required zone for two seconds. The final capture earns one overshield and marks the exit. Defeating a patrol leaves the order in force. |
| Exit | Reach the exit after completing the order to open the next place. At the fourth destination, finish in the turnaround between the pylons, within 1.5 world units of the floor. |
| Recovery | Respawn at the last entry reached, or on the pad before the first crossing. If both vehicle bays are blocked, continue on foot. Pausing preserves the last sample. Resuming requires the same map epoch. |

If the [host](../../extensions/agent/agent-api-sim.md#incursion-encounters) refuses or loses a traversal encounter, the run fails and the gate stays closed. Only the **opposing bot pilot** can bypass an unavailable encounter, preserving earned progress without granting a new reward. If the patrol fails to deploy but the control still works, the player must hold it.

### Incursion API

Use `director.incursion` on the ordinary Studio socket. Only the owner may start or stop a run. The Falls Road blockout and adaptive run cannot own the same game at once.

| Action | Result |
|---|---|
| `check` | Build the canyon and default continuation offline. Returns `{canyon, fallback, plan, max_destinations, neural}` with features for the fallback. With `all: true`, check 48 designs in each of four slots, including joins and capacity, then train the [environment scorer](#offline-environment-scorer). Returns `{sweep, neural}`. |
| `geometry` | Solve one place offline. Pass integer `index` 0 for the canyon or 1–4 for a destination. Returns `{report, patches, instances}`. Destinations also return `neural` and accept optional `design` and `model` objects. |
| `start` | Set `source` to `rush` or `scripted`. Optional booleans `traversal` and `observe_only` default to false and cannot both be true. Studio refuses unknown actor options. If the first Rush start returns `REFUSED`, check account readiness in `director.status`. |
| `status` (default) | Returns `state` and, for a run, `mode` (`traversal`, `opposing_bot_pilot` or `observe_only`), `traversal`, `run`, `source`, `trace` and any session, latest observation or errors. States are `idle`, `starting`, `observing`, `playing`, `stopping`, `stopped`, `failed` and `completed`. |
| `stop` | Requests shutdown and reports the current state. |

For a visual check, call `director.incursion` with `{"action":"geometry","index":1,"design":{"kind":"shore","side":"south","scale":"wide"}}`. Omitted fields default to freight, north, split, compact and tunnel. `live.rs` returns anchors, routes, checks, counts and the full [region payloads](../../extensions/agent/agent-api-edit.md#incursion-regions) without pairing, writing files or publishing. Patches carry base64 heights, holes and weights, and instance hulls carry draw faces and collision planes.

At each destination Studio checks two walks between the yard and dispatch in both directions with the gate closed. The front ramp follows `report.to_deck` and the east route through stores follows `report.checks.east_return`. The [offline pathfinding check](../../engine/sim-ai/actors-on-live-ground.md#incursion-corridor) in `report.checks.native_corridor` covers only the front approach across the seam and up the ramp. It runs without live actors.

The scripted fixture proposes wide freight in a vehicle or compact landing on foot. It reserves the last of two revisions for a voluntary visit. A stop can suggest a shore with either control, a return can suggest a relay, and a visible return can prompt one patrol diversion per place.

The owner and this match's Director can use the following tools.

| Method | Input and result |
|---|---|
| `director.incursion.obs` | `{run}` returns the latest observation, including map `epoch`, plan `revision`, `observation` number, game `tick`, `index`, `mode`, player, route, events, `visit`, `encounter`, `current` and `pending` plans, recent results, `can_plan` and `can_redirect`. In play, `anchors` gives `entry`, `yard`, `deck_or_rim`, `exit`, `forward` (+x) and `north` (+y). |
| `director.incursion.act` | Copy `run`, `epoch`, `revision` and `observation` from one sample. Supply `action`, a `reason` of 1 to 400 bytes and the action fields below. A receipt `{queued, decision, observation, revision}` confirms queuing. Check `recent` or the trace for the outcome. |

| Action | Fields |
|---|---|
| `plan` | `design` with `kind` (freight, shore, landing), `side` (north, south), `approach` (split, switchback), `scale` (compact, wide) and `exit` (tunnel, pass). Supply `squad_size` (1–4), `target` and `objective` (each yard or deck), and optionally `sequence`. Replaces only an unseen destination. Traversal retains size and target as design intent and sends no arrivals. |
| `redirect` | Only when `can_redirect` is true. Set `target` to `visit.zone` (yard or deck). Leaves the objective and next plan intact. |
| `wait` | No additional fields. |

`sequence` is `single` (default, hold `objective`), `relay` (hold it then the opposite zone) or `either` (free choice, with `objective` preferred). `current` preserves the revealed plan. The host reports the current `encounter.objective`, `sequence`, ordered `secured` zone strings and `objective_complete`. During a warning `pending_target` names the new zone while `target` stays put, then returns to null on release or cancellation.

`live/watch.rs` reports `visit` after four seconds on foot within three world units in the rim, yard, deck, north or south zone. A return requires a second settled on each visit and a second physically outside the area, on foot or in a vehicle. Death, missing positions, stale samples, pause timeouts, mandatory holds and a new place break continuity. The evidence includes `id`, `zone`, `dwell_ticks` (30 per second), `revisits` and `response` (null, plan, redirect or wait).

The Director may answer a visit once, and planning requires `can_plan` on both the cited and current samples. Only the opposing bot pilot can redirect a living patrol at its post with an open objective and no pending move. Studio estimates visibility at 6–45 world units against solved ground and solids, without testing facing or moving cover. The host checks the walk to the dispatch window and handles warning, cancellation and movement.

Only one decision can await a game sample. The worker rechecks revision, the 90-second observation window, any visit and local redirect eligibility before applying it. The trace at `<data>/director/incursion/<run>/incursion.jsonl` links each decision to its observation and names the earlier decision in `supersedes` for a replacement.

### Offline environment scorer

Call `director.incursion` with `{"action":"check","all":true}` on the ordinary
Studio socket. Allow time for the full terrain sweep. The [scorer](../../../crates/apps/studio/src/director/live/place/neural.rs)
uses the [compiled preferences](../../../content/incursion/environment-preferences.json)
and returns the fitted model in the reply. The [preference ledger](../../../content/incursion/environment-preferences.md)
records the evidence and limitations of each design choice. No images, text
embeddings or player traces enter training. The scorer ranks existing checked
proposals. It neither generates routes nor changes the live pilot.

For an experiment, supply `preferences` with `all: true`. The array replaces
the defaults for that call only. Supply 1–32 objects with exactly these keys.

```json
[{"id":"fork-study","feature":"fork_span","target":0.75,"weight":1.0}]
```

IDs must be unique and contain 1–64 ASCII letters, digits, dots, underscores or
dashes. Each target lies in [0, 1] and each positive weight is at most 10.
Unused axes are masked. The feature vector follows this order. Each raw value
is scaled linearly from the listed range to [0, 1] and clamped.

| Feature | Range | Measurement from the solved place |
|---|---|---|
| `fork_span` | 0–48 wu | Peak lateral gap between corresponding road samples up to the yard |
| `road_bend` | 0–48 wu | Sum of absolute lateral steps on the primary approach to the yard |
| `deck_offset` | 0–48 wu | Lateral distance from yard to deck |
| `walk_stretch` | 1–4 | Front walk length divided by straight 3D distance between its endpoints |
| `rim_relief` | 0–48 wu | Height range across both terrain rims, sampled every 4 wu at y = ±80 within 64 wu along x of the yard |
| `rim_asymmetry` | 0–48 wu | Mean absolute difference between opposite samples on those rims |
| `overhead` | 0–1 | Fraction of primary road samples past the yard whose upward ray meets a solid above 1.6 wu, excluding the gate |

The teacher score is the weighted mean of `1 − abs(feature − target)`.
Compare only pairs within the same slot and split. Ignore teacher differences
at most 0.000001. Each split needs at least one remaining pair. All 128 freight
and shore rows form the training set. All 64 landing rows stay out of fitting,
including mirrored and terminal variants. The families share a construction kit.
Held-out agreement measures how well the network recovers these judgments.
It cannot establish visibility, novelty or player enjoyment.

| Field under `neural` | Full check result |
|---|---|
| `preferences`, `seed`, `epochs` | Effective labels, fixed seed and 64 training passes. The [network](../../../crates/apps/studio/src/director/live/place/neural/network.rs) shuffles training pairs deterministically and updates both layers by pairwise logistic loss. |
| `metrics` | Candidate counts, held-out kind, `initial_train`, `train` and `held_out`. Each evaluation reports pairs, correct orders, ties, strict accuracy (ties score zero) and mean logistic loss. |
| `ranking` | All candidates grouped by ascending `index`, then descending neural `score` with sweep order breaking ties. Rows include `design`, normalized `features`, `teacher` and `held_out`. |
| `model` | Schema `incursion-environment-tanh-v1`, feature order and ranges in `normalization`, active mask and exact float32 coefficients. Center each active feature with `2x − 1`, zero the others, compute `tanh(hidden × x + bias)` for eight units, then dot with `output`. Higher scores rank first. |

To replay a row, pass its `index` and `design` with the full `neural.model`
object as `model` to `geometry`. Compare `neural.features` and `neural.score`
with that row on the same build. Without a model, destination geometry and
the short check return features, normalization and a null score. Studio
stores no model between calls and writes no files.

### Incursion session isolation

`director/live/brain.rs` uses the common Rush transport and the
[Incursion prompt](../../../crates/apps/studio/src/director/live/brain/first.md).
The first validated sample starts the conversation.

The game schedules a push every 15 seconds or on an event at least three game seconds after
the last scheduled push. While a turn runs, Studio keeps one pending
request and sends the latest observation when the turn ends. Studio
limits a session to 150 pushes.

If the opening turn exceeds 60 seconds or a later turn exceeds 30 seconds,
Studio refuses further session calls and cancels any queued Rush decision
before stopping that session. It records the timeout in the trace's
`disconnect` row and reports `brain_error`. The game keeps the checked route.

The session runs `"$H2_STUDIO_EDITOR" call` with an explicit
`--socket "$H2_STUDIO"`. The match listener accepts only its two tools
and checks its bound run against both the request and active run. A
connection from an earlier match cannot take over the next one. The
Firefight socket cannot use either Incursion tool.

The restrictions apply to Studio's endpoint. Codex still runs with the
same full shell access as the Firefight Director.

Each run holds a lock on its `rush.id` file. At startup Studio ignores
receipts held by another window and stops leftover sessions only when
both the receipt and the Rush tag `studio=incursion` match.

## Falls Road

Falls Road is a playable blockout for testing driving and orders. Its
terrain patches, solid gates and buildings use placeholder scenery.
Water, distant scenery and finished materials are outside this test.

Open **Console → Director → Incursion · Falls Road blockout**. Pair Studio with a
writable solo game on the `incursion` map, locally or on the lab. Start
with the player alive on the pad. **Start Falls Road** builds the route and
shows the current order, countdown or hold progress and retries.
**Stop Falls Road** ends the expedition. The Firefight controls below it
operate independently.

The route in [falls-road.json](../../../content/incursion/maps/falls-road.json)
runs from the canyon to the cliff base, island, raised coast and forest.
Studio keeps the ground behind the player in place. The complete route
uses 155 terrain cells including the approach from the pad. Gates hold the
player at crossings while the next place is being built.

The offline check compares all 65 height samples on every shared edge.
It follows the low road at half-unit intervals or closer. `low_road`
reports its length in world units, steepest grade in degrees and the
position of that grade.

The island camp sits on a turnout. The check reports the minimum distance
from a road sample to the island and forest camps’ horizontal hull bounds in
`camp_clearance_wu`. It reserves four units on each side of the centreline
plus a quarter unit for the gap between samples. Drive the route to check
the deliberate obstacles, turns and headroom.

| Order | What to do |
|---|---|
| Beat the Drop | Reach the pass in under 30 seconds for a clear run into the hangar. A slower crossing leaves a chicane. |
| Free the Freight | Hold the winch on foot for 20 seconds or take the haul road past it. |
| Link the Islands | Hold the high pylon on foot for 15 seconds or take the low road. |
| Break the Blockade | Cross the last barrier on the viaduct or the flats. |
| Carry the Light | Reach the falls pad on foot or in the vehicle. |

The run allows two checkpoint retries. The encounter descriptions stay
in the route data. This driving run has no combat.

`director.expedition {action?}` calls `director/expedition` through
`api/director.rs`. Only the owner can start and stop. Chat can inspect
the route and its progress. The Director's own socket excludes this method.

| Action | Result |
|---|---|
| `check` | Builds offline without a pair and returns `{places: [{id, patches, instances, order, encounters, exit}], patches, instances, seams, low_road, waypoints: [[x, y]]}`. A build error returns `FAILED`. |
| `start` | Starts work on the paired game and returns the run report. No pair returns `REFUSED`. Check status for errors the worker encounters. |
| `status` (default) | Returns `{state, journey?, patches, instances, error?}`. States are `idle`, `building`, `driving`, `stopped`, `failed` and `extracted`. `journey` includes the place, phase, order, target, race or hold clock, retries and completed outcomes. Times are in game ticks at 30 ticks per second. |
| `stop` | Requests a stop and returns the current report. The worker sets `stopped` when it exits. Ground stays under the player. Return to the start pad to restart. |

## Start a run

Pair a game first (`game.list`, `game.connect`), with Firefight running and the game the host.

| Source | Does | Starts from |
|---|---|---|
| Watch (`off`) | Reads the game and draws the pace; sends nothing | Console, Director, **Start Watch**; or `director.start {"source":"off"}` |
| Policy (`policy`) | Also applies the plan's rules through the gate | **Start Policy**; or `director.start {"source":"policy","plan":"<id>"}` |
| Director (`rush`) | Policy, plus a model in a Rush session that is pushed the fight and answers by calling `director.act` | **Start Director** (on only when the account is `ready`); or `director.start {"source":"rush"}` |
| Scripted (`scripted`) | Policy, plus a brain that plays a `replies` list; for tests, needs no account | `director.start` only |

`director.start` takes `agent` (`claude` or `codex`), `model`, `effort`, `plan`, `max_turns` (1 to 400, default 150), `cadence_s` (5 to 60, default 15), `dry_run` (judge and trace, send nothing) and, for `scripted`, `replies`. A rush run takes `agent` when named, else Codex when it is signed in to Rush, else Claude. Model and effort default to `gpt-6-luna` and `low` for Codex, `haiku` and `low` for Claude. It refuses when no game is paired, the game lists no `firefight.state`, Firefight is not running, the game is not the host or a run is on; for `rush` also when there is no `rush`, it is older than the Director's minimum, no account is signed in, the named agent is not, Studio has no director socket (`--no-listen`) or the account check has not answered yet (call again). `director.plans` lists the room plans; a run with no `plan` uses the first.

`scope::OWNER_ONLY` reserves `start`, `act`, `terrain`, `site`, `template` and `rate` for the owner. `scope::chat_call_refusal` also reserves the `start` and `stop` actions on `director.expedition`. The Director's own socket has its own [allowlist](#the-fences). A coding agent on the ordinary socket leaves owner actions to the owner ([Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md), section 4).

## The Rush conversation

```
 Studio (director worker)                    Rush session "Director" (Codex or Claude)
   each trigger:  rush session send  ───────►  reads the push
                                               decides
   director socket ◄── h2 studio director.act ──  calls the tool, zero or more times
     Actor::Director
     gate ─► game ─► verdicts ─────────────────► reads the verdicts
   rush session wait --until turn  ◄──────────  ends its turn
```

One session a run, started by `director.start` and stopped by `director.stop` (`rush session stop`). The conversation is the game's memory: a kept session would carry the last game's zones and grow without end.

On start Studio stops any session an earlier Studio left running with the mark `studio=director` (`rush session list --meta studio=director`). The model acts by a shell command the first message gives it; the verdict comes back as the command's result, so it learns from a refusal in the same turn. Studio parses no reply: the turn's last words go in the trace (`turn` row) only, and the turn's whole content, the model's words and calls, goes in a `words` row, since Rush cannot read a session after it stops.

### The session

Built by `rush_run::SessionSpec::args`, run by `brain/rush.rs`:

```
rush session start --cwd <data>/studio/director/session --agent <claude|codex>
     --session-id <uuid> --name Director --prompt-file <data>/studio/director/first.md
     --meta studio=director --meta studioRun=<run id> --model <M> --effort <E>
     [--permission-mode full-access]
     --env H2_STUDIO=<director socket> --env H2_STUDIO_EDITOR=<this executable>
     --env H2_STUDIO_CHAT=director --env H2_DIRECTOR_RUN=<run id> --json
```

| Part | Value | Note |
|---|---|---|
| `--cwd` | an empty folder Studio makes | Not the checkout: no project instructions, skills or memory load, so the agent's own preamble stays small |
| `--name`, `--meta` | `Director`; `studio=director`, `studioRun=<run id>` | The Chat's history lists `--meta studio=chat` only, so a director session never shows there |
| `--model`, `--effort` | Codex `gpt-6-luna`, `low`; Claude `haiku`, `low` | `director.start` may name others |
| `--permission-mode` | Codex `full-access`; Claude unset | Rush surfaces no permission request for Codex in any mode, and `read-only` blocks the socket. Nothing is asked of Studio, so no approver exists; the fences below hold instead |

Console, Director shows the session's first eight characters in the account row.

### The fences

| Fence | Holds |
|---|---|
| The director socket | `Listener::director` carries `Actor::Director` and admits `director.act`, `director.obs`, `director.terrain`, `director.site`, `director.places` and `director.templates` only (`api/scope.rs`, `DIRECTOR_ADMITTED`); every other method is refused with `data: {scope: "director", why: "not_admitted"}`. The session's `director.act` is judged as source `rush` and needs the run's id |
| The gate | `Gate::judge` checks every action ([The gate](#the-gate)); the model cannot reach the game another way |

The model runs unsandboxed in Codex's `full-access` mode, so these two are the whole fence; the first message tells it the command only talks to Studio and to run it outside any sandbox. The owner is told when the Director starts.

### The pushes

Plain lines, not JSON (`brain/text.rs`). The first message is `assets/director/first.md` with the catalogue and the first plan and run id appended; the places of the map follow the plan; it is byte-stable for one catalogue and plan.

| Push | Sent | Lines |
|---|---|---|
| `[obs t= tick=]` | A trigger with no turn under way | Pace now, target, 30 s average; a line a player (zone, vehicle, shield, hp, look); `threat` live, cap, mine, far, nearest, engaging; `budget` actors, threat, acts; `mine:` each squad the director placed as `slot class xN zone Z`, or `mine: none`; `zones:` only those changed since the last push; `after:` the windows closed since; `events:`; `gaps:` when they change |
| `[event t= tick=]` | A death or a new wave into a turn under way | One line and the lives left |
| `[plan <id>]` | A new plan, prepended to the next push | The plan as JSON |

Triggers (`director/policy.rs`): `cadence` (every `cadence_s`, stretched to one and a half times the median turn), `death`, `wave`, `idle`, `pace`, `plan`. A turn under way is left alone: only a death or a wave is sent into it; any other trigger is skipped and counted, since an interrupt throws away a call in flight and the verdict the model was about to read.

### The turns

| Limit | Value | When reached |
|---|---|---|
| `max_turns` | 150 (1 to 400) pushes a run | One `fallback: out_of_turns` row; the plan's rules carry on and the model is not pushed to |
| Turn timeout | 30 s | `rush session interrupt`, a `fallback: turn_timeout` row |
| Opening timeout | 60 s | The first message's turn is given up and pushes begin (`fallback: opening_timeout`) |
| Session gone, send failed | | `fallback: session_gone` or `send_failed`; the rules carry on |

### Measured timings

Measured once, with a stand-in tool that talks to a Unix socket, on Codex `gpt-6-luna`, effort `low`, `full-access`, from the first message and three pushes.

| Push | To the call at the socket | To the turn's end |
|---|---|---|
| First message | 6.3 s | 7.7 s |
| Three `[obs]` pushes | 2.9 to 8.5 s | 5.6 to 10.6 s |

A `session send` returns in 0.03 to 0.2 s. The meter keeps the live figures (below); `slow` is set when the median push to first call passes half the gate's stale window.

## Read the panel

The Console's third tab, **Director** (`ui/console/director.rs`), shows
[adaptive Incursion](#adaptive-incursion) and [Falls Road](#falls-road) above the Firefight panel. It reads the run
reports and the account check without calling the game from the draw.

| Part | Shows |
|---|---|
| Header | State (Idle, Watching, Running, Stopping), source (Watch, Policy, Director, Scripted), plan, run clock (`m:ss`); the game paired or not |
| Account row | By `account.state`: `checking`; `no_rush` with why, **Install Rush** and `brew install 0xdeafcafe/tap/rush`; `old_rush` with the version found and `brew upgrade rush`; `signed_out` with a **Sign in** button (opens Agent, where Rush's sign-in is); `ready` with the agents signed in, and in a run the agent, model and short session id |
| Buttons | Start Watch, Start Policy, Start Director, Stop; a Codex or Claude picker beside them when both are signed in. A start is off with its reason while a run is on or no game is paired; Director is also off unless the account is `ready` |
| Pace | Now against the plan's target over the last 120 s: the accent line is now, the dim line is the target |
| Players and zones | The first player's zone, distance, vehicle, shield and hp; one row a zone with distance in world units, seconds to reach, actors and whether it was looked at or visited |
| Decisions | The last eight, newest first: verb, the gate's worst verdict (`ok`, `clipped`, `stale`, `refused`; `(dry)` in a dry run), the reason and the decision's one-sentence `why` |
| Meter | Pushes, turns, turns left; calls by verdict; waits, skipped, mid-turn, interrupts, fallbacks; push to first call and turn length as p50 and p95; the cadence in use. **Slow** shows in amber when `slow`; **Out of turns** in red at none left. No dollars, no tokens |
| Rate | After a stop, **Too easy**, **Right**, **Too hard** (the feel, optional) and **Good** or **Not good**, which call `director.rate` for the last run |

A run that ended by itself (ten failed samples in a row) shows `Ended: <why>` in the header.

## Read a trace

Each run writes `director/runs/<run>.jsonl` under the data root, one JSON row a line (`director-trace/1`, `director/trace.rs`). A run id is `YYYYMMDD-HHMMSS-xxxx` (UTC).

| Row `kind` | Holds |
|---|---|
| `run` | Run id, start time, source, agent, model, effort, session, first message hash, cadence, `max_turns`, tuning, players |
| `obs` | One `obs/1` observation |
| `plan` | The plan in force and why (`start`, `round 2`, `named`) |
| `session` | The Rush session's id, written once the session has started (the `run` row's `session` is null: that row is written first) |
| `push` | A message to the model: trigger, mid-turn or not, bytes, hash |
| `decision` | Source, trigger (`cadence`, `death`, `wave`, `idle`, `pace`, `rule:<n>`, `manual`), the push it answers, latency, the reply (actions and `why`) |
| `gate` | The verdicts of a decision |
| `apply` | The game call sent, with the command's tick and `seq` (none for `world.patch.set`) |
| `place` | One place or Director terrain judged: `{id, cells, source, verdict, reason}`, `verdict` `ok` or `refused` (also a failed apply), `reason` empty for `ok`; written for every `open_place` and every `director.terrain` with `apply` from the Director's socket, besides the verb's own `decision`, `gate` and `apply` rows |
| `turn` | One model turn: its push, length, calls and last words |
| `words` | What the model said and called in a turn, read at its end (below) |
| `outcome` | Pace, vitals, deaths and kills 5, 15 and 60 s after an applied action |
| `reaction` | What the player did after a spawn: looked, moved toward or away, died, idled |
| `fallback` | Why the model's turn was not used (`turn_timeout`, `opening_timeout`, `skipped`, `send_failed`, `session_gone`, `out_of_turns`, `no_account`) |
| `score` | `flow`, `close_calls`, `deaths`, `cheap_deaths`, `idle_s`, counts, `total`, `rating?` |

### The `session` and `words` rows

`{"kind":"session","session":"<id>"}` is written once, at the first second after the brain's thread has made the session. A run with no Rush session (policy, scripted) has none.

At each turn end the brain's watcher reads the turn with `rush session read <id> --last 1 --json` through the shared runner, and the loop writes one `words` row after that turn's `turn` row (the opening turn has none, since no push answers it):

```json
{"kind":"words","push":3,"items":[
  {"at_ms":41250,"role":"assistant","text":"pace is low, adding grunts"},
  {"at_ms":41890,"role":"tool","tool":"Bash","text":"running a command"}]}
{"kind":"words","push":4,"error":"rush session read: no such session"}
```

| Field | Holds |
|---|---|
| `push` | The push whose turn this is |
| `items[].at_ms` | Run milliseconds (the `push` row's `sent_ms` clock), made from the entry's own time and clamped to the turn |
| `items[].role` | Rush's `who`: `assistant`, `tool` |
| `items[].text` | The entry's text, at most 4000 characters |
| `items[].tool`, `args`, `result` | A tool call; `args` and `result` are kept when Rush gives them, which `rush session read --json` does not yet (it gives a one-line `text` such as `running a command`) |
| `error` | In place of `items`: why the read failed. A failed read never fails the run |

Rush keeps no readable conversation for a Codex session: its first read answers `no conversation rush can read`, the run has that one `words` row and the watcher reads no later turn (`brain/rush.rs`, `NO_CONVERSATION`). The model's reasoning for such a run is each decision's `why` and each turn's last words.

`director.decisions {since?, limit?}` reads the live run's decisions with their gate rows, applies and outcomes. `director.runs {limit?}` lists the files, newest first. `director.obs` answers the latest observation, or `REFUSED` when idle.

## The gate

`Gate::judge` (`director/gate.rs`) never calls the game. Each action gets one verdict.

| Verdict | Meaning |
|---|---|
| `ok` | Applied as asked |
| `clipped` | Applied with a smaller count, tier or length |
| `stale` | The reply answered an older observation or plan |
| `refused` | Not applied, with a reason of at most 120 bytes |

The check that decided is one of `shape`, `ids`, `stale`, `engine_budget`, `director_budget`, `reach` or `confirm`. For `open_place`: `ids` needs a place of the map's bank that is not open this run; `director_budget` allows one a `place_gap_s` (default 60 s) and `place_cells` (default 64) cells open in all, counting the terrain the Director built too; `reach` refuses while a live player is within `place_clear_wu` (default 12 wu) of any of the place's cells, measured in xy to the cell squares, or has no known position. The tuning is `GateTuning`; a refused or failed open leaves the place closed. A reply carries at most three actions and a `why` of at most 160 bytes; a slot not in the director's own squads is refused.

## Rate a run

`director.rate {run?, good, feel?, note?}` appends a `score` row with the rating (`feel` is `easy`, `right` or `hard`); earlier rows stay as written. With no `run` it rates the last one. The score's `total` is 0 with any cheap death (a death within 2 s of an applied action), else `0.5 * flow + 0.3 * min(close_calls, 6) / 6 + 0.2 * (1 - min(idle_s, 120) / 120)`. The Console's buttons call the same function.

## Methods

| Method | Owner only | Answers |
|---|---|---|
| `director.incursion` | geometry, start and stop | Solve geometry, check, start, inspect or stop [adaptive Incursion](#incursion-api). |
| `director.incursion.obs` | no | Latest observation for the specified run. |
| `director.incursion.act` | owner or match session | Queue a plan, redirect or wait against an observation. |
| `director.expedition` | start and stop | Check, start, inspect or stop the solo [Falls Road](#falls-road) run on Incursion. Omit `action` for status. |
| `director.status` | no | State, source, run, `t`, plan, `game` (`paired`, `firefight`, `role?`), `account` (`state`: `checking`, `ready`, `no_rush`, `old_rush`, `signed_out`; `claude`, `codex`, `socket`; `rush?`, `version?`, `why?`, `agent?`, `model?`, `session?`), `pace`, `decisions` (8), `meter`, and in a run `obs`, `trace`; `ended` after a self-ended run |
| `director.plans` | no | `{plans: [{id, note, pace_target, threat_points, verbs, skulls, rules}]}` |
| `director.places` | no | `{map, places: [{id, note, cells, open}]}`: the bank of `map` (default the run's game's map; case-insensitive), `open` for the run's own map; also the Director's own socket |
| `director.start` | yes | `{run, trace, source, plan, agent?, model?, effort?, catalogue}` |
| `director.stop` | no | `{run, seconds, decisions, applied, turns, score}` |
| `director.obs` | no | The latest `obs/1`; also the Director's own socket |
| `director.decisions` | no | `{rows, next}` |
| `director.act` | yes | `{decision, verdicts, now}`: actions through the gate, as source `manual` from the owner or `rush` from the Director's socket (which names `run`); needs a run that is on |
| `director.rate` | yes | `{run, score}` |
| `director.runs` | no | `{runs: [{run, started, seconds, source, agent, turns, total, rating}]}`, newest first |
| `director.replay` | no | `{out, cards, decisions, bytes}`: writes the replay page for a trace to `out` (see Replay) |
| `director.terrain` | yes | `{report, patches}`, with `apply` also `{applied, ground, game}`: builds live terrain patches from a spec (see Terrain); also the Director's own socket, where `apply` is judged as an `open_place` is |
| `director.site` | yes | `{report, instances}`, with `apply` also `{applied, removed, ground, game}`: builds live structures (rooms, cover, ramps, towers, rocks) from a spec (see Sites) |
| `director.templates` | no | `{templates}`, `{theme, template}` or `{checks, ok, failed}`: the bank of place templates, listed, whole or checked (see Templates); also the Director's own socket |
| `director.template` | yes | `{terrain, sites}`: stamps a template at a lattice cell and height, dry or with `apply` (see Templates) |

The `meter` is `{pushes, mid_turn, skipped, turns, acts, ok, clipped, refused, stale, waits, interrupts, fallbacks, act_ms_p50, act_ms_p95, turn_ms_p50, turn_ms_p95, cadence_s, slow, turns_left}`.

Params and examples: `h2 studio methods`, and [the methods page](agent-api/agent-api-methods.md).

## Replay

`director.replay {trace, out, video?, frames?, video_start_tick?, video_fps?}` (`director/replay.rs`, `api/director.rs`) writes one self-contained HTML page from a trace to `out` and answers `{out, cards, decisions, bytes}`. It reads `trace` (and `frames`) and writes only `out`; a missing trace or a row that is not valid answers `INVALID_PARAMS`, naming the line.

```sh
h2 studio director.replay '{"trace":"director/runs/<run>.jsonl","out":"replay.html",
  "video":"run.mp4","frames":"frames.jsonl"}'
```

| Param | Meaning |
|---|---|
| `video` | The game's video, referenced by a path relative to `out`; without it the page shows a scrubber and a Play button in its place |
| `frames` | One `{"frame":i,"tick":n}` line a video frame; it wins over the two params below |
| `video_start_tick`, `video_fps` | Without `frames`: video frame `i` is game tick `N + i`, and the video plays `F` frames a second (default 30, with `N` the first `obs` tick) |

`frames`, `video_start_tick` and `video_fps` need `video`.

The trace and the page's data are embedded as JSON; the page loads nothing from a network. The game's tick is the one time axis: a row's milliseconds (`ended_ms`, `replied_ms`, `at_ms`) become ticks through the `obs` rows' `t` and `tick`.

The header counts the verdicts: `applied` changed the game, `waited` is an accepted `wait`, `refused` is a refusal or a stale reply.

The video is on the left with a bar under it: the pace now against the target over the run, one marker per decision (solid for the model, dashed for the rules; green applied, red refused, amber mixed) and the playhead. The right column is cards in time order: the plan, each push with a line of what it showed, the model's words and tool calls (`words` row), each decision's verbs with their parameters and `why`, the gate's verdicts (applied green, refused red with the check and the reason), the turn's end, the outcome and reaction windows, fallbacks and the final score. The card for the current time is highlighted and scrolled into view (the **follow** box turns that off); clicking a card or a marker, or the bar, seeks. The header holds the run id, model, effort, seconds, turns, applied and refused counts and the median push to decision latency.

A trace from before the `words` row shows the cards without the model's words.

## Places

A place is a named, ready-made [terrain spec](#terrain) a plan may open in the paired game: new ground for the fight to move onto. The banks are `assets/director/places/<map>.json`, compiled in (`director/places.rs`): `{"map", "places": [{"id", "note", "spec"}]}`, an `id` of 1 to 32 characters of `a-z`, `0-9` and `-`, a `note` of at most 120 bytes and a `spec` that `terrain::validate` accepts (checked at load, and by the tests). `places::for_map(name)` finds a bank by map name without case, by the last part of a path; an unknown map has none. Coagulation has `knoll`: two cells, a hill with a flat top and a ramp up from the south-west.

`director.start` reads the map's name from the paired game's `edit.map` (`name`) and keeps its bank in the gate's `Catalogue.places`; a game that does not answer it leaves the run with no places. The verb is `open_place {place}`; a plan allows it only when its `verbs` lists `open_place`, as the six built-in plans do. `director.places {map?}` lists a bank as `{id, note, cells, open}`; the spec is never listed, and never shown to the model, which reads `places:` and a line `id: note (N cells, open|closed)` for each place in the first message and after each `[plan]`.

An `open_place` is judged by the gate ([The gate](#the-gate)), then `apply` runs `terrain::run` with the place's id as the prefix: `Applied.method` is `world.patch.set`, `tick` is the game's answer's when it has one, and a failure is the `engine_error` and leaves the place closed. No `firefight.command` is sent. The gate remembers the places it opened this run and the cells they hold.

The clear check reads `PlayerObs.pos`, the player's world position `[x, y, z]` (`None` when the game gave none, filled by `obs/build.rs` from the same read the zones use). Lattice cell `[i, j]` spans x `32i` to `32i+32`, y `32j` to `32j+32`; a place is not clear when a live player is within `place_clear_wu` of any of its cells in xy.

| `GateTuning` | Default | Meaning |
|---|---|---|
| `place_gap_s` | 60 | seconds between two `open_place` actions |
| `place_cells` | 64 | cells open in all, over every place and the Director's own terrain |
| `place_clear_wu` | 12 | a live player nearer than this to the place's cells refuses it |

The Director's session may also call `director.terrain` with `apply` on its own socket. The run applies it on its own game link after the same cell and clear checks against the latest observation; a refusal is `REFUSED` with the same reason. Both paths write a `place` trace row.

## Templates

A template is a whole place in local coordinates: ground, structures, joins, one order and its squads. The bank is `content/incursion/templates/*.json` (format in its [README](../../../content/incursion/templates/README.md)), compiled in (`director/templates.rs`). A template's `terrain` is a [terrain spec](#terrain) without `cells` and each of its `sites` a [site spec](#sites) with an `id` and a `note`; `lines`, `order`, `encounters`, `knobs` and `checks` are kept as written. The Director's first message carries one line naming the bank's size.

| Method | Owner only | Answers |
|---|---|---|
| `director.templates {id?, check?, template?}` | no | No params: `{templates: [{id, name, theme, kind, faction, cells, pitch, order}]}`, `order` the order's text. With `id`: `{theme, template}`, the whole template. With `check`: `{checks: [{id, ok, errors, terrain, sites}], ok, failed}` for the `id` or every template. With `template`, a draft given whole: the same `checks` answer for that draft alone, the bank untouched. Changes nothing; also the Director's own socket |
| `director.template {id, cell, z?, prefix?, apply?}` | yes | `{terrain, sites: [{id, report, instances}]}`: `terrain` is what `director.terrain` answers, each site what `director.site` answers. With `apply` the terrain goes under `prefix` (default the template's id) and each site under `<prefix>.<site id>`, and the replies gain `applied`, `ground` and `game` |

`director.template` stamps with the paired game's map roles (`edit.map`'s `name`); with no game, dry, it uses the default roles. The relief and its domain warp use template coordinates, so moving the stamp keeps the hills and valleys the builder checked. The builder checks every spec before it sends any. Applying a stamp needs a paired game.

### Roles

A material of `role:<name>` resolves through `roles_for`. Terrain uses
`flat`, `steep`, `road` and `peak`. Sites use `wall`, `floor`, `trim`
and `rock`. An unknown role is an error naming it.

The map's `assets/director/roles/<map>.json` overrides `default.json`.
A starter map under its own name also uses the shaders kept by its
template's `multiplayer.roles`. Incursion uses `coag_ground` for grass,
`coag_rocks` for rock and `blood_cliffs` for cliffs. Other roles keep
their defaults.

| Role | Default | `coagulation` |
|---|---|---|
| `ground.grass` | `starter/human_ground` | `coag_ground` |
| `ground.dirt` | `starter/human_concrete` | `coag_ground` |
| `ground.sand` | `starter/human_floor` | default |
| `ground.snow` | `starter/human_wall` | default |
| `ground.rock` | `starter/covenant_rock` | `blood_cliffs` |
| `cliff.rock` | `starter/covenant_rock` | `blood_cliffs` |
| `road.dirt` | `starter/human_ground` | default |

`coag_ground` and `blood_cliffs` are `shad:scenarios\shaders\multi\halo\coagulation\<name>`.

### Instantiating

`instantiate(template, cell, z, roles)` puts the footprint's `w x h` cells at `[cell.0 + i, cell.1 + j]` and moves everything by `(32 * cell.0, 32 * cell.1)` in x and y: every feature point and each site's `at`. Every absolute height moves up by `z`: `base`, a pad's and terrace's `z`, a ramp's `from` and `to` z, a road's `z`, `peak_z`. A hill's and ridge's `height` and a basin's `depth` are relative and stay. Site parts are local to their site and do not move.

`check(template, roles)` collects every error without building a game: the footprint is at most 64 cells; every feature point, site `at` and join `at` lies inside it and a join on its named edge; site ids are unique; the terrain and each site build at cell `[0, 0]`, height 0; every road is drivable; the terrain has no walls.

## Terrain

`director.terrain {spec, prefix?, apply?}` (`director/terrain.rs`, `api/director.rs`) turns a small spec into live terrain patches ([`world.patch.set`](../../extensions/agent/agent-api-edit.md#live-terrain-patches)) so the Director can lay out a place. It is the owner's and the Director's session's (`scope::OWNER_ONLY`, `scope::DIRECTOR_ADMITTED`).

Without `apply` the builder returns `{report, patches: [{id, at, z0, min, max}]}` without contacting a game. Each patch covers one 32 wu lattice cell and has the id `<prefix>:<i>,<j>` (default prefix `terrain`).

With `apply: true` the builder reads the paired game’s epoch from `edit.map`. If the game lists `world.ground`, the builder samples the level alone at 1 wu across the bounding box in tiles of up to 65 × 65 samples, with a limit of 262,144 samples in total. Otherwise it skips blending. It sends up to 16 patches per call and includes `{applied, ground, game: [replies]}` in the result.

One height function `h(x, y) = base + amplitude * fbm(seed, x / scale, y / scale, octaves)` (with `relief.ridged`, `1 - |fbm|` in place of the fbm; with `relief.warp`, the sample point first moves by up to `warp * scale / 2` along a second noise) (`forge_shapes::noise`, the same bits on every host), then the features in order, gives every sample of every patch, so shared edges match by construction. Within `blend` wu of the outer boundary of the cell set (a side no other cell of the spec shares, as the distance to that boundary) the height eases to the level's ground minus a quarter of a wu: `lerp(ground - 0.25, h, smoothstep(d / blend))`, but only where that is a join a player could cross.

Where the ground is more than `join_limit` above the shaped height (a cliff or wall the patch runs into), or has no sample, the patch keeps its shaped height and tucks into the cliff, which hides the edge; a sample takes that branch when it or a neighbour within 2 wu does, and the tuck fades out over the next 2 wu so the join does not jump. Where the ground is more than `join_limit` below (the patch overhangs a drop) the edge eases down by `join_limit` and no further. The decision is a function of the world point, so shared edges still match.

| Spec field | Default | Meaning |
|---|---|---|
| `seed` | 0 | noise seed |
| `cells` | required | `[[i, j], ..]`, 1 to 64 distinct cells, each within 3,125 |
| `base` | 0 | wu the noise rises and falls about |
| `relief` | `{amplitude: 3, scale: 40, octaves: 4, ridged: false, warp: 0}` | noise height in wu, the wavelength it varies over in wu, 1 to 8 octaves; `ridged` sits the noise at 0 to 1 above `base` for rocky ground; `warp` 0 to 1 bends the grid alignment away; seeded, off by default |
| `features` | none | applied in order, below |
| `blend` | 6 | wu of the band that meets the ground; 0 turns it off |
| `join_limit` | 3 | 0.5 to 20 wu: the most the level's ground may differ from the shaped height for the band to meet it; above that the patch tucks under a cliff or eases down by this much over a drop |
| `allow_walls` | false | `apply` refuses a build whose report has `walls` unless this is true |
| `materials` | `{flat: "dev", steep: "dev", steep_deg: 35}`, `road`, `peak`, `peak_z` unset | each grid cell takes weight 255 on one material: `road` inside a road bed, else `steep` above `steep_deg`, else `peak` above `peak_z` (needs `peak`, and `peak_z` needs it), else `flat`. A patch lists `flat`, `steep` (when its name differs), then `road` and `peak` only where the patch uses them, so at most four; the weights index that list |

| Feature | Fields | Does |
|---|---|---|
| `hill` | `at: [x, y]`, `radius`, `height` | a smooth bump, `height` wu at `at` and 0 at `radius`; a negative `height` is a basin |
| `pad` | `at`, `radius`, `z` | flat at `z` inside `radius`, eased back to the terrain over the next quarter radius |
| `ramp` | `from: [x, y, z]`, `to: [x, y, z]`, `width` | flat across `width`, linear in z along `from` to `to`, eased over a quarter width at the sides and ends |
| `hole` | `at`, `radius` | no ground in the grid cells whose centre is within `radius`; the heights stay |
| `road` | `points: [[x, y]]` (2 to 16), `width` (2 to 16), `shoulder` (2), `grade_deg` (12, at most 30), `z: [first, last]` | a drivable bed along a Catmull-Rom through the points. The bed height starts as the ground under the centreline at this point in the list, is smoothed over a few wu, then limited to `grade_deg` forward and back; `z` pins the two ends. Across `width` the bed is flat (no camber); over `shoulder` wu each side it eases back to the ground (cut above, fill below). A bend tighter than half the width plus the shoulder is refused. Later features still apply on top, so a road usually comes last |
| `ridge` | `from`, `to`, `width`, `height` | a spine `height` wu high along the line (capped ends), full within a quarter width of it, gone at half the width |
| `basin` | `at`, `radius`, `depth`, `floor` | a bowl whose flat floor is `depth` under the terrain at `at`, held within `floor` of `at`, eased back to the terrain at `radius` |
| `terrace` | `at`, `radius`, `z`, `steps` (1 to 6), `rise` | `steps` concentric flat treads of equal width, the outer at `z`, each inward `rise` higher, joined by eased risers; the outer tread eases to the terrain at `radius` |

Unknown fields are refused. A spec is also refused for no cells, over 64 cells, a cell twice, a number that is not finite, a `radius`, `width` or `scale` of 0 or less, a ramp whose ends share x and y, and relief past 127.998 wu inside one patch (the `u16` range of a patch). Also refused: a road with fewer than 2 or more than 16 points, a `width` outside 2 to 16, a `grade_deg` above 30, a basin `floor` not under its `radius`, `steps` outside 1 to 6, a `warp` outside 0 to 1, and `peak` without `peak_z` or the reverse.

The report is `{min, max, steepest_deg, steep_cells, cells, seams_ok, max_slope_deg, drivable, roads, joined, tucked, overhang, walls}`: the lowest and highest sample in wu, the steepest grid cell in degrees, the grid cells over `steep_deg`, the patches built, whether every shared edge matches sample for sample, the steepest step between neighbouring samples in degrees, whether every road met its grade, and per road `{length, max_grade_deg, min_width_clear}` (the bed's length in wu, its steepest stretch, and its width left clear of holes). `drivable` is false when the pinned ends are too far apart in z for `grade_deg`; the build still succeeds, the ends stay pinned and `max_grade_deg` says how steep the bed is. A road meets the outer blend like any other height. `joined`, `tucked` and `overhang` count the samples of the outer edge that meet the ground, are left under higher ground (or where it has no sample) and sit over a drop; they are 0 without a ground. `walls` is true when a connected group of grid cells steeper than 75 degrees rises over 2 wu; a dry build shows it before `apply`, which is refused with `Fail::Invalid` naming the worst cell (and sends nothing) unless the spec has `allow_walls: true`. A cell set whose edge lies in a cliff builds with the patch under the cliff top instead of rising to it.

```sh
h2 studio director.terrain '{"prefix":"den","apply":true,"spec":{
  "seed":7,"cells":[[0,0],[1,0],[0,1],[1,1]],"base":2,
  "relief":{"amplitude":2,"scale":30},
  "features":[
    {"kind":"pad","at":[32,32],"radius":8,"z":3},
    {"kind":"ramp","from":[32,40,3],"to":[32,60,9],"width":6},
    {"kind":"hole","at":[10,50],"radius":2}],
  "materials":{"flat":"starter/human_floor","steep":"starter/covenant_rock"}}}'
```

A valley over two cells with a road through it (the road last, pinned at both ends):

```sh
h2 studio director.terrain '{"prefix":"valley","spec":{
  "seed":3,"cells":[[0,0],[1,0]],"relief":{"amplitude":1.5,"scale":20,"ridged":true,"warp":0.4},
  "features":[
    {"kind":"hill","at":[8,40],"radius":24,"height":6},
    {"kind":"basin","at":[32,16],"radius":14,"depth":3,"floor":6},
    {"kind":"road","points":[[4,16],[24,20],[40,12],[60,16]],"width":4,"grade_deg":10,"z":[0,0]}],
  "materials":{"flat":"starter/human_floor","steep":"starter/covenant_rock","road":"starter/human_trim"}}}'
```

The Director's session calls it on its own socket. There `apply` needs a run that is on and meets the checks of an `open_place` against the run's latest observation (a live player within `place_clear_wu` of the cells, or over `place_cells` open) and is refused with the same reason; the call writes one `place` row, and the terrain's cells count against `place_cells`. The owner's call is unchanged.

## Sites

`director.site {spec, prefix?, apply?}` (`director/site.rs`, `director/site/parts.rs`, `api/director.rs`) turns a small spec into live structures, rooms, cover and obstacles, as convex hulls sent to the paired game ([`world.instance.set`](../../extensions/agent/agent-api-edit.md#live-instances)). It is the sibling of `director.terrain`, the owner's and the Director's session's (`scope::OWNER_ONLY`, `scope::DIRECTOR_ADMITTED`). Without `apply` it builds and answers `{report: {parts, instances, hulls, faces, bounds}, instances: [{id, hulls, faces}]}` with every ground height 0 and touches no game.

With `apply: true` it needs the paired game: it reads the epoch from `edit.map`; removes the instances the game holds whose id starts `<prefix>:` (when it lists `world.instances` and `world.instance.remove`), so a second apply replaces the first and is not read as ground; reads the live ground (`world.ground` with `live: true`, so placed terrain patches count) over the bounding rectangle of the parts at 1 wu, in tiles of 65 x 65 samples (at most 262,144 samples); builds; sends the instances 16 a call; and answers also `{applied, removed, ground, game: [replies]}`. A game that lists no `world.ground` gets the site at ground 0.

An instance id is `<prefix>:<part index>` (default prefix `site`); a part of over 16 hulls (a big room, over 16 rocks) is split into `<prefix>:<part index>.<k>`, 16 hulls to an instance. Every hull is closed and convex, its faces rings wound counter-clockwise seen from outside, its planes outward and unit, one material a hull by role. The geometry is the same on every host: rocks take their shape from `forge_shapes::noise` (a stream from the seed, the part index and the rock index), so a rock does not change when another is added.

| Spec field | Default | Meaning |
|---|---|---|
| `seed` | 0 | seeds the rocks |
| `at` | `[0, 0]` | the site's origin in the world, wu |
| `yaw_deg` | 0 | turns the whole site about its origin |
| `parts` | required | 1 to 32 parts, below; a part's `at` is local to the site (x right, y forward, before `yaw_deg`), in wu |
| `materials` | all `"dev"` | `{wall, floor, trim, rock}`, each `starter/<name>`, `dev` or `shad:<tag path>` |
| `sink` | 0.15 | wu a part's base goes under the lowest ground of its footprint, 0 to 3 |

A part's ground is the lowest ground the footprint (a part's outer rectangle, a rock's own) meets, read at about 1 wu; a part over no ground is refused, naming it. Heights are above that ground (`g`), a part's base `g - sink`. Unknown fields are refused, and every number must be finite.

The game's unit is about 3 m (1 wu is 10 ft), so a part is sized against the people and vehicles that use it:

| Thing | Size in wu |
|---|---|
| Soldier | 0.7 tall (crouching 0.5, a jump about 0.8), 0.4 wide |
| Cover | chest-high, 0.35 to 0.45 |
| Doors | person 0.6 wide by 0.95 high; vehicle 2 wide by 1.3 high |
| Warthog | 2 long, 1 wide, 0.8 tall |
| Road | 3.5 to 4.5 wide (the builder allows 2 to 16) |

| Part (`kind`) | Fields (limits) | Makes |
|---|---|---|
| `wall` | `from`, `to` (at least 0.2 wu apart), `height` 0.2 to 12, `thick` 0.1 to 2 (0.15) | one box from `g - sink` to `g + height` |
| `cover` | `at`, `yaw_deg` (0), `length` 0.5 to 8, `height` 0.25 to 1.6 (0.4), `thick` 0.1 to 2 (0.15) | one box, a chest-high barrier |
| `slab` | `at`, `size: [w, d]` 0.5 to 40, `z` 0 to 30, `thick` 0.05 to 2 (0.1) | one box whose top is `z` above the ground at its centre; a floor or roof |
| `room` | `at`, `yaw_deg` (0), `size: [w, d]` 2 to 40, `height` 1 to 8 (1.3), `wall` 0.1 to 2 and at most a quarter of the smaller side (0.15), `doors` (up to 8), `roof` (true), `floor` (true) | a floor slab (top `g + 0.03`), four walls cut into boxes around the doors, a trim lintel over each door, a roof slab 0.1 thick on top; 2 to about 30 hulls |
| `ramp` | `from: [x, y, z]`, `to: [x, y, z]` (z -5 to 30, above the ground at `from`; 0.5 to 80 wu apart in x and y), `width` 0.6 to 10 | one hull: a box under the plane through both ends, walkable; its low end must clear its base by 0.05 wu |
| `tower` | `at`, `size: [w, d]` 1.2 to 20, `height` 1 to 14, `legs` (true) | a 0.1 wu platform slab with its top `height` over `g`, on four 0.2 wu legs (or one solid block with `legs: false`), a 0.35 wu parapet of four boxes 0.08 wu thick, open at the south-east corner (a gap 0.7 wu wide) |
| `rocks` | `at`, `radius` 1 to 40, `count` 1 to 24, `size: [min, max]` 0.2 to 6 | `count` boulders at seeded places in the disc, each one hull of 8 to 14 faces (a box cut at its top by seeded planes), sunk 20 to 40 percent of its height under the lowest ground of its own footprint, material `rock` |

A door is `{side: "n" | "e" | "s" | "w", offset, width, height}`: `n` is the room's +y side, `e` its +x side; `offset` is along the side from its middle as a part of its length, -0.5 to 0.5 (0); `width` 0.5 to 8 (0.7); `height` 0.8 wu to the room's height less 0.1 (0.95, or the most it can be). A door sits 0.1 wu or more inside its wall, between the corners (the `e` and `w` walls run between the `n` and `s` ones), and 0.1 wu or more from the next on its side. The opening is clear from the floor's top to the lintel; with `floor: false` it reaches the ground.

An outpost: a room with two doors, two covers, a tower and rocks.

```sh
h2 studio director.site '{"prefix":"outpost","apply":true,"spec":{
  "seed":7,"at":[40,-12],"yaw_deg":20,
  "materials":{"wall":"starter/human_floor","trim":"dev","rock":"starter/covenant_rock"},
  "parts":[
    {"kind":"room","at":[0,0],"size":[4,3],"height":1.3,
     "doors":[{"side":"s","offset":-0.25,"width":0.9},{"side":"e","width":0.9}]},
    {"kind":"cover","at":[-3,-2.5],"yaw_deg":20,"length":1.5,"height":0.4},
    {"kind":"cover","at":[3,-3],"yaw_deg":-30,"length":1.5,"height":0.4},
    {"kind":"tower","at":[-5,2],"size":[1.6,1.6],"height":2.8},
    {"kind":"rocks","at":[5.5,-3.5],"radius":2,"count":5,"size":[0.4,1.2]}]}}'
```

## Not verified

- Whether a human player can recognise the pilot's response, exploit it and influence the next plan without reading the trace.
- Consistent performance through live reveals and recovery after the player's death during an encounter.
- Firefight against a real paired game and Rush session together.
- The replay page in a browser with a video: its output was read as HTML and its page script run against a stub of the page, with no video element.
- `rush session read --json` for a Codex session and the shape of a tool call's arguments and result.
- Claude as the Director's agent: its permission mode is unset and a clean-environment session may reach no Claude login.
- The Console view's layout at both densities.

## Related

[Console](studio-console.md), [Chat](studio-chat.md), [agent API](agent-api/agent-api.md).
