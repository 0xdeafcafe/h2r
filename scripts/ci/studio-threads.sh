#!/usr/bin/env bash
# Cargo's compiler wrapper in the Linux checks: Studio's crate, by far the
# largest, is read and checked by four threads of rustc, and every other
# crate goes to sccache. The switch is not stable yet, so only that one call
# may use it (docs/dev/build-speed.md, "CI").
#
# The crate and its tests are two builds of it. Side by side they fill the
# runner's memory and GitHub loses the machine, so one waits for the other.
set -euo pipefail
if [[ " $* " == *' --crate-name studio '* ]]; then
    keep=${RUNNER_TEMP:-/tmp}
    measure=()
    if [[ -x /usr/bin/time ]]; then
        measure=(/usr/bin/time -a -o "$keep/studio-memory.txt" -f 'studio: %M KB at most, %e s')
    fi
    export RUSTC_BOOTSTRAP=1
    exec flock "$keep/studio.lock" "${measure[@]}" "$@" -Zthreads=4
fi
exec sccache "$@"
