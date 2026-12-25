# screen-bridge

Native handlers for menus, dialogs, player lists, squad and playlist browsers,
message screens and UI destruction. Each module owns its entry points,
continuations, guest calls and fixtures.

## Where it sits

[Boot](../../apps/boot/README.md) reads `FAMILIES` to build the image plan.
It passes the selected addresses, a byte reader and the runtime dispatch
table to `Family::install`. The package checks each fingerprint before
installing the handler. Its production dependencies are `runtime`,
[`guest-callback`](../../runtime/guest-callback/README.md) and `anyhow`.

## Layout

| File | Responsibility |
|---|---|
| `src/lib.rs` | Family catalogue and installation |
| `src/callback_abi.rs` | Screen entry descriptors and instruction-level fault reporting |
| `src/harness.rs` | Shared fixtures and comparisons at calls, tail jumps and returns |
| `src/pause.rs` and `src/pause/tests.rs` | Example of a screen and its fixtures |
| `src/destructors.rs` | Table of array and element destructors |

For another screen, declare the module and add its `screens!` row in
`FAMILIES`. Put call destinations in `CALLEES` and pointers handed to
other code in `REFERENCES`. Supply the initial state and callee responses
through `harness::Fixture`. Record the independent function and byte
counts in `boot/src/registration/tests.rs`.

## Tests

Run `scripts/agent-build cargo xtask test --disc -p screen-bridge` for the
package and its retail comparisons. Run the boot registration tests when
the selected entries, continuations or retained targets change.
