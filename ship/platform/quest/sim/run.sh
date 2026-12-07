#!/bin/zsh
# (`questsim hands` prints the pose post's hands and pad.)
# ship/platform/quest/sim/run.sh <outdir> [yaw...]: one frame of the running game's immersive
# eye stream (H2_HEAD_POSE=8771, /eyes?profile=immersive, as the app asks)
# through the Quest app's submission: an immersive picture shows each eye's
# rect blit, a floating one the screen's geometry, per head yaw.
set -e
out=$1; shift; mkdir -p $out
here=${0:A:h}
clang -O2 -o $out/questsim $here/questsim.c $here/../app/src/main/cpp/xrmath.c $here/../app/src/main/cpp/record.c $here/../app/src/main/cpp/pose.c -lm
curl -s -m 3 http://127.0.0.1:${H2_HEAD_POSE:-8771}/eyes?profile=immersive -o $out/eyes.chunked || true
# curl undoes the chunked framing: the body is the Annex-B stream
mv $out/eyes.chunked $out/eyes.h264
ffmpeg -loglevel error -y -f h264 -i $out/eyes.h264 -frames:v 1 $out/frame.ppm
for yaw in ${@:-0}; do
  $out/questsim $out/frame.ppm $out/eyes-yaw$yaw.ppm $yaw 0 $out/eyes.h264
  ffmpeg -loglevel error -y -i $out/eyes-yaw$yaw.ppm $out/eyes-yaw$yaw.png
  echo $out/eyes-yaw$yaw.png
  # a stream with the HUD layer: its canvas, written beside the eye images
  if [ -f $out/eyes-yaw$yaw-hud.pam ]; then
    ffmpeg -loglevel error -y -i $out/eyes-yaw$yaw-hud.pam $out/eyes-yaw$yaw-hud.png
    echo $out/eyes-yaw$yaw-hud.png
  fi
done
