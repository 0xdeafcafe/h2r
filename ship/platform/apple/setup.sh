#!/usr/bin/env bash
# Apple device recipes source this file. Only explicit Setup installs tools
# or opens the App Store. Keep Xcode selection local to the calling process.

apple_xcode_candidates() {
    if [[ -n "${DEVELOPER_DIR:-}" ]]; then
        printf '%s\n' "$DEVELOPER_DIR"
        return
    fi
    xcode-select -p 2>/dev/null || true
    local app
    for app in /Applications/Xcode.app /Applications/Xcode*.app "$HOME"/Applications/Xcode*.app; do
        if [[ -d "$app" ]]; then printf '%s\n' "$app"; fi
    done
}

apple_sdk_available() {
    local version
    version=$(xcrun --sdk "$1" --show-sdk-version 2>/dev/null) || return 1
    [[ ${version%%.*} =~ ^[0-9]+$ ]] && (( ${version%%.*} >= 17 ))
}

apple_select_xcode() {
    local target=$1 mode=${2:-select} sdk dir version fallback='' seen=''
    case "$target" in
        ios) sdk=iphoneos ;;
        tvos) sdk=appletvos ;;
        *) echo 'Expected ios or tvos.' >&2; return 2 ;;
    esac
    # The checked-in projects use Xcode 16's project format (version 77).
    # An explicit DEVELOPER_DIR takes precedence over auto-discovery.
    while IFS= read -r dir; do
        dir=${dir%/}
        if [[ "$dir" == *.app ]]; then dir=$dir/Contents/Developer; fi
        [[ -x "$dir/usr/bin/xcodebuild" ]] || continue
        seen=$dir
        version=$(plutil -extract CFBundleShortVersionString raw -o - "$dir/../version.plist" 2>/dev/null) || continue
        [[ ${version%%.*} =~ ^[0-9]+$ ]] && (( ${version%%.*} >= 16 )) || continue
        [[ -n "$fallback" ]] || fallback=$dir
        if DEVELOPER_DIR="$dir" apple_sdk_available "$sdk"; then
            export DEVELOPER_DIR="$dir"
            return
        fi
    done < <(apple_xcode_candidates)

    if [[ -n "$fallback" ]]; then
        if [[ "$mode" == setup ]]; then
            export DEVELOPER_DIR="$fallback"
            return
        fi
        echo "Missing $sdk device SDK. Run just $target-setup." >&2
    elif [[ -n "${DEVELOPER_DIR:-}" ]]; then
        echo 'DEVELOPER_DIR must point to Xcode 16 or newer. Check its path or unset it for automatic selection.' >&2
    elif [[ -n "$seen" ]]; then
        echo "Update Xcode to version 16 or newer, then run just $target-setup." >&2
    else
        echo "Install full Xcode from https://apps.apple.com/app/id497799835 and open it once. Then run just $target-setup." >&2
        if [[ "$mode" == setup ]]; then
            open 'macappstore://itunes.apple.com/app/id497799835' || true
        fi
    fi
    return 1
}

apple_setup_rust() {
    local pin version sysroot
    pin=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
    [[ -n "$pin" ]] || { echo 'Missing Rust version in rust-toolchain.toml.' >&2; return 1; }
    if ! command -v rustc >/dev/null || ! command -v cargo >/dev/null; then
        if command -v rustup >/dev/null; then
            rustup toolchain install "$pin" --profile minimal --component rust-src || return 1
        elif command -v brew >/dev/null; then
            echo 'Installing Rust with Homebrew.'
            brew install rust || return 1
        else
            echo "Install Rust $pin with https://rustup.rs and retry setup." >&2
            return 1
        fi
    fi
    version=$(rustc -V | awk '{print $2}')
    if ! command -v cargo >/dev/null || [[ -z "$version" || "$(printf '%s\n' "$pin" "$version" | sort -V | head -1)" != "$pin" ]]; then
        echo "This checkout needs Cargo and Rust $pin or newer. Check the active Rust toolchain and retry setup." >&2
        return 1
    fi
    sysroot=$(rustc --print sysroot) || return 1
    if [[ ! -f "$sysroot/lib/rustlib/src/rust/library/std/Cargo.toml" ]]; then
        if command -v rustup >/dev/null && [[ "$(rustup which rustc 2>/dev/null)" == "$sysroot/bin/rustc" ]]; then
            rustup component add rust-src || return 1
        fi
        if [[ ! -f "$sysroot/lib/rustlib/src/rust/library/std/Cargo.toml" ]]; then
            echo "Missing rust-src in $sysroot. Install the source component for the active compiler." >&2
            return 1
        fi
    fi
    echo "Rust $version and rust-src are available."
}

apple_setup() (
    local target=${1:-} platform sdk tool
    case "$target" in
        ios) platform=iOS; sdk=iphoneos ;;
        tvos) platform=tvOS; sdk=appletvos ;;
        *) echo 'Usage: ship/platform/apple/setup.sh ios|tvos' >&2; return 2 ;;
    esac
    [[ "$(uname -s)" == Darwin ]] || { echo 'Building for Apple devices requires macOS.' >&2; return 1; }
    cd "$(dirname "${BASH_SOURCE[0]}")/../../.." || return 1
    export PATH="$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin"
    apple_select_xcode "$target" setup || return 1
    echo "Using $DEVELOPER_DIR"
    # -runFirstLaunch implicitly accepts the license. Let Xcode show it.
    if ! xcodebuild -checkFirstLaunchStatus; then
        # Pending components can be unrelated to the selected device.
        # Confirm the license independently before requesting any download.
        if ! xcodebuild -license check </dev/null; then
            echo "Open ${DEVELOPER_DIR%/Contents/Developer} to review the license, complete installation and approve any administrator prompts. Then run just $target-setup." >&2
            return 1
        fi
        echo "Xcode has pending setup tasks. Checking the $platform tools directly. Open Xcode to finish any remaining prompts." >&2
    fi
    if ! apple_sdk_available "$sdk"; then
        echo "Requesting $platform support from Xcode. This can include a large simulator download."
        if ! xcodebuild -downloadPlatform "$platform" || ! apple_sdk_available "$sdk"; then
            echo "The $platform device SDK is unavailable. Open Xcode > Settings > Components, install $platform Platform Support and retry setup." >&2
            return 1
        fi
    fi
    for tool in clang swiftc devicectl; do
        if ! xcrun --find "$tool" >/dev/null; then
            echo "Missing $tool. Finish installing Xcode and retry setup." >&2
            return 1
        fi
    done
    apple_setup_rust || return 1
    bash ship/platform/device-assets.sh "$target" setup || return 1
    echo "$platform device tools are ready. For signed installs, sign in to Xcode and choose a development team in Studio or pass team=YOUR_TEAM_ID."
)

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    set -euo pipefail
    [[ $# == 1 ]] || { echo 'Usage: ship/platform/apple/setup.sh ios|tvos' >&2; exit 2; }
    apple_setup "$1"
fi
