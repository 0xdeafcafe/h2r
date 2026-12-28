#!/usr/bin/env bash
# Shared by the root just recipes and Studio. All user values stay arguments.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/just.sh
case "$1" in ios|iphone|ipad|tvos) . ship/platform/apple/setup.sh ;; esac
target=$1
action=$2
shift 2
if [ "$target" = quest ] && [ "$(uname -s)" != Darwin ]; then
  # Elsewhere than on a Mac the Quest's recipes are `cargo xtask device`,
  # which needs no Homebrew (docs/apps/device-play/device-play.md).
  headset=quest
  rest=()
  for arg in "$@"; do
    case "$arg" in device=*) headset=${arg#device=} ;; *) rest+=("$arg") ;; esac
  done
  case "$action" in
    setup) exec cargo xtask device setup quest tools ;;
    build) exec cargo xtask device build quest "${rest[@]}" ;;
    install|run) exec cargo xtask device play "$headset" "${rest[@]}" stay=0 ;;
    debug) exec cargo xtask device play "$headset" "${rest[@]}" ;;
    *) h2_die "quest $action needs a Mac" ;;
  esac
fi
device=
selector=device
ip=${H2_XBOX:-}
maps=all
module=build
family=
team=
keys=
halo1=
halo3=
custom=
customdata=
case "$target" in
  ios|iphone|ipad)
    if [ "$target" != ios ]; then family=$target; fi
    target=ios; platform=iOS; product=H2iOS; sdk=iphoneos; bundle=red.forbes.h2recomp.ios ;;
  tvos) platform=tvOS; product=H2TV; sdk=appletvos; bundle=red.forbes.h2recomp.tv ;;
  xbox) h2_xbox; selector=ip ;;
  quest) bundle=com.h2recomp.quest.game ;;
  quest-viewer) bundle=com.h2recomp.quest ;;
  *) h2_die "unknown device target $target" ;;
esac

case "$action" in
  setup)
    [ "$target" != xbox ] || h2_die "setup requires Apple or Quest"
    h2_args "" "$@" ;;
  build|install|kit)
    if [ "$action" = kit ] && [[ "$target" != quest* ]]; then h2_die "kit requires Quest"; fi
    allowed=
    if [ "$action" = install ]; then allowed=$selector; fi
    case "$target" in
      ios|tvos) allowed="$allowed iso mappack halo1 halo3 custom customdata maps module team" ;;
      xbox) allowed="$allowed iso mappack halo1 halo3 custom customdata maps module keys" ;;
      quest) allowed="$allowed iso mappack halo1 halo3 custom customdata maps" ;;
    esac
    h2_args "$allowed" "$@"
    if [ -n "$team" ]; then
      [[ "$team" =~ ^[A-Z0-9]{10}$ ]] || h2_die "team must be a 10-character Apple team ID (A-Z, 0-9)"
    fi
    if [ -n "$keys" ]; then
      [[ "$keys" = /* && -d "$keys" ]] || h2_die "keys must be an absolute path to a signing folder"
      . ship/platform/xbox/signing.sh
      xbox_check_signing_dir "$keys"
      export H2_XBOX_KEYS="$keys"
    fi
    if [ "$target" != quest-viewer ]; then
      h2_build_args
      if [ "$maps" != all ]; then
        for arg in "$@"; do
          case "$arg" in halo1=*|halo3=*|mappack=*|custom=*) h2_die "extra discs and custom maps require maps=all" ;; esac
        done
        mappack=
      else
        h2_mappack
        if [ -n "$mappack" ]; then build_args+=(--mappack "$mappack"); fi
        if [ -n "$halo1" ]; then build_args+=(--halo1 "$halo1"); fi
        if [ -n "$halo3" ]; then build_args+=(--halo3 "$halo3"); fi
        if [ -n "$custom" ]; then build_args+=(--custom-data "$customdata" --custom "$custom"); fi
      fi
      h2_iso
    fi ;;
  reload)
    [[ "$target" != quest* ]] || h2_die "screen reload requires Apple or Xbox"
    screen=
    h2_args "$selector screen" "$@"
    [ -f "$screen" ] && [[ "$screen" = *.yaml ]] || h2_die "pass screen=content/ui/screens/NAME.yaml"
    screen=$(h2_abs "$screen")
    name=$(basename "$screen" .yaml)
    [[ "$name" =~ ^[a-zA-Z0-9_-][a-zA-Z0-9_.-]*$ && "$name" != *..* && ${#name} -le 128 ]] ||
      h2_die "invalid screen name"
    size=$(wc -c < "$screen")
    (( size > 0 && size + ${#name} + 1 <= 1048576 )) || h2_die "empty screen or over 1 MiB" ;;
  check)
    [ "$target" = quest ] || h2_die "check requires standalone Quest"
    h2_args "device" "$@" ;;
  run|debug) h2_args "$selector" "$@" ;;
  data)
    case "$target" in
      quest) h2_args "device" "$@" ;;
      ios|tvos) h2_args "device iso mappack halo1 halo3 custom customdata" "$@"; h2_iso; h2_mappack ;;
      *) h2_die "data requires an Apple or standalone Quest target" ;;
    esac ;;
  *) h2_die "unknown device action $action" ;;
esac

for disc in "$halo1" "$halo3"; do
  if [ -n "$disc" ]; then
    [[ "$disc" = /* && -f "$disc" ]] || h2_die "halo1 and halo3 require absolute paths to ISO files"
  fi
done
# Custom maps: package names under <customdata>/maps, made or imported in
# Studio (ship/platform/pack-content.sh carries them).
if [ -n "$custom" ]; then
  [[ "$custom" =~ ^[A-Za-z0-9_-]{1,64}(,[A-Za-z0-9_-]{1,64})*$ ]] ||
    h2_die "custom takes map package names (letters, digits, _ and -) separated by commas"
  [[ ",$custom," != *,cache,* ]] || h2_die "cache is not a custom map"
  [[ "$customdata" = /* && -d "$customdata/maps" ]] ||
    h2_die "custom needs customdata=, the absolute data root whose maps folder holds them"
elif [ -n "$customdata" ]; then
  h2_die "customdata only goes with custom="
fi

if [ "$target" = xbox ]; then
  if [ "$action" != build ]; then
    [ -n "$ip" ] || h2_die "no console address: pass ip=ADDRESS or set H2_XBOX"
    export H2_XBOX="$ip"
  fi
  case "$action" in
    reload) exec ship/platform/xbox/xbox.sh reload "$name" "$screen" ;;
    run) exec ship/platform/xbox/xbox.sh launch ;;
    debug) exec ship/platform/xbox/xbox.sh debug ;;
  esac
  h2_size_warning xbox
  ship/platform/xbox/build.sh "$iso" "${build_args[@]}"
  [ "$action" = install ] || exit 0
  exec ship/platform/xbox/deploy.sh
fi

if [[ "$target" == quest* ]]; then
  dir=ship/platform/quest
  # shellcheck source=ship/platform/quest/setup.sh
  . "$dir/setup.sh"
  case "$action" in
    setup|build|install|kit)
      if [ "$target" = quest ]; then quest_setup game; else quest_setup viewer; fi
      if [ "$action" = setup ]; then echo "Quest tools ready"; exit 0; fi ;;
    *) quest_setup adb ;;
  esac
  if [ "$action" != build ] && [ "$action" != kit ]; then
    serial=${device:-${ANDROID_SERIAL:-}}
    if [ -z "$serial" ]; then
      serial=$(adb -d get-serialno) || h2_die "connect one authorised Quest over USB or use device=SERIAL"
    fi
    [ -n "$serial" ] && [ "$serial" != unknown ] || h2_die "no authorised Quest"
    export ANDROID_SERIAL="$serial"
    case "$(adb shell getprop ro.product.model)" in
      *Quest*) ;;
      *) h2_die "the selected device is not a Quest" ;;
    esac
  fi
  if [ "$action" = check ]; then exec "$dir/quest-tools.sh" check-launch; fi
  if [ "$action" = data ]; then exec "$dir/push-game.sh"; fi
  if [ "$action" = debug ]; then
    pid=$(adb shell pidof -s "$bundle" | tr -d '\r') || pid=
    if [[ $pid =~ ^[0-9]+$ ]]; then
      exec adb logcat --pid="$pid" -v threadtime
    fi
    # A native loader failure ends the process before a live log can attach.
    # Leave the buffers intact and show only lines identifying this app.
    echo "App closed. Recent Quest launch and crash messages:"
    adb logcat -d -b main -b system -b crash -v threadtime \
      h2quest:V AndroidRuntime:E linker:E libc:F DEBUG:F ActivityManager:I '*:S' |
      awk -v pkg="$bundle" 'index($0, pkg) || /h2quest[ :]|lib(h2quest|quest_host|h2game)\.so/ {print; found=1}
        END {if (!found) print "No matching messages retained. Launch the app and try again."}' |
      tail -n 80
    exit 0
  fi
  if [ "$action" != run ]; then
    if [ "$target" = quest ]; then
      "$dir/build.sh" --native "$iso" "${build_args[@]}"
      if [ "$action" = kit ]; then exec "$dir/kit.sh"; fi
      [ "$action" = install ] || exit 0
      "$dir/push-game.sh" --install
      adb shell am start -W -n "$bundle/android.app.NativeActivity"
      exec "$dir/quest-tools.sh" check-launch --after-install
    else
      "$dir/build.sh"
      if [ "$action" = kit ]; then exec "$dir/kit.sh" --viewer; fi
      [ "$action" = install ] || exit 0
      adb install -r "$dir/app/build/manual/h2quest.apk"
    fi
  fi
  exec adb shell am start -W -n "$bundle/android.app.NativeActivity"
fi

dir=ship/platform/$target
if [ "$action" = setup ]; then apple_setup "$target"; exit 0; fi
apple_select_xcode "$target"
if [ "$action" != build ]; then h2_device "$platform" "$family"; fi
if [ "$action" = reload ]; then
  id=$(h2_bundle_id "$dir" "$bundle")
  stage=$(mktemp -d "${TMPDIR:?}/h2-screen.XXXXXXXX")
  trap 'rm -rf "$stage"' EXIT
  { printf '%s\n' "$name"; cat "$screen"; } >"$stage/screen.yaml"
  : >"$stage/ready"
  for file in screen.yaml ready; do
    xcrun devicectl device copy to --device "$device" --domain-type appDataContainer \
      --domain-identifier "$id" --source "$stage/$file" --destination "Library/Caches/H2Preview/$file"
  done
  echo "Sent $name for validation. Check the app console and reopen the screen in the running game."
  exit 0
fi
if [ "$action" = data ]; then
  id=$(h2_bundle_id "$dir" "$bundle")
  exec ship/platform/apple/data.sh "$target" "$device" "$id" "$iso" "$mappack" "$halo1" "$halo3" "$customdata" "$custom"
fi
if [ "$action" = debug ] || [ "$action" = run ]; then
  id=$(h2_bundle_id "$dir" "$bundle")
  if [ "$action" = debug ]; then
    exec xcrun devicectl device process launch --console --device "$device" "$id"
  fi
  exec xcrun devicectl device process launch --device "$device" "$id"
fi
h2_size_warning "$target"
if [ "$action" = install ]; then
  if [ -z "$team" ] && ! grep -Eq '^[[:space:]]*DEVELOPMENT_TEAM[[:space:]]*=[[:space:]]*[A-Z0-9]+' "$dir/Local.xcconfig" 2>/dev/null &&
     ! grep -Eq '^[[:space:]]*DEVELOPMENT_TEAM[[:space:]]*=[[:space:]]*[A-Z0-9]+' ship/platform/apple/Local.xcconfig 2>/dev/null; then
    h2_die "pass team=YOUR_TEAM_ID or set DEVELOPMENT_TEAM = YOUR_TEAM_ID in ship/platform/apple/Local.xcconfig for signing"
  fi
  signing=(-destination "id=$device" -allowProvisioningUpdates)
elif [ -n "$team" ]; then
  signing=(-destination "generic/platform=$platform" -allowProvisioningUpdates)
else
  signing=(-destination "generic/platform=$platform" CODE_SIGNING_ALLOWED=NO)
fi
if [ -n "$team" ]; then signing+=("DEVELOPMENT_TEAM=$team"); fi
"$dir/build.sh" "$iso" "${build_args[@]}"
cd "$dir"
app=DerivedData/Build/Products/Release-$sdk/$product.app
# Xcode's incremental directory copy can leave assets from a larger build.
# Only reset generated resources inside this target, before signing.
if [ "$maps" != all ]; then rm -rf "$app/disc"; fi
rm -rf "$app/bootcache/h2data"
xcodebuild -quiet -project "$product.xcodeproj" -scheme "$product" -configuration Release \
  "${signing[@]}" -derivedDataPath DerivedData build
[ -x "$app/$product" ] && [ -s "$app/Frameworks/h2game.framework/h2game" ] ||
  h2_die "incomplete app at $PWD/$app"
if [ "$maps" = external ]; then
  [ -z "$(find "$app/disc" "$app/bootcache/h2data" -type f -print -quit 2>/dev/null)" ] ||
    h2_die "external app still contains disc data"
else
  [ -s "$app/disc/maps/mainmenu.map" ] || h2_die "missing menu in $PWD/$app"
fi
echo "Built $PWD/$app"
[ "$action" = install ] || exit 0
id=$(plutil -extract CFBundleIdentifier raw -o - "$app/Info.plist")
xcrun devicectl device install app --device "$device" "$app"
exec xcrun devicectl device process launch --device "$device" "$id"
