#!/bin/zsh
# ship/platform/quest/shot.sh <dir> [name]: a screenshot of what the headset
# shows, pulled into <dir> (created if needed) as <name>.jpg (default
# shot-<time>.jpg), and its path printed.
#
# The headset's own capture service (com.oculus.metacam) takes the picture,
# the compositor's view of both eyes with the app's layers on it, the one
# the user sees. It writes into /sdcard/Oculus/Screenshots; this waits for
# a file newer than the request and pulls it. Ground truth for the stream's
# colour and sharpness against the test card (`h2 agent head.testcard
# '{"on":true}'`, docs/extensions/game/vr-head-look.md, "Colour and the
# test card"). One headset on adb (or ANDROID_SERIAL set).
set -e
dir=${1:?usage: shot.sh <dir> [name]}
name=${2:-shot-$(date +%H%M%S)}
mkdir -p "$dir"
shots=/sdcard/Oculus/Screenshots

before=$(adb shell "ls -t $shots 2>/dev/null | head -1" | tr -d '\r')
adb shell am startservice -n com.oculus.metacam/.capture.CaptureService \
  -a TAKE_SCREENSHOT -e exitOnComplete true >/dev/null

# The capture takes a moment; a bounded loop, not an open wait.
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  sleep 0.5
  latest=$(adb shell "ls -t $shots 2>/dev/null | head -1" | tr -d '\r')
  if [ -n "$latest" ] && [ "$latest" != "$before" ]; then
    adb pull "$shots/$latest" "$dir/$name.jpg" >/dev/null
    echo "$dir/$name.jpg"
    exit 0
  fi
done
echo "shot.sh: no new screenshot in $shots after 10 s (headset awake? metacam present?)" >&2
exit 1
