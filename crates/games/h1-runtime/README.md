# h1-runtime

Halo 1 in the game, for converted Halo 1 maps: the command atoms, conversations, flags, glow, lightning, particle physics, recordings, squads, sound promotion, HUD text, the script builtins, the cinematic screen effect, projectile velocity curves and the scope zoom. It sits above `game-core` and `game-render` and below the `game` façade, which re-exports it and registers its hooks (docs/dev/crate-structure.md).

## Where it sits

`games`. Depends on `game-core` and `game-render` (every `crate::x` path of theirs resolves through a private glob at the root), `h1-contract` and the platform and rewrite crates below them. It does not depend on `game`. Used by `game` and `boot`.

`h1_cinematics` fills the seam `game-render` owns (`game_render::cinematic_pass`): `hooks` registers the reflection tint (`ReflectionTint`) and its screen-effect hook builds each frame's `Request` for the draw `native_cinematic_glue` installs.

## Layout

- Script: `src/hs_runtime.rs`, `h1_script_builtins.rs` and `h1_script_builtins/`, `h1_command_atoms.rs` and `h1_command_atoms/`, `h1_conversation.rs` and `h1_conversation/`.
- AI: `src/h1_ai_control.rs` and `h1_ai_control/`, `h1_squad_storage.rs`.
- Objects and effects: `src/h1_flag.rs`, `h1_glow.rs`, `h1_lightning.rs`, `h1_particle_physics.rs`, `h1_projectiles.rs` (projectile velocity curves), `h1_cinematics.rs` and `h1_cinematics/` (the cinematic screen effect and model reflection tint).
- Sound and recordings: `src/h1_sound_promotion.rs`, `h1_recordings.rs`.
- HUD: `src/h1_hud_text.rs` and `h1_hud_text/`, `h1_scope_zoom.rs`.

## Features

- `desktop-runtime`, `gpu`: the same features of `game-core` and `game-render`. `gpu` is on by default so `-p h1-runtime` builds what the game runs; `game` and `boot` take the crate with `default-features = false` and pass their own.

## Tests

`cargo xtask test -p h1-runtime`. The tests use `game-core`'s `testing` feature.

## Docs

- [h1 README](../../../docs/games/h1/README.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
