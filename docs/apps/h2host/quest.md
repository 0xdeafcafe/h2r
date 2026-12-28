# Meta Quest 3 (native, Android)

Status: Experimental. The local game uses a room-anchored screen. Hardware
boot, gameplay and performance still need a Quest test.
Code: `crates/apps/quest-host`, `crates/apps/h2host`, `crates/apps/app/src/embedded.rs`,
`ship/platform/quest/app/src/main/cpp/{main,xr,quest_game}.c`, `ship/platform/devtools/quest/`.
Tests: `quest-host`, `h2host`, `app`, `recomp`, `emit`,
`crates/apps/cli/tests/emit_options.rs`, `ship/platform/quest/test/`, `cd ship/platform/devtools && go test ./...`.

| Install | Package | Picture and controls |
| --- | --- | --- |
| H2 Standalone | `com.h2recomp.quest.game` | Local game, 1920×1080 screen, Touch as player one |
| [h2 quest player](../../extensions/game/vr-head-look.md) | `com.h2recomp.quest` | Mac game, streamed stereo, tracked head and hands |

The two apps install side by side. Each player builds from their own
checkout and disc. Keep the APK, module and disc files private.

## The build chain

On macOS the recipes reuse installed tools and install missing ones
through Homebrew and Android's SDK manager. Setup restores missing
icons and game assets from Git LFS.

`make quest-install` installs
`just` too. Run `just quest-setup` to prepare the toolchain before connecting
a headset. Review any Android SDK license in Terminal.

The build needs Android platform 34, Build Tools 34.0.0, NDK 27.0.12077973,
CMake 3.22.1 and platform-tools. The setup script keeps the existing
Android debug keystore or creates one. Standalone uses Rust's Android
standard library or builds it from rust-src.

The Android runtime builds in
`target/quest-cross`. The Mac packer keeps its own build files in
`target/release` so changing the Android toolchain leaves them intact.

Both apps use a native C/OpenXR activity. Standalone also links the Rust
game host and generated module. The JDK runs SDK tools and the APK signer
on the build Mac. Neither app ships Java bytecode.

From the repository root, build the APK and separate pack with `just quest`.
To build, install and launch in one step, connect an authorised Quest
over USB and close H2 Standalone.

```sh
just quest-install
```

To send only what changed and follow the game from this computer, use
`just device play quest` or the Devices page
([device-play.md](../device-play/device-play.md)). Off a Mac the recipes
that build, install and run the game are that.

`just quest-run` launches the installed game. `just quest-debug` follows
its logs. If it has already closed, the same command shows up to 80
matching launch and crash lines retained by Android. Studio exposes the same actions under **Home → Device builds**.

To check the package without a headset, run
`ship/platform/quest/quest-tools.sh verify-native` (Go, `ship/platform/devtools`). To resume an
interrupted data transfer, close the game and run `just quest-data`.

The installer creates the disc and staged boot cache directories with
`adb shell` before copying files. This avoids the Quest sync service's
`remote secure_mkdirs failed` error on nested paths. After a successful
APK install, `just quest-data` followed by `just quest-run` needs no rebuild.

After the copies, and before the stamp is published, `push-game.sh` runs
`chmod -R a+rX` over the disc and the staged boot cache and `chmod a+r`
on the stamp. The app is neither the owner of those files nor in their
`ext_data_rw` group, and reads them from the real filesystem, where every
directory the USB shell makes under `Android/data/<package>` is
`drwxrws---`. Without this the app cannot enter the pushed directories
and the card says `Permission denied (os error 13)`.

The installer compares SHA-256 hashes for each disc and boot cache file
on the Mac and headset. It recopies mismatches once and checks again.
A failed check leaves the game locked until a successful transfer.
Each successful transfer clears the launch report shown in Studio.

Keep the headset awake after **Install**. The installer checks that the
app is running and the Rust host recorded its first game frame. If the
frame is pending, it waits up to 45 seconds for a process-specific log
event, then reads the report again. The log alone cannot confirm a launch.

For an unconfirmed launch, open H2 Standalone and run `make quest-check`.
It checks the app, install stamp, executable and menu on the selected Quest,
then reports the last launch time or failure, even after the app closes.
Use `device=SERIAL` to select one of several headsets.

Open **H2 Standalone**. The app reads the installation from the headset.
It needs no stream, reverse route or paired computer.

In Studio, **Look on USB** checks both packages and basic file
presence over USB
([VR](../studio/vr-editor.md#quest-apps-on-usb)). Only the host verifies the stamp
and boots the guest.

The default build packs all maps. Append `--maps demo` after the ISO for
a smaller development pack containing the menu, The Heretic, Zanzibar
and shared resources. Other levels need the full pack.

On full builds the optional `halo1=`, `halo3=` and `mappack=` inputs
select additional discs, and `custom=` with `customdata=` selects custom
maps ([building.md](../cli/building.md#arguments)). The
[Devices page](../studio/agent-api/agent-api-workspace.md#device-builds) offers the same choices.
Halo 3 supplies multiplayer levels.

`ship/platform/pack-content.sh` stages the selected games and custom
maps in a fresh `bootcache/h2data`. The `device-imports` marker names a
transfer ID, then `halo1`, `halo3` and `maps` (custom maps), in that
order. At launch the host (`crates/apps/h2host/src/maps/imports.rs`)
validates the level records and each custom map's manifest and file
hashes, copies the permitted assets and the files each manifest names to
`<data>/maps/<name>`, and rebuilds the level index. The game lists the
maps at boot as it does on a Mac. Existing saves and player variants stay
in place. Omitting a game or map leaves prior installed data intact.

Close the game before replacing its data. Use the same signing key for
updates to keep the app's saved data: the key is this Mac's
`~/.android/debug.keystore`, and `adb install` refuses an update signed
with another one. To build the update on another Mac, **Export key** on
the first Mac's Devices page in Studio and **Import key** on the other
([Android signing](../studio/design/devices.md#signing)).

### Install from another Mac

`just quest-viewer-kit` prepares a small signed viewer for streaming VR,
with no disc files. Copy the entire folder and open `install.command`.

`just quest-kit` builds and verifies a private folder under
`ship/platform/quest/app/build/Quest-Standalone.*`. Copy the complete
folder to a Mac you trust. It includes game data from your own disc.
Keep the folder out of version control and public downloads.

Open `install.command` with the Quest attached. The installer uses ADB,
installing it through Homebrew when missing, and the kit's prebuilt `h2quest-tools`
binary (Go, `ship/platform/devtools`). It needs
no JDK, Rust, Android build tools or checkout. The build Mac checks the
APK signature, native libraries and disc identity before writing the receipt.

The receiving Mac verifies the APK against the receipt and checks the
module stamp against the disc before installing. The receipt detects
corruption in transit. Only use a kit you built or trust.

Open `check.command` in the standalone folder to read the same status as
`make quest-check` over USB. This leaves the app and game data untouched.

### The emit target

The Mac packer (`crates/apps/device-pack/src/main.rs`, `--platform quest`)
uses `recomp::build` with the Android target. `emit::compile::Arch::Arm64Android`
selects NDK clang and the API 32 sysroot. The module is an arm64 ELF shared
library with a 16 KiB maximum page size. Its default optimisation level is
2 on both the builder and the device. See [switches](../../runtime/switches.md)
for `H2_ANDROID_NDK`, `H2_EMIT_TARGET` and the shared object cache.

### The Rust runtime

`native.sh` builds the host packer first, then cross-compiles the Rust
runtime. The linker receives the NDK compiler-rt archive for arm64
atomic operations. The APK verifier rejects unresolved `__aarch64_`
helper imports before installation.

CMake links the activity against the runtime. Android extracts native
libraries into the installed app's library directory.

| APK path | Purpose |
| --- | --- |
| `lib/arm64-v8a/libh2quest.so` | NativeActivity, OpenXR session, input and status cards |
| `lib/arm64-v8a/libopenxr_loader.so` | Khronos loader |
| `lib/arm64-v8a/libquest_host.so` | Rust game host, renderer, simulation, audio and input |
| `lib/arm64-v8a/libh2game.so` | Generated clang-tier game code |
| `assets/libh2game.so.stamp` | Identity of the packed module |

`Layout::for_android` takes the app's external files directory and
`ApplicationInfo.nativeLibraryDir`. The Android boot paths are registered
once without changing the JVM process environment. The APK stamp must
match the transferred stamp. The host also computes the expected stamp
from the XBE and build inputs before starting the game.

### wgpu and the OpenXR surface

The local screen uses a Vulkan window surface. The OpenXR session has
a GLES binding for its status cards.

The two APIs communicate through
the Android buffer queue supplied by
[XR_KHR_android_surface_swapchain](https://registry.khronos.org/OpenXR/specs/1.1/html/xrspec.html#XR_KHR_android_surface_swapchain).
The game creates a wgpu Vulkan surface from the returned Android window.

OpenXR consumes its images as a quad layer. The app never acquires or
enumerates images of this special swapchain. The headset must offer
the extension.

## The frame

```text
Touch -> quest_screen_step -> quest_frame -> Headset -> guest input
                                             |
                                 local simulation and draw
                                             |
OpenXR quad <- Android Surface <- Embedded::redraw
```

The first layer is a loading card. The game replaces it after a successful
present. The shell skips unchanged guest frames and retries a missed
acquire.

OpenXR can reproject the same screen between game frames. Only
a focused, resumed app submits fresh game images. Losing focus pauses the
guest and clears controller state. The render thread releases the game
and its window before destroying the swapchain.

## What is shared with the streamed path

Both apps use `main.c`, `xr.c`, Touch action bindings, `pose.c` button
packing, the card drawing helpers and the game's
`input_hands::headset` pad mapping. The local app has no eye-wire client,
video decoder, host knock or network audio buffer. Its game audio goes to
the local output device.

## Input, audio and data

The Rust module `crates/apps/quest-host/src/screen.rs` owns placement,
resize and card controls. `test/game_screen_test.c` links that policy to
the C Touch sampler and compares placement with the viewer.

The standalone game, menus and cutscenes share one room anchor. The screen
is 3.36 m wide at 2.4 m by default. A recenter requested during tracking
loss takes effect when tracking returns.

| Task | Touch control |
| --- | --- |
| Navigate, select, go back | Left stick, A, B |
| Start or Back | Tap Menu, or hold the left grip and tap Menu |
| Recenter | Hold Menu for 0.7 seconds |
| Resize | Keep holding Menu and flick the right stick up or down. Return it to centre between steps. Five widths span 2.56 to 4.16 m |
| Retry or quit on a startup error | A or X to retry, B or Y to quit |

The game sends motor strengths back through the same two OpenXR haptic
actions as the viewer. The full pack includes the intro, attract clip
and credits. The Rust Bink player reads these from the disc through the
virtual filesystem.

| Under `/sdcard/Android/data/com.h2recomp.quest.game/files` | Owner |
| --- | --- |
| `disc/`, `bootcache/` | The packer and `push-game.sh`, opened to the app by the transfer |
| `libh2game.so.stamp` | Published after both copies succeed |
| `quest-launch.txt` | Last guest startup attempt, first non-loading present or error and elapsed milliseconds, read by Studio |
| `h2data/`, `h2boot-cache/` | Local saves, settings and writable caches, preserved by the transfer |

If the first copy is missing, finish the transfer and press A to retry.
B closes an error card and exits. A mismatched installation needs the
matching APK and pack.

A card that says the game files are not readable by this app means a
directory of the pushed trees is closed to the app, as a copy made by hand
leaves it: close the game and run `just quest-data`. The `h2quest` Android
log records adapter details, the first local present and failures.

## Risks

A Quest shares memory between game and GPU. When BC texture compression
is unavailable, decoded textures cost more memory. The adapter log lists
compression support, limits and the surface format. Neither the size of
the APK nor a successful cross-build establishes level memory usage.

## Stages

The standalone path covers the game host and one local screen. Immersive
stereo requires separate eye images, pose-matched submission and a HUD
layer. Use the streaming app for that mode.

## Not verified

- Cold launch, restart, first menu, sound and Touch feedback on hardware.
- Level loading, save and resume, sustained frame rate, heat and peak memory.
- Movie playback, audio sync and the transition to the first interactive frame on hardware.

## Related

- [VR head look and streaming](../../extensions/game/vr-head-look.md)
- [Embedded shells](../app/app.md)
- [Build cache](../../recompiler/emit/build-cache.md)
