#!/usr/bin/env bash
# Builds the README's 1600x500 and 3200x1000 headers and its 1280x720
# looping gameplay WebP. Uses HUD-less clips from readme-video.sh when
# available, with readme-screenshots.sh JPEGs filling in missing levels.
# Each mix-* clip (readme-video.sh's mix scenes) becomes its own 640x360
# looping mix-*.webp instead, for the README's "Mix and match" section,
# and the daynight clip the 1280x720 daynight.webp at the README's top, a
# day that loops on itself. --clips-only writes just those and leaves the
# headers and montage alone.
#
#   scripts/readme-art.sh [--frames <dir>] [--src <dir>] [--dest <dir>] [--header <n>]
#                         [--master <dir>] [--clips-only]
#
# Still sources default to docs/images/readme, frames to <src>/frames and
# output to <src>. The header takes the first three levels by default.
# The work is `scripts/agent-drive readme-art` (Go), which needs cwebp and
# img2webp (brew install webp).
# --master also requires ffmpeg with libx265 and writes MP4s outside git.
# Commit only the output WebPs under docs/images/** in Git LFS.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
exec "$root/scripts/agent-drive" readme-art --src "$root/docs/images/readme" "$@"
