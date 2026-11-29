# The retail image through the wasm tier, on the host

2026-11-29, commit `b7fdef550` (branch of the join, merged on master). The retail
`default.xbe` lifted by `wasmgen::lift_xbe` (lenient, the image entries) and
run in wasmi with every import served by the web runtime's helpers
(`crates/runtime/web-runtime/tests/retail_boot.rs`), on an M-series Mac,
release build.

How to reproduce: build the test binary (`cargo build --release -p
web-runtime --tests`), then run it with `H2_ISO=<your halo2.iso>` and
`--ignored --nocapture retail_boot`.

| Measure | Value |
|---|---|
| Functions lifted | 18,777 of 18,777, 0 stubbed |
| Lift | 8.2 s: analyse 7.0 s, lift 0.1 s, plan 0.6 s, lower and encode 0.3 s |
| Module | 136.4 MB; 18,984 entries, 64,147 resumes |
| Validate and instantiate (wasmi) | 0.9 s |
| Run | 569 handler calls, 59 ticks, 0 presents; 3,094 guest writes and 2,885 reads through imports |
| Stop | thread 2 at kernel ordinal 196, `NtDeviceIoControlFile`, code `0x70000` (the disk geometry request), which the web storage does not answer |

The analysis dominates the lift. The module's size is the next cost for a
browser: a tab compiles it before it runs.
