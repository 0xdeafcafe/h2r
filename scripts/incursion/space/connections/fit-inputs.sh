#!/bin/sh
set -eu
: "${RUSH_KEEP:?}" "${TMPDIR:?}"
if [ "$#" -ne 1 ]; then echo "usage: $0 halo1|halo2|halo3" >&2; exit 2; fi
export GO111MODULE=off GOCACHE="${GOCACHE:-$TMPDIR/train-gocache}"
exec go run "$(dirname "$0")/main.go" -game "$1" -fit-inputs
