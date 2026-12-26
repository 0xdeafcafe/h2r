#!/bin/sh
# Installs the pinned devenv onto PATH for a CI job
# (.github/workflows/buck.yml): DEVENV_NIXPKGS is a nixpkgs commit whose
# devenv is the version devenv.yaml requires and is in cache.nixos.org.
# With no build jobs Nix only downloads: a commit with no prebuilt devenv
# fails here at once, naming what it would have had to compile.
set -eu
: "${DEVENV_NIXPKGS:?}"
nix profile install --max-jobs 0 "github:NixOS/nixpkgs/$DEVENV_NIXPKGS#devenv"
devenv version
