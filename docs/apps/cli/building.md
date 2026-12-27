# Building every target with `just`

Status: Built. A guide to the root `justfile`.
Code: `Makefile`, `justfile`, `scripts/device.sh`, `scripts/doctor.sh`, `crates/apps/cli/src/update_cmd.rs` (`h2 update`). Tests: `scripts/tests/just_test.sh`.
Switch: `H2_ISO`, `H2_DISC`, `H2_MAPPACK`, `H2_OPT` and the toolchain variables, see [switches.md](../../runtime/switches.md).

The root `justfile` is one front door for building each target from your own
disc. It is a thin layer: each recipe resolves the disc image and the
arguments, then calls the command the platform's own doc describes
(`cargo h2`, `ship/platform/*/build.sh`, `xcodebuild`, `devicectl`). Those docs
stay the reference for what each piece is: [app.md](../app/app.md) for the Mac,
[tvos.md](../h2host/tvos.md), [ios.md](../h2host/ios.md), [windows.md](../app/windows.md) and
[xbox.md](../uwp-host/xbox.md).

```sh
brew install just
just              # the recipes, grouped, one line each
just doctor       # what is installed and what is missing, with the install command
```

From a Mac with Homebrew, `make` can install `just` on first use.
The device recipes and `doctor` accept the same names and arguments
through either command. For example, `make tvos-install device="Living Room"`
runs the matching `just` recipe.

## Inputs

| Input | From, in order | Default |
| --- | --- | --- |
| the Halo 2 disc | `iso=PATH` on the recipe, `just iso=PATH <recipe>`, `H2_ISO`, `H2_DISC` | `disc/halo2.iso` |
| the Multiplayer Map Pack disc | `mappack=PATH`, `just mappack=PATH <recipe>`, `H2_MAPPACK` | `disc/mappack.iso`, when it is there |

`H2_MAPPACK=0` (or `false`, `no`, `off`) means no map pack, as it does for
`h2 play`. A path that does not exist stops the recipe with the variable it
came from. `just inputs` prints what the recipes would use.

Recipes take `key=value` arguments after their name, in any order:
`just tvos maps=all module=skip`. An unknown key or a bare word stops the
recipe and lists the keys it takes.

## Recipes

| Recipe | What it runs | Needs (`just doctor` checks) |
| --- | --- | --- |
| `doctor` | `scripts/doctor.sh`: each target's prerequisites, ok or MISSING with the install command; free disk | nothing |
| `inputs` | prints the disc and map pack the recipes would use | |
| `mac [iso=]` | `cargo h2 build`: the game module for this Mac, in `$TMPDIR/h2boot` | Rust (the pinned version), clang |
| `mac-play [iso= mappack= out= profile= perf= timings=]` | Builds and runs `h2 play` in the checkout's Cargo target. Imports a map pack kept elsewhere first. | as `mac` |
| `mac-install [iso=]` | `ship/platform/macos/install.sh` packages the installed `h2` executable and the disc path in `~/Applications/Halo 2.app` and registers Live session links with macOS | macOS, the desktop CLI on PATH, the player's disc |
| `install-studio [dir= app_dir=]` | `cargo h2-all --release`, then `h2`, `h2studio` and `level-view` into `dir` (default `~/.cargo/bin`) and, on macOS, `h2 update --app-only` for [`ick.app`](#ick-in-the-dock) in `app_dir` (default `~/Applications`) | Rust, clang |
| `mac-studio-dock [dir= app_dir=]` | `h2 update --app-only --dock`: writes `ick.app`, then adds it to the Dock once | macOS, `h2` and `h2studio` installed in `dir` |
| `ios`, `iphone`, `ipad`, `tvos` | Release app (unsigned unless `team=` is supplied) in `ship/platform/<ios or tvos>/DerivedData/Build/Products` | Xcode, device SDK, rust-src |
| `quest`, `quest-viewer` | Standalone APK and disc pack, or streaming viewer APK | [Android tools](../h2host/quest.md) |
| `windows-dll [iso= out=]` | `ship/platform/windows/env.sh`, then `H2_EMIT_TARGET=windows cargo h2 build` into `out` (default `$TMPDIR/h2windows-gen`): `h2game.dll` and its stamp | llvm@22, lld@22, xwin and its splat |
| `xbox [maps= module= iso= mappack= halo1= halo3= custom= customdata= keys=]` | `ship/platform/xbox/build.sh`: the signed `h2recomp.msix` | as `windows-dll`, plus makemsix, osslsigncode, openssl |
| `xbox-deploy [ip=]` | `ship/platform/xbox/deploy.sh` with `H2_XBOX=ip` (default: `H2_XBOX`) | a console in Dev Mode, its Device Portal password in the keychain |
| `test [cargo args]` | `cargo test --workspace` | Rust |
| `check [--fix \| --crate NAME]` | `scripts/check.sh`: fmt, clippy, tests | Rust |
| `check-windows` | `cargo check -Zbuild-std --target x86_64-pc-windows-msvc --workspace` under `env.sh` | as `windows-dll` |
| `clean-device-builds` | removes the `build` directories under `ship/platform/tvos`, `ship/platform/ios` and `ship/platform/xbox`, and the `DerivedData` of tvOS and iOS | |

### Device actions

In Studio, open **Tools > Devices**
([device builds](../studio/agent-api/agent-api-workspace.md#device-builds)).
Choose a target and action, then check the command before starting.
The panel and the terminal use the same recipes. The job log stays in
Studio if you switch pages.

| Suffix | Example | Effect |
| --- | --- | --- |
| `-setup` | `just ios-setup` | Prepare Apple or Quest build tools without a disc or device. The streaming viewer uses `quest-viewer-setup`. |
| none | `just ios maps=external` | Build without installing |
| `-install` | `just ipad-install` | Build, sign, install and launch |
| `-run` | `just tvos-run` | Launch an installed app |
| `-check` | `just quest-check` | Check H2 Standalone files and its last launch over USB without starting the app |
| `-debug` | `just xbox-debug` | Xbox diagnostics, Apple launch console, or logs from a running Quest app |
| `-data` | `just ios-data` | Send a separate ISO and optional Map Pack to Apple, or sync an existing standalone Quest pack |
| `-reload` | `just iphone-reload screen=content/ui/screens/skulls.mp.yaml` | Preview one menu screen in a running Apple or Xbox build |

**Reload screen** sends one UTF-8 YAML document up to 1 MiB including
its name. The filename stem must match the screen name. The game validates
the edit and uses it the next time the screen opens.

A failed edit keeps
the last valid screen. Restarting clears previews.

On Apple, keep the app open. The paired Mac writes into
`Library/Caches/H2Preview` through the app container and marks a completed
transfer with `ready`. Check the device console for acceptance.

Xbox uses
the [opt-in agent](../uwp-host/xbox.md#remote-control) and `ui.reload`.
Only enable the Xbox agent on a trusted network.

### Arguments

- `profile=play|release` selects the Mac play build. The default `play`
  profile enables incremental compilation. `release` selects the lab's
  Rust profile for a paired build comparison.
- `perf=on` enables the CPU sampling profiler for Mac play. `timings=on`
  writes Cargo's compilation timeline and prints its path.
- `out=DIR` passes the existing game image directory to `h2 play`. Reusing
  it with the same tier and optimisation lets play check the existing stamp.
- `module=build|skip` defaults to `build`. Reuse requires a matching
  module stamp and boot analysis. The default rebuilds missing or stale
  output. On Apple and Xbox, `skip` stops instead (`build.sh --no-module`).
- `maps=all` is the default. Use `maps=demo` to limit the disc to the
  menu, shared files, The Heretic and Zanzibar. Apple also accepts
  `maps=external`.
- `halo1=` and `halo3=` take absolute ISO paths. Include either or both
  explicitly on standalone Quest, Apple or Xbox with `maps=all`. For
  `maps=external`, supply extra discs on `ios-data` or `tvos-data`.
- `custom=NAME[,NAME…]` carries custom maps, the packages Studio made or
  imported under `customdata=`, the absolute data root that holds their
  `maps` folder. Same targets, actions and `maps=` rule as `halo1=`. The
  pack step (`ship/platform/pack-content.sh`) copies each package's
  `manifest.toml`, the files it names (each hashed file checked against
  its manifest, so a stale map stops the build) and the newest baked
  lightmap bundle of each BSP. Studio's receipts and sources stay behind.
- `team=ABC1234567` selects an Apple team for this build or install.
  Use your 10-character team ID and sign in to Xcode. A build with no
  team is unsigned. An install with no team uses `DEVELOPMENT_TEAM` in
  the platform or shared Apple `Local.xcconfig`.
- `keys=` selects an existing Xbox signing folder by absolute path for one
  build or install. Use an empty directory outside Git for a new identity,
  or one with `h2recomp.pfx`, `h2recomp.cer` and `cert.pem`. Symlinks are
  refused. Omit the argument to use the [local default](../uwp-host/xbox.md#building).
- `device=NAME` or `device=UDID` selects a paired Apple device.
  Without it, exactly one matching device must be reachable.
  `iphone` and `ipad` restrict selection to that family. Quest takes
  an ADB serial, defaulting to a single authorised USB headset.
- `ip=ADDRESS` selects an Xbox, defaulting to `H2_XBOX`. Keep the
  Device Portal password in the login keychain.

## Maps on Apple TV and iPhone: `maps=demo|all`

**Bundled.** The app carries the extracted disc in `disc/`. Apple and
Xbox builds with `maps=all` also include the optional Multiplayer Map Pack.
Allow 7 GB or more for a full package. Switching to demo removes the other
maps from the build. Existing installed offers and saves remain on the device.

**Separate.** Run `just ios-install maps=external` or
`just tvos-install maps=external`. The Mac uses your Halo 2 ISO to
compile the game and package its signed framework and boot analysis.
The app reads the matching ISO directly, without extracting another tree.
An executable change or a different game build requires another install.

- On iPhone or iPad, choose **Choose ISO in Files** on the missing-disc
  screen. The app copies the selected file into its own storage.
  The active path in the app is `Documents/Games/halo2.iso`.
- Or send the disc and optional Map Pack with `just ios-data` or
  `just tvos-data`. Keep the app installed. The transfer writes into
  `Games/Incoming` and publishes a byte count last. Allow room for
  both images during replacement.
- Return to the waiting app, or quit and relaunch a running game.
  The app checks size, disc structure, menu and executable stamp before
  replacing the active ISO. On tvOS, `Library/Caches/Games` can be
  purged. Repeat Data if the disc disappears.

**Map Pack.** Use `mappack=PATH` with a full build or the Data step.
`device-mappack` shares the converter with `h2 import-mappack` and writes the [nine title
offers](../../formats/content/map-pack.md) in the device disk layout.
The guest thread copies only these offers into `h2data/disk/Partition1/TDATA/4D530064/$c`.
Profiles and saves stay separate. The optional disc is unnecessary for
levels on the main game disc.

**Quest.** On a Mac with Homebrew, `make quest-install` also installs
`just` if needed. `just quest-setup` installs missing build tools without
a headset. For streaming only, `just quest-viewer-setup` skips Rust. The
build recipes run setup automatically.

`just quest-install` sends the signed APK and extracted game files
separately, then checks for the first local game frame.
Close H2 Standalone and use `just quest-data`
to resume an interrupted copy. The streaming viewer uses no disc.
`just quest-kit` prepares a [private installer](../h2host/quest.md#install-from-another-mac)
for use without a build toolchain on the receiving Mac.

## Prerequisites by target

`just doctor` checks all of these and prints the install command for each
one that is missing:

- **Inputs**: the disc image; the map pack image (optional).
- **Mac**: `rustc` at the version in `rust-toolchain.toml` or newer; clang.
- **Apple TV, iPhone and iPad** require Xcode 16 or newer, the target
  device SDK and rust-src. Run `just ios-setup` or `just tvos-setup` to
  check Xcode and prepare missing tools. Finish any first-launch prompts
  in Xcode. Installation requires signing and a paired device (`devicectl`).
  xcodegen only matters to regenerate the Xcode projects.
- **Windows**: llvm@22 (`clang-cl`, `llvm-lib`), lld@22 (`lld-link`), xwin,
  and the CRT and SDK splat in `H2_XWIN` (default `$TMPDIR/xwin`).
- **Xbox**: `ship/platform/xbox` on the checkout, makemsix (`H2_MAKEMSIX`, `PATH`,
  then `$TMPDIR/msix-tools/bin`), osslsigncode, openssl.
- **Disk**: 12 GB free for the repository (a `maps=all` device build) and
  5 GB in `$TMPDIR` (the generated C and objects). `just clean-device-builds`
  and deleting `$TMPDIR/h2*-gen` free most of it.

## Device packaging

Quest, Apple and Xbox build `device-pack` on the Mac. It needs only the
clang image generator, the guest instruction boundaries and the disc
reader. The game runtime builds for the device.

A matching module and analysis skip lifting, C generation, compilation
and linking on a repeat build. Disc selection and file comparison still run.

The packer and device both call `device_pack::register_image_entries`.
This selects the complete image for the process, including functions
the [desktop build prunes](../../recompiler/emit/lift-pruning.md). The
extra code takes space in the generated module and avoids a second game
build on the Mac.

The optional Map Pack has its own helper. Selecting Halo 1 or Halo 3
also builds the desktop CLI and conversion tools.

## Target directories

The cross builds use cargo target directories of their own, because
`RUSTC_BOOTSTRAP` and `-Zbuild-std` would otherwise invalidate the host
build's artifacts, and back. Each can be moved (to another volume, say):

The variables are listed under Cross-build target directories in [switches.md](../../runtime/switches.md#cross-build-target-directories).

## The `h2` command

`.cargo/config.toml` defines an alias, so `cargo h2 <command>` is
`cargo run --profile play -q -p cli -- <command>`: the `play` profile is
release with incremental builds, so a local run after an edit recompiles
only what changed and shares the target's `play` objects with
`cargo build --profile play`. Perf numbers come from `h2 lab`, which builds
`--release` on its host.

The offline map, tag and script tools (`rules`, `variants`, `maps`, `tags`, `firefight`, `forge
build`, `hud`, `shader` and the rest) are a second binary, `h2-tools`, that
`h2` runs with the same words; `cargo h2-tools <tool>` builds and runs only
that one ([cli-tools.md](../h2-tools/cli-tools.md)). `cargo h2-all` builds
`h2`, Studio's `h2studio` and the renderer it shows a level with,
[`level-view`](../studio/level-view.md), in one invocation, so their shared
crates compile once ([editor-play.md](../studio/editor-play.md#launching-studio)).
To install `h2` and `h2studio`, use [`h2 update`](#fast-update) rather than
`cargo install --path crates/apps/cli`: `cargo install` builds in a new
temporary target every time, and installs no `h2studio`, so `h2 studio`
then stops with "Studio is missing beside". The offline tools install on
their own:

```sh
just update                   # the first time; then h2 update
cargo install --locked --path crates/apps/h2-tools
```

The lab (`h2 lab ...`, [lab.md](lab.md)) is a third binary, `h2-lab`, built
only on the machines that drive or host lab jobs: `cargo build --release -p
h2-lab`, or `cargo h2-lab <command>`. It is not installed with `h2`.

```sh
cargo h2 info                    # title, sections, libraries
cargo h2 ls                      # files on the disc
cargo h2-tools maps              # map headers and tag counts
cargo h2-tools tags <map> [group] # tags in a map
cargo h2 extract                 # copy the disc's files to disc/extracted/
cargo h2 analyze                 # function discovery and coverage
cargo h2 lift --stats            # lowering coverage
cargo h2 emit --out $TMPDIR/h2gen   # generate C and build the host library
cargo h2 h1 info disc/halo1.iso  # Halo 1 map headers (your own Halo 1 disc)
```

`emit` is slow and writes about 1 GB, so point `--out` at scratch space.
Unchanged output is cached ([BUILD-CACHE.md](../../recompiler/emit/build-cache.md)).
`cargo h2` with no arguments prints every command, including the tag
decoders (`tag`, `bitmap`, `sound`, `strings`, `ui`, `hs` and more).

Profiling and benchmarks need the `perf` feature, which the alias does not
pass ([profiling.md](../../tools/perf/profiling.md)):

```sh
cargo run --release -p cli --features perf -- bench list
cargo run --release -p cli --features perf -- bench --only hot-loop
cargo run --release -p cli --features perf -- profile hot-loop/memory --seconds 5 --out $TMPDIR/prof
```

## Fast update

`h2 update` takes a checkout from new commits to a game and Studio ready
to run and installed, doing only what changed
(`crates/apps/cli/src/update_cmd.rs`). It replaces
`cargo install --path crates/apps/cli`: it builds in the checkout's own
target folder, so only what changed recompiles, and installs `h2studio`
beside `h2`. Run it from the `h2` you already have; the first time, run
`just update` in the checkout (or `cargo build --profile play -p cli -p studio -p level-view --bin h2 --bin h2studio --bin level-view`, then `target/play/h2 update`). Plain `cargo h2 update` works but builds the shared crates twice: once for `h2` alone with cli's features, then again for both with Studio's added.

```sh
h2 update --pull              # pull, build what changed, update the image
h2 update --pull --dry-run    # say what would rebuild, change nothing
h2 update --no-install        # build and update the image, install nothing
```

| Step | Does | Skipped when |
| --- | --- | --- |
| `pull` | `git pull --ff-only` with `--pull` | no `--pull`; a tree with uncommitted changes stops the update before anything is touched |
| `rust` | `h2`, `h2studio` and `level-view` in one `cargo build --profile play`, the selection of `cargo h2-all`. On Windows a program of the build that is running, this `h2` too, is renamed first (`Aside`) and removed by a later update | the receipt (`<git dir>/h2-update`) names this commit, its binaries are still there, it was built from a clean tree, and only `docs/`, `.github/` or top-level `*.md` changed since. `--force` runs cargo anyway. |
| `image` | the new `h2` runs Play's module check (`boot::tier::plan`, then `boot::tier::prepare`) on Play's image folder (`--out`, else `$H2_IMAGE`, else `$TMPDIR/h2boot`) | its stamp matches: `image up to date`, with no compile |
| `install` | copies `h2`, `h2studio` and `level-view` side by side into the folder of the running `h2` when it is an installed copy, else `~/.cargo/bin`; `--install DIR` picks another. On Windows one that is running there is renamed first | `--no-install`, or the files there are already these |
| `app` | macOS: writes [`ick.app`](#ick-in-the-dock), with a copy of the installed `h2studio`, to `~/Applications` (`--app-dir DIR` picks another) | the app is current, `--no-app`, `--no-install` |
| `dock` | macOS, with `--dock` only: adds `ick.app` to the Dock | a Dock tile for that path is already there |

Each step prints a line with its time and what it did or skipped, and why:

```text
update: /src/h2recomp
pull      1.4s  fast-forwarded 3 commit(s), 4bbc12b893 to 3c8a5db617
rust     41.2s  built h2 and h2studio, 12 crate(s) compiled (crates/apps/studio/src/app.rs changed since 4bbc12b893)
image     0.2s  image up to date (clang tier in /tmp/h2boot, H2_OPT=2)
install   0.4s  copied h2 and h2studio and level-view into /Users/you/.cargo/bin
app       0.9s  wrote /Users/you/Applications/ick.app to run /Users/you/.cargo/bin/h2 studio
```

`h2` alone (`cargo h2 …`) and `h2` with `h2studio` (the update's `rust`
step, `cargo h2-all`, `just update`) resolve one feature set on macOS,
so they share every compiled crate: after a `cargo h2` build the update
compiles only Studio's own crates, and the other way round. `cargo xtask
features-match` fails when the two drift, and CI runs it on every push
([build-speed.md](../../dev/build-speed.md#one-feature-set)).

The image check runs in the new `h2` because only it carries the new
generator hash (`crates/runtime/recomp/build.rs`). A rebuild reuses the
image folder, so the emit receipt skips lifting and emission. The update
sets `H2_OBJ_CACHE` to the user cache's `h2recomp/obj` when it is unset,
so only the shards whose C changed recompile
([build-cache.md](../../recompiler/emit/build-cache.md)). The image line
names `H2_OPT`; run `h2 play` with the same value, or it rebuilds.
`H2_TIER=fast` updates the fast tier's module, any other value clang's.

`--dry-run` fetches but does not pull. When the Rust step would build, the
new stamp does not exist yet, so the image line is a forecast from the
changed paths: the folders recomp's `build.rs` hashes, kept in step by a
test (`image_inputs_follow_recomps_build_script`).

## ick in the Dock

A bare `h2studio` can't be kept in the Dock, so on macOS `h2 update` also
writes `~/Applications/ick.app` (`crates/apps/cli/src/studio_app.rs`).
Keep it in the Dock once and every later update keeps the tile.

```sh
h2 update --app-only --dock   # write ick.app for the installed h2, add it to the Dock once
just mac-studio-dock          # the same
h2 update --app-dir /Applications   # put the app somewhere else
```

```text
ick.app/Contents/
  Info.plist               red.forbes.h2recomp.ick, named ick, developer tools
  MacOS/ick                a copy of the installed h2studio, signed as the app
  Resources/start          sh: exec <install dir>/h2 studio
  Resources/made-from      which h2, h2studio and icon the app was made from
  Resources/AppIcon.icns   ick's icon (app_icon::ick), made at install
```

| Part | What it does |
| --- | --- |
| Program | macOS gives notifications only to a program inside an app, so the app holds its own `h2studio`. On APFS the copy shares the file's blocks until it is signed. The game, `level-view` and `h2-lab` are found beside the installed `h2` (`H2_BIN`). |
| Start script | A start from the Dock has no disc and no build settings, so the program hands it to `Resources/start` (`crates/apps/studio/src/dock_start.rs`). A start with arguments does not go through it. The script runs `h2 studio` from the folder `h2` was installed in. It sets the build settings the update ran with (`H2_OPT`, `H2_DEBUG`, `H2_CPU`, `H2_TIER`, `H2_DISC`, `H2_IMAGE`, `H2_DATA`, `H2_OBJ_CACHE`), which a Dock launch does not have, so Studio checks the same image as `h2 play` from the shell. It also sets `H2_STUDIO_APP`, so Studio keeps the bundle's icon. Output goes to `~/Library/Logs/ick.log`. With no `h2` there, it shows an alert. |
| One process | The program execs the script, that execs `h2 studio`, and that execs the app's program again (`studio_app::editor`), so Studio runs in the process Launch Services started for `ick.app`: one Dock tile, named `ick`, with the bundle's icon. |
| An `h2studio` newer than the app's | Installed with `--no-app`, or copied by hand: the next start from the Dock writes the app again first. If that fails, the installed `h2studio` runs outside the app, and `~/Library/Logs/ick.log` says why. |
| Outside the app | `h2 studio` from a terminal and a bare `h2studio` are no app to macOS: no notifications. [What they do instead](../studio/notices.md#on-a-mac). |
| Icon | `app_icon::ick::png` supplies the ten sizes to `iconutil`. About, the unbundled Dock tile and the bundle share the [embedded Cortana portrait](../studio/native-menu.md#icks-mark). A personal or checkout [logo](../studio/native-menu.md#the-logo-slot) overrides it. Run `h2 update --app-only` to refresh the bundle after changing the file. |
| Reinstall | An app made from the same `h2studio`, settings and icon is left alone, so an open ick is not told of an update. Else builds the new bundle beside the old one, signs it ad hoc (`codesign --force --deep --sign -`), then swaps it in with one `renamex_np(RENAME_SWAP)` and runs `lsregister -f`. The path never goes missing, so the Dock tile, which follows the path, stays. An app with another bundle id at that path is refused. |
| `--dock` | Reads `defaults read com.apple.dock persistent-apps`. With no tile for the app's path, it adds one (`defaults write com.apple.dock persistent-apps -array-add`) and restarts the Dock (`killall Dock`). With a tile, it does nothing. Only `--dock` or `just mac-studio-dock` touches the Dock. |

`just install-studio` writes the app too, after it installs both binaries.
`--no-app` leaves it alone.

## The store

`h2 build` extracts the disc into the asset store after it has built the
image: `tag_repo_build::compile::prepare` on `<data>/tags`, with progress on
stderr, then the disc's files that are not maps copied to `<data>/disc/`
once per image (`crates/apps/cmd-dev/src/store_prepare.rs`). `h2 package prepare` runs it too, before the packages' convert items.

`h2 play`, `h2 run` and `h2 serve` only look before they boot
(`store_prepare::plan_only`, `compile::Options::plan_only`): a stale store
or a map not converted is one line naming `h2 package prepare`, nothing is
extracted or converted in a game about to draw, and the boot never fails.
With nothing stale the look costs a stat of each map file.

The same step keeps
the store's asset catalogue (`<data>/tags/assets.idx`) current: rebuilt
after every extraction, written when missing or stale, with a line for
what it wrote; `h2 tags catalogue` rebuilds it by hand and prints the
variants by group. The slim host build
(`--profile host`) does not extract. The design is
[asset-store.md](../../tools/workspace/asset-store.md), "Extraction on compile".

## Zword

[Zword](zword.md) provides a second function index and decompilation for
the retail XBE. The game build works without it.

```sh
scripts/setup-zword.sh
h2 zword build
h2 analyze --against disc/zword/functions.tsv
scripts/zword decompile 0x12000
```

## CI

[CI](../../../.github/workflows/ci.yml) checks each push to `master`.
It checks patch whitespace, the lock file, routing, crate layers, the
crate table and docs in [preflight](../../../.github/workflows/preflight.yml).
Feature matching and the [browser checks](../../../.github/actions/wasm/action.yml)
follow. A push also checks [Buck rules](../../dev/buck.md#ci) and
[Linux](../../../.github/workflows/linux.yml). `scripts/ci/paths.sh` selects
Pages and [Studio](../../dev/build-speed.md#5-the-gate).

Live uses `Linux / ubuntu-latest` from a master push, even when its docs
fail. Only `Pages / build` from that same push can supply the browser
modules. Both jobs remain eligible on a push if another check fails.
See [deploy from CI](../../live/live-worker/live-worker-deploy.md#deploy-from-ci).

Pull requests, manual runs and the six-hour schedule share this order.

| Stage | Work | On failure |
|---|---|---|
| Repository | Preflight, including strict docs | Stop before type checks |
| Types | CLI desktop and host, Studio launcher and web, Clippy, features, wasm32, Windows and Swift | Stop the type matrix |
| Test builds | [Plan](../../dev/build-speed.md#4-the-test-ledger) and compile each suite once | Stop the compiler matrix and dependent builds |
| Tests and builds | Run all test parts alongside Buck, [Windows](../app/windows.md#windows-ci), [iOS](../h2host/ios.md#ci) and [Xbox](../uwp-host/xbox.md#building) | Each failing part reports names and messages in its own summary. Its siblings finish |

The 00:40 UTC run checks every package. The other three schedules skip a
master commit with successful scheduled or manual CI. A push alone
cannot satisfy that check. Missing run history means the checks run.
Dispatch CI with `all: true` before landing a large batch. Pull requests
always run every suite and never save passes.

Device workflows also accept manual dispatch. The separate
[XBE check](../../dev/xbe-ci.md) runs on its own schedule and by dispatch.
It never receives pull request code. The other workflows need no disc.

### Check a branch

[Branch check](../../../.github/workflows/check.yml) accepts a manual
dispatch or a workflow call. Give it a stable `name` and comma-separated
`packages`. Use `-` to run only the optional checks. A newer run replaces
an older one on that ref. For a trusted full commit SHA dispatched from
master, the name identifies the lane instead. Only the repository owner
can dispatch. Use a ref containing these workflows and xtask commands.
Never use the master dispatch to run untrusted code.

| Input | Effect |
|---|---|
| `commit` | Full trusted SHA to check from master. Empty uses the selected ref |
| `parts` | 1 runs directly. 2 to 32 share an archive |
| `filter` | One nextest filterset. A filtered run neither claims nor records a package pass |
| `errors` | Comma-separated packages to type-check with tests and all errors, plus the slim Studio web build |
| `wasm` | Run the same browser checks as CI |
| `docs` | Run package doctests in the builder. Preflight checks changed documentation independently |
| `all` | Ignore previous passes for the named packages |

The plan lists packages to run, the run IDs of matching passes and
packages outside the selection. An empty plan succeeds without building
tests. The branch can contain an ordinary merge commit. No workflow
file needs rewriting.

## Tests

`scripts/tests/just_test.sh` runs the justfile in a scratch copy of the
repository whose build scripts, cargo, xcodebuild and xcrun only print what
they were asked to do, and checks the arguments each recipe passes on. The
packer's `maps` logic (subset, seed, prune) is unit-tested in
`crates/apps/device-pack/src/maps.rs`.
