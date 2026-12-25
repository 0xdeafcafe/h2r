# callback-tests

Test support for native callbacks. Packages use this as a development
dependency. The original code runs only in the comparison process.

`compare` installs one native entry at a time. A `Fixture` supplies the
memory ranges, the initial state for each case and the behaviour of callees.
The same stand-ins handle calls and tail jumps from both implementations.
At each boundary the test compares CPU state and the listed memory ranges.
It checks that every declared return address is reached.

A body with `rdtsc` needs cases that reach each one. No guest clock is
installed: both sides restore the counter to the same value for each case,
and the test compares what is left of it.

The fixture also checks the executable fingerprint, discovery targets and
call return addresses. Use separate tests for cases expected to fault.
See [pause screens](../../engine/screen-bridge/src/pause/tests.rs) and
[world listeners](../../engine/physics-bridge/src/listeners/tests.rs).

For a call proven unreachable, `compare_with_resume` first checks the
ordinary cases against every other return. It then runs the saved frame
directly through both the original and the registered continuation.
The fixture supplies the evidence for why the original call cannot run.
