# level-view

The `level-view` binary: one level drawn by the renderer, with no game and no simulation. Studio starts it when a level opens, shows its picture until the game's is ready, and goes back to it when the game ends. A change to the renderer rebuilds this process and not the game.

## Where it sits

`apps`. Uses `level-frame`, `native-render` and `scenario-edit`. Used by `studio`, which starts the binary and takes the protocol and the level's stages from the library. It never depends on a game crate.

## Layout

- `src/wire.rs`: the `level.*` methods and their params.
- `src/state.rs`: what was asked for, shared by the socket and the draw loop.
- `src/server.rs`: the socket.
- `src/level.rs`: reading a level and drawing it.
- `src/layers.rs`: the level's stages, which Studio's own viewport draws too.
- `src/picture.rs`: `render.picture` for the frames drawn.
- `src/draw.rs`: the draw loop.
- `src/main.rs`: the command line.

## Running

`level-view --socket PATH`, then `h2 agent --socket PATH level.status`.

## Tests

`cargo xtask test -p level-view`.

## Docs

- [level-view.md](../../../docs/apps/studio/level-view.md)
