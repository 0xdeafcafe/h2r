# h2recomp: one front door for building every target from your own disc
# (docs/apps/cli/building.md). Install just with `brew install just`, then
# `just` lists the recipes and `just doctor` says what is missing.
#
# Recipes take key=value arguments: `just tvos maps=all module=skip`,
# `just tvos-install device="Living Room"`. The disc comes from iso=PATH,
# `just iso=PATH <recipe>`, H2_ISO (or H2_DISC), else disc/halo2.iso; the
# map pack from mappack=PATH, H2_MAPPACK, else disc/mappack.iso.

set positional-arguments
set shell := ["bash", "-euo", "pipefail", "-c"]

# The Halo 2 disc image (default: disc/halo2.iso).
export iso := env("H2_ISO", env("H2_DISC", ""))
# The Multiplayer Map Pack disc image (default: disc/mappack.iso, if there).
export mappack := env("H2_MAPPACK", "")

# List the recipes
default:
    @just --list --unsorted

# Check the prerequisites for every target and print what to install
[group('setup')]
doctor:
    scripts/doctor.sh

# Show which disc and map pack images the recipes would use
[group('setup')]
inputs *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    h2_args "iso mappack" "$@"
    h2_iso
    h2_mappack
    echo "iso:     $iso"
    echo "mappack: ${mappack:-none}"

# Build the game module for this Mac (h2 build) [iso=]
[group('mac')]
mac *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    h2_args "iso" "$@"
    h2_iso
    cargo h2 build "$iso"

# Play on this Mac, reusing the image and Cargo target [iso= mappack= out= profile= perf= timings=]
[group('mac')]
mac-play *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    h2_args "iso mappack out profile perf timings" "$@"
    h2_mac_play_args
    h2_iso
    h2_mappack
    # h2 play installs mappack.iso from beside the disc by itself; one kept
    # elsewhere is imported into the same data root first.
    if [ -n "$mappack" ] && [ "$(dirname "$mappack")" != "$(dirname "$iso")" ]; then
      "${play_cargo[@]}" -- import-mappack "$mappack" --disc "$iso"
    fi
    if [ -n "${out:-}" ]; then
      exec "${play_cargo[@]}" -- play "$iso" --out "$out"
    fi
    exec "${play_cargo[@]}" -- play "$iso"

# Install the macOS app and register the Live website's join links [iso=]
[group('mac')]
mac-install *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    h2_args "iso" "$@"
    h2_iso
    ship/platform/macos/install.sh "$iso"

# Build h2 (release) and install it, in place of `cargo install` [dir=~/.cargo/bin]
[group('install')]
install *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    dir="$HOME/.cargo/bin"
    h2_args "dir" "$@"
    cargo build --release --locked -p cli --bin h2
    h2_install_bins "$dir" h2

# Install h2, ick (h2studio) and its helpers, with ick.app on macOS [dir=~/.cargo/bin app_dir=~/Applications]
[group('install')]
install-studio *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    dir="$HOME/.cargo/bin" app_dir=
    h2_args "dir app_dir" "$@"
    cargo h2-all --release
    cargo build --locked --release -p texture-upscale-run --bin texture-upscale-run
    h2_install_bins "$dir" h2 h2studio level-view texture-upscale-run
    h2_install_app "$dir" "$app_dir"

# Add ick.app to the Dock, once; writes the app first (h2 update --app-only --dock) [dir=~/.cargo/bin app_dir=~/Applications]
[group('install')]
mac-studio-dock *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    dir="$HOME/.cargo/bin" app_dir=
    h2_args "dir app_dir" "$@"
    h2_install_app "$dir" "$app_dir" --dock

# Fast update: rebuild and install only what changed (h2 update) [pull=1 dry=1 image=0 dir=]
[group('install')]
update *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    pull= dry= image= dir=
    h2_args "pull dry image dir" "$@"
    flags=()
    [ -n "$pull" ] && flags+=(--pull)
    [ -n "$dry" ] && flags+=(--dry-run)
    [ "$image" = 0 ] && flags+=(--no-image)
    [ -n "$dir" ] && flags+=(--install "$dir")
    # Bootstrap h2 with the same roots used by the desktop build in
    # h2 update (docs/apps/cli/building.md, "Fast update").
    cargo build --profile play --locked -p cli -p studio -p level-view --bin h2 --bin h2studio --bin level-view
    exec target/play/h2 update "${flags[@]}"

# Prepare Xcode and Rust for Apple TV
[group('apple')]
tvos-setup:
    @scripts/device.sh tvos setup

# Build Apple TV [iso= mappack= halo1= halo3= custom= customdata= maps= module= team=]
[group('apple')]
tvos *args:
    @scripts/device.sh tvos build "$@"

# Build, install and launch Apple TV [device=] [iso= mappack= halo1= halo3= custom= customdata= maps= module= team=]
[group('apple')]
tvos-install *args:
    @scripts/device.sh tvos install "$@"

# Launch the installed app on Apple TV [device=]
[group('apple')]
tvos-run *args:
    @scripts/device.sh tvos run "$@"

# Launch Apple TV with the device console [device=]
[group('apple')]
tvos-debug *args:
    @scripts/device.sh tvos debug "$@"

# Preview a UI screen on the running game [screen=PATH.yaml device=]
[group('apple')]
tvos-reload *args:
    @scripts/device.sh tvos reload "$@"

# Stage a disc and optional map pack for the external build [device= iso= mappack= halo1= halo3= custom= customdata=]
[group('apple')]
tvos-data *args:
    @scripts/device.sh tvos data "$@"

# Prepare Xcode and Rust for iPhone and iPad
[group('apple')]
ios-setup:
    @scripts/device.sh ios setup

# Build iPhone and iPad [iso= mappack= halo1= halo3= custom= customdata= maps= module= team=]
[group('apple')]
ios *args:
    @scripts/device.sh ios build "$@"

# Build, install and launch iPhone and iPad [device=] [iso= mappack= halo1= halo3= custom= customdata= maps= module= team=]
[group('apple')]
ios-install *args:
    @scripts/device.sh ios install "$@"

# Launch the installed app on iPhone and iPad [device=]
[group('apple')]
ios-run *args:
    @scripts/device.sh ios run "$@"

# Launch iPhone and iPad with the device console [device=]
[group('apple')]
ios-debug *args:
    @scripts/device.sh ios debug "$@"

# Preview a UI screen on the running game [screen=PATH.yaml device=]
[group('apple')]
ios-reload *args:
    @scripts/device.sh ios reload "$@"

# Stage a disc and optional map pack for the external build [device= iso= mappack= halo1= halo3= custom= customdata=]
[group('apple')]
ios-data *args:
    @scripts/device.sh ios data "$@"

# A person's own devices: list, setup, build, play, crashes; sends only what changed
[group('device')]
device *args:
    @cargo xtask device "$@"

# Install missing Quest tools and create a signing key, without a headset or ISO
[group('quest')]
quest-setup:
    @scripts/device.sh quest setup

# Prepare viewer tools and a signing key without installing Rust
[group('quest')]
quest-viewer-setup:
    @scripts/device.sh quest-viewer setup

# Build a private, self-contained standalone installer for a second Mac [iso= mappack= halo1= halo3= custom= customdata= maps=]
[group('quest')]
quest-kit *args:
    @scripts/device.sh quest kit "$@"

# Build H2 Standalone for Quest [iso= mappack= halo1= halo3= custom= customdata= maps=]
[group('quest')]
quest *args:
    @scripts/device.sh quest build "$@"

# Build, install and launch H2 Standalone for Quest [device=] [iso= mappack= halo1= halo3= custom= customdata= maps=]
[group('quest')]
quest-install *args:
    @scripts/device.sh quest install "$@"

# Check the standalone installation and last game frame over USB [device=]
[group('quest')]
quest-check *args:
    @scripts/device.sh quest check "$@"

# Launch the installed app on H2 Standalone for Quest [device=]
[group('quest')]
quest-run *args:
    @scripts/device.sh quest run "$@"

# Sync the existing standalone pack without reinstalling the APK [device=]
[group('quest')]
quest-data *args:
    @scripts/device.sh quest data "$@"

# Follow logs from H2 Standalone for Quest while it runs [device=]
[group('quest')]
quest-debug *args:
    @scripts/device.sh quest debug "$@"

# Build the Quest streaming viewer
[group('quest')]
quest-viewer *args:
    @scripts/device.sh quest-viewer build "$@"

# Prepare the small VR viewer installer for another Mac, no ISO needed
[group('quest')]
quest-viewer-kit:
    @scripts/device.sh quest-viewer kit

# Build, install and launch the Quest streaming viewer [device=]
[group('quest')]
quest-viewer-install *args:
    @scripts/device.sh quest-viewer install "$@"

# Launch the installed app on the Quest streaming viewer [device=]
[group('quest')]
quest-viewer-run *args:
    @scripts/device.sh quest-viewer run "$@"

# Follow logs from the Quest streaming viewer while it runs [device=]
[group('quest')]
quest-viewer-debug *args:
    @scripts/device.sh quest-viewer debug "$@"

alias ipad := ios
alias ipad-setup := ios-setup
[group('apple')]
ipad-install *args:
    @scripts/device.sh ipad install "$@"

[group('apple')]
ipad-run *args:
    @scripts/device.sh ipad run "$@"

[group('apple')]
ipad-debug *args:
    @scripts/device.sh ipad debug "$@"

# Preview a UI screen on the running game [screen=PATH.yaml device=]
[group('apple')]
ipad-reload *args:
    @scripts/device.sh ipad reload "$@"

# Stage a disc and optional map pack for the external build [device= iso= mappack= halo1= halo3= custom= customdata=]
[group('apple')]
ipad-data *args:
    @scripts/device.sh ipad data "$@"

alias iphone := ios
alias iphone-setup := ios-setup
[group('apple')]
iphone-install *args:
    @scripts/device.sh iphone install "$@"

[group('apple')]
iphone-run *args:
    @scripts/device.sh iphone run "$@"

[group('apple')]
iphone-debug *args:
    @scripts/device.sh iphone debug "$@"

# Preview a UI screen on the running game [screen=PATH.yaml device=]
[group('apple')]
iphone-reload *args:
    @scripts/device.sh iphone reload "$@"

# Stage a disc and optional map pack for the external build [device= iso= mappack= halo1= halo3= custom= customdata=]
[group('apple')]
iphone-data *args:
    @scripts/device.sh iphone data "$@"


# Cross-build the game module as a Windows DLL (H2_EMIT_TARGET=windows) [iso= out=DIR]
[group('windows')]
windows-dll *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    out=${TMPDIR%/}/h2windows-gen
    h2_args "iso out" "$@"
    h2_iso
    host_target=${CARGO_TARGET_DIR:-$PWD/target}
    . ship/platform/windows/env.sh
    # The h2 tool itself is a host build: without the cross build's
    # bootstrap flag, in the usual target directory.
    env -u RUSTC_BOOTSTRAP CARGO_TARGET_DIR="$host_target" H2_EMIT_TARGET=windows \
      cargo h2 build "$iso" --out "$out"
    echo "windows-dll: h2game.dll and its stamp are in $out"

# Build the Xbox app's signed package (ship/platform/xbox/build.sh) [maps=demo|all module=build|skip iso= mappack= halo1= halo3= custom= customdata= keys=]
[group('xbox')]
xbox *args:
    @scripts/device.sh xbox build "$@"

# Build, install and launch on a Dev Mode console [ip= iso= mappack= halo1= halo3= custom= customdata= maps= module= keys=]
[group('xbox')]
xbox-install *args:
    @scripts/device.sh xbox install "$@"

# Launch the installed game on Xbox [ip=]
[group('xbox')]
xbox-run *args:
    @scripts/device.sh xbox run "$@"

# Inspect Xbox installation, startup logs and agent status [ip=]
[group('xbox')]
xbox-debug *args:
    @scripts/device.sh xbox debug "$@"

# Preview a UI screen on the running game [screen=PATH.yaml ip=]
[group('xbox')]
xbox-reload *args:
    @scripts/device.sh xbox reload "$@"

# Install and launch the Xbox package through Device Portal [ip=ADDRESS]
[group('xbox')]
xbox-deploy *args:
    #!/usr/bin/env bash
    set -euo pipefail
    . scripts/just.sh
    ip=${H2_XBOX:-}
    h2_args "ip" "$@"
    h2_xbox
    [ -n "$ip" ] || h2_die "no console address: pass ip=ADDRESS or set H2_XBOX"
    H2_XBOX=$ip ship/platform/xbox/deploy.sh

# Run the workspace tests
[group('checks')]
test *args:
    cargo test --workspace "$@"

# Format, lint and test, as before a push (scripts/check.sh)
[group('checks')]
check *args:
    scripts/check.sh "$@"

# Check the workspace cross-compiles for Windows (ship/platform/windows/env.sh)
[group('checks')]
check-windows:
    . ship/platform/windows/env.sh && cargo check -Zbuild-std --target x86_64-pc-windows-msvc --workspace

# Delete the device build outputs (platform/*/build, DerivedData), keeping the code
[group('clean')]
clean-device-builds:
    #!/usr/bin/env bash
    set -euo pipefail
    for d in ship/platform/tvos/build ship/platform/tvos/DerivedData ship/platform/ios/build ship/platform/ios/DerivedData ship/platform/xbox/build; do
      if [ -e "$d" ]; then
        echo "removing $d ($(du -sh "$d" | cut -f1))"
        rm -rf "$d"
      fi
    done
