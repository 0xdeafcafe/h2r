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

```sh
H2_OPT=2 h2 play-check --game halo1 --level a10 --only campaign --disc "$H2_DISC" --data "$H2_DATA" --image "$H2_IMAGE" --out "$RUSH_KEEP/campaign"
```

Repeat `--level` to run a selection in one pass. Omit it to cover the
selected game's installed levels. Omit `--game` to cover all three.
`--difficulty` takes easy, normal, heroic or legendary for campaign runs.
Give `--only` once. `--only walk` and `--only vehicles` reload
using each physics choice unless `--physics` names one. The exit code
is non-zero for a failed check, a failed run or a stop.

## Checks and evidence

| Check | Evidence |
|---|---|
| Open and faults | The requested level reaches gameplay and the log cut lists missing tags or faults |
| Spawns | `probe.spawns` casts against the active BSP, instances and solid objects, with a row for each authored start |
| Player | `probe.move` measures support, running speed and jump rise and time. The game reports crouch fraction. A nearby riser and a clear vertical drop provide additional trials when found. The drop must hurt under Halo 1 and leave the player alive under Halo 2 and Halo 3. A level that starts the player in a vehicle is not walked |
| Vehicles | Every live vehicle, plus a trial spawn of each additional loaded vehicle definition. Seats are read from the tag and checked by the rider's parent and seat index. Driver tests cover forward, turn, stop and flight by mobility. Parked vehicles are checked for drift and tipping. The player is stood beside a vehicle before its seats are tried; a boarding seat, or one the tag closes to players, is not run |
| Weapons and grenades | Loose weapon pickup, barrel events, reload where reserve rounds are available, controlled projectile damage, and inventory change from grenade input |
| Campaign | The level played from its start to its end by a Clanker, with each place it was stuck, each crash and each cutscene ([A campaign level](#a-campaign-level)) |
| Performance | Physical footprint and frame interval when the game reports them |

Every check but the campaign one skips the cutscenes, since some levels open
on minutes of one.

### A campaign level

The Clanker gets one instruction, `player.bot {"goal":"campaign"}`, and
[works the level out itself](../../live/bots/journey.md). The check only
watches. The cutscenes play. `cheat.set` turns `god` and `infinite_ammo` on
at the menu, before the level loads, and `cheat.list` is read through the
level.

| Row | Failed when |
|---|---|
| `campaign.end` | the level was not finished, or took a rescue or a crash |
| `campaign.god` | the player could be hurt at any check |
| `campaign.own_steps` | never. It gives the share of steps the Clanker found itself |
| `campaign.stuck.<trigger>` | the Clanker's own tries ran out on the way there. The row says why, what it tried and what the scripts wait for |
| `campaign.crash.<trigger>` | the game ended, or ran no tick for 60 seconds |
| `campaign.script_fault.<script>` | the script machine stopped a script |
| `campaign.scene.<script>` | a cutscene never ended, ran a different length from its script, played no sound where the script starts one, or left the player without control, the camera held or the screen faded out |

Once the Clanker says it is stuck the check moves the player on. That is a
rescue. It picks the trigger the Clanker was after, then one further on that
a script waits for, then the next, and a trigger with ground under it goes
before one with none. A Halo 3 level's zone boxes are never picked. After a crash the game starts again, skips the
opening and goes on from the next trigger. `--no-hints` keeps from the
Clanker where the scripts wait.

`--only campaign` draws the game on a headless GPU for its pictures: one a
stuck place, and the start, middle and end of each cutscene.

The runner sets the gameplay axis for the multiplayer and campaign
sandboxes before each physics load. During driving, a vehicle must report
the chosen movement step for the sampled tick in
`world.object.object.drive.moved_by` and `moved_tick`. Turrets use their
seat checks. Movement, turning or an old stamp alone cannot pass a drive
check.

A player action is judged the same way. Each `probe.move` row carries
`moved_by` and `moved_tick`, and only a stamp of the row's own tick
counts: that tick or the one before it, since the game counts its tick up
after the objects moved. The action fails when another game's step moved the player on any
tick, or when no tick was stamped.

## Reports and Studio

| File under `--out` | Contents |
|---|---|
| `report.json` | Run state and the rows written so far |
| `levels/<game>/<name>.json` | The last reported observation per check for one level |
| `levels/<game>/<name>.baseline.json` | The last observed verdict per check |
| `report.html` | The same as a plain page, with the pictures |
| `pictures/<level>/*.png` | Pictures of stuck places and cutscenes |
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
teleporters and bot match scoring remain unmeasured. A campaign level has
an hour of real time and two hours of play.

A cutscene's characters are not checked: a rest pose, a still mouth, a
missing character and a camera in a wall show only in its pictures.

## Evidence

**Test.** Recorded replies exercise load and physics selection, spawn
coverage and failures, timeouts, report comparison and stale vehicle
movement stamps in `crates/tools/play-check/src/tests.rs` and
`crates/tools/play-check/src/vehicles.rs`. The campaign's are in
`crates/tools/play-check/src/campaign/tests.rs`.

## Not verified

Live level runs, motion trials and Studio's retry on an installed disc.

## Related

[Game agent API](../../extensions/agent/agent-api.md) and
[Halo 1 behaviour parity](../../games/h1-runtime/parity.md).
