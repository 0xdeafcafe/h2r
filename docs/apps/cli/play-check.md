# Unattended level checks

Status: Partly built. Biped step attribution requires a per-object movement stamp. The campaign and multiplayer checks have partial coverage.
Code: `crates/apps/cli/src/play_check_cmd.rs` (process and reports), `crates/tools/play-check/src/lib.rs` (checks), `crates/apps/studio/src/app/play_check.rs` (Studio).
Tests: `crates/tools/play-check/src/tests.rs`, `crates/extensions/agent/src/probe/spawns.rs`, `crates/extensions/agent/src/sim/vehicle_seats.rs`.
Switch: none.

```text
h2 play-check / Studio Level checks
       │            ▲
       ▼            │ report.json and per-level reports
one h2 serve ── game agent API ── play-check
       │
       └── game.load ── disc and imported levels
```

## Run

Build the matching clang image and import the Halo 1 and Halo 3 content
into the data root. The CLI reads Halo 2 level headers from the disc and
uses the installed store's own level catalogue. A qualified level name
selects a game where several games share a name.

```sh
H2_OPT=2 h2 play-check --game halo1 --level bloodgulch --only spawns --disc "$H2_DISC" --data "$H2_DATA" --image "$H2_IMAGE" --out "$RUSH_KEEP/play-check"
```

```sh
H2_OPT=2 h2 play-check --game halo1 --level bloodgulch --only vehicles --physics halo1 --disc "$H2_DISC" --data "$H2_DATA" --image "$H2_IMAGE" --out "$RUSH_KEEP/play-check"
```

Repeat `--level` to run a selection in one pass. Omit it to cover the
selected game's installed levels. Omit `--game` to cover all three.
`--difficulty` takes easy, normal, heroic or legendary for campaign runs.
`--only walk` and `--only vehicles` reload
using each physics choice unless `--physics` names one. The exit code
is non-zero for a failed check, a failed run or a stop.

## Checks and evidence

| Check | Evidence |
|---|---|
| Open and faults | The requested level reaches gameplay and the log cut lists missing tags or faults |
| Spawns | `probe.spawns` casts against the active BSP, instances and solid objects, with a row for each authored start |
| Player | `probe.move` measures support, running speed and jump rise and time. The game reports crouch fraction. A nearby riser and a clear vertical drop provide additional trials when found |
| Vehicles | Every live vehicle, plus a trial spawn of each additional loaded vehicle definition. Seats are read from the tag and checked by the rider's parent and seat index. Driver tests cover forward, turn, stop and flight by mobility. Parked vehicles are checked for drift and tipping |
| Weapons and grenades | Loose weapon pickup, barrel events, reload where reserve rounds are available, controlled projectile damage, and inventory change from grenade input |
| Campaign | Local player after the intro, AI snapshot, bot travel through compiled script trigger volumes, script call trace, sampled BSP switches and checkpoint state |
| Performance | Physical footprint and frame interval when the game reports them |

The runner sets the gameplay axis for the multiplayer and campaign
sandboxes before each physics load. During driving, a vehicle must report
the chosen movement step for the sampled tick in
`world.object.object.drive.moved_by` and `moved_tick`. Turrets use their
seat checks. Movement, turning or an old stamp alone cannot pass a drive
check.

A biped capture returns the match model and any reported gaps from
`probe.move`. Those fields cannot identify a fallback for a particular
biped on a particular tick. A measured player action fails its physics
verdict while attribution is missing. To supply it, record the salted
object datum, tick and actual mover at both successful movement branches
of `crates/engine/sim-objects/src/biped/update.rs` and expose the stamp
in each `probe.move` tick. Give the stamp the vehicle mover's lifetime
and clear it on full game activation. Use the actual registered model or
Halo 2 fallback after the dispatch outcome. The configured match model is
already present separately.

## Reports and Studio

| File under `--out` | Contents |
|---|---|
| `report.json` | Run state and the rows written so far |
| `levels/<game>/<name>.json` | The last reported observation per check for one level |
| `levels/<game>/<name>.baseline.json` | The last observed verdict per check |
| `logs/serve-*.log` | The game's output for each process |

The worker writes report files atomically after each check. A previous
passed or failed row can become newly broken or newly mended. A row marked
not run leaves its last observed verdict in the baseline. Each row names
the result and includes the place, tick, measurements, a bounded log cut
and references to any pictures the check records.

[Level checks](../studio/level-checks.md) in Studio reads the same reports.
The socket starts and stops the runner and opens a recorded fault or
trial. Opening a fault frames its position and selects its placement when
the report names one.

The retry starts a fresh level at the recorded
position with its requested physics. Pass `play:false` to frame the
failure in the editor.

```sh
h2 studio play_check.start '{"game":"halo1","level":"bloodgulch","only":"vehicles","physics":"halo1","image":"/path/to/image"}'
h2 studio play_check.state '{}'
```

## Rules and limits

The runner uses one private, unpaced headless game through successive
loads. Its guest disk and settings live in scratch. It shares the
installed tag store, campaigns and bot navigation with the data root. A
wall clock deadline bounds each check and each level. A crash or
timeout ends the current level and the next level gets a new process.
The stop marker `stop.<runner_pid>` stops that worker. The `stop` marker
stops the worker that owns the report directory.

Per-game player reference numbers, powerup effects, doors, lifts,
teleporters and bot match scoring remain unmeasured. The campaign route
reports the last observed script call and the trigger where progress
stops. Alternate mission starts and the complete encounters, objectives
and script-device sequence remain unmeasured.

## Evidence

**Test.** Recorded replies exercise load and physics selection, spawn
coverage and failures, timeouts, report comparison and stale vehicle
movement stamps in `crates/tools/play-check/src/tests.rs` and
`crates/tools/play-check/src/vehicles.rs`.

## Not verified

Live level runs, motion trials and Studio's retry on an installed disc.

## Related

[Game agent API](../../extensions/agent/agent-api.md) and
[Halo 1 behaviour parity](../../games/h1-runtime/parity.md).
