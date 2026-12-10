# Vendored crates

Crates.io crates patched in through the root `Cargo.toml`'s `[patch.crates-io]`.
Each change is marked `h2recomp patch` in the source.

| Crate | Version | License | Change |
|---|---|---|---|
| `dear-imgui-winit` | 0.23.0 | MIT OR Apache-2.0 | `handle_window_event` routes by the window's target (`window_target`) instead of a full `WinitWindowSnapshot`, whose native state asked AppKit `isZoomed` (about 3 ms) on every event |
