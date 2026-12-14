#!/usr/bin/env bash
# Exercise setup with shell doubles. Never open the App Store, invoke an
# installer or change the machine's developer selection.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../setup.sh"
work=$(mktemp -d "${TMPDIR:?}/apple-tools.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
unset DEVELOPER_DIR
log=$work/calls
good="$work/Xcode 16.app/Contents/Developer"
old="$work/Xcode 15.app/Contents/Developer"
other="$work/Xcode 17.app/Contents/Developer"
sys="$work/Rust Toolchain"
pin=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$here/../../../../rust-toolchain.toml")
for dev in "$old" "$good" "$other"; do
    mkdir -p "$dev/usr/bin"
    : >"$dev/usr/bin/xcodebuild"
    chmod +x "$dev/usr/bin/xcodebuild"
done
echo 15.4 >"$old/../version.plist"
echo 16.2 >"$good/../version.plist"
echo 17.0 >"$other/../version.plist"
touch "$good/iphoneos" "$other/appletvos"

fail() { echo "FAIL $*" >&2; exit 1; }
uname() { echo Darwin; }
plutil() { cat "$6"; }
open() { echo "open $*" >>"$log"; }
xcode-select() { [[ "$*" == -p ]] || fail 'attempted global switch'; echo "$good"; }
xcodebuild() {
    echo "xcodebuild $*" >>"$log"
    case "$*" in
        -checkFirstLaunchStatus) [[ ${fixture:-} != license && ${fixture:-} != pending ]] ;;
        '-license check') [[ ${fixture:-} != license ]] ;;
        '-downloadPlatform iOS') touch "$DEVELOPER_DIR/iphoneos" ;;
        '-downloadPlatform tvOS')
            [[ ${fixture:-} != network ]] || return 1
            if [[ ${fixture:-} != simulator ]]; then touch "$DEVELOPER_DIR/appletvos"; fi ;;
        *) fail "unexpected Xcode command $*" ;;
    esac
}
xcrun() {
    case "$1" in
        --sdk) [[ -f "$DEVELOPER_DIR/$2" && "$3" == --show-sdk-version ]] || return 1
               echo 18.1 ;;
        --find) [[ ${fixture:-} != "missing-$2" ]] ;;
        *) fail "unexpected xcrun $*" ;;
    esac
}
# Leave the real checkout and its LFS settings alone.
mkdir "$work/bin"
cat >"$work/bin/git" <<'GIT'
#!/bin/bash
[[ "$*" == 'lfs ls-files '* || "$*" == 'lfs version' || "$*" == 'config --get filter.lfs.clean' ]]
GIT
chmod +x "$work/bin/git"
export PATH="$work/bin:$PATH"
brew() { fail 'unexpected Homebrew install'; }
cargo() { fail 'setup tried to build'; }
rustc() {
    case "$*" in
        -V) echo "rustc $pin" ;;
        '--print sysroot') echo "$sys" ;;
        *) fail "unexpected rustc $*" ;;
    esac
}
rustup() {
    case "$*" in
        'which rustc') echo "$sys/bin/rustc" ;;
        'component add rust-src')
            echo "rustup $*" >>"$log"
            mkdir -p "$sys/lib/rustlib/src/rust/library/std"
            : >"$sys/lib/rustlib/src/rust/library/std/Cargo.toml" ;;
        *) fail "unexpected rustup $*" ;;
    esac
}
expect_failure() {
    : >"$log"
    if "$@" >"$work/out" 2>&1; then fail "unexpected success: $*"; fi
}

# The configured path is authoritative even when it contains spaces.
(
    export DEVELOPER_DIR="${good%/Contents/Developer}"
    apple_select_xcode ios
    [[ "$DEVELOPER_DIR" == "$good" ]] || fail 'app bundle path not normalized'
    expect_failure apple_select_xcode tvos
    [[ ! -s "$log" ]] || fail 'ordinary device action initiated setup'
    apple_setup tvos >"$work/out"
    grep -qx 'xcodebuild -downloadPlatform tvOS' "$log"
    grep -qx 'rustup component add rust-src' "$log"
    [[ -f "$good/appletvos" ]] || fail 'tvOS SDK missing after successful setup'
    : >"$log"
    apple_setup ios >"$work/out"
    [[ "$(cat "$log")" == 'xcodebuild -checkFirstLaunchStatus' ]] || fail 'setup repeated an install'
)
[[ -z ${DEVELOPER_DIR:-} ]] || fail 'process selection escaped setup'

# Replace discovery before exercising the no-Xcode paths on a Mac with Xcode.
apple_xcode_candidates() {
    if [[ ${fixture:-} != absent ]]; then
        printf '%s\n' "$work/CommandLineTools" "$old" "$other" "$good"
    fi
}
(
    apple_select_xcode ios
    [[ "$DEVELOPER_DIR" == "$good" ]] || fail 'did not prefer compatible SDK'
)
fixture=absent expect_failure apple_select_xcode ios
[[ ! -s "$log" ]] || fail 'App Store opened without explicit setup'
fixture=absent expect_failure apple_setup ios
grep -qx 'open macappstore://itunes.apple.com/app/id497799835' "$log"
fixture=license expect_failure apple_setup ios
grep -q 'review the license' "$work/out"
[[ "$(cat "$log")" == $'xcodebuild -checkFirstLaunchStatus\nxcodebuild -license check' ]] || fail 'license check performed additional work'
fixture=pending apple_setup ios >"$work/out" 2>&1
grep -q 'pending setup tasks' "$work/out"
grep -q 'iOS device tools are ready' "$work/out"
fixture=missing-devicectl expect_failure apple_setup ios
grep -q 'Missing devicectl' "$work/out"
rm "$good/appletvos" "$other/appletvos"
for fixture in network simulator; do
    expect_failure apple_setup tvos
    grep -q 'Platform Support' "$work/out"
    grep -qx 'xcodebuild -downloadPlatform tvOS' "$log"
done
echo 'Apple setup fixtures passed'
