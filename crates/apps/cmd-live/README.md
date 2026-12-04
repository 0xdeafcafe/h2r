# cmd-live

The `h2` binary's the Live commands: admin, art, maps, mods and their captures, the Map Pack, lighting and forge looks. A library of the bin (`crates/apps/cli`), which names each module it dispatches to with a `use` in `main.rs` (docs/dev/crate-structure.md).

## Where it sits

`apps`. Depends on `cmd` and `cmd-h1` (their modules, and `cli-common`'s helpers, answer to `crate::x` here through private globs) and on the domain crates below. It does not depend on `boot` or `game`, so editing the game does not rebuild it. Used by `cli`, and the command crates above it.

## Layout

- `src/live_*.rs`: one module per `h2 live` command group; `src/live_cmd.rs` dispatches them
- `src/mappack_cmd.rs`, `src/mappack_package.rs`: the Map Pack and its package item
- `src/lighting.rs` and `src/lighting/`, `src/forge_looks.rs`
- `live_mod_capture` takes the game's map bases through `MAP_BASES`, which the `h2` bin fills at start

## Features

- `default` = `desktop`: the windowed client's commands, as the `h2` bin's `desktop` feature has them; the bin turns it on with its own.

## Tests

`cargo xtask test -p cmd-live`.

## Docs

- [crate-structure.md](../../../docs/dev/crate-structure.md)
