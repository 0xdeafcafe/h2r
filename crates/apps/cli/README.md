# cli

The `h2` binary: building and running the game, the importers, the agent client, simulation, co-op and bot drivers, and the Live admin commands. The offline map, tag and script tools are the `h2-tools` binary (`crates/apps/h2-tools`); `h2 <tool>` runs it ([cli-tools.md](../../../docs/apps/h2-tools/cli-tools.md)).

## Where it sits

`apps`, the top of the dependency graph. It depends on every domain and nothing depends on it.

## Layout

- `src/main.rs`: the command table; it names each command crate's module with a `use`.
- `src/tools.rs`: the commands `h2-tools` runs, and running it.
- `src/play_cmd*`, `src/boot_cmd.rs`, `src/theater_cmd.rs`, `src/sim_cmd*`: running the game and the simulation.
- `src/graph/`, `src/ghidra.rs`, `src/port.rs`, `src/fonts.rs`, `src/completion.rs`: the commands that need `boot` or the game, and shell completion (`build.rs` reads every command crate's usage tables).
- The rest live in the command crates beside it: `cmd`, `cmd-h1`, `cmd-host`, `cmd-live`, `cmd-drive` and `cmd-dev`, none of which depends on `boot` or `game`.

## Features

- `default` = `desktop`.
- `host`: the runtime commands, the agent client, simulation and the dedicated-host entry point.
- `desktop`: the windowed client and the authoring, import and diagnostic commands (includes `host`).
- `perf`: the sampling profiler (includes `desktop`).

## Tests

`cargo nextest run -p cli`. Tests that need a disc or built data are `#[ignore]`d and read `H2_DISC` or `H2_XBE`; the lab tests take `H2_PROFILE`, `H2_FPS`, `H2_INPUT_RECORD` and `H2_FRAME_STATS_CSV`.

## Docs

- [agent-api.md](../../../docs/extensions/agent/agent-api.md)
- [switches.md](../../../docs/runtime/switches.md)
- [building.md](../../../docs/apps/cli/building.md)
- [cli-tools.md](../../../docs/apps/h2-tools/cli-tools.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
