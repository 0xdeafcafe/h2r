# iPhone and iPad (iOS)

Status: Built. A guide to the iPhone and iPad app; touch, speed and older devices are under "Known gaps".
Code: `ship/platform/ios/`, `crates/apps/h2host`, `crates/platform/input/src/touch.rs`. Tests: `crates/platform/input/src/touch_tests.rs`.
Switch: `H2_TOUCH_LOOK_ACCEL`, `H2_TOUCH_AUTO_FIRE`, `H2_ICONS`, see [switches.md](../../runtime/switches.md).

The game runs on an iPhone or iPad as an app built from `ship/platform/ios/`. It is
the tvOS app's sibling ([tvos.md](tvos.md)): the same Rust runtime, game
module build and disc options, with a UIKit host for touch. It needs a real
device (arm64, iOS 17 or later); there is no simulator build. Horizontal orientation only.

## How it is put together

| Piece | What it is | Built by |
| --- | --- | --- |
| `crates/apps/h2host` | the runtime as a static library (`libh2host.a`), shared with tvOS: `boot::run_hosted` inside `app::embedded::Embedded` | `cargo build -Zbuild-std --target aarch64-apple-ios` |
| `h2game.framework` | the generated module built for `arm64-apple-ios17.0`, embedded and signed by Xcode, loaded with `dlopen` | `recomp::build` with `H2_EMIT_TARGET=ios` (`crates/apps/device-pack/src/main.rs --platform ios`) |
| `disc/`, `bootcache/` | the bundled disc (empty in external mode) and boot analysis | `device-pack` |
| `ship/platform/ios/H2iOS` | a UIKit host: a view controller whose view is a `CAMetalLayer`, a 30 Hz `CADisplayLink`, the on-screen controls and the keyboard | Xcode |
| `H2iOS/Assets.xcassets` | the app icon: `AppIcon.appiconset`, one 1024 universal image with dark and tinted appearances (iOS 18 and later use them; 17 shows the default) ([content/app-icon](../../../content/app-icon/README.md)) | Xcode (actool), named by `ASSETCATALOG_COMPILER_APPICON_NAME` in `project.yml` |
| `ship/platform/apple` | what both apps share: the C API (`h2host.h`), the keyboard view (`GameKeyInput.swift`) and `build.sh` | |

As on tvOS, the winit shell is compiled out and the Swift host hands its layer
to Rust. The app uses the scene lifecycle (tvOS 27 refuses to launch without
it), hides the status bar and home indicator, and defers system edge gestures,
so a swipe from the edge reaches the controls first and a second one still
opens Control Centre or goes home.

Saves, settings and the Xbox hard disk (`h2data/`) go to the app's Documents
directory, which lasts. The boot cache and built pipelines go to Caches.

## Controls

Pair an Xbox, PlayStation or MFi extended gamepad before or during play.
The first pad drives player one. The prompts follow its type
([`H2_ICONS=auto`](../../platform/input/button-icons.md)).

Menu is Start and Options is Back. On a pad without Options, tap Menu
for Start or hold it for half a second for Back. The app requests direct
delivery of these buttons to avoid delays from system shortcuts.

**Touch.** With no controller connected, the app draws its own touch
controls (`ship/platform/ios/H2iOS/TouchControls.swift`), plain shapes in the
layout below. They draw stick clicks (crouch and zoom), a d-pad beside the
left stick, and Menu and Options, which Apple's `GCVirtualController` does
not offer. Touch fire reaches player one as a full right trigger, as
`map_snapshot` and `touch_fire_reaches_player_one_as_a_full_right_trigger`
test.

Layouts follow player one's state (below). On foot:

```
 [LIGHT]                 [Back] [Start]

                                              [SWITCH]
                                    [ZOOM]               [RELOAD]
                                              ( FIRE )
   (move stick appears                                    [MELEE]
    where the thumb lands)       [GRENADE]
                         [SWAP GREN]          [CROUCH]   [JUMP]
```

* **Left half: move.** A thumb landing anywhere on the left side, away from
  a button, puts the stick there; its centre follows a thumb that runs past
  the rim, so turning back answers at once. 56 points is full deflection
  (80 while driving), with a 12% radial deadzone.
* **Right side: look.** A drag anywhere on the right side turns the camera
  by an angle, as mouse look does on the Mac, with no stick in between:
  `crates/platform/input/src/touch_look.rs` turns points into yaw and
  pitch, and the boot's touch hook (`crates/extensions/game-core/src/touch_glue.rs`) adds
  them to player one's facing in the player-control record once a tick.
  Halo's own stick path (its deadzone, response curve, maximum turn rate)
  is not involved, so slow drags are exact and fast flicks turn far.
  - 0.2 degrees per point at Touch Look Speed 5 (a slow drag across the
    right half of a phone, about 400 points, turns about 80 degrees). The
    speed setting multiplies it (1 to 10, each step 20%).
  - Acceleration: no extra gain below 150 points a second; above it the
    gain rises smoothly to 3x at 1500 points a second (Look Acceleration 5;
    0 turns it off, 10 doubles the extra). No deadzone.
  - Zoomed, the turn is divided by the magnification, so a drag moves the
    scope as far on screen as an unzoomed view.
  - Aim slowdown: while the crosshair is on an aim-assist target (the red
    reticle: the player-control record's target is set with a positive
    cone or pull strength) the turn is 0.55x. Fire turns red too.
  - Every button on the right side looks as well: a finger on Fire looks
    at once, one on any other button once it has moved 8 points (so a tap
    stays a tap), and keeps holding its button.
  - Gyro Aim adds the device's rotation (1:1 at 5) to the same turn.
  - Without the hook (a host with no boot features) touch look falls back
    to round 1's stick path.
  - Determinism: the turn reaches the facing before the next action is
    built, so films, Theater and the netcode carry it in the action's yaw
    and pitch. It is taken from a host accumulator by a tick hook, not from
    a pad read, so pad logs (`H2_INPUT_RECORD`) and a client's machine tape
    do not hold it and their replays do not turn. Mouse look rides with
    the pad read instead (docs/platform/input/input.md, "Mouse look").
* **Buttons**, by Halo 2's Default layout: Fire (right trigger), Grenade
  (left trigger), Jump (A), Melee (B), Reload (X), Switch (Y), Crouch
  (left-stick click), Zoom (right-stick click), Swap Gren (Black), Light
  (White), Back and Start. A finger holds the button it landed on until it
  lifts. Another layout (Southpaw, Boxer, ...) moves the actions, not the
  labels. There is no d-pad: Halo 2 does not use one in play and its menus
  move with the stick (the C API has the bits if one is wanted).
* **Crouch** is a toggle by default (it stays lit while crouched); the
  Touch Crouch setting makes it hold-to-crouch.

### Layouts

Each tick the boot reads player one's unit, seat and held weapon from guest
memory (`touch_glue::context`; offsets and evidence in that file) and
publishes an `input::touch_layout::Context`. `touch_layout::plan` picks
the layout (unit-tested); the app reads it with `h2host_touch_layout` each
frame and animates a change (0.25 s). The log says `touch: layout on foot
-> driver` once per change.

| State | Layout |
|---|---|
| menus, no unit, dead | the full on-foot set, nothing dimmed |
| on foot | the full set; Zoom dimmed with no scope; a scoped weapon (zoom levels at `weap+0x1fe`) moves a large Zoom next to Fire |
| dual-wielding (unit `+0x213`) | a second Fire ("FIRE L", the left trigger) on the left side; Grenade and Zoom gone (Halo 2 throws no grenades and has no zoom then), Swap Gren dimmed |
| driving (seat flag bit 2) | Fire, Boost (left trigger), Exit (hold X), Zoom, Back, Start; no Jump, Crouch, Melee, Grenade or Switch; the move stick is 80 points |
| passenger or gunner | turret: Fire, Exit (hold X; a tap still reloads), Zoom, Back, Start |

```
 driving                                    turret (passenger, gunner)
 [LIGHT]        [Back] [Start]              [Back] [Start]
                                [EXIT]                          [EXIT]
                         [ZOOM]
                                 ( FIRE )         [ZOOM] ( FIRE )
  (wider move stick)
                                   [BOOST]
```

### Touch Auto Fire

Off by default. On, the touch controls pull the trigger while the reticle
is on a target (the same test as aim slowdown), on foot or in a passenger
seat, never while driving: an automatic weapon (trigger behaviour 0) is
held, a semi-automatic one (1, 4, 5) is pulled for one game read and
released until its next shot is due (one over the barrel's time between
shots, `+0x20`), a charging one (the plasma pistol) is tapped so it never
charges, and the sword (no triggers) never lunges by itself. The decision
is `touch_layout::fire_mode` and `AutoFire` (unit-tested). In
multiplayer it is as allowed as the player's own thumb: it only presses the
trigger.

The view only tracks fingers. Each change, and once a frame, it sends an
`H2TouchFrame` (held buttons, the move thumb's offset, the look drag since
the last call, the gyro's rate) through `h2host_touch_update`. Rust
(`crates/platform/input/src/touch.rs`, unit-tested) turns it into a pad (the stick
deadzone, the crouch toggle, auto-fire) and a queued turn
(`touch_look`).

The keyboard pad merges it into player one
(`KeyboardMouse::touch_update`), so it shares port 0 with every other
device, and the game shows pad prompts while touch is in use. The app logs
each change of the touch pad (`h2host: touch RT look(+0.25,+0.00)`), at
once for buttons and at most four times a second for sticks.

Settings, on the Controls screen (they replace the Steam Controller's rows
on iOS): **Touch Look Speed** 1 to 10 (5), **Touch Crouch** Toggle or Hold,
**Gyro Aim** 0 (off, the default) to 10: turning the device aims as well
(CoreMotion, only running while it is on), **Look Acceleration** 0 to 10
(5; `H2_TOUCH_LOOK_ACCEL`), **Touch Auto Fire** Off or On (Off;
`H2_TOUCH_AUTO_FIRE`) and **Aim Assist**, which
is Auto by default, which is Strong while the touch controls show
([docs/extensions/game/aim-assist.md](../../extensions/game/aim-assist.md)).

The overlay goes away when a controller connects and comes back when the last
one disconnects. A controller counts if it has an extended gamepad profile; a
Siri Remote paired to an iPad doesn't. It also hides while the system
keyboard is up. Hiding releases held inputs and stops the gyro.

The view checks `h2host_pad_counts` and `h2host_overlay_wanted`
(`crates/apps/h2host/src/overlay.rs`, unit-tested) on connection changes
and when the app returns to the foreground.

## Typing

With a controller connected, use the game's keyboard to enter a name.
Tap the screen to type with the system keyboard instead. Connecting a pad
returns control to the game's keyboard without losing the text.

Without a pad, the app makes an invisible `UIKeyInput` view first responder
and the system keyboard comes up. Typed text, Delete and Return (Done) go into the
game's field through the same path as typing on the Mac
(docs/platform/input/host-keyboard.md): the game's own insert, Backspace and Done code runs,
with its own limits and checks. Only committed text arrives, never marked
(composing) text. A hardware keyboard on an iPad types into the field the same
way, and Escape cancels it.

Hiding the system keyboard does not cancel the field: the controls come back,
B or Back backs out as the game's keyboard does, and tapping the screen brings
the system keyboard back. When the game closes the field, the keyboard goes
away by itself. The edge detection and the text-to-edit mapping are
`crates/apps/h2host/src/text.rs` (unit-tested).

## Building

From the repository root, prepare the Mac for either iPhone or iPad.
Setup needs no disc, signing team or paired device.

```sh
just ios-setup
```

Setup installs Git LFS through Homebrew if needed. Setup and Build restore
missing app icons and embedded game assets from Git LFS before compilation.
With those files present, the asset check works offline.

The Apple recipes use Xcode 16 or newer. `ship/platform/apple/setup.sh`
checks the selected Xcode, then Xcode apps in `/Applications` and
`~/Applications`. It prefers a copy with the device SDK. Set
`DEVELOPER_DIR` to an Xcode app or its `Contents/Developer` directory to
[select a specific copy](https://developer.apple.com/documentation/xcode/configuring-command-line-tools-settings)
for the command. The Mac's global developer selection stays unchanged.

If full Xcode is missing, Setup opens its
[App Store page](https://apps.apple.com/app/id497799835). Install Xcode
and open it to review the license and any administrator prompts, then
repeat Setup. For a missing SDK, Setup requests iOS through
`xcodebuild -downloadPlatform iOS`, which may include a simulator runtime.
If the device SDK remains unavailable, install iOS Platform Support in
[Xcode Settings → Components](https://developer.apple.com/documentation/xcode/downloading-and-installing-additional-xcode-components).

When Xcode reports pending setup tasks, Setup checks the license separately.
With an accepted license it continues checking the selected platform.
It never accepts terms or runs administrator actions on your behalf.

Setup checks Rust against `rust-toolchain.toml`. It uses rustup to add
`rust-src` for a rustup-managed compiler. On a Mac without Rust it can
install Rust via rustup or Homebrew. The build uses `-Zbuild-std` and
`RUSTC_BOOTSTRAP=1` to compile the device standard library from source.

With the disc image available, build the app.

```sh
just ios
```

This builds the runtime, framework, boot cache and full disc, including
the optional map pack. Xcode creates an unsigned Release app.
`just ios maps=external` omits the disc and map pack. Both builds
use the ISO on the Mac to generate the matching game framework.
Use `module=skip` to reuse a matching framework and analysis.

`H2iOS.xcodeproj` is generated from `project.yml` with `xcodegen generate` (in
`ship/platform/ios`); both are committed. Regenerate it after adding or removing
files under `H2iOS` (xcodegen needs `build/disc` and `build/bootcache` to
exist, even empty).

## Signing and installing

Put your team in `ship/platform/apple/Local.xcconfig` (not committed):

```
DEVELOPMENT_TEAM = ABCDE12345
```

The bundle id is `red.forbes.h2recomp.ios`; override
`PRODUCT_BUNDLE_IDENTIFIER` in `ship/platform/ios/Local.xcconfig` if that one is taken for your team.

Connect the iPhone or iPad by cable once (or pair it in Xcode's Devices and
Simulators window), trust the Mac, and turn on Developer Mode on the device
(Settings > Privacy & Security > Developer Mode). `xcrun devicectl list
devices` should then show it as available.

`just device play iphone` builds, signs and sends only what changed, and
follows the game ([device-play.md](../device-play/device-play.md)). For the
self-contained app, from the root,
run `just iphone-install` or `just ipad-install`. For a smaller install,
use `just ios-install maps=external`, then **Choose ISO in Files**.

The app stages a local copy and checks it before replacing
`Documents/Games/halo2.iso`. To include the map pack, use `just ios-data`
from the Mac. A game in progress needs a relaunch to switch discs.

`just ios-debug` launches with the device console.
`just ios-reload screen=content/ui/screens/skulls.mp.yaml` sends an edit
to a running game. Reopen that menu to preview it. See
[device actions](../cli/building.md#device-actions) for Studio and CLI details.
The first launch may require trusting the profile in Settings → General →
VPN & Device Management.

## CI

[The iOS workflow](../../../.github/workflows/ios.yml) runs on `macos-latest`
on demand and through [CI](../cli/building.md#ci) for pull requests
and scheduled checks. It builds
`libh2host.a` for `aarch64-apple-ios` as `ship/platform/apple/build.sh` does
(`-Zbuild-std` on the pinned compiler). A second runner type-checks the Swift host
(`ship/platform/ios/H2iOS` and `ship/platform/apple/*.swift`) against the
iOS SDK and `h2host.h`. It does not build the app: `h2game.framework`,
`disc/` and `bootcache/` come from the disc, which CI never has, and
nothing is signed.

## Known gaps

- The touch layout is not adjustable yet (positions, sizes, opacity).
- Speed is unmeasured. Older devices (A12 and earlier) will be slow.
- The app may need the increased memory limit entitlement on devices with
  little RAM; it does not ask for it yet.
- Xbox Live is on by default, against `https://live.forbes.red`;
  `live.toml` in the data root (`enabled = false`, or `server = "URL"`)
  or `H2_LIVE_SERVER` in the scheme changes that ([live.md](../../live/live.md)
  "Playing on Live"). Signing in needs an account in the data root's
  `live/accounts.json` until the in-game account setup has a screen; with
  one, saves are synced ([live-cloud-saves.md](../../live/cloud-saves/live-cloud-saves.md)).
- No controller speaker, no `--level`.
- Gyro aiming's axes assume the device held sideways like a camera;
  it is untested on hardware.
