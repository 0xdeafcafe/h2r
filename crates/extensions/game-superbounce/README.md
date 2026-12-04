# game-superbounce

The Superbounce game type and the Pogo Stick in our additions to the game: the mode, its HUD, readout, guide, assist and verifier, the pogo's pose, camera, ride and sound, the practice bot and teabag. It sits above `game-core` and below the `game` façade, which re-exports it (docs/dev/crate-structure.md).

## Where it sits

`extensions`. Depends on `game-core` (every `crate::x` core path resolves through a private glob at the root) and on the platform, format and live crates below it. It does not depend on `game`. Used by `game`, whose registration installs the mode and whose agent methods call its verifier.

## Layout

- The mode: `src/superbounce_mode.rs`, `superbounce_world.rs`, `superbounce_seams.rs`, `superbounce_targets.rs`, `superbounce_reload.rs`, `superbounce_second.rs`.
- Movement and flight: `src/superbounce_charge.rs`, `superbounce_flight.rs`, `superbounce_capsule.rs`, `superbounce_assist.rs`, `superbounce_ghost.rs` and `superbounce_ghost/`.
- Guide, HUD and readout: `src/superbounce_guide.rs`, `superbounce_hud.rs`, `superbounce_prompts.rs`, `superbounce_readout.rs`, `superbounce_view.rs`, with their `*_tests.rs`.
- Verifier: `src/superbounce_verify.rs` and `superbounce_verify/`.
- The Pogo Stick: `src/pogo.rs`, `pogo_agent.rs`, `pogo_camera.rs`, `pogo_mode.rs`, `pogo_pose.rs`, `pogo_pose_glue.rs`, `pogo_ride.rs`, `pogo_skeleton.rs`, `pogo_sound.rs`; its pose data and sounds are read from `content/pogo/`.
- Players: `src/player_bot.rs` and `player_bot/`, `player_goto.rs` and `player_goto/`, `teabag.rs`.

## Features

- `desktop-runtime`, `gpu`: the same features of `game-core`; `gpu` also turns on `gfx/gpu` and is on by default so `-p game-superbounce` builds what the game runs.

## Tests

`cargo xtask test -p game-superbounce`. The tests use `game-core`'s `testing` feature. The announcer-against-the-HUD test stays in `game` (`medal_announcer_tests.rs`).

## Docs

- [pogo-stick.md](../../../docs/live/superbounce/pogo-stick.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
