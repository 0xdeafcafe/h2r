#!/bin/bash
# Finder entry point included with the standalone kit. Read-only on Quest.
set -euo pipefail
root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
source "$root/setup.sh"
quest_setup adb
exec "$root/quest-tools.sh" check-launch
