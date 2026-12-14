# cmd-h1

The `h2` binary's the Halo 1 commands: `h2 h1` and the Halo 1 import with its package. A library of the bin (`crates/apps/cli`), which names each module it dispatches to with a `use` in `main.rs` (docs/dev/crate-structure.md).

## Where it sits

`apps`. Depends on `cmd` (their modules, and `cli-common`'s helpers, answer to `crate::x` here through private globs) and on the domain crates below. It does not depend on `boot` or `game`, so editing the game does not rebuild it. Used by `cli`, and the command crates above it.

## Layout

- `src/h1_cmd.rs`: `h2 h1`
- `src/h1_store_import.rs`: the CLI over `h1-import` (`crates/games/h1-import`, the import itself, shared with the browser): `h2 h1 store`, and `import` with the disc recorded as read-only
- `src/h1_import.rs`, `src/h1_import_package.rs`: the import and its `convert` package item; `src/h1_import_tests.rs` reads what an import installed through `boot` (a dev-dependency)

## Features

- `default` = `desktop`: the windowed client's commands, as the `h2` bin's `desktop` feature has them; the bin turns it on with its own.

## Tests

`cargo xtask test -p cmd-h1`.

## Docs

- [crate-structure.md](../../../docs/dev/crate-structure.md)
