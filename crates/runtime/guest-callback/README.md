# guest-callback

Shared guest calling convention for native Rust callbacks. Its only
dependency is [runtime](../runtime/).

## Where it sits

Screen, collision and boot adapters use the same checked operations.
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
