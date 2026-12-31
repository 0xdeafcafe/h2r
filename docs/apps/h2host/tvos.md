# Apple TV (tvOS)

Status: Partly built. A spike: the app boots to the menu on an Apple TV 4K. Levels and their frame rate are not measured there ("Known gaps").
Code: `ship/platform/tvos/`, `crates/apps/h2host`, `crates/platform/input/src/backend/game_controller/remote.rs`. Tests: in `remote.rs`.
Switch: `H2_EMIT_TARGET=tvos` and the build variables, see [switches.md](../../runtime/switches.md).

The game runs on an Apple TV as an app built from `ship/platform/tvos/`. It needs a
real arm64 Apple TV on tvOS 17 or later. Level performance is experimental.

## How it is put together

| Piece | What it is | Built by |
| --- | --- | --- |
| `crates/apps/h2host` | the runtime as a static library (`libh2host.a`), shared with the iOS app ([ios.md](ios.md)): `boot::run_hosted` as `h2 play` runs it, inside `app::embedded::Embedded`, the shell for a host that owns the window | `cargo build -Zbuild-std --target aarch64-apple-tvos` |
| `h2game.framework` | the generated module (`libh2game.dylib` built for `arm64-apple-tvos17.0`), embedded and signed by Xcode, loaded with `dlopen` as on the Mac | `recomp::build` with `H2_EMIT_TARGET=tvos` (`crates/apps/device-pack/src/main.rs --platform tvos`) |
| `disc/` | the disc files the app needs, as a directory (`vfs::DirDiscBackend` serves it as D:) | `device-pack` (`h2host::layout::DISC_FILES`) |
| `bootcache/` | the XBE's analysis, copied to Caches on first launch so the fallback interpreter need not redo it | `device-pack` |
| `ship/platform/tvos/H2TV` | a UIKit host: a `GCEventViewController` whose view is a `CAMetalLayer`; a 30 Hz `CADisplayLink` calls `h2host_redraw` | Xcode |
| `H2TV/Assets.xcassets` | the app icon and Top Shelf images: `App Icon & Top Shelf Image.brandassets`, with the layered App Icon (400x240 @1x/@2x) and App Store (1280x768) stacks, Front, Middle and Back, and Top Shelf Image and Top Shelf Image Wide at @1x/@2x ([content/app-icon](../../../content/app-icon/README.md)) | Xcode (actool), named by `ASSETCATALOG_COMPILER_APPICON_NAME` in `project.yml` |

winit has no tvOS backend, so the Swift host owns the window and hands the
layer to Rust (`ship/platform/apple/h2host.h`, shared with iOS); wgpu renders into it through Metal. On tvOS
`app::run` and the winit shell are compiled out; the frame handoff, compositor,
pacing and guest thread are the same as `h2 play`'s.

Writes go to the app's Caches directory: `h2data/` (the hard disk, settings
and **saves**) and `h2boot-cache/`. tvOS may purge Caches when it is short of
space, so saves can disappear. The pipeline cache goes to
`Library/Caches/h2recomp` as on the Mac.

## Building

Prepare the Mac for Apple TV from the repository root. Setup needs no
disc, signing team or paired device.

```sh
just tvos-setup
```

Setup installs Git LFS through Homebrew if needed. Setup and Build restore
missing app icons and embedded game assets from Git LFS before compilation.
With those files present, the asset check works offline.

As in [iOS setup](ios.md#building), `ship/platform/apple/setup.sh`
selects Xcode 16 or newer for this command and checks Rust and `rust-src`.
If Xcode is missing, Setup opens the App Store. Install Xcode, open it to
review the license and administrator prompts, and repeat Setup.

For a missing SDK, Setup requests tvOS through
`xcodebuild -downloadPlatform tvOS`. This can include a simulator runtime.
If the device SDK remains unavailable, install tvOS Platform Support in
[Xcode Settings → Components](https://developer.apple.com/documentation/xcode/downloading-and-installing-additional-xcode-components).

With the disc available, build the app. The Rust target
`aarch64-apple-tvos` is tier 3, so `ship/platform/apple/build.sh` builds
`std` from source with `-Zbuild-std` and `RUSTC_BOOTSTRAP=1`.

```sh
just tvos
```

Xcode builds an unsigned Release app from `ship/platform/tvos/build/`.

- `libh2host.a` (about 70 MB);
- `h2game.framework`, about 345 MB (the lift, emit and clang of the whole
  XBE for tvOS, like `h2 build`: about 560 MB of C and 600 MB of objects, 15
  minutes of clang on a busy 10-core Mac; the C and objects stay in
  `$TMPDIR/h2tvos-gen`, which you can delete afterwards);
- `disc/` (full disc by default) and `bootcache/` (analysis and optional
  Map Pack offers). `just tvos maps=external` leaves the disc and offers
  out of the app.

`just tvos module=skip` keeps an existing framework. Rebuild it whenever the
generator, the runtime ABI or `Cargo.lock` changes (the boot cache's analysis
is keyed by `Cargo.lock` too): the app compares the module's stamp
(`h2game.stamp`, which for tvOS names the `arm64-apple-tvos17.0` target) and
refuses a stale one at start-up, with a message on screen. Leave `H2_FASTMEM`,
`H2_X87_NATIVE`, `H2_PASSES` and the other generator switches unset; the app
computes the stamp with their defaults, and `pack` refuses to run with any set.

`H2TV.xcodeproj` is generated from `project.yml` by `xcodegen generate` (in
`ship/platform/tvos`); both are committed, so only Xcode is needed to build.
Regenerate it after adding or removing files under `H2TV` (xcodegen needs
`build/disc` and `build/bootcache` to exist, even empty).

## Signing and installing

Set `DEVELOPMENT_TEAM = ABCDE12345` with your team ID in the untracked
`ship/platform/apple/Local.xcconfig`. To override the bundle ID, set
`PRODUCT_BUNDLE_IDENTIFIER` in `ship/platform/tvos/Local.xcconfig`.

Your team id is in Xcode (Settings, Accounts, the team) or in
`security find-identity -v -p codesigning` (the parentheses after your name).

### Pairing the Apple TV with Xcode (once)

1. Put the Mac and the Apple TV on the same network.
2. On the Apple TV: Settings > Remotes and Devices > Remote App and Devices.
   Leave that screen open.
3. In Xcode's Device Hub: press **+**, then **Pair Nearby Device…** and Apple TV.
   Select yours, click Next, then type the code the TV shows. (Xcode 26 and
   older: Window > Devices and Simulators, under Discovered.)
4. Check from a terminal: `xcrun devicectl list devices` lists it as
   `available (paired)`. Use the name it shows below (here, `Living Room`).

### Install from Xcode

Open `ship/platform/tvos/H2TV.xcodeproj`, pick the Apple TV as the run
destination, and Run. The first time, Xcode registers the device and makes the
provisioning profile.

### Install from the command line

`just device play apple-tv` builds, signs and sends only what changed, and
follows the game ([device-play.md](../device-play/device-play.md)). The
recipes below make the self-contained app.

`just tvos-install` builds, signs, installs and launches. Add
`device="Living Room"` to pick one of several paired devices.
For a smaller install use `just tvos-install maps=external`, then
`just tvos-data` to stage the matching ISO and optional map pack.
Return to the waiting app or relaunch a running game.
tvOS may purge the external disc in Caches.

`just tvos-debug` launches with the console. Use `just tvos-reload
screen=content/ui/screens/skulls.mp.yaml` for a running game, then reopen
that screen. See [device actions](../cli/building.md#device-actions).

## Controls

Pair an Xbox, PlayStation or MFi extended gamepad before or during play.
Menu is Start and Options is Back. On a pad without Options, tap Menu
for Start or hold it for half a second for Back. The app requests direct
delivery of these buttons to avoid delays from system shortcuts.

The Apple TV remote works in the menus.

| Remote | Xbox pad |
| --- | --- |
| click the middle of the clickpad | A |
| click the top, bottom, left or right edge | d-pad that way, held while clicked |
| swipe | one d-pad step per half a clickpad of travel (`input::backend::game_controller::remote`) |
| Back (Menu on older remotes) | B |
| Play/Pause | Start |

The remote has no sticks or triggers, so it cannot play a level. It is merged
into the first controller, so both work at once; on its own it is player one.
The app's view controller is a `GCEventViewController` with controller
interaction off, so Back reaches the game instead of leaving the app; the TV
button still goes home. With `H2_ICONS=auto` (the default here) the prompts
show the remote's buttons after it was last used, and the pad's after the pad
was (`--icons remote` / `H2_ICONS=remote` fixes it; docs/platform/input/button-icons.md).

## Typing

With a controller connected, use the game's keyboard to enter a name.
Connecting a pad while typing hands control back to the game without
losing the text.

Without a pad, the app makes an invisible `UIKeyInput` view
(`ship/platform/apple/GameKeyInput.swift`) first responder, which brings up the
system keyboard, and turns controller interaction on so the remote drives
it. What is typed goes into the game's field through the same path as the
Mac's typing (docs/platform/input/host-keyboard.md); Done submits, Back on the game's own
keyboard still cancels.

## Memory

tvOS ends an app that takes more than about 2 GB, with signal 9 and no crash
report. `h2host` starts the same watcher the desktop has
(`crates/runtime/mem-watch`). On a TV and a phone it looks five times a second
and writes a line for each 64 MB: `memory: 1412 MB used, 636 MB left`. The
second number is the system's own (`os_proc_available_memory`). Every two
seconds it hands back what a map load freed. The Devices page shows the same
numbers.

| Kept small there | How |
|---|---|
| The picture | drawn at 1440 lines at most (`GameViewController.viewDidLayoutSubviews`); the TV scales it |
| Freed memory | goes back to the system at once (`mem_watch::TaggedAllocator`, the desktop's) |
| Drawing programs | each built as it is first drawn, not a thousand ahead (`pipelines::WARMS`) |
| Maps with our changes in them | 8 MB in place of 64 (`MAP_CACHE_BYTES`) |
| Levels made ready ahead | 32 MB in place of 256 (`READY_BYTES`, [asset-store.md](../../games/h1/asset-store.md#resolved-ahead)) |

The app's own record of a run that ended is in its data folder, `logs/mem`:
which part had how much, every ten seconds.

## Known gaps

- Run on an Apple TV 4K (3rd generation, A15): it boots to the menu with the
  remote, its icons and sound working. Levels and their frame rate have not
  been measured yet.
- The system keyboard for the game's text fields is unverified on tvOS
  (`UIKeyInput` may not bring up the tvOS keyboard).
- Speed: expect 3 to 4 fps in a level. Nothing is tuned for the A15 yet.
- No BC textures on the Apple TV's GPU: DXT textures are repacked as ASTC
  ([graphics.md](../../platform/gfx/graphics.md#textures-a-device-does-not-take)).
- Saves and settings live in Caches and can be purged by tvOS.
- Audio uses the default output through cpal; if it fails to open, the game
  runs silent (the log says so).
- Xbox Live is on by default, against `https://live.forbes.red`;
  `live.toml` in the data root (`enabled = false`, or `server = "URL"`)
  or `H2_LIVE_SERVER` in the scheme changes that ([live.md](../../live/live.md)
  "Playing on Live"). Signing in needs an account in the data root's
  `live/accounts.json` until the in-game account setup has a screen; with
  one, saves are synced ([live-cloud-saves.md](../../live/cloud-saves/live-cloud-saves.md)).
  The data root is in Caches here, so tvOS may purge the account key too.
- No controller speaker, no `--level`.
- The app must be rebuilt (with `build.sh`) for every generator change; the
  module is about 345 MB and the bundle 1.2 GB, so installs are slow.
