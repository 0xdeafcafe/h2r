# Native object functions

Status: Built. Halo 1 is the one game behind the seam; no game run has checked it yet.
Code: `crates/engine/sim-objects/src/functions/native.rs` (the seam), `crates/engine/sim-objects/src/functions/evaluator.rs` (`Export::native`, `Eval::native_export`, `NativeCall`), `crates/games/h1-sim/src/functions.rs` (Halo 1's evaluator), `crates/games/h1-contract/src/functions.rs` (the data), `crates/games/h1-objects/src/functions.rs` (`carry`). Tests: `crates/engine/sim-objects/src/functions/evaluator/tests.rs`, `crates/games/h1-sim/src/functions/tests.rs`, `crates/games/h1-objects/src/tests.rs`.
Switch: none.

An object function export (`obje +0x64` element) that another game evaluates
with its own formulas, because Halo 2's shapes (`0x000ba8c0`: one curve of
an import or of time, times the import, times another export) cannot express
them. The game's converter marks the export; the native evaluator hands it
to the game's registered decoder once per definition and asks it for the
value each time a consumer reads the export. Every other export pays one
`Option` test.

## How it works

```mermaid
sequenceDiagram
    participant C as consumer (attachment, light, colour)
    participant E as evaluator (bab40 / ba8c0, Rust)
    participant N as game's NativeFunction
    C->>E: value(object, name)
    E->>E: definition decoded once (Library::exports)
    alt export.native is None
        E->>E: Halo 2's export (ba8c0)
    else marked and claimed
        E->>N: value(&mut Host)
        N->>E: tick, import(i), export(i), state
        N-->>E: Output { value, active }
    end
    E-->>C: value, al
```

| Step | Where | Cost |
|---|---|---|
| Mark | flags bit 31 (`native::NATIVE`) on the element; data a Halo 2 header of no Halo 2 type, then the game's programme | written by the converter |
| Decode | `Export::read` hands a marked export's whole data (at most `MAX_DATA`) to `Natives::decode`; the first decoder that claims the bytes by content returns an `Arc<dyn NativeFunction>` | once per definition per map |
| Evaluate | `Eval::value_at` calls `native_export` for an export whose `native` is `Some` | one `Option` test per export for everything else |
| Host | `NativeCall`: `tick` (`game_time +8`), `import(i)` (export `i`'s `+4` name through `0x00108d90`, 0 for an unknown name), `export(i)` (export `i` evaluated, inside the depth guard), `state`/`set_state` (one `native::State` per handle in `Library.states`) | per call |
| Every tick | a function whose `every_tick` is true is remembered by handle once it answers (`Library.ticking`); `Library::tick`, called by `engine::sim_objects::functions::library::tick` from the tick driver's close (`sim_bridge::tick::WorldSeam::enter`, row `RECORD_AFTER`), evaluates those objects. One deleted since it answered (`Library::live`, the pool's `datum_try_and_get` test: its slot free or holding another object) leaves the set with its state, not evaluated, since `bab40` reads the body without a salt check and a free slot's body is null; one that no longer answers leaves the set too | one empty-set test a tick; one pass a tick per such object |

An export's import (`+4`) and turn-off name go through the type handlers
only (`0x00108d90`, from `0x000ba8c0` and `0x000baac7`), so a Halo
2-shaped function cannot read another export as its input. A carried
function reads an ordinary input export through `import(i)` and a vehicle
input export, which another native function answers, through `export(i)`.

In play the typed `bab40` (`sim_objects::functions::values::value`, entry
`sim_bridge::sim_function_values`) walks the exports itself. For an export
with flag bit 31 it asks the library (`NativeExports`,
`engine::sim_objects::functions::library::native_export`) in place of the
guest call of `0x000ba8c0`, whose Halo 2 header would evaluate to 0. A
native export the library declines (a float environment off the game's, a
fault, a recursion past 16) is a gap that logs once, and `ba8c0` answers it
from the header.

## Halo 1

| Piece | What |
|---|---|
| Converter (`h1_objects::functions::carry`) | each output Halo 2's shapes cannot express, whose inputs have Halo 2 imports or are vehicle inputs and whose kinds Halo 1 has tables for, becomes export `a_out`..`d_out` with `EXPORT_FLAG` and data `h1_contract::functions::Program`: the function's index, the four input exports (`a_in`..`d_in`, an identity blob of the input's import, or a vehicle input), a mask of the inputs that are vehicle inputs (`+0x13`, `Program::native_inputs`), and the object's four functions (carried record, a Halo 2 export, or none). The note says `carried for Halo 1's evaluator (<why>)` |
| Vehicle inputs (`h1_objects::functions::vehicle_input`) | a function that reads a vehicle source is always carried: the source is Halo 1's own number (H1 `0x35a70`), and Halo 2's names for the sources compute others. Its input export `a_in`..`d_in` has `EXPORT_FLAG`, import `zero` and data `h1_contract::functions::Input` (magic `H1VI`, the slot at `+0x11`); `h1_sim::functions::VehicleInput` answers it with the vehicle step's published input (`h1_sim::outputs::read(handle).inputs[slot]`, 0 with none), active when above 0 |
| Record | `h1_contract::functions::Record`: `0x4c` bytes, Halo 1's element `+0x00..+0x3c` and its stored inverses `+0x138..+0x144` |
| Evaluator (`h1_sim::functions`) | `evaluate` is Halo 1's per-function body (`0x0008bd50`, steps in the table below); `Carried::value` runs the object's carried functions in order once per tick and keeps their outputs and active bits in the state; an object with an accumulator (flag bit 1) asks for every tick |
| Waves | Halo 1's waves 3, 5, 7, 9 and 11 differ from Halo 2's tables and are always carried; waves 2, 4, 6, 8 and 10 convert to Halo 2 periodic blobs at frequency `0.7 / period` (`h1_objects::functions::HALO2_WAVES`, `PHASE_RATE`), Halo 1's 25.6 table entries a unit of phase |
| Tables | Halo 1's twelve waves and six maps, built once at the first decode as Halo 1 builds them at boot (`0x00174350`) |
| Registration | `h1_sim::register()` (boot's composition root) calls `functions::register()` |

Halo 1's body, in order (H1 XBE addresses):

| Step | Address |
|---|---|
| time: `(handle & 0xffff) * 0x39 + tick`, over 30 | `0x0008bd50` |
| frequency `+0x144`, divided by a positive scale-period-by slot; wave `+0xa` at `frequency * time` | `0x00173f20` |
| times scale-function-by; invert (flag bit 0); wobble (`+0xe`, `+0x10`, `+0x14`); square threshold `+0x18` | `0x0008bdb9..` |
| steps `+0x1c` (floor times `+0x140`); sawtooth `+0x20` (`fmod` by `+0x13c`) | `0x0008bed2`, `0x0008bf03` |
| add slot `+0x22` (at most 1); times scale-result-by `+0x24` | `0x0008bf29` |
| map `+0x1e`; result scale `+0x38` | `0x00173e10` |
| bounds `+0x26`/`+0x28` (clip, normalise by `+0x138`, scale to fit) and the active bit | `0x0008bfcc` |
| turn off with `+0x36`; additive (flag bit 1): `fmod(previous + x, 1)` | `0x0008c050`, `0x0008c06d` |

## Rules and limits

- An object's state is per handle and resets with the library (map load).
- The pass runs on the first read in a tick. An object with an
  accumulator (additive) also runs it at every tick's close, from its first
  read on; Halo 1 steps it from the object's creation, so an accumulator
  first read late starts from 0 there.
- A carried function reading a Halo 2-converted output reads it at the
  current tick; Halo 1 reads a later function's output from the last tick.
- A carried pass that declines (an import fault, depth) leaves the state as
  it was.
- A function kind past 11, a map past 5, a slot past 8 or a unit, weapon,
  device or object input with no Halo 2 import stays a named refusal.
- A vehicle input reads 0 until the Halo 1 vehicle step has published the
  object's inputs, and on a vehicle no Halo 1 step runs.

## Evidence

- **E** the body and table builders above: H1 XBE, `h2 disasm`.
- **V** the stored inverses `+0x138..+0x144` are in the map, not computed
  at load: [the note](../../games/h1/objects/notes/2026-12-07-h1-function-evaluator.md).
- **Test** `a_marked_export_is_the_registered_games`,
  `an_every_tick_export_runs_at_each_tick_close`,
  `only_an_accumulator_asks_for_every_tick`; the `h1_sim::functions`
  tests (`small_door_b_is_a_sawtooth_of_the_delay_mapped_by_table_1`,
  `small_door_c_adds_the_position_to_b_and_scales_to_fit`,
  `holo_sphere_c_is_six_steps_of_a_wave_times_the_power`,
  `a_vehicle_input_export_reads_the_published_input`,
  `a_carried_function_reads_a_vehicle_input_from_its_export`);
  `a_vehicle_input_round_trips_and_is_no_programme` (`h1_contract`);
  `a_vehicle_input_function_is_carried_with_a_vehicle_input_export`,
  `halo1_functions_become_halo2_functions_by_their_inputs` (`h1_objects`).

## Not verified

- a50 and d20 small doors and a50's holo control sphere in a game run.
- A vehicle's carried functions (the warthog's engine and taillights, the
  pelican's loops) against Halo 1 in a game run.
- That a tool reading the marked data (Studio's checks) accepts a header of
  no Halo 2 type.

## Related

- [multi-game.md](../../dev/multi-game.md), "Seams".
- [objects-build.md](../../games/h1/objects/objects-build.md), "Functions and what they scale".
- [Research note](../../games/h1/objects/notes/2026-12-07-h1-function-evaluator.md).
