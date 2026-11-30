# Handover: a host clock for the sim, and one feature plan for boot and the browser

For the sim owner (h2recomp-03), who folds this branch into the integration
build. Delete this file when it lands. Nothing here has been compiled by the
author: the verify commands are at the end.

## 1. The host clock (`timeline::host_clock`)

New: `crates/runtime/timeline/src/host_clock.rs` (`pub mod host_clock` in
timeline's lib.rs). `timeline` has no dependencies and is guest-free, so
engine and sim-bridge may use it (crate-domains: rewrites uses runtime).

- `host_clock::Instant`: `now()`, `elapsed()`, `saturating_duration_since`,
  `duration_since`, `+ Duration`, `- Instant`. Natively it wraps
  `std::time::Instant` and calls straight through, so native timings are
  std's to the nanosecond. On wasm32-unknown-unknown it is nanoseconds from
  the installed `Source`, or `timeline::now_ns`'s cell before one is.
- `host_clock::since_unix_epoch() -> Duration`: `SystemTime` natively; the
  installed source on wasm32 (0 before one).
- wasm32 only: `Source { monotonic_ns: fn() -> u64, wall_unix_ns: fn() -> u64 }`
  and `install(Source)`. `web_runtime::clock::PageClock::install_host_clock()`
  installs the page's `performance.now()` / `Date.now()`; `h2rt_init`
  (web-runtime `src/exports.rs`) calls it before `WebMachine::init`.

The sim edits are one line each, so they rebase over your lanes:

| File | Change |
|---|---|
| `crates/rewrites/engine/src/sim_tick.rs` | `use std::time::Instant;` -> `use timeline::host_clock::Instant;` (+1 comment line). Every `Instant::now()`, the `Ledger`'s `Option<Instant>`, `begin_tick(now: Instant)`, `ns_between` and the `the_loop_is_entry_to_entry` test are unchanged. |
| `crates/rewrites/engine/src/sim_lightmap/mod.rs` | `std::time::Instant::now()` -> `timeline::host_clock::Instant::now()` |
| `crates/rewrites/sim-bridge/src/sim_sound/entries.rs` | `use std::time::Instant;` -> `use timeline::host_clock::Instant;` |
| `crates/rewrites/sim-bridge/src/sim_sound/lifecycle.rs` | the seed's `SystemTime::now()...as_secs() as u32` -> `timeline::host_clock::since_unix_epoch().as_secs() as u32` (same value natively) |
| `crates/rewrites/engine/Cargo.toml`, `crates/rewrites/sim-bridge/Cargo.toml`, `Cargo.lock` | `timeline` dependency |

Rule for new sim code: time host work with `timeline::host_clock::Instant`,
never `std::time::Instant`/`SystemTime`; they panic in the browser.

## 2. One feature plan

The registration moved, whole, into the game crate, where every row it adds
lives, so web-runtime can call it without depending on boot (which pulls
recomp/emit/libloading and is an app crate):

- `git mv crates/apps/boot/src/registration.rs crates/extensions/game/src/registration.rs`
  (`pub mod registration;` in game's lib.rs). Git records it as a rename
  (~98% similar), so your edits to the old path merge onto the new one.
  Edits inside it: the module doc; `pub(crate)` -> `pub` on
  `profile_switches`, `register_viewer_skips`, `non_player`, `local_forge`,
  `TakeoverInputs`, `Takeover`, `lab_takeover`, `register_core_film`,
  `register_late_for_profile` (boot calls them from another crate now);
  `game::forge_*`/`game::spectator_view` -> `crate::...`; the trailing
  `mod declared; mod profiles; pub use profiles::{..}; mod prune_check; mod tests;`
  removed (they moved to boot's inline module, below). No row changed.
- Boot: `pub mod registration;` in `crates/apps/boot/src/lib.rs` is now an
  inline `pub mod registration { pub use game::registration::*; ... }` that
  keeps `src/registration/{declared,profiles,prune_check,tests}.rs` where
  they were (they read the lift: `emit`, `analyze`, which extensions may
  not use) and re-exports `profiles`' items, so `boot::registration::*`
  paths (cli's ghidra, boot's lib.rs) are unchanged.
- New `crates/extensions/game/src/plan.rs` (`game::plan`):
  - `register_render_stream(features)`: render_rng, render_scratch,
    flare_store. Boot's lib.rs calls it in place of the three installs.
  - `register_sim(features, rt)`: `SimNative::new(rt)` and `LightmapStore`.
    Boot's lib.rs calls it in place of the two adds.
  - `Host { rt, vfs, settings, data_root, packages, disc, live, telemetry, xa, presents }`,
    `Game { core, late }`, `memory_settings()`, and
    `register_game(features, Host) -> Game`: `register_core`, the render
    stream, `register_late`, Forge (`local_forge`), `register_sim`,
    `register_viewer_skips`, and `RenderFrame` in a `gpu` build that
    presents. That is boot's order.
  - `BOOT_SITES` in `crates/apps/boot/src/registration/tests.rs`: the
    three render-stream rows became `plan::register_render_stream`, and
    `SimNative` + `LightmapStore` became `plan::register_sim` (boot's
    lib.rs now has 22 registration sites, BOOT_SITES 22 rows).
- web-runtime: `services::install_plan` calls `game::plan::register_game`
  with the page's services (kernel VFS, in-memory settings, no Live, no
  telemetry, XAPI over `PagePads`, `presents: true`) instead of its
  hand-listed rows. `services` depends on `game` (no default features,
  `rules`); `draw` turns on `game/gpu`, so the canvas build is the native
  `gpu` profile (frame step, scene step, native stages); without `draw` it is
  the Slim profile, as a native build without `gpu`.
- `crates/tools/h1objects/src/tests.rs`: its `include_str!` of the
  registration follows the move.

When you add a row: sim rows that every profile runs belong in
`plan::register_sim` (or `register_late`), so the browser gets them too; a
new `pub(crate)` helper in `registration.rs` that boot's lib.rs calls must be
`pub`; a new check module under `boot/src/registration/` is declared in
boot's inline `registration` module.

## Still blocked

- `game` does not build for wasm32: `recomp` (plain dependency) -> `emit`
  host side, `libloading`; `live-telemetry`, `coop`, `live-hle` ->
  `rustls`, `tungstenite`, `ureq`, `polling`; and game's `xapi`, `dsound`,
  `audio`, `kernel` with default features bring `zstd-sys` back by feature
  unification. Until the lane fixing those lands, `web-runtime --features
  services|draw` does not build for wasm32 (CI's wasm32 step for it is
  advisory). No row was dropped for it.
- Not run in a browser: rows that start a thread, open a host file or read
  std's clock at install or in a hook will fail there.
- Boot's host-only rows around the two calls (Theater, render aspect, lab
  takeover, host metrics/lobby, film, lockstep, light host, `h2 sim`) are
  not in `register_game`.
- `scripts/crate-graph.py layers --check` already refuses web-runtime's
  platform/hooking/rewrites dependencies; `game` adds one more. web-runtime
  is a composition root and probably belongs in `apps`.

## Verify

```sh
export H2_TIER=fast
cargo check -p timeline -p engine -p sim-bridge --tests
cargo check -p game -p boot --tests
cargo check -p game --no-default-features --features rules
cargo check -p cli --no-default-features --features host
cargo check -p web-runtime --features services --tests
cargo check -p web-runtime --features draw
cargo clippy -p timeline -p engine -p sim-bridge -p game -p boot -p web-runtime --tests -- -D warnings
cargo xtask test -p timeline -p engine -p sim-bridge
cargo xtask test -p boot      # registration::tests (BOOT_SITES, the plan cases), prune_check
cargo xtask test -p h1objects # no_halo1_drive_code_remains reads the moved file
# wasm32 (toolchain 1.100.0): the clock alone, then the blocked plan
cargo +1.100.0 check --target wasm32-unknown-unknown -p timeline -p engine -p sim-bridge
cargo +1.100.0 check --target wasm32-unknown-unknown -p web-runtime --features machine
cargo +1.100.0 check --target wasm32-unknown-unknown -p web-runtime --features draw   # expected to stop in game's deps
python3 scripts/docs-check.py docs/runtime/web-runtime/web-runtime.md docs/runtime/web-runtime/wasm32-port.md docs/dev/crate-structure.md
```
