# guest-callback

Shared guest calling convention for native Rust callbacks. Its only
dependency is [runtime](../runtime/).

## Where it sits

Screen, physics, collision and boot adapters use the same checked operations.
The adapters own the guest addresses and select instructions. This
package has no knowledge of the executable or application profiles.

## Layout

`src/lib.rs` defines the `Memory` interface and its implementation for
`Guest`. It also provides stack operations, arithmetic flags, fingerprint
helpers and SIMD exception delivery. A test double can implement the
same interface to record writes or model aliases.

## Tests

Run `scripts/agent-build cargo xtask test -p guest-callback`. For comparisons
with the original instructions, run the tests in the consuming package.

## Entry points

`src/site.rs` defines a `Family` of handlers and their guest targets.
Installation checks the whole selection before publishing any entries.
`Site::invoke` releases the guest memory borrow before reporting a divide
error, a protection fault, an SSE or x87 exception, or an unmodelled stop.
For `rdtsc` a handler returns `READ_TSC`; the adapter reads the counter
with memory released and continues the handler after the instruction.
The [comparison harness](../callback-tests/) uses the same installer.
