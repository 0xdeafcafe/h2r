#!/bin/sh
# ship/platform/tvos/build.sh /abs/path/to/disc/halo2.iso [--no-module] [--maps demo|all|external] [--mappack ISO]
# Fills ship/platform/tvos/build/ for H2TV.xcodeproj; see ship/platform/apple/build.sh.
exec "$(cd "$(dirname "$0")" && pwd)/../apple/build.sh" tvos "$@"
