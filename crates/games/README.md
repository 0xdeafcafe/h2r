# crates/games

Every crate for one game other than Halo 2 (Halo 1, Halo 3 and later), plus Halo 2's manifest, `h2-game`. A crate here is named `<game>-<role>` (`h1-render`, `h3-convert`) and plugs into the engine through the seams the engine crates define. A games crate may use every domain but `apps`; only `apps` uses it, and no engine crate may. See [multi-game.md](../../docs/dev/multi-game.md); the layering is checked by `cargo xtask crate-graph layers --check`.

| Crate | What it is |
|---|---|
| [`h1-assets`](h1-assets/) | Halo 1 bitmaps, models, sounds, skies and text as Halo 2 tags. |
| [`h1-campaign`](h1-campaign/) | Halo 1 campaign levels as Halo 2 v8 maps. |
| [`h1-contract`](h1-contract/) | Names shared by the Halo 1 converters and the in-game Halo 1 hooks. |
| [`h1-convert`](h1-convert/) | Halo 1 multiplayer maps converted to Halo 2 tags. |
| [`h1-game`](h1-game/) | Halo 1's manifest: its answer to every engine capability (docs/dev/game-capabilities.md). |
| [`h2-game`](h2-game/) | Halo 2's manifest: the host registers like any other game (docs/dev/game-capabilities.md). |
| [`h3-game`](h3-game/) | Halo 3's manifest: its answer to every engine capability (docs/dev/game-capabilities.md). |
| [`campaign-evolved-game`](campaign-evolved-game/) | Halo: Campaign Evolved's manifest: its answer to every engine capability, every object capability borrowed through the import's placements (docs/dev/game-capabilities.md). |
| [`h1-map`](h1-map/) | Halo 1 Xbox cache file reader. |
| [`campaign-evolved-convert`](campaign-evolved-convert/) | Campaign Evolved scenario geometry conversion. |
| [`campaign-evolved-import`](campaign-evolved-import/) | Campaign Evolved level geometry into the tag store. |
| [`campaign-evolved-map`](campaign-evolved-map/) | Halo: Campaign Evolved (UE5) container reader: the IoStore `.utoc`/`.ucas` pairs and legacy `.pak`s (docs/games/campaign-evolved/containers.md). |
| [`campaign-evolved-view`](campaign-evolved-view/) | What Studio shows of a Campaign Evolved level, read-only from its containers (docs/games/campaign-evolved/view.md). |
| [`campaign-evolved-tags`](campaign-evolved-tags/) | Campaign Evolved tag definitions and typed payload trees ([tags.md](../../docs/games/campaign-evolved/tags.md)). |
| [`h1-objects`](h1-objects/) | Halo 1 sandbox objects as Halo 2 tags. |
| [`h1-runtime`](h1-runtime/) | Hooks only converted Halo 1 maps need. |
| [`h1-sim`](h1-sim/) | Halo 1 vehicle and biped physics as a native sim system (docs/games/h1/physics.md). |
| [`h1-store`](h1-store/) | The installed Halo 1 content: converted tags by key, levels and their sources. |
| [`h3-assets`](h3-assets/) | Halo 3 assets as Halo 2 tags: bitmaps and sounds read from Xbox 360 cache files (docs/games/h3/bitmaps.md, docs/games/h3/sound.md). |
| [`h3-convert`](h3-convert/) | Halo 3 (Xbox 360) tags converted to Halo 2 tags for the tag store: the structure BSP's render geometry and collision, its lighting as a lightmap bundle, and the multiplayer scenario. |
| [`h3-map`](h3-map/) | Halo 3 Xbox 360 cache file reader. |
| [`h1-render`](h1-render/) | Halo 1's side of the render seams: the live-cube claim of a converted level ([h1-live-reflections.md](../../docs/engine/native-render/h1-live-reflections.md)) |
| [`h3-sim`](h3-sim/) | Halo 3 biped movement and a hit's aftermath behind `sim-objects`'s `MovementStep` and `DamageStep` seams ([h3-bipeds.md](../../docs/games/h3/bipeds.md)) |
| [`h1-tags`](h1-tags/) | Halo 1's tag layouts and script slots: the effect attachment, glow and lightning words, the AI slots and conversation wire contract, the weapon glyph set (docs/dev/multi-game.md). |
| [`h3-tags`](h3-tags/) | Halo 3's stored shader root (docs/games/h3/materials.md). |
| [`h3-water`](h3-water/) | Halo 3's water on other levels: settings, ripples, the player's own maps and stand-ins ([water.md](../../docs/engine/native-render/water.md)) |
