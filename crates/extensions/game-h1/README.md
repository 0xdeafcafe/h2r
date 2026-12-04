# game-h1

Halo 1 in our additions to the game: the converted maps' command atoms, conversations, flags, glow, lightning, particle physics, recordings, squads, sound promotion and HUD text. It sits above `game-core` and below the `game` façade, which re-exports it (docs/dev/crate-structure.md).

## Where it sits

`extensions`. Depends on `game-core` (every `crate::x` core path resolves through a private glob at the root) and on the platform and rewrite crates below it. It does not depend on `game`. Used by `game`.

`h1_script_builtins` stays in `game`: it calls `h1_cinematics`, which goes to the render leaf, and this crate may use the render leaf only once that crate exists.

## Layout

- Script: `src/hs_runtime.rs`, `h1_command_atoms.rs` and `h1_command_atoms/`, `h1_conversation.rs` and `h1_conversation/`.
- AI: `src/h1_ai_control.rs` and `h1_ai_control/`, `h1_squad_storage.rs`.
- Objects and effects: `src/h1_flag.rs`, `h1_glow.rs`, `h1_lightning.rs`, `h1_particle_physics.rs`.
- Sound and recordings: `src/h1_sound_promotion.rs`, `h1_recordings.rs`.
- HUD text: `src/h1_hud_text.rs` and `h1_hud_text/`.

## Features

- `desktop-runtime`, `gpu`: the same features of `game-core`. `gpu` is on by default so `-p game-h1` builds what the game runs.

## Tests

`cargo xtask test -p game-h1`. The tests use `game-core`'s `testing` feature.

## Docs

- [h1 README](../../../docs/tools/h1/README.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
