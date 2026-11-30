# The sim rig: game ticks in a test

Status: Partly built. The rig and its first two checks are written; no
fixture has been saved yet, so the checks skip, and kernel calls inside a
frame stop the rig by name.
Code: `crates/apps/boot/src/sim_rig.rs` (`Rig`, `Fixture`, `Pad`). Tests: `crates/apps/boot/tests/sim_rig.rs`.
Switch: `H2_SIM_RIG_FIXTURES`, listed in [switches.md](../../runtime/switches.md).

The rig runs the played game's simulation in a test process: no window,
renderer, audio, kernel, image build or `h2 play`. It is a `runtime::Runtime`
over a fixture's guest RAM with the feature plan of the game that saved it installed,
so every Rust body (the tick driver, the native sim, the World) runs as it
does in the game. Guest code the plan does not replace runs on the IR
interpreter, lifted from the XBE as it is reached. A check is one test
function: open the rig, set the pad, run frames, read the state.

```sh
cargo xtask test -p boot --disc -E 'test(walk)'
```

## How it works

```mermaid
flowchart LR
  F[(fixture .h2snap)] -- layout, RAM, sections --> G[Guest]
  P[saved game's plan over this runtime] -- install --> D[Dispatch]
  I[IR interpreter] -- entry fallback, originals --> D
  D --> T[frame: poll, remap, 0x1870a0, GAME_TICK]
  X[Pad] -- XInputGetState --> T
```

`Rig::new`, in order:

| Step | What | Code |
|---|---|---|
| 1 | Restore the fixture's RAM and mappings, less the feature arena (`hooks::arena`), into a fresh `Guest`. The plan's checks read the image's code there. | `restore` |
| 2 | Read the plan inputs from the fixture's build key (`PlanInputs::from_build_key`) and build that boot's plan (`registration::profiles::Case::from_inputs`, its switches included) with every feature built over this runtime. The rig's own `H2_FEATURES` is not read. The plan's guest allocations are pinned to the fixture's allocation table (see Rules and limits), so each feature's pages sit where the game put them whatever sizes or order this build's features ask for. Each hooked address gets the interpreter as its original; each hook's resume sites get resumes. Name the allocations that differ from the table, then install it. | `registration::rig_registry`, `layout_problems` |
| 3 | Restore the whole fixture, arena bytes included, over the pages the plan mapped at the game's addresses. | `restore` |
| 4 | Each section feature of the plan loads its saved bytes (`SnapshotPolicy::Section`). | `Rig::new` |
| 5 | Map the rig's stack and an `fs` block (`fs:[0]` is the empty exception-handler chain). Answer `XInputGetState`, `XInputSetState` and `XGetDeviceChanges` from `Pad`. | `install_pad` |

A frame (`Rig::frame`) is the main loop's pieces that feed and run the
tick ([high-framerate.md](../../extensions/game/high-framerate.md), "Frame phases"):

| Order | Call | Why |
|---|---|---|
| 1 | input poll `0x00124950` | reads the pad through `XInputGetState` |
| 2 | remap `0x00217c40` | raw input to the layout's abstract input |
| 3 | player control `0x001870a0(dt = 1/30, ticks = 1)` | builds and submits each local player's action |
| 4 | `GAME_TICK` `0x00137fe0` | the tick driver and its rows |

Frame timing, the network, the director and the render are not run.

The interpreter (`Interp::run`) runs from a transfer's target to the next
call, return or tail jump and hands the transfer back to the runtime, so a
call into an address the plan overrides runs the Rust body. x87 and SSE
instructions the lifter does not lower go to `recomp::x87` and
`recomp::sse`, as the boot's fallback does.

## The fixture

A machine snapshot from `state.save`
([agent-api-input.md](../../extensions/agent/agent-api-input.md#state-machine-snapshots)). The rig
reads three sections: `guestmap`, `ram` and `features`. It does not check the
build key: guest RAM and the feature sections are the same whatever build saved
them. The kernel, threads and devices are not used.

```sh
h2 agent state save cyclotron        # multiplayer Cyclotron, player standing, nothing held
cp "<snapshot dir>/<build id>/cyclotron.h2snap" disc/sim-rig/
```

The rig looks in `H2_SIM_RIG_FIXTURES`, then `sim-rig/` beside the XBE
(`H2_XBE`, which the disc tier sets), then `disc/sim-rig/`. A check whose
fixture is missing skips. Fixtures hold game data and never enter the
repository.

| Fixture | State | Checks |
|---|---|---|
| `cyclotron` | multiplayer Cyclotron, the local player spawned and standing on the ground | `walk_standing_still_on_ground_stays_grounded`, `walk_left_stick_moves_the_player` |

## Rules and limits

- **The rig's plan is the fixture's.** Boot writes its plan inputs into the
  snapshot's build key: the switches (`hooks::Switches::spec`) and what the
  boot had (`crates/apps/boot/src/plan_inputs.rs`: settings, window drawing,
  XAPI, VFS, telemetry, level boot, agent, audio device, lockstep, co-op probe, Theater,
  Live HLE, lab takeover, light host, replay, and a recording film with its
  player-features and Live-service flags). The rig builds the plan from them,
  so the fixture's switches need no matching `H2_FEATURES`. A fixture saved
  by a build that wrote no plan inputs is refused with `PlanMismatch`; save it
  again. A rig has no pads, settings model or sound device, so with those
  inputs it adds the parts a played game has on top of the plan tests'
  (`Case::host_parts`): the Video screen's list classes from a settings
  model, the agent's controller routes, and the looping-sound monitor
  (`agent-audio`); the return to the menu is planned only with no film, as
  boot does. Inputs the list does not carry (the agent's kind, the campaign
  loading widget, the bink and attract hooks, the camera hooks) can still
  differ; the allocation check names the feature that does.
- **The rig's arena is the fixture's.** A snapshot save also writes the
  game plan's allocation table (`allocs` section, `snapshot::features`;
  `hooks::Plan::alloc_table`): per feature, each allocation's address,
  length and protection, numbered in the order the feature asked for them
  (separately for presentation-only ones; the plan's return shadows are the
  feature `(plan)`). The rig builds its plan over a pinned arena
  (`hooks::Registry::pin_layout`, `hooks::Arena::pinned`): a request takes
  the recorded address of its feature's next unused allocation of the same
  length and protection, so one feature growing cannot move the others. A
  request the table has no match for is placed past every recorded page.
  UI features allocate by host data (display modes, strings), so after the
  build `hooks::arena::pin_differences` names each allocation only one side
  made and the rig logs them (`sim rig: layout differs`) and goes on: the
  game's keeps the fixture's bytes, the rig's gets fresh pages. A fixture
  saved before the table was recorded is refused; save it again.
- **Map-sized stores read the arena first.** The objects, lights and
  effects tables take their capacities from the map's arrays at map load.
  The rig imports them from the restored arena
  (`sim_bridge::world::import_objects`) before the sections load, so each
  section decodes at the map's capacity.
- **No kernel.** A kernel call in a frame stops the rig with
  `RigError::Stopped` naming the call (`describe` in `boot/src/lib.rs`). The
  fix is a Rust body for the caller, or a rig answer for that one call.
- **One thread.** The rig runs the game thread's frame alone. Work another
  guest thread does (the resource loader, sound) does not happen.
- **Not bit-exact with the clang build.** The interpreter's x87 is the
  lifter's; the native sim, which owns the physics, is the same code.

## Not verified

- Whether a frame runs with no kernel call: the poll's tick count read
  (`0x003314b0`, `[[0x411690]]`) is data, but the XAPI and resource paths
  under it have not been run on the rig.
- Whether the plan's allocations match a fixture from `h2 serve`, and from a campaign level (its loading widget).
- How long a frame takes.

## Related

[sim.md](../../live/sim-bench/sim.md) (the whole game headless), [snapshots.md](../../runtime/snapshot/snapshots.md),
[sim-rewrite-tick.md](../../rewrites/sim-bridge/sim-rewrite-tick.md) (the tick driver).
