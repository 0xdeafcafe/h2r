# cmd

The `h2` binary's the shared command modules: bitmap export, play sessions, the tunnel, the web build and the Live account store. A library of the bin (`crates/apps/cli`), which names each module it dispatches to with a `use` in `main.rs` (docs/dev/crate-structure.md).

## Where it sits

`apps`. Depends on nothing above `cli-common` (their modules, and `cli-common`'s helpers, answer to `crate::x` here through private globs) and on the domain crates below. It does not depend on `boot` or `game`, so editing the game does not rebuild it. Used by `cli`, and the command crates above it.

## Layout

- `src/bitmap.rs`, `src/play_session.rs`, `src/tunnel.rs`, `src/web_build.rs`: desktop only
- `src/live_accounts.rs`: the Live account store, also built for the headless host (`sim_cmd` reads it)

## Features

- `default` = `desktop`: the windowed client's commands, as the `h2` bin's `desktop` feature has them; the bin turns it on with its own.

## Tests

`cargo xtask test -p cmd`.

## Docs

- [crate-structure.md](../../../docs/dev/crate-structure.md)
