#!/usr/bin/env bash
# Cargo's compiler wrapper in the Linux checks: Studio's crate, by far the
# largest, is read and checked by four threads of rustc, and every other
# crate goes to sccache. The switch is not stable yet, so only that one call
# may use it (docs/dev/build-speed.md, "CI").
#
# The crate and its tests are two builds of it. Side by side they fill the
# runner's memory and GitHub loses the machine, so one waits for the other.
# Without incremental compilation rustc cuts a crate in 16, and holds several
# of those at once beside all it knows of the crate: 256 are small ones.
set -euo pipefail
if [[ " $* " == *' --crate-name studio '* ]]; then
    keep=${RUNNER_TEMP:-/tmp}
    measure=()
    if [[ -x /usr/bin/time ]]; then
        measure=(/usr/bin/time -a -o "$keep/studio-memory.txt" -f 'studio: %M KB at most, %e s')
    fi
    export RUSTC_BOOTSTRAP=1
    exec flock "$keep/studio.lock" "${measure[@]}" "$@" -Zthreads=4 -Ccodegen-units=256
fi
exec sccache "$@"
