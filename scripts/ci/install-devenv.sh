#!/bin/sh
# Installs the pinned devenv onto PATH for a CI job
# (.github/workflows/buck.yml): DEVENV_NIXPKGS is a nixpkgs commit whose
# devenv is the version devenv.yaml requires and is in cache.nixos.org.
# With no build jobs Nix only downloads: a commit with no prebuilt devenv
# fails after the retries, naming what it would have had to compile.
set -eu
: "${DEVENV_NIXPKGS:?}"
# Retry transient Nix cache and GitHub download failures, keeping the pin.
for attempt in 1 2 3; do
    if nix profile install --max-jobs 0 "github:NixOS/nixpkgs/$DEVENV_NIXPKGS#devenv"; then
        break
    fi
    [ "$attempt" -lt 3 ] || exit 1
    sleep "$((attempt * 5))"
done
devenv version
