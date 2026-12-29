#!/usr/bin/env bash
# Cargo's compiler wrapper in the Linux checks: Studio's crate, by far the
# largest, is read and checked by four threads of rustc, and every other
# crate goes to sccache. The switch is not stable yet, so only that one call
# may use it (docs/dev/build-speed.md, "CI").
set -euo pipefail
if [[ " $* " == *' --crate-name studio '* ]]; then
    RUSTC_BOOTSTRAP=1 exec "$@" -Zthreads=4
fi
exec sccache "$@"
