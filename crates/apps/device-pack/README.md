# device-pack

The build Mac uses the Rust binary to pack the selected disc files, boot
analysis and a clang module for Quest, iOS, tvOS or Xbox. The device host
uses the library for the same module names, instruction sites and file
layout. Keep the desktop game and fast compiler out of this dependency tree.

Use the [root recipes](../../../docs/apps/cli/building.md#device-packaging).
Run `cargo xtask test -p device-pack` for file and stamp checks.
