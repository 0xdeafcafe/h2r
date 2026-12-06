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
`h1_render::world`.

| Role | Holds | Domain it stands in for |
|---|---|---|
| `<game>-map` | Reading the game's own map or cache files | formats |
| `<game>-tags` | That game's tag layouts as read from its files | formats |
| `<game>-contract` | Names the converter writes and the runtime reads (markers, slots, function names) | formats |
| `<game>-assets` | Asset decoding: bitmaps, sounds, models | tools |
| `<game>-convert` | Writing converted tags and maps for the host | tools |
| `<game>-campaign` | Campaign-only conversion: scripts, AI, cinematics | tools |
| `<game>-store` | The installed-content index | tools |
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

The sketch is the shape. As built, `h1_render::register()` and `h3_render::register()` (called from `boot` under its `gpu` feature) register the live-cube claim and the exposure `FrameStage`; each level's `ShaderFamily` is installed on the `ProgramSet` by the host (`h1_render::world::install`, `h3_render::world::install`).

| Engine crate | Seam | Today's code that should sit behind it |
|---|---|---|
| `native-render` | `family::ShaderFamily` (a game's material family: `has`, `batch`, `pipelines`, `described`, `frame_write`, `lights_write`; installed per level with `ProgramSet::install_family`, reached by its own crate through `GpuWorld::with_family::<T>`), the view block `family::VIEW` and `family::frame_bytes`, `ProgramSet::install_level_water`; `frame_graph::game_stages::FrameStage` (built: `h3-render` registers its exposure pass) | none |
| `sim-objects` | `MovementStep` and `MovementSteps` (`src/steps.rs`, built: `h3-sim` registers its step, keyed by the sandbox `MovementModel` word and claiming a definition by its format; a step reaches the host's world store, the object's `Motion` and its definition through `step(kind, object, &mut dyn StepHost)`), `DamageStep` and `DamageSteps` (`src/damage_steps.rs`, built the same way for a biped's hits and recharge), `VehicleBehaviour` | `src/h1.rs` (Halo 1 route), `vehicle_physics/h3_extension.rs` |
| `tags` | layouts owned by the game crate (`h1-tags`, `h3-tags`) | `h3_shader.rs`, `effects/h1_*.rs` |
| `hs` | script slots and builtins | `h1_conversation.rs`, `h1_ai_slots/` |
| `game-core` | settings rows | `h1_options.rs`, `h1_options_row.rs` |
| `game-render` | cinematics and layer glue | `h1_cinematics/`, and the `native_*` glue that loads and draws Halo 1's and Halo 3's looks, probes, lights and parts through `h1_render` and `h3_render` types (including `native_layers_glue/h3.rs`) |
| `engine` | `render::live_cubes::LiveCubeLevel`: which levels' objects read the live probe for their cubes (built; `h1-render` claims by the `ltmp` marker; it sits in `engine` because `native-render` is guest-free) | none |

When a seam you need does not exist yet, add it to the engine crate in
this shape, in the same branch as the first game code behind it, and add
it to this table.

## Known gaps

Code that predates this page and breaks it. Do not add to it. Leave it
where it is unless your change rewrites it anyway; the cleanup moves it.

| Where | Breaks |
|---|---|
| `game-h1` in `extensions` (a leaf of the `game` split), `cmd-h1` in `apps` (uses `cli-common`) | rule 3 |
| Every engine crate that depends on a `games` crate: one `[[exception]]` each in `scripts/crate-domains.toml`, whose `until` names this page | rule 1 |
| `h1-contract/src/physics/h2_materials` | rule 4: the host's table inside a game crate |
| `sim-objects/src/h1.rs` and the `Route::Halo1` arms (`movement.rs`, `biped/update.rs`, `vehicle.rs`), `sim-world` `kind::H1`, `MovementModel::Halo1` | rule 2: the Halo 1 route calls `h1-sim` directly, not through `MovementSteps`; the move is `h1-sim` registering a `MovementStep` |
| `formats/font/src/h1_weapons` | rule 2 |
| `scenario-edit/src/native_view/h1_look.rs` (reaches `h1-render`'s looks), `studio`, `editor-core`, `cmd-live` | rule 2 |
| The modules in the seam table above | rule 2 |
| `game-render` (`native_objects_glue`, `native_world_glue`, `first_person_*`, `lights_glue`, `native_layers_glue/h3.rs`): names `h1-render` and `h3-render` types, with `[[exception]]`s; the shape of a fix is a per-family object and layer seam, which moves the glue with it | rule 1 |
| `native-render/src/family/view.wgsl`: keeps the `h1_position` and `h1_w_depth` identifiers the shared view block grew from; families that do not claim levels by tag content are installed by the host per level, with no claims registry | rule 2 |

## Not verified

- The seam traits above are a shape, not code, except `engine::render::live_cubes`, `native_render::family::ShaderFamily`, `frame_graph::game_stages::FrameStage` and the `sim-objects` seams (`MovementStep`, `DamageStep`).
- Whether `games` crates need a guest-free tier like `engine` has.
