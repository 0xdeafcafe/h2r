# Sandbox HUDs at the game boundary

Status: Partly built. Studio can start a level with a mix. Changing the live widget graph and confirming its activation need game support.
Code: `crates/apps/studio/src/play/setup.rs`, `crates/extensions/game-core/src/sandbox.rs`, `crates/tools/workspace/src/level_sandbox.rs`.
Tests: `sandbox_picture_disc::real_store_weapon_pictures_cover_all_huds`, Studio's `play::setup` and `ui::sandbox` tests.
Switch: none.

| Need | Studio can do | Missing work |
|---|---|---|
| Change HUD during play | Change the preview immediately and start a fresh trial | Boot needs to mount the replacement definitions, sprites and player references together. A style change alone leaves the old panel in memory. |
| Show what is live | Compare the draft with the ID of a connected Studio launch on this level | Game-core and boot need to report the active image, effective axes and the point at which each change applies, including respawn. |
| Preserve a modified map | Preview its exact local copy or play a clean store level with the selected sources | Boot needs a way to compose an edited scenario or package copy with the resolved graph before the level loads. |
| Match the held frame | Set the hand, ammo, grenade and shield inputs in Design | The game needs to expose the active widget pass, aim point, damage direction and effect clock for a reproducible hold. |
| Match shield layers and motion | Draw the converted gates, placement and base meter | The converter needs the missing authored curves and layer conditions. The renderer needs a way to consume those curves and extra layers where the widget format cannot express them. |

Use the [sandbox resolver](../../dev/cross-game-data.md#weapon-icons) for content.
Keep per-game mappings in the game crates. The engine interface takes resolved
widgets and state. No disc pixels belong in a package or in this repository.

## Not verified

The ignored disc test checks the images reached through weapon references.
It cannot verify final shader tint, clipping, timing, split screen or whether
a running game has installed a replacement. Check those in the game.
