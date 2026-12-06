# Other games in the engine: the `games` domain and its seams

Status: Design. New code for another game follows this page; code that predates it is listed under "Known gaps" and moves later.
Code: [crate-domains.toml](../../scripts/crate-domains.toml) (`[games]`), [`crates/games/`](../../crates/games/).
Switch: none.

The Halo 2 engine is the host. Halo 1, Halo 3 and any later game are
guests that plug into it. Engine crates never name a game: every line
that knows about one game lives in that game's crates under
`crates/games/`, and reaches the engine through a seam the engine
defines.

```
 crates/formats engine extensions tools ...     never name h1/h3
      native-render   ShaderFamily, FrameStage      ┐
      sim-objects     MovementModel, VehicleBehaviour│ traits + registries
      tags, hs        tag layouts, script builtins   │ (the seams)
      game-core       settings rows                  ┘
            ▲ implements                 the engine never depends on games
 crates/games/
      h1-map h1-convert h1-render h1-sim h1-runtime ...
      h3-map h3-convert h3-render h3-sim ...
            ▲ registers
 crates/apps/   boot, cli, studio: call each game's register() at startup
```

## The rules

| # | Rule | Checked by |
|---|---|---|
| 1 | An engine crate (any domain but `games` and `apps`) never depends on a `games` crate | `crate-graph.py layers --check` |
| 2 | An engine crate has no `h1_`, `h3_` or `<game>/` module, no `Game::H1` match arm, and no type, constant or table for one game | review |
| 3 | A crate for one game lives at `crates/games/<game>-<role>` and is listed in `[games]` | `crate-graph.py layers --check` |
| 4 | Data the host owns stays in the engine: another game maps onto it from its own crate (the Halo 2 material table belongs to the engine; the Halo 1 to Halo 2 mapping belongs to `h1-*`) | review |
| 5 | Dispatch is by content (a tag group, a marker, a field the converter wrote), not by asking which game a map came from | review |
| 6 | Code two games share and that names neither (a mesh welder, a bitmap packer) goes in the engine domain it fits, not in the first game's crate | review |

## Crate names

Always `<game>-<role>`, hyphenated, game first. `h1` and `h3` are the
game keys. The module inside is plain: `h1_render::world`, never
`native_render::h1::world`.

| Role | Holds | Domain it stands in for |
|---|---|---|
| `<game>-map` | Reading the game's own map or cache files | formats |
| `<game>-tags` | That game's tag layouts as read from its files | formats |
| `<game>-contract` | Names the converter writes and the runtime reads (markers, slots, function names) | formats |
| `<game>-assets` | Asset decoding: bitmaps, sounds, models | tools |
| `<game>-convert` | Writing converted tags and maps for the host | tools |
| `<game>-campaign` | Campaign-only conversion: scripts, AI, cinematics | tools |
| `<game>-store` | The installed-content index | tools |
| `<game>-view` | What Studio shows of the game's own maps, read-only (sources, triangles, placements, base maps) | tools |
| `<game>-sim` | Ported simulation (movement, physics, AI) behind the engine's sim seams | engine |
| `<game>-render` | Shader families, frame stages and lighting behind the engine's render seams | engine |
| `<game>-runtime` | In-game hooks, script builtins, settings rows, HUD | extensions |
| `<game>-cli` | The `h2 <game>` commands | apps |

Add a role only when none of these fits, and add it to this table.

## Seams

A seam is a trait and a registry in the engine crate that owns the
subsystem. The game crate implements the trait and exposes
`pub fn register(..)`; the app calls it once at startup. No `inventory`
or link-time magic: the call is visible in the composition root.

```rust
// engine: crates/engine/native-render
pub trait ShaderFamily: Send + Sync {
    fn name(&self) -> &'static str;
    fn claims(&self, shader: &ShaderRef) -> bool;   // by tag content (rule 5)
    fn prepare(&self, gpu: &Gpu, shader: &ShaderRef) -> Box<dyn PreparedFamily>;
}
#[derive(Default)]
pub struct Families(Vec<Box<dyn ShaderFamily>>);
impl Families {
    pub fn register(&mut self, family: Box<dyn ShaderFamily>) { self.0.push(family) }
}

// game: crates/games/h3-render
pub fn register(families: &mut native_render::Families) {
    families.register(Box::new(Standard));
    families.register(Box::new(Water));
}

// app: crates/apps/boot
h1_render::register(&mut families);
h3_render::register(&mut families);
```

| Engine crate | Seam | Today's code that should sit behind it |
|---|---|---|
| `native-render` | `ShaderFamily`, `FrameStage` | `src/h1/`, `src/h3/`, `frame_graph/h3_exposure.rs` |
| `sim-objects` | `MovementStep` and `MovementSteps` (`src/steps.rs`, built: `h3-sim` registers its step, keyed by the sandbox `MovementModel` word and claiming a definition by its format; a step reaches the host's world store, the object's `Motion` and its definition through `step(kind, object, &mut dyn StepHost)`), `DamageStep` and `DamageSteps` (`src/damage_steps.rs`, built the same way for a biped's hits and recharge), `VehicleBehaviour` and `VehicleBehaviours` (`src/vehicle_behaviour.rs`, built: `h3-sim` registers its `vehi` extension behaviours, claimed by the definition's format), and `h1-sim` registers the Halo 1 `MovementStep` (`h1_sim::seam`) | none |
| `tags` | layouts owned by the game crate (`h1-tags`: `attachment`, `glow`, `lightning`; `h3-tags`: `shader`); built: `ShaderLibrary::stored_bytes` hands a game's crate the root of a tag in its group, and `tags` names no game group for it | none |
| `hs` | `marked::MarkedCalls` and `marked::register` (`crates/formats/hs/src/marked.rs`, built: `h1-tags` registers its AI control calls, which `Scenario::builtin_names` and `validate` consult; the composition root and the converter's entry points call `h1_tags::register()`) | none |
| `font` | `patch::Patcher` (built: `h1-tags`' weapon glyph `Set` implements it and boot hands it to the `glyphs` kit) | none |
| `game-core` | settings rows | `h1_options.rs`, `h1_options_row.rs` |
| `game-render` | `cinematic_pass` (`ReflectionTint`, `Request`, `install_draw`: built, `h1-runtime`'s `h1_cinematics` registers the tint and pushes the pass), layer glue | `native_layers_glue/h3.rs` |
| `game-render` | `live_cubes::LiveCubeLevel`: which levels' objects read the live probe for their cubes (built; `h1-render` claims by the `ltmp` marker) | none |

When a seam you need does not exist yet, add it to the engine crate in
this shape, in the same branch as the first game code behind it, and add
it to this table.

## Tools

A tools crate reads another game through plain data in a `formats` crate, never through a `games` crate. What the cut has put there:

| Need | Where it lives |
|---|---|
| A tag built outside the cache (`Converted`, `SELF_ID`) | `map::converted` |
| An invented `bitm` for fixtures | `map::flat_bitmap` |
| The Halo 2 `sky ` reader | `map::sky` (`h1_assets::sky::h2` re-exports it) |
| Halo 1 maps as Studio's read-only source | `h1-view`, used by `studio` only |

## Known gaps

Code that predates this page and breaks it. Do not add to it. Leave it
where it is unless your change rewrites it anyway; the cleanup moves it.

| Where | Breaks |
|---|---|
| `cmd-h1` in `apps` (uses `cli-common`) | rule 3 |
| `game-core/src/h1_options.rs` and `h1_options_row.rs`: the Sandbox rows and the Game Setup list primitives (`LOBBY_MAP`, `CHANGE_MAP`, `SetupRow`, `insert_row_ordered`) that the lobby, skulls and clankers modules and their tests share; a settings-row seam has to move the row statics, `page` and the Skulls page's `OptionRow` use together, and split the Halo 2 lobby list code out of `h1_options_row` first | rule 2 |
| Every engine crate that depends on a `games` crate: one `[[exception]]` each in `scripts/crate-domains.toml`, whose `until` names this page | rule 1 |
| `sim-objects` `MovementModel::{Halo1, Halo3}` (`src/movement.rs`) | rule 2: the sandbox's model words are an enum of two games; the move is a registered key (a string word the steps claim) |
| `h1-sim` `Halo1Movement` | the step answers a named gap until a host holds the `H1` store and a `World` (slice 8); when it runs, the biped's registered route replaces only Halo 2's movement, where retail Halo 1's `0x4c980` replaced the whole update |
| `studio` (`src/api/h1_look.rs` reads `native_render::h1`), `cmd-live` | rule 2 |
| `content-kit`, `workspace` and `firefight-kit` in `tools`: one `[[exception]]` each per Halo 1 crate they call (`h1-assets`, `h1-convert`, `h1-map`, `h1-objects`, `h1-store`, `h1-campaign`) | rule 1: they stage, sandbox and rebuild Halo 1 content through the converters' own functions (`Converted` trees, shader and material tables, `ScenarioAi`, the store's level index); the cut is an importer seam in `content-kit` that `h1-*` implement and the apps register, which has not been built |
| The modules in the seam table above | rule 2 |
| `native-render/src/h3/` (all of it), `game-render/src/native_{objects,world}_glue.rs`, `game-h1` | rule 1: read `h3_tags::shader::Halo3Shader`, `h1_tags::{ai_slots, attachment, conversation}` directly; one `[[exception]]` each until the Halo 3 family and the Halo 1 hooks sit behind seams |
| `native-render/src/h3/{standard.wgsl, world.rs, reference.rs}`: the Halo 3 self-illumination (`plasma`, `3_channel_self_illum`, `multilayer_additive`) and `rmcs` multiply-map maths | rule 2: `crates/games/h3-render` does not exist, so they extend the Halo 3 family path in `native-render` |

## Not verified

- The seam traits above are a shape, not code, except `game_render::live_cubes` and the `sim-objects` seams (`MovementStep`, `DamageStep`, `VehicleBehaviour`).
- Whether `games` crates need a guest-free tier like `engine` has.
