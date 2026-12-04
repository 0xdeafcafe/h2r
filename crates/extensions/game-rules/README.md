# game-rules

The rules half of our additions to the game: the rules script runtime, the Firefight host, the actors' net replication and the objective HUD. It sits above `game-core` and below the `game` façade, which re-exports it behind its `rules` feature (docs/dev/crate-structure.md).

## Where it sits

`extensions`. Depends on `game-core` (every `crate::x` core path resolves through a private glob at the root) and on the platform, format and rewrite crates below it. It does not depend on `game`. Used by `game` and `game-forge`.

## Layout

- Rules scripts: `src/rules/` (the runtime, world API, census, base HUD, reload).
- Firefight: `src/firefight/` (the host, the HUD, pods, the ship).
- Actors: `src/actor_net/` and `link.rs`, declared at the root as `actor_net_link`.
- `src/objective_hud.rs`.

## Features

- `rules`: the rules host runtime (`game-core/rules`); on by default.
- `desktop-runtime`, `gpu`: the same features of `game-core`.

## Tests

`cargo xtask test -p game-rules`. The tests use `game-core`'s `testing` feature.

## Docs

- [rules-engine.md](../../../docs/formats/rules/rules-engine.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
