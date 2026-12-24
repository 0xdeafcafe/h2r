# Unit pose and overlays (`112070`)

Status: Built. Disc parity and game timing await verification.
Code: `crates/engine/sim-objects/src/unit_slots.rs` (`unit_pose`), with
`unit_slots/interpolation.rs`, `unit_slots/angles.rs` and
`unit_slots/tracks.rs`,
entered from `crates/engine/sim-bridge/src/sim_poses_crate.rs`
(`unit_pose_entry`) and from the type pose dispatcher
(`sim_objects::object_update::type_pose`).
Tests: `crates/engine/sim-bridge/src/sim_poses_crate/tests.rs`
(`the_typed_unit_pose_matches_112070`),
`crates/engine/sim-objects/src/unit_slots/interpolation_tests.rs`,
`crates/engine/sim-objects/src/unit_slots/tracks/tests.rs` and the
`angles` tests.
Native only, no switch.

The unit pose selects and weights animation layers for a unit's node
buffer. It is a typed kernel over a `Callout` host: the animation
manager, the clip preload and the evaluators are guest calls made at retail's
`ESP`, and their results can change which layers play next. The small
animation operations it repeats each update run in Rust (see
"Animation operations in Rust"). The
register-level body `sim_native::unit::run` (`crates/engine/engine/src/sim_native/unit.rs`)
stays for the engine's differential and is not installed.

## Pose evaluation

- **Layers** (`unit_pose`, **E** `112070..1124e6`). Set up the
  scratch channel, select the base, action and overlay layers, and
  evaluate each active aim channel. The channel weight is scaled and
  clamped with scalar SSE. The comparison with its neutral weight uses
  extended precision.
- **Aim slot** (`1123fa`). Each iteration stores the entire handle at
  `A+20` before testing its high word. An empty channel still overwrites
  the model graph or preceding handle in that shared slot.
- **Angles** (`aim_and_look`, **E** `1124e6..112769`). After the
  object basis call, form the sideways axis and resolve the two aim
  tracks. Project the aim direction onto the three axes in scalar SSE.
  The yaw and pitch (`angles::aim_angles`) are x87 values under the
  game's control word: `atan2` of the side over the forward, and of the up
  over the root of the two squared horizontal projections. The selected track supplies the four signed angular extents.
- **Overlays** (`aim_blend`, `aim_one` and `seat_overlays`,
  **E** `112769..112db8`). Test the angle magnitudes, resolve and blend the
  active channels, and apply the directional overlay. The final layers
  select according to the unit's seat fields. The epilogue restores the
  saved registers and pops the four arguments.

## Animation operations in Rust

| Retail | Rust | What |
|---|---|---|
| `get_ratio` `1d9370` | `interpolation::Interpolation::ratio` | elapsed over duration (at least 1), shaped by the curve byte `+2`, clamped to `[0, 1]` |
| `set_status` `1d9240` | `interpolation::Interpolation::set_status` | the duration from the seconds at the game time's ticks a second, rebasing the elapsed ticks; the first-person block's crossfade timer (`sim_players::seats::first_person::PoseBlend`, the same bytes with no curve) restarts through it |
| `get_time_remaining` `1d9430` | `interpolation::Interpolation::time_remaining` | 0 when idle, else the ticks left going forward or elapsed going back, times the seconds a tick (`PoseBlend::time`) |
| `ease_in_ease_out` `10e8e0`, `ease_in_ease_out_heavy` `1d9670` | curves 1 and 2 of `ratio` | `a t^2 - b t^3` and `e t^5 - d t^4 + c t^3`, coefficients read from `.rdata` |
| `1c62f0` | `reset_channel` | the blend channels at `A+a4`, `A+c4` cleared; the prologue clears `A+48` with the same stores |
| `euler_angles2d_from_vector3d` `11df30` | `angles::euler_angles2d_from_vector3d` | the look direction's yaw and pitch, x87 |
| `10ee20` | `unit_update::anim_leaves::block_done` | the wait words' gate |
| `1daf30(graph; key)` | `tracks::graph_track` | the blend screen's track the key's animation names (screen byte `+12`, none `ff`), or 0 |
| `111590(unit; which)` | `tracks::track_gate` | 0 when the block channel (`body + [body+12a]`) or the base channel (`U+9c`) names an animation whose mask word `+18` has bit `which`, else 1 |
| `1daea0(graph; key)` | `tracks::element` | the animation a key names, in the graph or the parent its low word indexes |

The key's high word is the animation index and its low word the parent
graph's index (`ffff`: the graph itself). A parent index the graph does not
hold, or a parent with no tag, names no graph, and the lookup reads the
animation block from the null graph's `+30` as retail does.

The lookups make the preload `1dd9d0` (`edx` the graph the lookup began
with, the key on the stack) as retail does: `1daf30` before its lookup,
`1daea0` after it finds an animation. The preload returns without effect
while either of the bytes `[510c20]` and `[510c21]` is 0, so the lookups
read them and make no call then; otherwise the call is made, and the
cold resource load it starts runs unchanged in the guest, or in the
manager's Rust body where that is armed. The call starts at retail's
`ESP`: under `1daf30`'s four saved registers (frame base `A` less `0x20`)
or `111590`'s and `1daea0`'s pushes (`A` less `0x2c`), the host placed
there by `GuestMem::place` and back at `A` after.

The four interpolation states are the pose's `U+80` (seat), `U+88`
(second blend), `U+8c` (look) and `U+90` (aim): elapsed, duration, curve,
flags. Retail's float steps are scalar SSE, the tick count's `fistp`
rounds to nearest, ties to even.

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
interpreter against the typed entry over 3000 seeded worlds, the ten
guest callees stubbed on both sides and the Rust operations (the five above and the three track
lookups) run by the interpreter on the lifted side, over graph
definitions with parents, screens and animation masks, the cache bytes `[510c20]`
and `[510c21]` seeded, the preload `1dd9d0` stubbed only in worlds where both are set (the
lifted preload returns at once otherwise, and the typed entry has no stub for it, so a call it
made there would fail), and compares the callee log, the
unit part (its interpolation states included), the body and the frame;
it requires every guest callee reached.

`the_typed_track_lookups_match_1daf30_and_111590` runs each leaf against
its lifted body over the same worlds, the preload's `edx` and key compared
at every call. `unit_slots/tracks/tests.rs` holds the lookups' own paths
without a disc: the parent graph, the signed indices, the null graph, the
mask bit and the preload's gate and arguments.

`an_empty_final_aim_channel_still_overwrites_the_shared_frame_slot`
checks the final handle without requiring a disc.
`each_unit_slot_call_starts_at_retails_esp` holds each call to retail's
`ESP` (the preload at either depth above),
`the_preload_starts_at_retails_esp_under_each_leaf` holds each depth to its
leaf, and `sim_objects::object_update::tests` holds the dispatcher's entry.

## Not verified

The disc differential, whole-tick state hashes and Waterworks timing.
