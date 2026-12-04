# cmd-drive

The `h2` binary's the driven-game commands: the bots and co-op tests, their drives and verdicts, and `follow` and `watch`. A library of the bin (`crates/apps/cli`), which names each module it dispatches to with a `use` in `main.rs` (docs/dev/crate-structure.md).

## Where it sits

`apps`. Depends on `cmd`, `cmd-h1` and `cmd-live` (their modules, and `cli-common`'s helpers, answer to `crate::x` here through private globs) and on the domain crates below. It does not depend on `boot` or `game`, so editing the game does not rebuild it. Used by `cli`, and the command crates above it.

## Layout

- `src/bots_*.rs`, `src/coop_*.rs`: the drives, tests and verdicts
- `src/follow.rs`, `src/watch.rs`: unix only

## Features

- `default` = `desktop`: the windowed client's commands, as the `h2` bin's `desktop` feature has them; the bin turns it on with its own.

## Tests

`cargo xtask test -p cmd-drive`.

## Docs

- [crate-structure.md](../../../docs/dev/crate-structure.md)
