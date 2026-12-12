# cmd-host

The `h2` binary's the dedicated-host commands: the host supervisor and the server's map. A library of the bin (`crates/apps/cli`), which names each module it dispatches to with a `use` in `main.rs` (docs/dev/crate-structure.md).

## Where it sits

`apps`. Depends on `cmd` (their modules, and `cli-common`'s helpers, answer to `crate::x` here through private globs) and on the domain crates below. It does not depend on `boot` or `game`, so editing the game does not rebuild it. Used by `cli`.

## Layout

- `src/host_cmd.rs` and `src/host_cmd/`: the supervisor, built for the headless host
- Desktop `src/host_cmd/kits.rs` supplies the Firefight packages for `h2 host bundle`.
- `src/server_map.rs` runs on desktop only.

## Features

- `default` = `desktop`: the windowed client's commands, as the `h2` bin's `desktop` feature has them; the bin turns it on with its own.

## Tests

`cargo xtask test -p cmd-host`.

## Docs

- [crate-structure.md](../../../docs/dev/crate-structure.md)
