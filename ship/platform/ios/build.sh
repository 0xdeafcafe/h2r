#!/bin/sh
# ship/platform/ios/build.sh /abs/path/to/disc/halo2.iso [--no-module] [--maps demo|all|external] [--mappack ISO]
# Fills ship/platform/ios/build/ for H2iOS.xcodeproj; see ship/platform/apple/build.sh.
exec "$(cd "$(dirname "$0")" && pwd)/../apple/build.sh" ios "$@"
