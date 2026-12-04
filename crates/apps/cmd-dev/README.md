# cmd-dev

The `h2` binary's the developer commands: the agent client, emit output, films, the lab, lockstep, memory, movies, parity and the store. A library of the bin (`crates/apps/cli`), which names each module it dispatches to with a `use` in `main.rs` (docs/dev/crate-structure.md).

## Where it sits

`apps`. Depends on `cmd`, `cmd-h1`, `cmd-live` and `cmd-drive` (their modules, and `cli-common`'s helpers, answer to `crate::x` here through private globs) and on the domain crates below. It does not depend on `boot` or `game`, so editing the game does not rebuild it. Used by `cli`.

## Layout

- `src/agent_*.rs`: `h2 agent` (built for the headless host too)
- `src/emit_cache.rs`, `src/emit_output.rs`, `src/lab.rs`, `src/parity.rs`, `src/movies_cmd.rs`, `src/store_prepare.rs`: desktop only
- `src/film_cmd.rs`, `src/mem_cmd.rs`, `src/sim_store_cmd.rs`, `src/lockstep_cmd.rs`

## Features

- `default` = `desktop`: the windowed client's commands, as the `h2` bin's `desktop` feature has them; the bin turns it on with its own.

## Tests

`cargo xtask test -p cmd-dev`.

## Docs

- [crate-structure.md](../../../docs/dev/crate-structure.md)
