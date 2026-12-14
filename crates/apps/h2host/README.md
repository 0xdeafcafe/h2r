# h2host

The embedded Rust runtime for Quest, Xbox, iPhone, iPad and Apple TV. The Apple hosts link it as a static library and provide their `CAMetalLayer`.

## Where it sits

`apps`. Uses `device-pack`, `boot`, `app`, `audio`, `input`, `vfs`, `xiso`, `kernel`, `settings`, `live-hle`, `live-proto` and `cloud-saves`. Used by `uwp-host` and `quest-host`.

## Layout

- `src/host.rs`: the shell and the C entry points the host calls (Apple, Windows and Android) (`h2host_start`, `h2host_redraw`, `h2host_resize`, `h2host_status` and the text-input calls). `src/lib.rs` declares the modules.
- `src/layout.rs`, `src/overlay.rs`, `src/touch.rs`: on-screen controls and touch input.
- `src/text.rs`: the system keyboard bridge.
- `src/maps.rs`: shared device file helpers and the imported level installer.

## Features

- `perf`: the sampling profiler (`boot/perf`); the Xbox app turns it on.

## Tests

`cargo xtask test -p h2host -p device-pack`. No test needs a disc.

## Docs

- [tvos.md](../../../docs/apps/h2host/tvos.md)
- [ios.md](../../../docs/apps/h2host/ios.md)
- [app.md](../../../docs/apps/app/app.md)
- [live.md](../../../docs/live/live.md)
