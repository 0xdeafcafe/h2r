# recomp

Build and load. The XBE is lifted, emitted and compiled into one host
module; this crate holds the build stamp, loads the module with the boot
bridge, and runs the interpreter for what the module leaves out (x87 and
SSE paths, fallbacks). `boot` re-exports it, so `boot::build`,
`boot::tier` and `boot::load_module` resolve here.

## Where it sits

Domain `runtime`; it depends on `analyze`, `lift`, `ir`, `emit`, `x87`,
`lifted`, `runtime`, `xbe` and `xiso`, and on `clif` behind a feature.
`clif` and `libloading` are native only: loading code is a host service,
and on wasm32 the module is the page's lifted wasm module, which
`web-runtime` registers ([docs/runtime/web-runtime/wasm32-port.md](../../../docs/runtime/web-runtime/wasm32-port.md),
"Host services"). `boot` and `game` use it. The retail image's hooked
render sites come from the composition root (`register_retail_entries`,
called by `boot::register_image_entries`), not from a hooking crate.

## Layout

- `src/tier.rs`: the tiers and the clang build.
- `src/native_load.rs`: the module opened as a dylib, its bridge installed
  and its rows registered (`load_module`); not on wasm32.
- `src/web_load.rs`: wasm32's `Module` and `load_module`, through the
  loader the browser installs (`set_loader`).
- `src/shim.rs`: the boot bridge the module is loaded with.
- `src/fallback.rs`, `src/x87.rs`, `src/sse.rs`: the interpreter for what
  the module leaves out.
- `src/host_coverage.rs`, `src/host_report.rs`: what the module covers.

## Features

- `desktop-runtime`: the Cranelift fast tier and the clang build
  (`clif`). `tests/fast_tier.rs` requires it.

## Tests

`cargo nextest run -p recomp`. The fast tier test needs
`--features desktop-runtime`. Tests that build need `H2_OPT` to match the
image; the build reads `H2_BOOT_CACHE`, `H2_TIER` and `H2_OPT`
([docs/runtime/switches.md](../../../docs/runtime/switches.md)).

## Docs

- [docs/runtime/boot.md](../../../docs/runtime/boot.md)
- [docs/recompiler/clif/cranelift-tier.md](../../../docs/recompiler/clif/cranelift-tier.md)
- [docs/recompiler/float.md](../../../docs/recompiler/float.md)
