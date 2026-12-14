#!/usr/bin/env bash
# Tests the root justfile's argument handling (scripts/just.sh) end to end,
# without building anything: the justfile and its helper run in a scratch
# copy of the repository whose platform scripts, cargo, xcodebuild and xcrun
# only print what they were asked to do. No game data: the "discs" are
# minimal fixtures.
#
#   scripts/tests/just_test.sh
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
command -v just >/dev/null || { echo "just_test: needs just (brew install just)" >&2; exit 2; }
work=$(mktemp -d "${TMPDIR:-/tmp}/h2just.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

repo=$work/repo
mkdir -p "$repo/ship/platform/macos" "$repo/scripts" "$repo/ship/platform/tvos" "$repo/ship/platform/ios" "$repo/ship/platform/windows" "$repo/disc" "$work/bin"
cp "$root/justfile" "$root/Makefile" "$repo/"
cp "$root/scripts/just.sh" "$root/scripts/device.sh" "$repo/scripts/"
mkdir -p "$repo/ship/platform/apple" "$repo/ship/platform/quest"
stub() {
  printf '#!/bin/sh\necho "%s $*"\n' "$2" >"$1"
  chmod +x "$1"
}
cp "$root/ship/platform/apple/data.sh" "$repo/ship/platform/apple/"
cat >"$repo/ship/platform/apple/setup.sh" <<'EOF'
apple_setup() { echo "apple_setup $1"; }
apple_select_xcode() { echo "apple_select_xcode $1"; }
EOF
stub "$repo/ship/platform/apple/pack-maps.sh" "pack-maps.sh"
stub "$repo/ship/platform/macos/install.sh" "macos/install.sh"
stub "$repo/ship/platform/tvos/build.sh" "tvos/build.sh"
stub "$repo/ship/platform/ios/build.sh" "ios/build.sh"
stub "$work/bin/cargo" "cargo"
# shellcheck disable=SC2016 # The fixture expands $1.
printf 'quest_setup() { echo "setup $1"; }\n' >"$repo/ship/platform/quest/setup.sh"
stub "$repo/ship/platform/quest/kit.sh" "quest/kit.sh"
stub "$repo/ship/platform/quest/build.sh" "quest/build.sh"
stub "$repo/ship/platform/quest/push-game.sh" "quest/push-game.sh"
cp "$root/ship/platform/quest/quest-tools.sh" "$repo/ship/platform/quest/"
(cd "$root/ship/platform/devtools" && go build -o "$repo/ship/platform/quest/h2quest-tools" ./cmd/h2quest-tools)
cat >"$work/bin/adb" <<'EOF'
#!/bin/sh
case "$*" in
  "-d get-serialno") echo SERIAL ;;
  "shell getprop ro.product.model") echo "${MODEL:-Quest 3}" ;;
  "shell pidof -s "*) [ -z "${CLOSED:-}" ] || exit 1; echo 321 ;;
  "logcat -d "*)
    echo "E AndroidRuntime: unrelated app error"
    echo "E AndroidRuntime: dlopen failed for libquest_host.so (__aarch64_cas4_acq_rel)" ;;
  "shell "*quest-launch.txt*)
    printf 'since=1000\npid=321\n%s\n' "${LAUNCH:-frame 1234}" ;;
  *) echo "adb ${ANDROID_SERIAL:-none} $*" ;;
esac
EOF
cat >"$work/bin/xcodebuild" <<'EOF'
#!/bin/sh
echo "xcodebuild $*"
case "$PWD" in
  */ios) product=H2iOS; sdk=iphoneos ;;
  *) product=H2TV; sdk=appletvos ;;
esac
app=DerivedData/Build/Products/Release-$sdk/$product.app
mkdir -p "$app/disc/maps" "$app/Frameworks/h2game.framework"
echo game > "$app/$product"
chmod +x "$app/$product"
if [ -z "$EXTERNAL" ]; then echo map > "$app/disc/maps/mainmenu.map"; fi
echo lib > "$app/Frameworks/h2game.framework/h2game"
EOF
printf '#!/bin/sh\necho com.example.signed\n' >"$work/bin/plutil"
chmod +x "$work/bin/"{adb,xcodebuild,plutil}
# xcrun: devicectl's device list (one paired Apple TV, one iPhone that is
# not reachable, one simulator), else print.
cat >"$work/bin/xcrun" <<'EOF'
#!/bin/sh
if [ "$1 $2 $3" = "devicectl list devices" ]; then
  while [ $# -gt 0 ]; do [ "$1" = --json-output ] && out=$2; shift; done
  cat >"$out" <<'JSON'
{"result": {"devices": [
 {"deviceProperties": {"name": "Living Room"}, "hardwareProperties": {"platform": "tvOS", "reality": "physical", "udid":"TV-ID"},
  "connectionProperties": {"pairingState": "paired", "tunnelState": "disconnected"}},
 {"deviceProperties": {"name": "Sim TV"}, "hardwareProperties": {"platform": "tvOS", "reality": "simulated"},
  "connectionProperties": {"pairingState": "paired", "tunnelState": "disconnected"}},
 {"deviceProperties": {"name": "Test phone"}, "hardwareProperties": {"platform":"iOS","deviceType":"iPhone","udid":"PHONE","reality":"physical"},
  "connectionProperties": {"pairingState":"paired","tunnelState":"connected"}},
 {"deviceProperties": {"name": "Old iPad"}, "hardwareProperties": {"platform": "iOS", "reality": "physical"},
  "connectionProperties": {"pairingState": "paired", "tunnelState": "unavailable"}}
]}}
JSON
  exit 0
fi
if [ "${FAIL_ISO:-}" = 1 ] && echo "$*" | grep -q '/Incoming/halo2.iso'; then
  echo "transfer interrupted"
  exit 1
fi
echo "xcrun $*"
EOF
chmod +x "$work/bin/xcrun"
printf 'MICROSOFT*XBOX*MEDIA' | dd of="$repo/disc/halo2.iso" bs=2048 seek=32 2>/dev/null
printf 'screen: test.screen\n' >"$repo/test.screen.yaml"
mkdir -p "$work/elsewhere"
: >"$work/elsewhere/pack.iso"

fails=0
# expect NAME WANT-SUBSTRING -- just ARGS...: runs just in the scratch repo
# and checks its combined output contains WANT.
expect() {
  local name=$1 want=$2 got rc=0
  shift 3
  got=$(cd "$repo" && env -u H2_XBOX -u H2_ISO -u H2_DISC -u H2_MAPPACK PATH="$work/bin:$PATH" "${RUNNER:-just}" "$@" 2>&1) || rc=$?
  if [[ "$got" == *"$want"* && "$rc" = "${EXPECTED_RC:-0}" && ( -z "${NOT_WANT:-}" || "$got" != *"$NOT_WANT"* ) ]]; then
    echo "ok   $name"
  else
    echo "FAIL $name: status $rc, wanted '$want' in:"
    printf '%s\n' "$got" | sed 's/^/     /'
    fails=$((fails + 1))
  fi
}
disc=$(cd "$repo/disc" && pwd -P)

expect "tvos defaults to the full disc" "tvos/build.sh $disc/halo2.iso --maps all" -- tvos
expect "module=skip keeps the framework" "tvos/build.sh $disc/halo2.iso --no-module" -- tvos module=skip
expect "maps=all without a map pack is the disc alone" "tvos/build.sh $disc/halo2.iso --maps all" -- tvos maps=all
expect "maps=all warns about size" "7 GB or more" -- tvos maps=all
expect "tvOS warns that Caches can be purged" "Caches, which tvOS may purge" -- tvos maps=all
: >"$repo/disc/mappack.iso"
expect "maps=all takes disc/mappack.iso" "tvos/build.sh $disc/halo2.iso --maps all --mappack $disc/mappack.iso" -- tvos maps=all
expect "maps=demo leaves the map pack out" "ios/build.sh $disc/halo2.iso --maps demo" -- ios maps=demo
expect "mappack= names another disc" "--mappack $(cd "$work/elsewhere" && pwd -P)/pack.iso" -- ios maps=all mappack="$work/elsewhere/pack.iso"
expect "mappack=off turns the map pack off" "no map pack disc" -- mappack=off ios maps=all
rm "$repo/disc/mappack.iso"
EXPECTED_RC=2 expect "iso= as a just variable" "no disc image at /none" -- iso=/none tvos
mv "$repo/disc/halo2.iso" "$work/halo2.iso"
EXPECTED_RC=2 expect "a missing disc says where to put it" "put yours at disc/halo2.iso" -- ios
mv "$work/halo2.iso" "$repo/disc/halo2.iso"
EXPECTED_RC=2 expect "bad maps value" "maps must be demo or all (also external on Apple), not 'some'" -- tvos maps=some
EXPECTED_RC=2 expect "bad module value" "module must be build or skip" -- ios module=no
EXPECTED_RC=2 expect "bare word" "expected key=value, not 'all'" -- tvos all
EXPECTED_RC=2 expect "unknown key" "unknown argument 'device'" -- tvos device=x
NOT_WANT="xcodebuild" expect "iOS setup skips signing" "apple_setup ios" -- ios-setup
NOT_WANT="xcodebuild" expect "tvOS setup skips signing" "apple_setup tvos" -- tvos-setup
expect "ordinary actions choose Xcode" "apple_select_xcode ios" -- iphone-run
expect "signed Apple build uses selected team" "-destination generic/platform=iOS -allowProvisioningUpdates DEVELOPMENT_TEAM=A123456789" -- ios team=A123456789
expect "install accepts team without config" "-destination id=TV-ID -allowProvisioningUpdates DEVELOPMENT_TEAM=A123456789" -- tvos-install team=A123456789
EXPECTED_RC=2 NOT_WANT="xcodebuild" expect "bad team refused" "10-character" -- tvos-install 'team=BAD X'
EXPECTED_RC=2 expect "team is Apple only" "unknown argument" -- quest team=A123456789
expect "Apple build does not require signing" "CODE_SIGNING_ALLOWED=NO" -- ipad
EXPECTED_RC=2 expect "install explains missing signing" "DEVELOPMENT_TEAM" -- tvos-install
printf 'DEVELOPMENT_TEAM = EXAMPLETEAM\n' >"$repo/ship/platform/apple/Local.xcconfig"
expect "team overrides local signing" "DEVELOPMENT_TEAM=B123456789" -- iphone-install team=B123456789
expect "install builds from scratch" "tvos/build.sh $disc/halo2.iso --maps all" -- tvos-install
expect "paired TV selected by UDID" "devicectl device install app --device TV-ID" -- tvos-install
expect "explicit name selects a unique UDID" "-destination id=TV-ID" -- tvos-install "device=Living Room"
EXPECTED_RC=2 expect "iPad install refuses phone" "no paired iOS device is available" -- ipad-install
expect "iPhone install" "devicectl device install app --device PHONE" -- iphone-install
expect "install launches signed identifier" "launch --device TV-ID com.example.signed" -- tvos-install
expect "debug uses the console" "launch --console --device TV-ID red.forbes.h2recomp.tv" -- tvos-debug
printf 'DEVELOPMENT_TEAM = X\nPRODUCT_BUNDLE_IDENTIFIER = com.example.tv // mine\n' >"$repo/ship/platform/tvos/Local.xcconfig"
expect "Local.xcconfig's bundle id wins" "TV-ID com.example.tv" -- tvos-run
EXTERNAL=1 expect "external build omits disc" "ios/build.sh $disc/halo2.iso --maps external" -- ios maps=external
EXTERNAL=1 expect "external install selects phone" "install app --device PHONE" -- iphone-install maps=external
EXPECTED_RC=1 NOT_WANT='device copy to' expect "Data refuses a non-disc" "XDVDFS" -- ios-data iso="$work/elsewhere/pack.iso"
expect "iPhone reload" "Library/Caches/H2Preview/ready" -- iphone-reload screen=test.screen.yaml
expect "tvOS reload" "Library/Caches/H2Preview/screen.yaml" -- tvos-reload screen=test.screen.yaml
EXPECTED_RC=2 expect "missing preview file" "screen=content/ui/screens" -- ios-reload
expect "iPhone data stages only inside Games" "Documents/Games/Incoming --remove-existing-content true" -- iphone-data
expect "tvOS data uses the cache" "Library/Caches/Games/Incoming/ready --remove-existing-content false" -- tvos-data
expect "Apple data imports extra discs" "/Incoming/h2data $disc/halo2.iso $disc/halo2.iso" -- ios-data halo1="$disc/halo2.iso" halo3="$disc/halo2.iso"
expect "Apple data imports offers" "pack-maps.sh $disc/halo2.iso" -- ios-data mappack="$work/elsewhere/pack.iso"
FAIL_ISO=1 EXPECTED_RC=1 NOT_WANT=/Incoming/ready expect "interrupted copy cannot publish" "transfer interrupted" -- ios-data
EXPECTED_RC=2 expect "Data refuses wrong family" "no paired iOS device" -- ipad-data
EXPECTED_RC=2 expect "external is Apple-only" "requires an Apple target" -- quest maps=external
expect "Quest data only" "quest/push-game.sh" -- quest-data
NOT_WANT="adb " expect "Portable VR viewer" "quest/kit.sh --viewer" -- quest-viewer-kit
NOT_WANT="adb " expect "Portable Quest kit" "quest/kit.sh" -- quest-kit
NOT_WANT="setup game" expect "Quest viewer setup omits Rust" "setup viewer" -- quest-viewer-setup
expect "Quest setup without a device" "setup game" -- quest-setup
expect "Quest viewer skips Rust" "setup viewer" -- quest-viewer
expect "Quest debug skips SDK" "setup adb" -- quest-debug
expect "Quest builds all content" "quest/build.sh --native $disc/halo2.iso --maps all" -- quest
expect "Quest install transfers files" "quest/push-game.sh --install" -- quest-install
expect "Quest install confirms first frame" "game frame in 1.23 s" -- quest-install
LAUNCH="failed 55" EXPECTED_RC=1 expect "Quest start error fails install" "startup or runtime error" -- quest-install
NOT_WANT="quest/build.sh" expect "Quest check skips the build" "game frame in 1.23 s" -- quest-check
RUNNER=make NOT_WANT="quest/push-game.sh" expect "make Quest check only reads" "App is running." -- quest-check device=second
EXPECTED_RC=2 expect "Quest check rejects ISO" "unknown argument" -- quest-check iso=bad
expect "Quest standalone launch" "adb SERIAL shell am start -W -n com.h2recomp.quest.game/android.app.NativeActivity" -- quest-run
expect "Quest viewer install" "adb second install -r ship/platform/quest/app/build/manual/h2quest.apk" -- quest-viewer-install device=second
expect "Quest debug follows the process" "adb SERIAL logcat --pid=321" -- quest-debug
CLOSED=1 NOT_WANT="unrelated app error" expect "Quest debug reads a closed app's linker failure" "__aarch64_cas4_acq_rel" -- quest-debug
EXPECTED_RC=2 expect "Quest viewer rejects game options" "unknown argument 'iso'" -- quest-viewer iso=bad
MODEL=Phone EXPECTED_RC=2 expect "refuse non-Quest devices" "not a Quest" -- quest-viewer-install
EXPECTED_RC=2 expect "xbox is guarded until merged" "ship/platform/xbox is not on this checkout yet" -- xbox
EXPECTED_RC=2 expect "xbox-deploy is guarded until merged" "ship/platform/xbox is not on this checkout yet" -- xbox-deploy ip=10.0.0.2
mkdir -p "$repo/ship/platform/xbox"
cp "$root/ship/platform/xbox/signing.sh" "$repo/ship/platform/xbox/"
stub "$repo/ship/platform/xbox/build.sh" "xbox/build.sh"
cat >>"$repo/ship/platform/xbox/build.sh" <<'EOF'
echo "keys=${H2_XBOX_KEYS:-default}"
EOF
# shellcheck disable=SC2016 # expanded by the stub
printf '#!/bin/sh\necho "deploy.sh to $H2_XBOX $*"\n' >"$repo/ship/platform/xbox/deploy.sh"
chmod +x "$repo/ship/platform/xbox/deploy.sh"
keys="$work/test keys"
mkdir "$keys"
H2_XBOX_KEYS=/default expect "Xbox preserves configured keys" "keys=/default" -- xbox
H2_XBOX_KEYS=/default expect "Xbox overrides keys" "keys=$keys" -- xbox keys="$keys"
EXPECTED_RC=2 expect "Xbox rejects relative folders" "absolute path" -- xbox keys=disc
echo test >"$keys/h2recomp.pfx"
EXPECTED_RC=2 expect "Xbox rejects partial signing folder" "empty folder" -- xbox keys="$keys"
echo test >"$keys/cert.pem"
echo test >"$keys/h2recomp.cer"
expect "Xbox install reuses signing folder" "keys=$keys" -- xbox-install ip=10.0.0.1 keys="$keys"
ln -s "$keys" "$work/link"
EXPECTED_RC=2 expect "Xbox rejects signing folder symlink" "symlink" -- xbox keys="$work/link/"
ln -s "$keys/cert.pem" "$keys/key.pem"
EXPECTED_RC=2 expect "Xbox rejects key symlink" "symlink" -- xbox keys="$keys"
git init -q "$work/git"
EXPECTED_RC=2 expect "Xbox keeps keys outside Git" "outside Git" -- xbox keys="$work/git"
for build in quest tvos ios xbox; do
  expect "$build optional discs" "--mappack $disc/halo2.iso --halo1 $disc/halo2.iso --halo3 $disc/halo2.iso" -- "$build" mappack="$disc/halo2.iso" halo1="$disc/halo2.iso" halo3="$disc/halo2.iso"
done
EXPECTED_RC=2 expect "external disallows extra discs" "extra discs require" -- ios maps=external halo1="$disc/halo2.iso"
EXPECTED_RC=2 expect "demo disallows extra discs" "extra discs require" -- quest maps=demo halo3="$disc/halo2.iso"
EXPECTED_RC=2 expect "relative extra disc rejected" "absolute paths" -- xbox halo3=disc/halo2.iso
stub "$repo/ship/platform/xbox/xbox.sh" "xbox.sh"
expect "Xbox defaults to full disc" "xbox/build.sh $disc/halo2.iso --maps all" -- xbox
expect "Xbox install deploys" "deploy.sh to 10.0.0.2" -- xbox-install ip=10.0.0.2
expect "Xbox preview" "xbox.sh reload test.screen" -- xbox-reload screen=test.screen.yaml ip=10.0.0.2
expect "Xbox launch" "xbox.sh launch" -- xbox-run ip=10.0.0.2
expect "Xbox diagnostics" "xbox.sh debug" -- xbox-debug ip=10.0.0.2
expect "xbox runs build.sh once merged" "xbox/build.sh $disc/halo2.iso --no-module" -- xbox module=skip
expect "xbox maps=all without a map pack is the disc alone" "xbox/build.sh $disc/halo2.iso --maps all" -- xbox maps=all
: >"$repo/disc/mappack.iso"
expect "xbox maps=all takes disc/mappack.iso" "xbox/build.sh $disc/halo2.iso --maps all --mappack $disc/mappack.iso" -- xbox maps=all
expect "xbox warns that the map pack is copied" "copied into LocalState" -- xbox maps=all
expect "xbox maps=demo leaves the map pack out" "xbox/build.sh $disc/halo2.iso" -- xbox maps=demo
rm "$repo/disc/mappack.iso"
expect "xbox-deploy passes ip= as H2_XBOX" "deploy.sh to 10.0.0.2" -- xbox-deploy ip=10.0.0.2
EXPECTED_RC=2 expect "xbox-deploy needs an address" "no console address" -- xbox-deploy
expect "mac-install packages a reference to the selected disc" "macos/install.sh $disc/halo2.iso" -- mac-install
expect "mac builds with h2 build" "cargo h2 build $disc/halo2.iso" -- mac
play_cargo="cargo run --profile play -p cli --bin h2 -q"
expect "mac-play defaults to the play profile" "$play_cargo -- play $disc/halo2.iso" -- mac-play
pack=$(cd "$work/elsewhere" && pwd -P)/pack.iso
expect "mac-play imports a map pack kept elsewhere with the same profile" \
  "$play_cargo -- import-mappack $pack --disc $disc/halo2.iso"$'\n'"$play_cargo -- play $disc/halo2.iso" \
  -- mac-play mappack="$pack"
dev_cargo="cargo run --profile dev -p cli --bin h2 -q"
expect "mac-play uses the dev profile for import and play" \
  "$dev_cargo -- import-mappack $pack --disc $disc/halo2.iso"$'\n'"$dev_cargo -- play $disc/halo2.iso" \
  -- mac-play profile=dev mappack="$pack"
: >"$disc/other.iso"
expect "mac-play passes the chosen profile, perf, timings, disc and image output" \
  "cargo run --profile release -p cli --bin h2 --features perf --timings -- play $disc/other.iso --out $work/image" \
  -- mac-play profile=release perf=on timings=on iso="$disc/other.iso" out="$work/image"

RUNNER="make" EXPECTED_RC=2 expect "make rejects misspelled destination" "Unknown device option" -- tvos-install devce=TV
RUNNER="make" expect "make iPad setup" "apple_setup ios" -- ipad-setup
RUNNER="make" expect "make Apple install keeps spaces" "-destination id=TV-ID -allowProvisioningUpdates DEVELOPMENT_TEAM=A123456789" -- tvos-install 'device=Living Room' team=A123456789
RUNNER="make" expect "make viewer skips Rust" "setup viewer" -- quest-viewer-setup
RUNNER="make" expect "make Quest keeps content" "--halo1 $disc/halo2.iso" -- quest halo1="$disc/halo2.iso"
RUNNER="make" expect "make Xbox debug" "xbox.sh debug" -- xbox-debug ip=10.0.0.2
if [ "$fails" -ne 0 ]; then
  echo "just_test: $fails failed"
  exit 1
fi
echo "just_test: all passed"
