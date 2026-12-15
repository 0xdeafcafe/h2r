# Unit pose and overlays (`112070`)

Status: Built. Disc parity and game timing await verification.
Code: `crates/engine/sim-objects/src/unit_slots.rs` (`unit_pose`),
entered from `crates/engine/sim-bridge/src/sim_poses_crate.rs`
(`unit_pose_entry`) and from the type pose dispatcher
(`sim_objects::object_update::type_pose`).
Tests: `crates/engine/sim-bridge/src/sim_poses_crate/tests.rs`
(`the_typed_unit_pose_matches_112070`).
Native only, no switch.

The unit pose selects and weights animation layers for a unit's node
buffer. It is a typed kernel over a `Callout` host: the animation
manager, graph lookups and evaluators are guest calls made at retail's
`ESP`, and their results can change which layers play next. The
register-level body `sim_native::unit::run` (`crates/engine/engine/src/sim_native/unit.rs`)
stays for the engine's differential and is not installed.

## Pose evaluation

- **Layers** (`unit_pose`, **E** `112070..1124e6`). Set up the
  scratch channel, select the base, action and overlay layers, and
  evaluate each active aim channel. The channel weight is scaled and
  clamped with scalar SSE. The comparison with its neutral weight uses
  extended precision.
- **Angles** (`aim_and_look`, **E** `1124e6..112769`). After the
  object basis call, form the sideways axis and resolve the two aim
  tracks. Project the aim direction onto the three axes in scalar SSE.
  Yaw uses x87 `fpatan`. Pitch takes the square root of the sum of the
  two squared horizontal projections on the x87 stack before its
  `fpatan`. The selected track supplies the four signed angular extents.
- **Overlays** (`aim_blend`, `aim_one` and `seat_overlays`,
  **E** `112769..112db8`). Test the angle magnitudes, resolve and blend the
  active channels, and apply the directional overlay. The final layers
  select according to the unit's seat fields. The epilogue restores the
  saved registers and pops the four arguments.

## Call and fallback boundaries

The entry is marked `replaces_guest`: no guest body runs and no resume
site is named, so the lift leaves `112070` out. Each guest call reserves
the `e4`-byte frame below the entry, and the frame words a callee reads
through a pointer (the scratch channel at `A+48`, the two aim channels
at `A+a4` and `A+c4`, the angles at `A+2c`) are written where retail
keeps them. The x87 steps (`fpatan`, `fsqrt`, the magnitude tests) run on
the `x87` model under the game's control word `027f`; a step the model
does not take logs a gap and carries on. Nothing panics and nothing falls
back to lifted code.

## Evidence

`the_typed_unit_pose_matches_112070` runs the lifted body in the
interpreter against the typed entry over 3000 seeded worlds, all
seventeen callees stubbed on both sides, and compares the callee log,
the unit part, the body and the frame; it requires every callee reached.
`each_unit_slot_call_starts_at_retails_esp` holds each call to retail's
`ESP`, and `sim_objects::object_update::tests` holds the dispatcher's
entry.

## Not verified

The disc differential, whole-tick state hashes and Waterworks timing.
