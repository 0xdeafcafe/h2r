# Halo 1 unit, object and miscellaneous script builtins

Status: **Built.**
Code: `crates/games/h1-campaign/src/scripts/{unit_builtins,identified}.rs` (the converter), `crates/formats/hs/src/identified.rs` (the descriptors both name), `crates/games/h1-runtime/src/h1_script_builtins.rs` (the runtime), `crates/games/h1-contract/src/unit_builtins.rs` (`RUNTIME_SLOTS`, shared by both).

| Layer | Does |
|---|---|
| converter | resolves each Halo 1 builtin to a retail Halo 2 evaluator, checking its signature before naming a descriptor |
| runtime | adds behaviour on converted campaign maps for builtins retail lacks; checks the called index and the loaded map |

Addresses are from the owner's retail Xbox executables.

## Retail equivalents

| Halo 1 builtins | Halo 2 slot and evidence |
|---|---|
| `unit_open`, `unit_close`, `unit_suspended` | 194, 195, 249: unit open, close and suspension routines at `0x2a32a0`, `0x2a32e0`, `0x2a4570`; the first two share the converter's checks for absent named units |
| `unit_enter_vehicle` | 216: entry routine `0x2a3ad0`; `0x11ade0` compares the label at offset 4 of each seat. The converter resolves the seat text with the name function of the rebuilt seats |
| `unit_set_seat` | Halo 1 `0xf11d0` resolves a pose through the six-entry table at `0x1f7684`; Halo 2 slot 234 (`0x2a41a0`) writes an animation mode ID. Pose names come from the Halo 1 XBE and resolve through the converted graph's naming rules; an unknown pose selects the default mode |
| `unit_set_emotion`, `vehicle_riders`, `vehicle_gunner`, `unit_get_total_grenade_count` | 218, 236, 238, 241: emotion by index (`0x10e9f0`), rider list (`0x11b040`), gunner seat type search (`0xbadc0`), the unit's grenade counts |
| `object_destroy_all`, `object_set_ranged_attack_inhibited`, `object_set_melee_attack_inhibited`, `object_set_collideable`, `object_beautify` | 54, 66, 67, 72, 93: all-types mask to `0x29fe10`; attack flags at `0x2a1920`, `0x2a19a0`; collision flag `0x2a1b50` and header flag `0xbc100`, same polarity as Halo 1 |
| `object_pvs_activate`, `game_lost` | aliases of `pvs_set_object` and `game_revert` |
| `breakable_surfaces_enable`, `_reset`, `render_lights` | 136, 137: enable byte and breakable-surface state array; 143 (`0x2a2ea0`): dynamic-light toggle, checked at `0xc1859` |
| `player_effect_set_max_translation`, `_rotation`, `_rumble`, `player_effect_start`, `_stop` | 651-655; translation setter `0x2aac10` writes three reals to the player-effect state the other four share |
| `players_unzoom_all`, `player_action_test_jump`, `_zoom`, `_action`, `_look_relative_up`/`_down`/`_left`/`_right` | 473, 480, 484, 488, 491-494: unzoom `0x2a8e90` clears the four zoom controls and latches; the look evaluators read the signed pitch and yaw latches set at `0x187bda`-`0x187c25` (Halo 1 `0xf8aed`-`0xf8b4f`) |
| `player0_look_invert_pitch`, `player0_look_pitch_is_inverted`, `player_action_test_back` | 726, 727 (inversion setter and getter) and 490 (tutorial dismissal) |
| `unit_solo_player_integrated_night_vision_is_active` | 476: the tutorial queries that player's flashlight; local player flag tests `0x3c030` (Halo 1) and `0x14ed80` |
| `cinematic_suppress_bsp_object_creation`, `cinematic_set_near_clip_distance` | 562, 710: spawn-suppression flag (`0x2a9910`, checked at `0xd4e4a`); real clip distance in the rasterizer state (`0x2ab3b0`) |
| `game_safe_to_speak`, `game_all_quiet` | 586, 587: `0x2a9bd0`, `0x225fe0` against Halo 1's `0x108880`, `0x108b50` |
| `inspect`, `cls` | 23 (`0x208e10`, the console expression printer); 644 returns void, as Halo 1's `0xec730` |
| `player_add_equipment` | 250 (`unit_add_equipment`): every surveyed Halo 2 call passes `true` as the fourth argument; the equipment path indexes the scenario profile block (`0xcce00`). The converter resolves profile names to rebuilt block indices and keeps Halo 1's reset argument |

The unit and object descriptor table supplies the names of slots 23, 54, 66,
67, 72, 93, 136, 137, 143, 218, 234, 236, 238, 241, 473, 480, 484, 488,
491-494, 562, 586, 587, 644, 651 and 710; 194, 195, 216 and 249 are named in
the shared retail table. The AI controls ([ai-control.md](ai-control.md)) also
use slot 241 for a marked vehicle-count call (retail grenade counts appear in
a10, the marked calls in a30 and b30); the name census skips the marked
operation, so the retail grenade count is the descriptor name when both share a cache.

Slot 312 also serves the native `ai_braindead_by_unit`. The runtime reads the
function name from the current expression and dispatches only the authored
flashlight call to the light handler; both names share the retail descriptor.

## Rust bodies for the retail equivalents

A retail evaluator with no Rust body is a named gap: it logs once and answers zero or none, so a script that waits on its answer waits for ever (docs/formats/hs/hs_vm.md, "Builtins in Rust"). The Halo 1 campaign's calls to these evaluators run in `sim_script::natives`:

| Builtins | Evaluator | Body |
|---|---|---|
| `object_set_facing`, `unit_suspended`, `unit_set_emotion`, `object_pvs_set_camera` | `0x2a2530`, `0x2a4570`, `0x2a3b70`, `0x2a8e30` | `hand_calls`: one guest call each (`0x29ffb0`, `0x11a770`, `0x10e9f0`, `0x138a40`) |
| `hud_clear_messages` | `0x2aae20` | `sim_players::scripted_hud_messages` |
| `vehicle_riders` | `0x2a4230` | `hand_calls` uses the typed rider-list function. It walks the vehicle’s child chain and prepends seated units to an object list. [Original-image differential test](../../../crates/engine/engine/src/hs_runtime/host/hand_calls/tests.rs) |
| `cinematic_set_near_clip_distance` | `0x2ab3b0` | `camera`: settings `+0x190`, as the far clip's `+0x194` |
| `cinematic_suppress_bsp_object_creation`, `breakable_surfaces_enable`, `breakable_surfaces_reset` | `0x2a9910`, `0x2a2c70`, `0x2a2cb0` | `world`: byte stores |
| `enable_hud_help_flash`, `hud_help_flash_restart` | `0x2aa700`, `0x2aa770` | `world`: the flash block's on byte and start tick |
| `game_safe_to_speak` | `0x2a9bd0` | `world`: true with no projectile alive and the player-control byte `+5` clear |

## Converted-campaign hooks

| Builtin | Slot | Behaviour and evidence |
|---|---:|---|
| `numeric_countdown_timer_stop`, `_restart` | 68, 169 | toggle the running flag, keeping the duration (Halo 1 `0xecbc0`, `0xecba0`) |
| `game_speed` | 170 | sets the simulation rate the native tick-budget routine reads (`0x1467b3`) |
| `unit_set_desired_flashlight_state`, `unit_get_current_flashlight_state`, `units_set_desired_flashlight_state` | 192, 214, 312 | switch or query the unit's integrated-light flag; the list form visits each live unit (Halo 1 `0x3c740`). AI uses the power ramp at Halo 1 `0x45bc0`, `0x45c1f`; player lights use Halo 2's update |
| `player_action_test_look_relative_all_directions` | 495 | any of the four look latches (`0x2a9340`) |
| `player_action_test_move_relative_all_directions` | 496 | any of the four movement latches (`0x2a9370`); no stock campaign calls it |
| `player0_joystick_set_is_normal` | 722 | the two layouts with the look stick normal; Halo 2 routes layouts 2 and 3 through the Legacy path (`0x217f26`); Halo 1 `0xec5f0` |
| `game_skip_ticks` | 725 | queues up to 15 ticks for the active campaign cinematic on the local world or synchronous host. The frame hook consumes them after the ordinary batch through the tick loop `0x137f70`, before per-frame updates `0x137ed0` (Halo 1 `0xef110`, `0xbd6f6`). Followers simulate the host's sequenced updates (co-op protocol, section 15.1) |
| `numeric_countdown_timer_get` | 729 | the requested digit (Halo 1 `0x56aa0`); Halo 2's short-argument descriptor, the interpreter converts the long result to short |
| `numeric_countdown_timer_set` | 843 | sets milliseconds and the start flag (Halo 1 `0xf1fa0`); the compiler inserts an unused leading long |
| `game_time` | 888 | the simulation tick from the game clock (Halo 1 `0xed5b0`) |

The countdown advances when the tick changes, with the whole-millisecond
update of Halo 1 `0x56e40`. In d40 the digits render on the countdown display
model: four shader permutations select places 3 to 6 from Halo 1's numeric
shader code (`0x67b1e`), built as four animated `shad` tags with the original
bitmap, with input values supplied from the loaded map's StringIDs at the
object-function lookup `0xbab40`. The HUD escape timer has its own state.

In a50 the marine rifle's flashlight attachment uses output C scaled by
weapon source 14. Halo 1 copies the holder's light power to the active weapon
(`0x45741`); the rebuilt attachment reads it at the object-function import
boundary (`0x108d90`). The AI flag and power live in guest unit state and
travel with the snapshot.

## Cinematic renderer and light caches

Halo 2's campaign reset (`0x13bf60`) starts with full letterbox bars.
Before the converted campaign scripts start, `h1_cinematics::prepare_letterbox`
clears the initial amount and target. This lets a skip restore a full gameplay
frame even when the opening checkpoint precedes `cinematic_start` and the
skipped scene contains `cinematic_stop`. The scripts control later framing.

| Builtin | Behaviour and evidence |
|---|---|
| `cinematic_screen_effect_set_convolution` | Halo 1's blur (`0x6c4c4`, `0x6b9ff`, `0x6bac0`) selects and repeats the kernel; the renderer samples the viewport and alternates two render targets. a30's opening runs it |
| `cinematic_screen_effect_set_filter`, `_set_filter_desaturation_tint` | brightness and tinted desaturation ramps, including the additive filter and the green default at `*0x232f7c` (filter math `0x6cc64`-`0x6cde8`); durations use simulation time so a restored checkpoint restores the ramp |
| `cinematic_screen_effect_set_video` | rebuilds the mask and noise bitmaps from the Halo 1 globals rasterizer block (read at `0x61990`) and combines them with the scene; the noise offset uses Halo 1's two random samples (`0x6bc52`, `0x11910`) by tick |
| `rasterizer_model_ambient_reflection_tint` | Halo 1 `0x70986`-`0x70a2f` overrides the reflection ramp. Rebuilt environment-mapped model shaders end their colours in the ramp and `MODEL_REFLECTION_SIGNATURE`; while the script holds the tint, the native path resolves them again with the tint at both ends (`ShaderLibrary::material_with`, `h1_cinematics::tint_model_reflection`) and draws reflective models from that variant (`native_objects_glue`, `Tinted`) |
| `rasterizer_lights_reset_for_new_map` | slot 687 (`0x2ab130`); Halo 1 `0xec680`. Clears the validity byte and previous frame on occupied object render states used by `0x3dfe0`, keeping the owner and live light links. Halo 2's map reset (`0xc0040`) would release registrations |

The screen setters compile to typed scenario globals, ordinary retail HS
operations and the game clock (888); start and stop still call retail's 705
and 709. The renderer reads the state at the screen-effect call inside the
view render, before the retail pass; model reflection is independent of the
fullscreen effect's lifetime.

## a10 cryotube action

Both setup scripts create the cryotube and immediately seat the player.
Halo 2's vehicle constructor starts `opening` and stops it at the last
frame (`0xeec21`–`0xeec4e`, `0x1cdf50`, `0x1c6500`). Halo 1's tube has
one clip, `stand opening`, with the lid closed at frame 0 and open at 153.

Before `UNIT_ENTER_VEHICLE`, `h1_script_builtins/cryotube.rs` holds that
stopped channel at frame 0 and clears its action name. Otherwise
`0x113fd5` treats the script's later `unit_open` as a repeated request.
The check matches a10's cryotube by vehicle tag and leaves an opening
already playing alone. The machines sharing its model keep their own poses.

Solo Normal runs `tutorial_setup`; other difficulties and co-op run
`fast_setup`, which dismounts the player on a timer. The tutorial creates
`cryotube_1` (a stationary one-seat vehicle), seats `player0` in `CT-driver`
with `unit_enter_vehicle`, then `tutorial_action` shows the help row
`tutorial_action_1` with the action glyph (18), enables input, resets the
action tests and polls `player_action_test_action` every tick with no timeout;
one sampled press suffices. On success the script hides the help, fades and
calls `unit_exit_vehicle` (slot 227 passes mode 0 to `0x11af90` to request
the seat's exit animation). After a 170-tick animation wait it places
the player at the exit flag and sets `mark_tutorial_action`, which wakes
`tutorial_moving_1`.

| Stage | Executable evidence |
|---|---|
| Halo 1 input | mapped control 2 sets packet `+0x18` bit 6 on button-down (`0xfa00a`); the gather (`0xf8a9a`) records Action in bit 0; the hold threshold is a separate bit |
| Halo 1 script | slot 345 (`0xed420`) reads the bit and claims the button; slot 340 (`0xed520`) clears latch and claim; `0xf8bb3` consumes the claimed action through release |
| Halo 2 | slots 488 (`0x2a91c0`) and 479 (`0x2a9020`) test and reset. The gather writes action/reload (default X) to packet `+0x20` bit 0 and the hold threshold to bit 1 (`0x186a07`); the script sampler reads bit 2 (`0x187b33`), so holding X leaves the latch clear |
| Converted campaign | `sim_seats::look` calls `Leaf::Submit` inline. The Halo 1 hook reads the returned packet in ECX after `PLAYER_CONTROL_UPDATE`, before the builder resumes at `0x186b1b`. It latches a mapped press and consumes it only when Submit marked the packet handled (bit 3), carrying suppression until button-up. An unclaimed press continues to ordinary interaction |

The look lesson uses the signed latches and all four directions (slots
491-495); the pitch-choice lesson uses Accept and Cancel; the shield lesson
drives `shield_charge_power` and waits for Accept (default A, slot 489; packet
bit sampled at `0x187b73`). Movement, jump and crouch use trigger-volume
membership and script flags; first-contact doors use power, position,
automatic-operation calls and volumes.

### Cryotube exit check

Use a local player in a fresh solo Normal session with a matching `h2`, a built image and installed a10. A headless session without a player cannot run the tutorial.

```sh
H2_AGENT="${TMPDIR%/}/a10-cryo.sock" H2_OPT=2 h2 play disc/halo2.iso \
  --out /Volumes/Builds/h2recomp/image --level halo1_a10 --difficulty normal --no-import
```

In a second shell, drive it by game ticks, so dialogue length doesn't decide
when X is pressed. A failed assertion stops the check; inspect `hs.threads`,
`hs.globals` and `hs.player_actions` to find the last gate passed.

```sh
(
  set -euo pipefail
  a() { h2 agent --socket "${TMPDIR%/}/a10-cryo.sock" --timeout 330 "$@"; }
  ticks() { a wait "{\"ticks\":$1}" 300000 >/dev/null; }
  marked() { a hs.globals | jq -e --arg n "$1" 'any(.globals[]; .name == $n and .value.boolean == true)' >/dev/null; }
  active() { a hs.threads | jq -e --arg n "$1" 'any(.threads[]; .script == $n and .wake >= 0)'; }
  claimed() { a hs.player_actions | jq -e '.capture % 2 == 1' >/dev/null; }
  await_gate() {
    for i in $(seq 1 240); do
      if "$@"; then return 0; fi
      ticks 30
    done
    echo "Timed out awaiting $*" >&2
    return 1
  }
  a wait '{"phase":"gameplay","map":"a10"}' 300000
  await_gate marked mark_tutorial_introduction
  ticks 180
  a pad '{"steps":[{"right":[1,0],"ticks":8},{"right":[-1,0],"ticks":8},{"right":[0,1],"ticks":8},{"right":[0,-1],"ticks":8},{"ticks":2}]}'
  await_gate marked mark_tutorial_looking
  await_gate marked mark_tutorial_hud_health
  await_gate claimed
  active tutorial_action
  a object player.0 | jq -e '.object.vehicle != null'
  a press b
  ticks 15
  claimed
  a object player.0 | jq -e '.object.vehicle != null'
  a pad '{"steps":[{"buttons":["x"],"ticks":30},{"ticks":2}]}'
  await_gate marked mark_tutorial_action
  a object player.0 | jq -e '.object != null and .object.vehicle == null'
  await_gate active tutorial_moving_1
)
```

## Tests

The ignored disc tests check descriptor signatures, campaign call sites, seat
labels on rebuilt vehicles, profile indices and the a10 tutorial definitions
(missing calls, globals, stubbed indexed arguments, interpreter dispatch and
casts against the Halo 2 executable, the action wait, native dismount, and
representative look, volume, shield and door opcodes). The `h1-runtime` tests use
synthetic guest memory for the script ABI, game clock, input flags and tick
dispatch.

## What's left

| Item | State | Where |
|---|---|---|
| `magic_seat_name`, `magic_melee_attack`, `object_set_emotion_animation` | no stock calls across the ten campaign maps, so not exercised | `h1_campaign::scripts::unit_builtins` |
| `player_action_test_move_relative_all_directions` | built from the evaluator; no stock campaign calls it | slot 496 |
| Exit check in CI | a manual agent-API script against a local game | the sh block above |
