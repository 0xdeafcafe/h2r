# Input

Status: Built. A reference for `crates/platform/input`.
Code: `crates/platform/input/src/lib.rs` (`InputManager`), `crates/platform/input/src/backend/mod.rs` (`HostBackend`). Tests: `crates/platform/input/tests/mouse_look.rs`, `crates/platform/xapi/tests/`.
Switch: see the sections below; each is in [switches.md](../../runtime/switches.md).

`crates/platform/input` replaces Xbox XInput (XAPI) at the API level. The recompiled
game calls `XInitDevices`, `XGetDevices`, `XGetDeviceChanges`, `XInputOpen`,
`XInputPoll`, `XInputGetState`, `XInputSetState`; the guest adapters in
[`crates/platform/xapi`](../xapi/xapi.md) marshal those calls to `InputManager`. No USB stack
is emulated.

```
host backends (GameController pads, gilrs pads, keyboard+mouse, timeline)
        | HostPad { HostPadState: floats }
        v
host::to_gamepad  (deadzones, Xbox button mapping)
        |
        v
InputManager: 4 ports, packet numbers, polling, rumble
        |
        v
XINPUT_STATE bytes (State::to_bytes) written into guest memory
```

## The gamepad as games see it

`gamepad.rs`. `XINPUT_GAMEPAD` is packed (18 bytes): `wButtons` (u16),
`bAnalogButtons[8]` (u8), `sThumbLX/LY/RX/RY` (i16). `XINPUT_STATE` is
`dwPacketNumber` (u32) plus that (22 bytes). `Gamepad::to_bytes` and
`State::to_bytes` emit the little-endian guest layout.

- Digital `wButtons` bits: d-pad up/down/left/right = 0x01/0x02/0x04/0x08,
  Start 0x10, Back 0x20, left thumb click 0x40, right thumb click 0x80.
- `bAnalogButtons` indices: A 0, B 1, X 2, Y 3, Black 4, White 5, left
  trigger 6, right trigger 7. All are 0..255 pressure values. On a real pad
  the face buttons and Black/White are pressure sensitive too.
- Sticks: signed 16-bit, +Y up. The pad reports raw values and the game does
  its own deadzone.
- `XINPUT_CAPABILITIES`: `SubType` (`XINPUT_DEVSUBTYPE_GC_GAMEPAD` = 1), `In`
  gamepad mask, `Out` rumble mask. `XINPUT_FEEDBACK`: header with `dwStatus`
  plus `XINPUT_RUMBLE` (two u16 motor speeds). `XINPUT_POLLING_PARAMETERS`:
  `fAutoPoll`, `fInterruptOut`, intervals.

Sources, pinned:

- Struct layouts, device type constants, polling parameters, Cxbx-Reloaded
  `Xapi.h`:
  https://github.com/Cxbx-Reloaded/Cxbx-Reloaded/blob/585c49a50af1255ab155099e06f24505f9c5a800/src/core/hle/XAPI/Xapi.h
- Packet number and error-code behaviour (`dwPacketNumber` incremented when
  new input is read and copied to the state; `ERROR_DEVICE_NOT_CONNECTED`,
  `ERROR_IO_PENDING` for `XInputSetState`, `XGetDeviceChanges` handling of
  remove-then-reinsert), Cxbx-Reloaded `Xapi.cpp`:
  https://github.com/Cxbx-Reloaded/Cxbx-Reloaded/blob/585c49a50af1255ab155099e06f24505f9c5a800/src/core/hle/XAPI/Xapi.cpp
- Button bit positions and analog indices, xemu's XID report (`BUTTON_MASK(b)
  = 1 << (b - GAMEPAD_DPAD_UP)`, which fixes d-pad..thumb at bits 0..7):
  https://github.com/xemu-project/xemu/blob/4bdad199102b22ed0cfa998e9af6b35d76238b3e/hw/xbox/xid.h

Not verified against an XDK header (none available here): the Win32 constants
(0, 997, 1167 are the standard winerror.h values) and the default polling
intervals (8). The `Out` capability mask follows each backend's
`supports_rumble`: both motors are all-ones only when supported; otherwise
both are zero. The standard input mask alone does not advertise rumble. The XAPI boundary is `0x00409994`
(capabilities) / `0x00409bdf` (feedback). Memory units and expansion slots
are out of scope.

## Device model

`device.rs`.

- Four ports. A host pad takes the lowest free port when it appears and keeps
  it until it disappears. Backends added first win free ports first; extra
  pads beyond four are ignored.
- Insertion bumps the port's generation and starts a fresh device at packet
  number 0. Handles from `open` carry the generation, so after unplug/replug
  an old handle returns `ERROR_DEVICE_NOT_CONNECTED` (`InputError::win32`).
- `device_changes()` drains raw host `(insertions, removals)` edges. XAPI
  applies the retail Cur/Prev/Chg formulas at `0x004098c5`: insert/remove
  with Prev=Cur=0 reports neither; remove/reinsert with Prev=Cur=1 reports both.
  `connected_mask()` is `XGetDevices`.
- Packet numbers increment only when the published `XINPUT_GAMEPAD` differs
  from the previous one. A pad idling at neutral stays at its packet number.
- Polling: default `fAutoPoll = 1`, state is published on every `sync()`. With
  auto-poll off, state is published only by `poll(handle)`, so `get_state`
  returns the last polled snapshot.
- Rumble: on a capable backend, each `set_state` with a
  `FeedbackRequest { addr, h_event, rumble }` is its own request, identified
  by the guest address of its `XINPUT_FEEDBACK`, and returns `ERROR_IO_PENDING`. `sync()` completes every
  pending request independently with `ERROR_SUCCESS` and the runtime drains
  them with `take_completions()`, writing `dwStatus` at `addr` and signalling
  `h_event`. A backend without rumble returns `InputError::NotSupported`
  (Win32 50) and does not queue feedback. Requests apply in order; the last
  rumble value wins on the backend. If the pad is unplugged first, its pending
  requests complete with `ERROR_DEVICE_NOT_CONNECTED`.
- Raw `device_changes()` edges accumulate in `sync()`, so a pad inserted
  and removed between drains appears in both raw masks. The XAPI adapter
  normalizes these against the last connection mask seen by the guest.
- PlayStation [lightbars](../audio/playstation-audio.md#player-colour-lightbars)
  follow the same port assignment as the buttons. `sync()` forwards
  changes to the assigned controller's backend.
- `InputManager::new` validates the deadzones (finite, in `[0, 1)`).
- Guest reads: `get_state` is `XInputGetState` and marks the device read; the
  next `sync()` calls the backend's `HostBackend::state_read` for it before
  polling, at most once per sync. That is how the keyboard pad spends mouse
  motion only once the game has seen it. Host bookkeeping (XAPI refreshing
  each handle's last state on every sync, `XInputOpen`) uses `peek_state`,
  which does not count as a read.

Guest layouts (`gamepad.rs`, little-endian, packed, 32-bit guest):

- `XINPUT_FEEDBACK` is 70 bytes: header 66 bytes (`dwStatus` @0, `hEvent`
  @4, `Unknown1[4]` @8, `IoCompletedEvent` @12, `Unknown2[48]` @16,
  `bReportId` @64, `bLength` @65) then `XINPUT_RUMBLE` @66. Unknown header
  fields are written as zero.
- `XINPUT_CAPABILITIES` is 25 bytes: `SubType` @0, `Reserved` u16 @1, `In`
  gamepad @3, `Out` rumble @21.
- Layout tests check the exact offsets. Both come from the pinned Cxbx
  `Xapi.h`; they were not checked against an XDK header.

The caller owns the frame cadence: call `sync()` once per host frame (or per
emulated USB poll interval) before running the guest.

## Host backends

`backend/`. The trait is `HostBackend { name(), poll() -> Vec<HostPad>, state_read(), set_rumble() }`;
`state_read` and `set_rumble` default to doing nothing.
Backends are platform-separated modules; a tvOS or Xbox build swaps them.

### DualSense raw HID (`pad_hid`, feature `hid`, default)

Not a `HostBackend`: a thread of its own that opens a DualSense over IOKit
without seizing it, so the backends below keep reading its buttons. It reads
only the mute button and writes only the mute LED and the speaker path
(`H2_PAD_MUTE`, `H2_PAD_SPEAKER`). See
[playstation-audio.md](../audio/playstation-audio.md).

### Steam Controllers (`steam_pad`, feature `hid`, default)

A thread of its own that reads Valve's controllers over raw HID, turns their
lizard mode off and drives their trackpad haptics; its `SteamBackend` sits
beside the platform's pads (`backend/multi.rs`). The right trackpad aims
through the mouse-look path. See [steam-controller.md](steam-controller.md).

### Physical pads: Apple GameController (`backend/game_controller/`, feature `game-controller`, default)

The macOS pad backend. `GameControllerPads::new()` reads
`GCController.controllers()` through `objc2-game-controller` (0.3.2, the
maintained objc2 bindings) and the extended gamepad profile, so Xbox,
DualShock/DualSense, Switch Pro and MFi pads all arrive in one layout.

Split for testability: `game_controller/mod.rs` is portable and holds the
`ControllerSource` trait (a list of `RawPad` plus a rumble sink), the
`Snapshot` of floats, `map_snapshot` and `GameControllerPads<S>` (the
`HostBackend`). `game_controller/apple.rs` (macOS only) is `AppleSource`, the
only code that touches Objective-C. Tests drive the mapping and the
`InputManager` through a fake source: no hardware needed.

- **Ports and hot-plug.** The backend reports pads in connection order, each
  with a never-reused key (so a replug gets a new `HostPadId`). The manager
  assigns the first four to ports 0 to 3, a fifth waits for a free port, and
  `device_changes()` returns the insertion and removal masks, including the
  unplug-and-replug-between-syncs case. Tested.
- **Axes.** Sticks are -1..1 with +Y up; framework-calibrated values are
  scaled independently to -32768..32767 without an extra radial deadzone.
  Triggers are 0..1 pressure, rescaled to 0..=255.
- **The eight analog buttons.** `bAnalogButtons` takes real pressure from
  `GCControllerButtonInput.value`: A, B, X, Y, Black (right shoulder), White
  (left shoulder) via the new `HostPadState::analog_buttons`, and the two
  triggers. The host button bit is set at pressure >= 0.5, while the Xbox
  report retains pressure below that threshold. Face buttons keep their
  physical position (south = A).
- **Menu / Options** are Start / Back; stick clicks are the thumb buttons.
- **Touchpad** (DualSense through `GCDualSenseGamepad`, DualShock 4 through
  `GCDualShockGamepad`): the click and up to two fingers (-1..1, +Y up, (0, 0)
  for no finger) go to `HostPadState::touchpad`. The guest pad never gets
  them. `input::touchpad::Gestures` turns them into swipes, clicks and
  two-finger taps for the debug menu ([docs/extensions/debug-menu/debug-menu.md](../../extensions/debug-menu/debug-menu.md)),
  which watches every pad through `InputManager::set_gate`.
- **Rumble.** `GCDeviceHaptics.createEngineWithLocality:` gives one
  CoreHaptics engine per handle: left handle for the heavy motor, right for
  the light one. Each runs a looping 30 s continuous event whose intensity is
  set by a dynamic parameter (`HapticIntensityControl`), 0 stops it. The
  generated objc2 binding for `createEngineWithLocality:` is gated to
  iOS/tvOS although macOS has the API, so `apple.rs` calls it with `msg_send!`.
  `supports_rumble` is true when the controller exposes haptics; pads without
  haptics (many third-party ones) report no motors, as with gilrs.
- **Background input.** `shouldMonitorBackgroundEvents` is set so a windowless
  host keeps receiving input.

Not verified: no physical controller was available, so `AppleSource` is
compile-checked and the mapping is unit tested but live input, haptics output
and connect notifications have not been checked on hardware.
Connect/disconnect discovery requires the main run loop; windowed app hosts
already run it. Headless physical-input hosts must call
`game_controller::service_main_loop` regularly on the main thread. Scripts
have no run-loop dependency. Controllers without an extended profile are
skipped, except the Apple TV remote (a `GCMicroGamepad`), which
`game_controller/remote.rs` (`RemoteNav`) turns into a menu pad: a click near
the clickpad's edge is a d-pad direction, a click in the middle is A, a swipe
steps the d-pad, Back is B and Play/Pause is Start (docs/apps/h2host/tvos.md).
`apple.rs` and the framework dependencies build on every Apple platform
(`target_vendor = "apple"`), so iOS and tvOS use this backend too.

Do not attach both this backend and gilrs on macOS: they see the same pads and
each would take a port. The `pads` example picks GameController on macOS and
gilrs elsewhere. Disable the `game-controller` feature to keep gilrs only.

### Physical pads: gilrs (`backend/gilrs_pads.rs`, feature `gilrs`, default)

Evaluation of gilrs 0.11.2 on macOS, from its README support table and by
building it here: input and hotplug are supported (IOKit HID with the SDL
mapping database, so Xbox, PlayStation and most generic pads arrive in the
standard layout), force feedback is not. It has not been tested with a physical pad, only
that it initialises and enumerates zero pads cleanly.

gilrs reuses a gamepad id on replug, so the backend consumes connect and
disconnect events and folds a per-pad generation into the `HostPadId`; the
manager then sees a removal plus an insertion and old handles go stale.

gilrs remains the backend for non-Apple desktop hosts. Its rumble is
unavailable on macOS: requests return 50 and motor capability masks are zero
(`supports_rumble` is false). On Linux and Windows it drives gilrs's effect
API, left motor = strong, right = weak. On macOS the app selects
GameController, which carries rumble and pressure buttons. tvOS has no
gilrs support (not tested).

### Headset controllers (`crates/platform/input-hands`: `headset.rs`, `hands.rs`)

The headset's hands live in their own crate, `input-hands`, which depends on
`input` for the pad model and `HostBackend`; `input` knows the headset pad only
by its name, `backend::HEADSET_PAD_NAME`. The tuning numbers are the `vr-tuning`
crate's (`crates/platform/vr-tuning`).

The Touch controllers of a VR headset, from the `pad` and `hands` objects of
the immersive pose post ([vr-head-look.md](../../extensions/game/vr-head-look.md#hands-and-pad)).
`Headset` is the shared half: the pose server pushes samples
(`Headset::global().push`), and `HeadsetPads` is the backend the app puts
first in its physical `Multi` (`crates/apps/app/src/lib.rs`
`physical_pads`). Once a headset has posted, the keyboard fallback makes its
pad (named `backend::HEADSET_PAD_NAME`) port 0's primary even when another pad was
primary first; that pad moves to the next port (`KeyboardFallback::poll`).
No pad exists before the first sample. The pad is not physical (no host
deadzone) and prefiltered; `supports_rumble` is true and `set_rumble` keeps
the motors for the pose server's answer. Silent for 1 s it reads neutral.

While hand aim is live the right stick is a turn rate, not a game input:
`input_hands::hand_aim::StickTurn` turns the rig with the deflection (no momentum),
slows in proportion the moment the deflection falls, and holds a 125 ms grace
(`hand_aim.turn_grace`) before a push the other way turns, so a release flick never
turns the view back. It runs on the game tick's `dt`, so it does not depend
on the host frame rate
([vr-head-look.md](../../extensions/game/vr-head-look.md#hand-aim)); the
game itself reads a centred right stick.

While a menu owns the pad, `headset::menu_state` maps Touch A, B, X and Y
to the matching Xbox labels for every layout. Both sticks keep their
screen axes. The index triggers are reserved for pointer clicks and
grips send no analog pressure. A button held across a menu transition
must be released before it can take its new meaning.

During gameplay the Touch buttons map onto the Xbox pad through `headset::state_with`, from the one list `headset::BINDINGS`. This table is `headset::bindings_table()`, and a unit test fails if they differ. The grips are the game's analog triggers (fire, grenade; their 0 to 1 value passes through); the index triggers are buttons (melee, switch weapons) pressed at 0.6 and released at 0.4.

A grip is never the flashlight. Each row is a game action, pressed on the button the player's [button layout](controller-layouts.md) gives it (`Layout::button`; `Headset::set_layout`, set from the profile when the game builds its action table), so on Bumper Jumper A presses White (jump) and the flashlight is X; the Xbox column is the Default layout.

The table is what ships. The tuning's `controls` (`vr_tuning::controls`, [vr-head-look.md](../../extensions/game/vr-head-look.md#tuning-is-content)) say which input each action is on: `foot` has every action, and `vehicle` (any seat) and `dual` (a weapon in each hand) name only what they have elsewhere. `headset::state_with` reads them for the place the player is in, which the hand-aim row sets each tick (`Headset::set_place`). `nothing` puts an action on no button. An action on a grip keeps its pressure, and a grip that grabs presses nothing whatever is on it. Start and Back are the headset app's.

`headset::WIRE` pins each input to its OpenXR binding in `xr.c`, the line in `pose.c` and the `PAD_*` bit in `pose.h`; a unit test reads those files. Right stick click is zoom.

| Touch | Xbox (Default layout) | Halo 2 default |
|---|---|---|
| A | A | jump |
| B | X | reload, use or pick up |
| Right grip | right trigger | fire; a grab instead when the hand is within reach of a Grunt |
| Right trigger | B | melee |
| Right stick click | right stick click | zoom |
| Left grip | left trigger | throw grenade or fire the left weapon while dual wielding; a grab instead when the hand is within reach of a weapon, shield or Grunt |
| Left trigger | Y | switch weapons, hold to pick up a second weapon or take a shield |
| X | White | flashlight or active camo in campaign |
| Y | Black | change grenade type |
| Left stick click | left stick click | crouch |
| Menu tap | Start | pause |
| Left grip then Menu | Back | Back |

### Grips: grab or trigger

A grip squeeze is a grab or a trigger, decided once at the press and kept until
the release (`grip_role::Squeeze::decide`, the one function for both hands). A
squeeze that starts while its hand is within reach of something it can grab is a
grab: the grip reads released to the game (no fire, grenade or left weapon) and
the grab paths see it (`Headset::grabs`). One that starts away is the trigger and
the grab paths do not see it. A hand walking into reach mid-fire keeps firing; one
that leaves reach mid-grab keeps grabbing. A squeeze starts when the pressed bit
is set or the analog level passes 0.1 and ends when both fall (the analog under
0.05), so the choice is made as soon as the trigger moves.

Reach comes from the grab paths, each tick, through `Headset::set_near(source, hand,
near)`; any source near makes the hand near:

| Source | Hand | Near when |
|---|---|---|
| `Pickup` | left | the marked weapon is within `hand_interact::NEAR_M` (35 cm) of the grip |
| `Grunt` | right | a [Grunt](../../extensions/game/vr-grunt-carry.md) is reachable or held |
| `Shield` | left | reserved for the shield pickup, which is not yet driven |

The sim reads the squeeze at the tick: `hand_aim_glue` clears `Admitted::left_grip`
and `left_tap` unless the left squeeze is a grab, and `grunt_carry_glue::admit` does
the same for the right. The right grip a toss holds ahead of a swap stays raw.
Motion detections from `gestures.rs` are reported in diagnostics.

A press that fits between two samples arrives in `edge`, and is held until
the game has read the pad once (`state_read`). The sim's grips follow the
same rule: a sample's grip level is `b | edge`, and a grip that rose and fell
inside one tick's admitted batch is `Admitted::left_tap` / `right_tap`
(`hand_admit.rs`). `Commands::make_side` turns it into one `Press` on that
tick, against that tick's target, and the `Release` on the next. `hands.rs` is the controllers'
grip and aim poses, a process-wide slot with `set`, `current`, `at` and `clear`.

### Keyboard and mouse (`backend/keyboard.rs`)

A virtual pad, at the front of the port order if added first. `KeyboardMouse`
is a cloneable handle: clone it, box one clone into
`InputManager::add_backend`, and keep the other in the platform layer. There
is no window dependency: the platform layer calls `key_down("KeyW")`,
`key_up`, `mouse_button`, `mouse_motion(dx, dy)` and `release_all()` on focus
loss. Key names are W3C `KeyboardEvent.code` style, case-insensitive; the
`Key`/`Digit` prefixes are optional.

`InputManager::with_keyboard_pad(bindings)` builds the default host input. The
keyboard pad is the first backend, so it is on port 0 and connected from the
first `sync`, and the call returns the handle to feed. That pad accepts rumble
like a standard controller: it advertises both motors, its requests complete
with status 0, and `KeyboardMouse::rumble()` holds the newest speeds. A plain
`KeyboardMouse::new` has no motors, so requests return 50.
`set_rumble_supported(true)` changes that; call it before the pad's first
`sync`, because capabilities are fixed at insertion.

Bindings are a TOML table (`bindings.rs`, `Bindings::from_toml`), layered on
the defaults, one list of inputs per control:

```toml
[convert]
stick_deadzone = 0.08
trigger_deadzone = 0.03

[mouse]
look = true          # mouse motion turns the player
sensitivity = 0.04   # 0.12 degrees a count ("Mouse look")
invert_y = false

[bind]
a = ["Space"]
right_trigger = ["MouseLeft"]
left_stick_up = ["W"]
b = []               # empty list unbinds the control
```

Config values are validated: deadzones must be finite and in `[0, 1)`,
`mouse.sensitivity` finite and >= 0, and unknown keys in `[convert]` and
`[mouse]` are errors.

Controls: `a b x y black white left_trigger right_trigger dpad_up dpad_down
dpad_left dpad_right start back left_thumb right_thumb` and
`left_stick_{up,down,left,right}`, `right_stick_{up,down,left,right}`.
Unknown controls, unknown input names and unknown top-level keys are errors.
Defaults: WASD move, Space A, V or middle mouse B, E X, Q Y, F Black, R
White, left mouse right trigger, G or mouse-back left trigger, Ctrl or C
left-thumb (crouch), right mouse right-thumb (zoom), Escape Start, Tab Back,
arrow keys d-pad.

Behaviour: keys are digital (buttons 255, triggers 1.0, stick keys full
deflection, opposing keys cancel, diagonals normalised to the unit circle).
There is no "walk" modifier for half stick deflection.

#### Mouse look

Mouse counts turn the player's facing by an angle, 1:1. The right stick
stays for gamepads (and for keys bound to it).

```
mouse counts ──> KeyboardMouse::state: LookMotion::sample, look::direct_turn
                  │  radians [right, up]; zoom divided out; none under a menu
                  v
HostBackend::look_turn ──> Device: published with the state (replaced, never added)
                  │
XInputGetState ── InputManager::take_look: the first read of the state takes it
                  │
input taps ────── InputTap::look: logged, replayed, zeroed or passed on with the packet
                  │
Xapi look sink ── game_core::mouse_look::apply: the user on that port,
                  │  in that read, before the frame's player control 0x1870a0
                  v
player-control record yaw/pitch  ──>  the action (+0x04, +0x08)  ──>  film, netcode
```

| Step | What it does | Code |
|---|---|---|
| Angle | `sensitivity * 3` degrees a count (0.12 at the default 0.04): `sensitivity * STICK_RATE_DEG / 60`, the stick's meaning of sensitivity (deflection per count per 1/60 s) at 180 degrees a second. No deadzone, curve, turn-rate ceiling or acceleration | `input::look::direct_turn`, `radians_per_count` |
| Held until read | motion stays pending until the game has read a state carrying it (`state_read`), however many syncs pass; the first `XInputGetState` of that state takes the turn, a second read of it gets none, and the next sync spends it. Motion unread for over a second (`STALE_MOTION`) is dropped | `LookMotion`, `InputManager::take_look` |
| Carried by the read | the turn is part of the read: the input taps see it beside the packet (`InputTap::look`) | `xapi` `input_get_state` |
| Applied | the look sink finds the local user whose player is on the read's controller (player `+0x24`) and adds the turn to that user's yaw and pitch in the player-control record, in the read, before the frame's player control integrates the stick and builds the action | `game_core::mouse_look::apply`, `touch_glue::turn` |

What the game applies on top of look input:

| | Mouse look |
|---|---|
| Pitch limits | the record's live limits (`+0x80`, `+0x84`; the engine's 85.5 degrees when unreadable), so a seat's narrower limits hold |
| Inverted look | the profile's Look Inversion, read where the remap `0x217c40` reads it (look-rate record `0x51ea18 + 0x1c * port`, `+0x1a`), negates pitch; `mouse.invert_y` inverts on top, as it does on the stick path |
| Zoom | the turn is divided by player one's zoom magnification (`touch_look::zoom`, from the camera's field of view) before the read takes it, so a count moves a scoped view as far on screen as an unzoomed one |
| Vehicles and turrets | the turn sets the aim; a seat or turret that follows its aim at its own rate (the tank's turret) keeps that rate |
| Aim slowdown (friction) | not applied: the game's `slowdown` scales the stick's rate in `0x185be0`, and the mouse turn does not pass through the stick |
| Aim follow and bullet magnetism | the game's own: `0x185be0` still runs its follow and the target search (`0x1a4900`) with a centred stick, and the shot is bent in the simulation (`0x1a4c00`) as for any input |
| No turn | while a menu owns the pad, scripted control holds look (`0x4e8c99 + 0x140 * user`), unit input is disabled (players globals `+6`), a cinematic blocks input (`cinematic_barrier`), or the user has no unit |

Mouse look goes direct when a look sink is installed: the game's
registration installs one on XAPI (`mouse_look::install_sink`, which also
sets `input::look::set_direct`). With none (a host that does not run the
game's features), motion stays on the right stick:
`delta * sensitivity * (1/60 s) / interval`, the interval counted as at least
1/60 s, scaled back onto the unit circle (direction kept); Halo treats the
stick as a turn rate. `KeyboardMouse::set_direct_look` forces either path for
one pad. There is no setting: the direct path is on whenever a sink is.

**Replay.** A read's turn is recorded and replayed with the read, so every
system that reproduces a game reproduces the look:

| Record | What reproduces the turn |
|---|---|
| Input film, Theater, the netcode | the action's yaw and pitch, built after the sink wrote the facing ([input-film.md](../../live/film/input-film.md)) |
| Pad logs (`H2_INPUT_RECORD`, `H2_INPUT_REPLAY`, the agent's, lockstep's) | `xapi::tap::Read::look`, ` look=` in the text log; a replay hands the logged bits to the sink on the same read |
| The machine tape (a client's film) | `film::tape::PadRead::look` (tape version 2) |
| Theater playback | `NeutralPads` gives no turn; the film's actions turn the player |
| Co-op's pad schedule (`crates/live/coop`) | carries pads only, so no machine applies a turn |

Motion is not spent by `sync`: `h2 play` syncs after every guest slice,
far more often than the game polls, and a per-sync spend would lose most
of it. `crates/platform/input/tests/mouse_look.rs` and
`crates/platform/xapi/tests/mouse_look.rs` cover the stick path at
slice-rate syncs and game-rate reads; `xapi/tests/mouse_look.rs`
(`a_direct_turn_reaches_the_sink_once_with_its_read_and_replays_from_the_log`),
`input::look`, `input::device` and `game_core::mouse_look`'s tests cover the
direct path, its record and its replay.

Nothing builds a backlog. A read carries only the motion since the read
before, whatever the event, sync or present rate, so once a read has
followed the last motion every later read sees no turn and, on the stick
path, a centred right stick, even after flicks that saturate it. A
controller's stick is a position, so the read after it is let go sees it
centred, however many syncs ran in between
(`no_turn_is_left_once_the_mouse_stops_at_any_event_and_sync_rate`,
`a_released_stick_reads_centred_however_many_syncs_ran`).

#### Menu keys

While a menu owns the pad (`pointer::menu_up`, below) and no text field is
focused, the keyboard pad (`backend/keyboard.rs`) gives three keys their
menu meaning in place of their bindings (`bindings::MENU_KEYS`):

| Key | In a menu | In gameplay |
|---|---|---|
| Escape | B (back); not Start | its binding (Start by default) |
| Backspace | B (back) | its binding (none by default; `h2 play` binds it to B) |
| Enter | A (select) | its binding (none by default; `h2 play` binds it to A) |

Every other key keeps its binding in menus too, so V still goes back and
Space still selects. A key's meaning is fixed when it goes down and kept
until it comes up, autorepeat included. Escape held while it opens the
pause menu stays Start and does not also go back; Escape held while a
menu closes stays B and does not pause.

A menu key counts as keyboard activity, so it switches the icons to the
keyboard set, which shows Back as ESC while a menu owns the pad
([button-icons.md](button-icons.md), "Menu keys"). A focused text field
(the virtual keyboard, `set_text_target`) takes Enter, Escape and
Backspace first. `press_control` (a host's own Start or Back button) has
no menu meaning: Start stays Start.

### Menu pointer (`pointer.rs`)

Pointers over the game's menus: the host mouse and VR hands, as state the
window feed writes and the pad read reads. Lock-free (atomics), no backend.

| Item | Meaning |
|---|---|
| `PointerId` | `Mouse`, `Hand(0)`, `Hand(1)`; `Pointers<N>` has `N` slots (global: `SLOTS`) |
| position | `Option<[f32; 2]>`, `[0, 1]` over the presented frame, top-left origin; `None` is off screen or in a bar |
| buttons | `Primary` (the game's A), `Secondary` (B); `take_edges` returns presses and releases since the last take |
| scroll | `add_scroll` accumulates notches; `take_scroll` returns and clears them |
| `motion_seq` | counts position changes |
| `active()` | the pointer that last moved or was pressed. The [Quest panel](../../extensions/game/vr-menu-panel.md) tap selects its configured hand even while the ray is absent |
| `Pointers::take_input` | takes edges and their hit point. A pending hand press carries its own position in one atomic word until consumed or cancelled |
| `menu_up` | a menu owns the screen; set by the pad read, read by the window, the keyboard pad's menu keys and the button icons |

The window (`apps/app/src/shell.rs`) feeds the mouse only while `menu_up` is
set, no debug menu is open and the theater player is not playing (Forge and
the theater keep the mouse): the cursor in the frame (`keymap::frame_point`,
over the last drawn viewport), left and right buttons, the wheel
(`keymap::mouse_action` returns `Pointer`). Mouse look is unchanged
otherwise. When `menu_up` rises the shell releases mouse capture and hides
the OS cursor; when it falls it shows the cursor, clears the mouse slot and
restores capture if it was held.

### On-screen touch controls (`touch.rs`, iOS)

The iOS app's own touch overlay reports held buttons, the move thumb's
offset and the look drag (`TouchFrame`); `TouchPad` turns them into a pad:
a radial deadzone on the move stick, a crouch toggle on the left-stick
click and Touch Auto Fire (`touch_layout`). Look is direct when the boot's
touch hook is installed (always in the game): a drag becomes yaw and pitch
in radians (`touch_look`), added to player one's facing once a tick, with
no stick in between. Without the hook it falls back to `look::LookMotion`
(held until the guest reads it) with acceleration, sensitivity and a
response curve, plus optional gyro.
`KeyboardMouse::touch_update` merges it into the keyboard pad, so it joins
player one on port 0 (buttons add, triggers and the move stick take the
stronger, look adds to the mouse's). Using it marks the last-used device as
a pad, for pad prompts. See docs/apps/h2host/ios.md, "Controls".

### Neutral pads

`backend/neutral.rs`'s `NeutralPads::new(first, count)` is a connected pad on each of ports
`first` to `first + count - 1` that reads released buttons and centred
sticks, asks for its own port, and has no motors. Ports past the fourth are
dropped. `h2 play --players N` adds one after port 0's backend for each
extra local player (`AppConfig::neutral_pads`,
[level-boot.md](../../apps/app/level-boot.md#local-players)), so the guest
opens ports 1 to N - 1 with no controller attached and the agent API's
`input.pad` steps merge over their reads. A port another pad holds first
sends its neutral pad to the lowest free port.

## Button layouts

Halo 2's retail layouts (Default, Southpaw, Boxer, Green Thumb), the added
ones (Bumper Jumper, Recon, Walkie Talkie), how the game implements them and
what an in-game menu entry needs are in [controller-layouts.md](controller-layouts.md).
`input::layouts` holds the symbolic tables. The host does not remap for
layouts: menu confirm and cancel would move with them.

## Analog mapping and deadzones

`host.rs`.

- Face buttons A/B/X/Y and Black/White are 0..255 on Xbox. GameController
  carries each element's reported pressure; digital-only hosts report 255
  for a press and 0 for release. Hardware that exposes only on/off buttons
  still produces only those endpoints.
- Layout: south/east/west/north become A/B/X/Y. Right bumper is Black, left
  bumper is White (one place to change: `to_gamepad`).
- Triggers: host 0..1, subtract the trigger deadzone (default 0.03), rescale
  to 0..255. Digital-only triggers give 0 or 255.
- Sticks span -32768..32767, with +Y up. Raw physical backends use the
  configured radial drift deadzone (default 0.08) and rescale the live range.
  Set it to 0 for raw independent axes. GameController is already calibrated,
  so it skips that filter and preserves both axes, including full diagonals.
  Scripted Xbox values also pass through exactly. Keyboard/mouse normalises
  its own synthetic diagonals before conversion. Halo applies its gameplay
  deadzone after reading XInput; the host must not apply that deadzone twice.
- Non-finite host axis values (NaN, infinity) become 0 for that axis only;
  finite values are clamped to range before the deadzone test.
- D-pad: opposing directions cancel (a real d-pad can't press both).

Per-controller calibration, curves and a settings UI are not done.

## Testing

`cargo test -p input` covers struct byte layouts, button masks, stick and
trigger conversion, d-pad rules, the device model (insertion, removal,
change masks, stale handles, port limit, packet numbering, manual poll,
rumble) and the binding table including TOML errors. `tests/mouse_look.rs`
syncs at host rate and reads at game rate, checking that every read after
motion sees it, that deflection is proportional to mouse speed at 60, 30 and
5 reads per second, and that a read spends the motion (the stick path).
`look::tests`, `backend::keyboard::tests` (`direct_look_*`) and
`device::tests` (`a_direct_turn_is_given_to_the_first_read_once_*`) cover
the direct path: an angle per count with no deadzone, curve or ceiling,
inversion and zoom, and a turn given once and spent once. `cargo run -p input
--example pads` prints live state for every connected pad, one line per port,
whenever it changes (`-- --rumble` attempts one rumble on the first pad;
gilrs on macOS rejects it as unsupported).

`backend::keyboard::menu_tests` covers the menu keys: Escape is B and not
Start in a menu and Start in gameplay, Enter is A in a menu and counts as
activity, a key held across a menu change keeps its meaning, a focused
text field wins, and a host's Start button stays Start.

## Campaign host configuration

`h2 play` takes `--bindings FILE` (a table like the one above, replacing the
play defaults, which are the Halo defaults plus Enter for A and Backspace for
B) and `--input-timeline FILE` (a timeline, below, played on guest time
instead of live input; `--no-gamepads` and a timeline both keep Steam
Controllers out).

[`input-default.toml`](../../input/input-default.toml) is a complete, tested binding
config. Load it with `Bindings::from_toml(&std::fs::read_to_string(path)?)`
and assign `AppConfig::bindings`; the shell demo accepts `--input-config PATH`.
Omitted bindings retain defaults, and an empty list unbinds a control.
Physical pad mapping follows the GameController layout above; `[bind]`
configures keyboard/mouse controls.

The app's `gamepads` feature selects GameController on macOS and gilrs on
other desktop hosts. With `AppConfig::keyboard = true`, `KeyboardFallback`
combines the first physical pad and keyboard/mouse into one persistent pad
on port 0. Pressure uses the greater value, digital buttons combine (opposed
d-pad directions cancel), and each stick uses the source with the greater
whole-stick deflection (keyboard wins ties). Remaining pads take ports 1–3.
This prevents the keyboard pad from occupying player one while a real pad
can only control player two. The same primary pad is retained until unplugged.

The combined pad also records which half the player used last
(`input::active::ActiveDevice`, from `KeyboardMouse::active_device`): the
keyboard and mouse, an Xbox-style pad, a PlayStation pad, the Apple TV remote or
a Steam Controller (by the pad's name).
Fresh presses and motion select the device; held buttons, key autorepeat and
small pad jitter do not take the selection back. Slow mouse look counts too. The
runner uses it to pick the button icons ([button-icons.md](button-icons.md)).

The combined virtual pad remains connected when hardware disappears and
accepts/completes feedback even without physical motors. Rumble is forwarded
to the selected physical pad and restored on attach. To expose actual
physical insertion/removal, disable `keyboard`; physical devices then use
native identities, stale-handle rules and capability masks. `InputManager`
without this wrapper always exposes those native semantics.

## Deterministic timelines for boot and headless runners

`backend::scripted::{Timeline, ScriptedInput}` supplies one virtual controller
and accepts rumble with the same asynchronous completion path as hardware.
It needs no window, GPU, run loop or controller. The tested
[`input-menu-example.toml`](../../input/input-menu-example.toml) shows A, release, down,
release, A. Its timings are illustrative, not a verified retail Campaign route.

Each `[[frame]]` is a **complete state** at absolute `at_ticks` (100 ns guest
ticks; 10,000,000 = one second). Omitted buttons and axes are released; the
state is held until the next timestamp, including after the final frame.
Before the first frame the pad is connected and neutral. Include a final
neutral frame to release the last press. Unknown fields/buttons, out-of-range
integers, empty timelines and non-increasing timestamps are errors.

`buttons` accepts the eight analog names (`a`, `b`, `x`, `y`, `black`,
`white`, `left_trigger`, `right_trigger`) and eight digital names (`dpad_up`,
`dpad_down`, `dpad_left`, `dpad_right`, `start`, `back`, `left_thumb`,
`right_thumb`).
`analog = [1, 32, 64, 96, 128, 160, 192, 255]` optionally replaces all eight
pressures, in A/B/X/Y/Black/White/LT/RT order. `left_stick = [-32768, 32767]`
and `right_stick = [32767, -32768]` are exact Xbox axis values, including
small values that Halo's own deadzone evaluates. `connected = false` removes
the pad; a later connected frame creates a fresh identity. A disconnect and
reconnect skipped by a coarse clock advance still invalidates old handles.

For a runner without the app shell:

```rust,ignore
let timeline = input::backend::scripted::Timeline::from_toml(&text)?;
let script = timeline.playback();
let mut input = input::InputManager::new(Default::default())?;
input.add_backend(Box::new(script.clone()));
// Supply input to Xapi::new, register its verified entries, then per slice:
script.advance_to(relative_guest_ticks)?;
xapi::service_input(&runtime, &xapi, &mut kernel_events)?;
// Run the next bounded scheduler slice.
```

For the app shell, set `AppConfig::scripted_input = Some(script.clone())`
before `app::run` or `GuestHost::headless`. It replaces all live backends,
including keyboard/mouse, so headless results cannot depend on human input.
Take the manager with `host.take_input()`, build XAPI as usual, and retain the
other script clone in the guest closure. Advance it to guest time before
`app::pump_input` or `xapi::service_input`. Use ticks relative to a fixed run
or menu-ready epoch; wall time is deliberately not consulted. `host.tick`
paces the guest but does not advance the script itself.

Playback polls never consume a step. Repeated init, sync, GetState or Poll
calls at one timestamp see the same input. `advance_to` rejects a backwards
clock; use `timeline.playback()` for a fresh run. `next_transition_ticks()`
lets a runner limit its slice to the next transition. Pump at least once
inside every desired press interval: jumping straight past a press and its
release cannot make the guest observe the press. Longer holds or starting
the timeline after a known menu-ready condition handle slow boot/loading.
Do not rewind input on checkpoint/revert; use monotonic runner time or
start a new playback epoch explicitly.

The shell demo accepts `--input-script docs/input/input-menu-example.toml` and
advances it from the demo's logical clock. This validates wiring; entering
retail Campaign is the boot runner's job (`H2_BOOT_INPUT`, docs/runtime/boot.md),
which chooses menu-ready timing and pumps while running the generated game. Tests establish XAPI values,
not completion of Armory's generated pitch/movement gates.

`tests/input_semantics.rs` in xapi covers every control's press/hold/release,
all 256 pressures, exact stick extremes/small values, packet changes,
manual polling, capabilities, rumble completion and disconnect/reconnect.
The registered-runtime test also crosses the verified capabilities/state/
feedback addresses. Input unit tests cover packet wrapping and timeline
validation; app tests load both checked-in TOML examples without a GPU.


## Host text in the game's virtual keyboard

While the game's virtual keyboard is focused, host typing edits it directly: see [host-keyboard.md](host-keyboard.md).
