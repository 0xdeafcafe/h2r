# game-theater

Theater's side of our additions to the game: the film recorder and player, the playback screens and HUD, the start points, and the Forge monitor's film. It sits above `game-core`, `game-rules` and `game-forge` and below the `game` façade, which re-exports it (docs/dev/crate-structure.md).

## Where it sits

`extensions`. Depends on `game-core`, `game-rules` and `game-forge` (every `crate::x` path of theirs resolves through a private glob at the root) and on the platform and rewrite crates below them. It does not depend on `game`. Used by `game`.

## Layout

- `src/theater.rs` and `src/theater/`: the session, recorder, film player, game start, start points, the Forge monitor's film (`forge_film/`) and the host view.
- `src/theater_ui.rs` and `src/theater_ui/`: the playback screens, pause screen, overlay gate and HUD.

## Features

- `desktop-runtime`, `gpu`: the same features of `game-core`, `game-rules` and `game-forge`; `gpu` also turns on the native renderer and wgpu for the host view.

## Tests

`cargo xtask test -p game-theater`. The tests use `game-core`'s `testing` feature.

## Docs

- [theater.md](../../../docs/live/theater-state/theater.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
