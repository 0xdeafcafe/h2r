# The Director

Status: Built. Studio watches a paired Firefight game, applies a room plan's local rules and, when asked, lets a model on the owner's Rush account nudge the fight; every action goes through one gate. Not verified against a real paired game and Rush session in this page's tests (see "Not verified").
Code: `crates/apps/studio/src/director/` (the run, `run.rs`; the terrain builder, `terrain.rs`; the site builder, `site.rs`; the Rush session, `brain/rush.rs`; the pushes' text, `brain/text.rs`), `crates/apps/studio/src/api/director.rs` (the methods), `crates/apps/studio/src/ui/console/director.rs` (the Console view). Tests: `director/tests.rs`, `director/run/tests.rs`, `director/brain/tests.rs`, `ui/console/director.rs`.
Switch: none.

The game type the Director runs is called Incursion: that is the name on menus, variants and player-facing pages, and "the Director" names this tool and its `director.*` methods.

The Director reads the paired game once a second, keeps a pace line against a room plan's target, and nudges the game with a small set of verbs sent as `firefight.command`. The game's own director is never held; the script stays the floor. Studio holds no key and calls no model API: the model is a Rush session on the owner's own Claude or Codex login.

```
 paired game ──firefight.state──► Builder ──► Obs (obs/1) ──► Policy (plan rules)
      ▲                                           │                 │
      │                                           └──► Triggers ──► Brain (Rush | scripted)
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
| Director (`rush`) | Policy, plus a model in a Rush session that is pushed the fight and answers by calling `director.act` | **Start Director** (on only when the account is `ready`); or `director.start {"source":"rush"}` |
| Scripted (`scripted`) | Policy, plus a brain that plays a `replies` list; for tests, needs no account | `director.start` only |

`director.start` takes `agent` (`claude` or `codex`), `model`, `effort`, `plan`, `max_turns` (1 to 400, default 150), `cadence_s` (5 to 60, default 15), `dry_run` (judge and trace, send nothing) and, for `scripted`, `replies`. A rush run takes `agent` when named, else Codex when it is signed in to Rush, else Claude. Model and effort default to `gpt-6-luna` and `low` for Codex, `haiku` and `low` for Claude. It refuses when no game is paired, the game lists no `firefight.state`, Firefight is not running, the game is not the host or a run is on; for `rush` also when there is no `rush`, it is older than the Director's minimum, no account is signed in, the named agent is not, Studio has no director socket (`--no-listen`) or the account check has not answered yet (call again). `director.plans` lists the room plans; a run with no `plan` uses the first.

`start`, `act` and `rate` are owner only (`scope::OWNER_ONLY`): the Chat's session is refused them with `owner_only`, since `start` opens a model session on the owner's account, `act` changes the owner's game and `rate` is the owner's verdict. The Director's own socket is admitted `director.act` and `director.obs` ([The fences](#the-fences)). A coding agent on the ordinary socket leaves the three to the owner too ([Studio agent skill](../../../.claude/skills/h2-studio-agent/SKILL.md), section 4).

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
| The director socket | `Listener::director` carries `Actor::Director` and admits `director.act`, `director.obs`, `director.terrain` and `director.site` only (`api/scope.rs`, `DIRECTOR_ADMITTED`); every other method is refused with `data: {scope: "director", why: "not_admitted"}`. The session's `director.act` is judged as source `rush` and needs the run's id |
| The gate | `Gate::judge` checks every action ([The gate](#the-gate)); the model cannot reach the game another way |

The model runs unsandboxed in Codex's `full-access` mode, so these two are the whole fence; the first message tells it the command only talks to Studio and to run it outside any sandbox. The owner is told when the Director starts.

### The pushes

Plain lines, not JSON (`brain/text.rs`). The first message is `assets/director/first.md` with the catalogue and the first plan and run id appended; it is byte-stable for one catalogue and plan.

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

The Console's third tab, **Director** (`ui/console/director.rs`), is drawn from `director.status` and the account check; it makes no call to the game and runs no `rush` from the draw.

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
| `apply` | The game call sent, with the command's tick and `seq` |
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

The check that decided is one of `shape`, `ids`, `stale`, `engine_budget`, `director_budget`, `reach` or `confirm`. A reply carries at most three actions and a `why` of at most 160 bytes; a slot not in the director's own squads is refused.

## Rate a run

`director.rate {run?, good, feel?, note?}` appends a `score` row with the rating (`feel` is `easy`, `right` or `hard`); earlier rows stay as written. With no `run` it rates the last one. The score's `total` is 0 with any cheap death (a death within 2 s of an applied action), else `0.5 * flow + 0.3 * min(close_calls, 6) / 6 + 0.2 * (1 - min(idle_s, 120) / 120)`. The Console's buttons call the same function.

## Methods

| Method | Owner only | Answers |
|---|---|---|
| `director.status` | no | State, source, run, `t`, plan, `game` (`paired`, `firefight`, `role?`), `account` (`state`: `checking`, `ready`, `no_rush`, `old_rush`, `signed_out`; `claude`, `codex`, `socket`; `rush?`, `version?`, `why?`, `agent?`, `model?`, `session?`), `pace`, `decisions` (8), `meter`, and in a run `obs`, `trace`; `ended` after a self-ended run |
| `director.plans` | no | `{plans: [{id, note, pace_target, threat_points, verbs, skulls, rules}]}` |
| `director.start` | yes | `{run, trace, source, plan, agent?, model?, effort?, catalogue}` |
| `director.stop` | no | `{run, seconds, decisions, applied, turns, score}` |
| `director.obs` | no | The latest `obs/1`; also the Director's own socket |
| `director.decisions` | no | `{rows, next}` |
| `director.act` | yes | `{decision, verdicts, now}`: actions through the gate, as source `manual` from the owner or `rush` from the Director's socket (which names `run`); needs a run that is on |
| `director.rate` | yes | `{run, score}` |
| `director.runs` | no | `{runs: [{run, started, seconds, source, agent, turns, total, rating}]}`, newest first |
| `director.replay` | no | `{out, cards, decisions, bytes}`: writes the replay page for a trace to `out` (see Replay) |
| `director.terrain` | yes | `{report, patches}`, with `apply` also `{applied, ground, game}`: builds live terrain patches from a spec (see Terrain) |
| `director.site` | yes | `{report, instances}`, with `apply` also `{applied, removed, ground, game}`: builds live structures (rooms, cover, ramps, towers, rocks) from a spec (see Sites) |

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

## Terrain

`director.terrain {spec, prefix?, apply?}` (`director/terrain.rs`, `api/director.rs`) turns a small spec into live terrain patches ([`world.patch.set`](../../extensions/agent/agent-api-edit.md#live-terrain-patches)) so the Director can lay out a place. It is the owner's and the Director's session's (`scope::OWNER_ONLY`, `scope::DIRECTOR_ADMITTED`). Without `apply` it builds and answers `{report, patches: [{id, at, z0, min, max}]}` and touches no game. With `apply: true` it needs the paired game: it reads the epoch from `edit.map`, reads the level's ground over the cells' bounding box at 1 wu when the game lists `world.ground` (otherwise the place is not blended), builds, sends the patches 16 a call and answers also `{applied, ground, game: [replies]}`. A patch is one 32 wu lattice cell; its id is `<prefix>:<i>,<j>` (default prefix `terrain`).

One height function `h(x, y) = base + amplitude * fbm(seed, x / scale, y / scale, octaves)` (`forge_shapes::noise`, the same bits on every host), then the features in order, gives every sample of every patch, so shared edges match by construction. Within `blend` wu of the outer boundary of the cell set (a side no other cell of the spec shares, as the distance to that boundary) the height eases to the level's ground minus a quarter of a wu: `lerp(ground - 0.25, h, smoothstep(d / blend))`. Where the ground has no sample the height is kept.

| Spec field | Default | Meaning |
|---|---|---|
| `seed` | 0 | noise seed |
| `cells` | required | `[[i, j], ..]`, 1 to 64 distinct cells, each within 3,125 |
| `base` | 0 | wu the noise rises and falls about |
| `relief` | `{amplitude: 3, scale: 40, octaves: 4}` | noise height in wu, the wavelength it varies over in wu, 1 to 8 octaves |
| `features` | none | applied in order, below |
| `blend` | 6 | wu of the band that meets the ground; 0 turns it off |
| `materials` | `{flat: "dev", steep: "dev", steep_deg: 35}` | a grid cell steeper than `steep_deg` takes weight 255 on `steep`, else on `flat`; one name for both gives a one-material patch |

| Feature | Fields | Does |
|---|---|---|
| `hill` | `at: [x, y]`, `radius`, `height` | a smooth bump, `height` wu at `at` and 0 at `radius`; a negative `height` is a basin |
| `pad` | `at`, `radius`, `z` | flat at `z` inside `radius`, eased back to the terrain over the next quarter radius |
| `ramp` | `from: [x, y, z]`, `to: [x, y, z]`, `width` | flat across `width`, linear in z along `from` to `to`, eased over a quarter width at the sides and ends |
| `hole` | `at`, `radius` | no ground in the grid cells whose centre is within `radius`; the heights stay |

Unknown fields are refused. A spec is also refused for no cells, over 64 cells, a cell twice, a number that is not finite, a `radius`, `width` or `scale` of 0 or less, a ramp whose ends share x and y, and relief past 127.998 wu inside one patch (the `u16` range of a patch). The report is `{min, max, steepest_deg, steep_cells, cells, seams_ok}`: the lowest and highest sample in wu, the steepest grid cell in degrees, the grid cells over `steep_deg`, the patches built, and whether every shared edge matches sample for sample.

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

## Sites

`director.site {spec, prefix?, apply?}` (`director/site.rs`, `director/site/parts.rs`, `api/director.rs`) turns a small spec into live structures, rooms, cover and obstacles, as convex hulls sent to the paired game ([`world.instance.set`](../../extensions/agent/agent-api-edit.md#live-instances)). It is the sibling of `director.terrain`, the owner's and the Director's session's (`scope::OWNER_ONLY`, `scope::DIRECTOR_ADMITTED`). Without `apply` it builds and answers `{report: {parts, instances, hulls, faces, bounds}, instances: [{id, hulls, faces}]}` with every ground height 0 and touches no game. With `apply: true` it needs the paired game: it reads the epoch from `edit.map`; removes the instances the game holds whose id starts `<prefix>:` (when it lists `world.instances` and `world.instance.remove`), so a second apply replaces the first and is not read as ground; reads the live ground (`world.ground` with `live: true`, so placed terrain patches count) over the bounding rectangle of the parts at 1 wu, in tiles of 65 x 65 samples (at most 262,144 samples); builds; sends the instances 16 a call; and answers also `{applied, removed, ground, game: [replies]}`. A game that lists no `world.ground` gets the site at ground 0.

An instance id is `<prefix>:<part index>` (default prefix `site`); a part of over 16 hulls (a big room, over 16 rocks) is split into `<prefix>:<part index>.<k>`, 16 hulls to an instance. Every hull is closed and convex, its faces rings wound counter-clockwise seen from outside, its planes outward and unit, one material a hull by role. The geometry is the same on every host: rocks take their shape from `forge_shapes::noise` (a stream from the seed, the part index and the rock index), so a rock does not change when another is added.

| Spec field | Default | Meaning |
|---|---|---|
| `seed` | 0 | seeds the rocks |
| `at` | `[0, 0]` | the site's origin in the world, wu |
| `yaw_deg` | 0 | turns the whole site about its origin |
| `parts` | required | 1 to 32 parts, below; a part's `at` is local to the site (x right, y forward, before `yaw_deg`), in wu |
| `materials` | all `"dev"` | `{wall, floor, trim, rock}`, each `starter/<name>`, `dev` or `shad:<tag path>` |
| `sink` | 0.3 | wu a part's base goes under the lowest ground of its footprint, 0 to 3 |

A part's ground is the lowest ground the footprint (a part's outer rectangle, a rock's own) meets, read at about 1 wu; a part over no ground is refused, naming it. Heights are above that ground (`g`), a part's base `g - sink`. Unknown fields are refused, and every number must be finite.

| Part (`kind`) | Fields (limits) | Makes |
|---|---|---|
| `wall` | `from`, `to` (at least 0.2 wu apart), `height` 0.5 to 12, `thick` 0.2 to 2 (0.4) | one box from `g - sink` to `g + height` |
| `cover` | `at`, `yaw_deg` (0), `length` 1 to 8, `height` 0.6 to 1.6, `thick` 0.2 to 2 (0.4) | one box, a chest-high barrier |
| `slab` | `at`, `size: [w, d]` 1 to 40, `z` 0 to 30, `thick` 0.1 to 2 (0.3) | one box whose top is `z` above the ground at its centre; a floor or roof |
| `room` | `at`, `yaw_deg` (0), `size: [w, d]` 4 to 40, `height` 2.5 to 8, `wall` 0.2 to 2 and at most a quarter of the smaller side (0.4), `doors` (up to 8), `roof` (true), `floor` (true) | a floor slab (top `g + 0.1`), four walls cut into boxes around the doors, a trim lintel over each door, a roof slab 0.3 thick on top; 2 to about 30 hulls |
| `ramp` | `from: [x, y, z]`, `to: [x, y, z]` (z -5 to 30, above the ground at `from`; 1 to 80 wu apart in x and y), `width` 1.5 to 10 | one hull: a box under the plane through both ends, walkable; its low end must clear its base by 0.1 wu |
| `tower` | `at`, `size: [w, d]` 3 to 20, `height` 3 to 14, `legs` (true) | a 0.3 wu platform slab with its top `height` over `g`, on four 0.5 wu legs (or one solid block with `legs: false`), a 1 wu parapet of four boxes 0.2 wu thick, open at the south-east corner |
| `rocks` | `at`, `radius` 2 to 40, `count` 1 to 24, `size: [min, max]` 0.5 to 6 | `count` boulders at seeded places in the disc, each one hull of 8 to 14 faces (a box cut at its top by seeded planes), sunk 20 to 40 percent of its height under the lowest ground of its own footprint, material `rock` |

A door is `{side: "n" | "e" | "s" | "w", offset, width, height}`: `n` is the room's +y side, `e` its +x side; `offset` is along the side from its middle as a part of its length, -0.5 to 0.5 (0); `width` 1.5 to 8; `height` 1.8 wu to the room's height less 0.3 (2.4, or the most it can be). A door sits 0.3 wu or more inside its wall, between the corners (the `e` and `w` walls run between the `n` and `s` ones), and 0.3 wu or more from the next on its side. The opening is clear from the floor's top to the lintel; with `floor: false` it reaches the ground.

An outpost: a room with two doors, two covers, a tower and rocks.

```sh
h2 studio director.site '{"prefix":"outpost","apply":true,"spec":{
  "seed":7,"at":[40,-12],"yaw_deg":20,
  "materials":{"wall":"starter/human_floor","trim":"dev","rock":"starter/covenant_rock"},
  "parts":[
    {"kind":"room","at":[0,0],"size":[12,8],"height":3.2,
     "doors":[{"side":"s","offset":-0.25,"width":2.4},{"side":"e","width":2.4}]},
    {"kind":"cover","at":[-9,-8],"yaw_deg":20,"length":3,"height":1.1},
    {"kind":"cover","at":[9,-9],"yaw_deg":-30,"length":3,"height":1.1},
    {"kind":"tower","at":[-16,6],"size":[5,5],"height":6},
    {"kind":"rocks","at":[16,-10],"radius":6,"count":5,"size":[1,3]}]}}'
```

## Not verified

- A run against a real paired game (the loop is tested on a scripted game link and a fake Rush runner).
- `director.site` with `apply` against a real game: it is tested on a scripted game link; the live ground and `world.instances` replies are assumed from the docs.
- `director.terrain` with `apply` against a real game: it is tested on a scripted game link, and the game side of `world.ground` (its params and the reply `{at, step, size, z}`) is assumed from the builder's reader.
- The replay page in a browser with a video: its output was read as HTML and its page script run against a stub of the page, with no video element.
- `rush session read --json` for a Codex session and the shape of a tool call's arguments and result.
- Claude as the Director's agent: its permission mode is unset and a clean-environment session may reach no Claude login.
- The Console view's layout at both densities.

## Related

[Console](studio-console.md), [Chat](studio-chat.md), [agent API](agent-api/agent-api.md).
