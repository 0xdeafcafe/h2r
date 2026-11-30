# logging

Structured logging for the game, the CLI and the tools: `tracing` events with a level and a subsystem target, filtered by `H2_LOG`, shown on stderr, kept in a bounded ring for `log.read`, and optionally written as JSON lines (`H2_LOG_JSON`).

## Where it sits

`runtime`. Depends on `tracing`, `tracing-subscriber`, `serde` and `serde_json` only. Used by `cli`, `agent`, `game` and `render-bridge`.

## Layout

- `src/lib.rs`: re-exports the level macros and the `once` macros.
- `src/init.rs`: `init`, the subscriber (filter, stderr, ring, JSON file).
- `src/ring.rs`: `Ring`, `Entry`, `Query`, `Reply`, and the layer that fills the ring.
- `src/once.rs`: `first`, `Seen` and the `warn_once!` family.

## Tests

`cargo xtask test -p logging`.

## Docs

- [logging.md](../../../docs/runtime/logging/logging.md)
