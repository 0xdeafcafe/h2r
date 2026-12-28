#!/usr/bin/env bash
set -euo pipefail
case $1 in
    studio)
        cargo check --locked -p studio --bin h2studio
        cargo check --locked -p studio --no-default-features --features web,web-screens
        ;;
    ios)
        xcrun --sdk iphoneos swiftc -typecheck \
            -target arm64-apple-ios17.0 -swift-version 5 \
            -import-objc-header ship/platform/ios/H2iOS/H2iOS-Bridging-Header.h \
            ship/platform/ios/H2iOS/*.swift ship/platform/apple/*.swift
        ;;
    *) exit 2 ;;
esac
