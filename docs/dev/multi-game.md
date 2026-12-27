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
| 1 | An engine crate (any domain but `games` and `apps`) never depends on a `games` crate | `cargo xtask crate-graph layers --check` |
| 2 | An engine crate has no `h1_`, `h3_` or `<game>/` module, no `Game::H1` match arm, and no type, constant or table for one game | review |
| 3 | A crate for one game lives at `crates/games/<game>-<role>` and is listed in `[games]` | `cargo xtask crate-graph layers --check` |
| 4 | Data the host owns stays in the engine: another game maps onto it from its own crate (the Halo 2 material table belongs to the engine; the Halo 1 to Halo 2 mapping belongs to `h1-*`) | review |
| 5 | Dispatch is by content (a tag group, a marker, a field the converter wrote), not by asking which game a map came from | review |
| 6 | Code two games share and that names neither (a mesh welder, a bitmap packer) goes in the engine domain it fits, not in the first game's crate; offline code of that kind goes in a `tools` crate (`weapon-glyph`: a mesh and markers into a pickup glyph, the glyph file, its font patch; each game gives it a `Layout` and reads its own models) | review |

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
| `<game>-import` | Installing converted tags and level records in the store | tools |
| `<game>-campaign` | Campaign-only conversion: scripts, AI, cinematics | tools |
| `<game>-store` | The installed-content index | tools |
| `<game>-view` | What Studio shows of the game's own maps, read-only (sources, triangles, placements, base maps) | tools |
| `<game>-sim` | Ported simulation (movement, physics, AI) behind the engine's sim seams | engine |
| `<game>-render` | Shader families, frame stages and lighting behind the engine's render seams | engine |
| `<game>-runtime` | In-game hooks, script builtins, settings rows, HUD | extensions |
| `<game>-game` | The game's manifest: its key, names, store place, campaign levels and answer to every capability ([game-capabilities.md](game-capabilities.md)); the one role Halo 2 has (`h2-game`) | engine |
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
| `sim-objects` | `MovementStep` and `MovementSteps` (`src/steps.rs`, built: `h3-sim` registers its step, keyed by the sandbox `MovementModel` word and claiming a biped definition by its format and a vehicle definition by the record it carries, `MovementStep::claims_vehicle`, `MovementSteps::vehicle_claim`, which hands a bipeds-only game's vehicles to the native step, Halo 2's update registered as `vehicle::Halo2Step` and run in place, `MovementStep::native`; except that a step answering `MovementStep::pins_vehicles` keeps its format's vehicles under every gameplay model, `MovementSteps::vehicle_model` (`h1-sim` pins Halo 1's, whose refit Halo 2 drive does not drive yet); a step reaches the host's world store, the object's `Motion` and its definition through `step(kind, object, &mut dyn StepHost)`; a whole-body step also reads the definition's datum, the tags, the body, the driver's control and the structure, and hands back the body and its gaps (`definition`, `with_tags`, `body`, `control`, `with_structure`, `set_body`, `note_gap`, each defaulting to none; the biped host lends the definition, tags, structure and gaps too, `BipedHost::step_tags`, `step_structure`); a step that moves a biped through the structure itself says so in `Motion::placed`, and one that turns it itself answers `MovementStep::owns_facing`, so the host's facing update does not run; a vehicle step reports what its tick did as `StepEvent`s (`event`: a suspension or crash sound, rider or collision damage, a material effect, an effect at a point, the blur state, the animation tail, and `Pose`, the steering, speed, slide, wheel and tread travel, hover, flight, engine, gear and suspension words the vehicle pose and function imports read) and reads a model marker's points with `markers`, and the native vehicle update applies them through Halo 2's own sound, damage, effect, state and animation services (`sim_objects::vehicle::step_events`, `VehicleHost::step_*`, live in `sim_bridge::sim_vehicle`); a game registers its world store with `steps::register_store`, and the composition root the loaded map's strings reader, `steps::register_map_strings`, that names a structure view's materials), the step seams below cross one router over (capability, model word) (`src/bridge.rs`, `bridge::Registry`: a game registers per capability a step, `Native`, `Host` or `Off`, and Halo 2 registers its native and off entries, `src/native.rs`, `native::register`; a definition routes by the match's model and its model word, a missing bridge is a named gap, [game-capabilities.md](game-capabilities.md#the-step-router)): `DamageStep` and `DamageSteps` (`src/damage_steps.rs`, built for what a hit leaves on a biped after Halo 2's damage: `h3-sim` registers `Halo3Hit`, the movement stun; Halo 1 and Halo 2 answer off), `EquipmentStep` and `EquipmentSteps` (`src/equipment_steps.rs`, built: a unit's deployable equipment, deploy and the item's tick as plain-data actions for the host, routed by the definition's model word under the `MovementModel`; `h3-sim` registers `Halo3Equipment`, [equipment.md](../games/h3/equipment.md); host wiring pending), `GrenadeStep` and `GrenadeSteps` (`src/grenade_steps.rs`, built: a unit's grenade slots, throw start and release counts, routed by the match globals' model word) with `LaunchStep`, `register_launch` and `launch_for` in the same file (a release's placement and velocity from the thrower's `Throwing` words, routed by the unit definition's model word, asked by `sim-bridge`'s typed release `e7900`, `sim_grenade::release`; `h1-sim` registers `h1_sim::grenade::Halo1Launch`), `VehicleBehaviour` and `VehicleBehaviours` (`src/vehicle_behaviour.rs`, built: `h3-sim` registers its `vehi` extension behaviours, keyed by the `MovementModel` and claiming a definition by its format; the vehicle's game, `movement::vehicle_game`, picks the one that runs), `DetachRule` and `DetachRules` (`src/detach_rules.rs`, built: `h3-sim` registers the turret detach rule; the native unit update's held action calls it), `GravityScale` and `GravityScales` (`src/gravity.rs`, built: `h1-sim` registers `Halo1Gravity`, a factor on the world's gravity for a definition with its data under its movement model, which the projectile step, the item fall and the biped's character physics apply), and `h1-sim` registers the Halo 1 `MovementStep` and its `H1` store (`h1_sim::seam`); `functions::native::NativeFunctions` and `native::register` (`src/functions/native.rs`, built: `h1-sim` registers Halo 1's object function evaluator, claiming an export marked with flag bit 31 by its data, [object-functions-native.md](../engine/sim-objects/object-functions-native.md)) | none |
| `sim-havok` | `halo::contact_filter::ContactFilter` and `register` let a game refuse a pair before the solver. The filter gets the two bodies and the listener's read-only journal. `h1_sim::contact_filter::Halo1Vehicles` refuses vehicle contacts with the structure and pairs of vehicles with positive physics radii ([havok-runtime.md](../engine/sim-havok/havok-runtime.md), "Keeping a body off the structure"). | none |
| `tags` | layouts owned by the game crate (`h1-tags`: `attachment`, `glow`, `lightning`; `h3-tags`: `shader`); built: `ShaderLibrary::stored_bytes` hands a game's crate the root of a tag in its group, and `tags` names no game group for it | none |
| `hs` | `marked::MarkedCalls` and `marked::register` (`crates/formats/hs/src/marked.rs`, built: `h1-tags` registers its AI control calls, which `Scenario::builtin_names` and `validate` consult; the composition root and the converter's entry points call `h1_tags::register()`) | none |
| `font` | `patch::Patcher` (built: the shared `weapon_glyph::Set`, which `h1-tags` and `h3-tags` give a layout, implements it and boot hands each to the `glyphs` kit) | none |
| `game-core` | `GameFeatures` in `src/lib.rs`. Boot and the browser supply `h1_runtime::Halo1` to the hook registry before layout, before the script VM, after health, after the HUD swap and before post-processing. | `h1_options.rs`, `h1_options_row.rs` |
| `game-render` | `hud_overlay::map_glyphs::Source` (the map’s inline HUD pictures, registered by `h1-runtime` for converted HUD text), `cinematic_pass` (`ReflectionTint`, `Request`, `install_draw`: built, `h1-runtime`'s `h1_cinematics` registers the tint and pushes the pass), layer glue | the `native_*` glue that loads and draws Halo 1's and Halo 3's looks, probes, lights and parts, and `level-objects`' object parts, through `h1_render` and `h3_render` types (including `native_layers_glue/h3.rs`) |
| `engine` | `render::level_light::Footprint` supplies extra lightmap sample offsets in units of bounding radius. `h1-render` registers the four scenery offsets for converted levels. | none |
| `hud-kit-core` | `damage_glow::DefaultGlow`, `register_default` and `default_for` (built: `h3-render` registers `Halo3Glow`, which claims its HUD's damage marker and lends Halo 3's slow bullet response to a hit whose effect has none, [hud.md](../games/h3/hud.md#damage-glow)) | none |
| `engine` | `render::live_cubes::LiveCubeLevel`: which levels' objects read the live probe for their cubes (built; `h1-render` claims by the `ltmp` marker; it sits in `engine` because `native-render` is guest-free); `render::level_light::LevelObjectLight`: a level that lights its objects itself, whose light the record refresh writes over Halo 2's build for the body's sphere (built; `h3-render` answers from its probes while a Halo 3 level is installed) | none |

Which game answers which capability, and the one router a seam's steps sit behind, is [game-capabilities.md](game-capabilities.md).

When a seam you need does not exist yet, add it to the engine crate in
this shape, in the same branch as the first game code behind it, and add
it to this table.

## Level sources

Studio's Open level picker lists the levels each game's own discs and map
folders hold. The host reads the disc folder without knowing a game, and
each game's crate names what it owns:

```
 level_sources::Facts::gather(folder)       what each disc image and .map header is
        │
 Registry::find ── Finder (one per game) ── Found { game, slug, edition, path, levels[mode] }
        ▲ register()
 level-sources::host   (Halo 2: Xbox disc, Map Pack, DLC, PC maps)
 h1-store::finder      (Halo 1: Xbox disc, PC, Custom Edition)
 h3-map::finder        (Halo 3: Xbox 360 disc)
 campaign-evolved-map::finder   (Campaign Evolved: a UE5 IoStore Paks folder, claimed by the `.utoc` magic)
        │
 studio  app/level_catalog.rs  ── joins the install state, builds the tabs
```

| Part | Where | What |
|---|---|---|
| `Facts` | `crates/tools/level-sources/src/facts.rs` | each disc's layout (Map Pack, Xbox title ID, Xbox 360) and each `.map`'s first `0x800` bytes, from the folder and its immediate subfolders |
| `Finder` | `level-sources/src/lib.rs` | `game()` (key, label, tab order) and `find(&Facts)`; it claims by content (rule 5): a title ID, a cache version, a header word, never a file name |
| `Registry` | same | `register`, `games`, `find` (sorted by game, edition, slug, path), `picture` |
| picture | `Finder::picture` | the level's picture as encoded PNG or JPEG bytes, read at run time from the user's own files: Halo 1 the store's rendered card (`<data>/tags/halo1/levels/<stem>/preview.png`, `h2 h1 cards`), Halo 3 the import's `preview.jpg` else the disc's `maps/images/<picture>.blf` through `maps/info/<stem>.mapinfo`; none in the repository. Studio reads them on a thread after each folder look and draws a glyph for a level with none |
| things | `Finder::things` | what one level has to place, read from its map's own tag index before anything is converted: the Halo 2 group each thing converts to and its store path (`halo1\vehicles\warthog\warthog`; a Halo 1 actor variant is a `char`). Studio's picker lists them, and converts a source when one of them is first wanted |
| the call | `studio::app::level_catalog::registry` | one `register` per game, the composition root |

Studio opens imported levels through `studio::app::store_levels::StoreLevels` (`holds`, `store_file`). The window's `FromStore` calls `boot::store_status::level_store_file` with the store folder's `level_store::key::Game`. Tests supply an invented store. The worker reads the same seekable Halo 2 image as the game, fetching raw resources by range ([Halo 3 in Studio](../games/h3/import.md#in-studio)).

`workspace::level_sandbox` includes a stored `wgeo` tag sharing an imported
scenario BSP's key path as an additional build root. The same path serves
wide render geometry with the structure's retail collision.

Store addressing uses the `level_store::key::Game` descriptor registry,
filled from the game registry: each manifest names its store place
(`game_registry::Store`: folder slug, tag-key prefix, map-name prefix and
stored tag format; [game-capabilities.md](game-capabilities.md#identity)),
and `game::sandbox::register_stores`, called by `boot::register_games` (at
the start of `h2`'s and `h2studio`'s `main`, and in `register_level_build`
and the run) and by web-runtime after the games register, hands each to the level store
before the game or Studio reads it. Halo 1's and Halo 3's descriptors are
also built into `level_store` (a known gap below); `register_stores` asserts
they agree with the manifests. `Game::all()` searches the built-in folders
first, then registered folders. The resolver accepts the folder-qualified
level name and the corresponding prefixed map name. Campaign Evolved's
manifest names its store, which holds Halo 2 tags
([E10 import](../games/campaign-evolved/import.md));
`campaign_evolved_import::register` registers the same descriptor.

To add a game: write `<game>-<role>::finder` with a `Finder`, add its
`register` to that function, and add its disc or folder to the Open level
picker's tabs by nothing else: the tab is the game's `GameInfo`. The
slugs a finder uses (`halo1-xbox`, `ce`) are the installer's kinds
(`cmd_import::Kind::slug`), which is how a card imports or opens its source.

## Tools

A tools crate reads another game through plain data in a `formats` crate, never through a `games` crate. What the cut has put there:

| Need | Where it lives |
|---|---|
| A tag built outside the cache (`Converted`, `SELF_ID`) | `map::converted` |
| An invented `bitm` for fixtures | `map::flat_bitmap` |
| Map sound gestalts, locale rows and stored sky scale | `tag-writers`, shared by importers, `workspace` and kits |
| The Halo 2 `sky ` reader | `map::sky` (`h1_assets::sky::h2` re-exports it) |
| Halo 1 maps as Studio's read-only source | `h1-view`, used by `studio` only |
| The levels a disc folder holds, by game, edition and kind | `level-sources`; each game's `finder` module registers with it |

## Known gaps

Code that predates this page and breaks it. Do not add to it. Leave it
where it is unless your change rewrites it anyway; the cleanup moves it.

| Where | Breaks |
|---|---|
| `cmd-h1` in `apps` (uses `cli-common`) | rule 3 |
| `game-core/src/h1_options.rs` and `h1_options_row.rs`: the Sandbox rows and the Game Setup list primitives (`LOBBY_MAP`, `CHANGE_MAP`, `SetupRow`, `insert_row_ordered`) that the lobby, skulls and clankers modules and their tests share; a settings-row seam has to move the row statics, `page` and the Skulls page's `OptionRow` use together, and split the Halo 2 lobby list code out of `h1_options_row` first | rule 2 |
| Every engine crate that depends on a `games` crate: one `[[exception]]` each in `scripts/crate-domains.toml`, whose `until` names this page | rule 1 |
| `sim-objects` `MovementModel::{Halo1, Halo3}` (`src/movement.rs`) | rule 2: the sandbox's model words are an enum of two games; the move is a registered key (a string word the steps claim) |
| `level-store` `key::Game::{Halo1, Halo3}`, `game-core` `map_select::Category::{Halo1, Halo3}`, `hs` `recording::Game`, and `workspace`'s comparisons with `level_store::key::Game::Halo1`/`Halo3` | rule 2: the games are the registry's ([game-capabilities.md](game-capabilities.md#identity)); these readers still name two of them ([What it replaces](game-capabilities.md#what-it-replaces)) |
| `h1-sim` `Halo1Movement` | every type control but the tread's is ported; the tread type answers its slice's gap after reading the store and the structure the vehicle host lends (`VehicleHost::step_structure`); the biped step is a named gap ([physics.md](../games/h1/physics.md), "What's left"); when it runs, the biped's registered route replaces only Halo 2's movement, where retail Halo 1's `0x4c980` replaced the whole update |
| `studio` (`src/api/h1_look.rs` reaches `h1-render`'s looks), `editor-core`, `cmd-live` | rule 2 |
| `cmd-import`'s `scan` and `Kind` (the installer's own detection of the same discs and folders the finders name; `level_catalog_tests` keeps the two equal) | rule 5: the installer should read `level_sources::Registry::find` and keep only the install states |
| `content-kit`, `skybox`, `workspace` and `firefight-kit` in `tools`: one `[[exception]]` each per Halo 1 crate they call (`h1-assets`, `h1-convert`, `h1-map`, `h1-objects`, `h1-campaign`) | rule 1: they stage, sandbox and rebuild Halo 1 content through the converters' own functions (`Converted` trees, shader and material tables, `ScenarioAi`); the cut is an importer seam in `content-kit` that `h1-*` implement and the apps register, which has not been built |
| The modules in the seam table above | rule 2 |
| `level-objects` and `game-render` (`native_objects_glue`, `native_world_glue`, `first_person_*`, `lights_glue`, `native_layers_glue/h3.rs`): names `h1-render` and `h3-render` types, with `[[exception]]`s; the shape of a fix is a per-family object and layer seam, which moves the glue with it | rule 1 |
| `native-render/src/family/view.wgsl`: keeps the `h1_position` and `h1_w_depth` identifiers the shared view block grew from; families that do not claim levels by tag content are installed by the host per level, with no claims registry | rule 2 |

## Not verified

- The seam traits above are a shape, not code, except `engine::render::live_cubes`, `engine::render::level_light`, `native_render::family::ShaderFamily`, `frame_graph::game_stages::FrameStage` and the `sim-objects` seams (`MovementStep`, `DamageStep`, `VehicleBehaviour`, `GravityScale`) and `sim-havok`'s `ContactFilter`.
- Whether `games` crates need a guest-free tier like `engine` has.
