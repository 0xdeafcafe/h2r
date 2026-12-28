# Game capabilities: what each game declares, and the bridge every object crosses

Status: Partly built. Slice 0 (the registry, a manifest per game, `h2 games`), slice 1 (vehicles: every vehicle crosses a registered step, Halo 2's included), slice 2's build half (dual modes for every biped under a dual-wield weapon set), slice 4 (health and HUD: model words resolved through the registry), slice 5 (the other step seams cross one shared router, `sim_objects::bridge`, Halo 2's native entries included) and slice 6 in part (identity: the sites ask the registry for a game's folder, words and levels; the level store's built-in games, the map list's categories, the recording stream's table and the installer's games remain) are built; the routers read the registered entries and the definition's home, not yet a recorded bridge. It takes over slice 5 of [cross-game-data.md](cross-game-data.md) ("Model words and one router") and extends it to Halo 2 and to features that are not facets (dual wielding, animation modes).
Code: `crates/engine/game-registry/src/lib.rs` (`Capability`, `Game`, `register`), `crates/games/{h1,h2,h3}-game/src/lib.rs` and `crates/games/campaign-evolved-game/src/lib.rs` (the manifests), `crates/apps/h2-tools/src/games_cmd.rs` (`h2 games`), `crates/apps/boot/src/lib.rs` and `crates/apps/web-runtime/src/services.rs` (registration), `crates/engine/sim-objects/src/{movement,steps,vehicle,vehicle_behaviour}.rs` (the vehicle routers, `vehicle::Halo2Step`), `crates/tools/workspace/src/sandbox_source/dual_wield.rs` (dual modes at build), `crates/extensions/game-core/src/{health,hud,hud_swap}.rs` (the health and HUD models at run), `crates/engine/sim-objects/src/{bridge,native}.rs` (the shared step router, Halo 2's entries), `crates/extensions/game-core/src/sandbox.rs` (`register_stores`, `game_word`), `crates/tools/workspace/src/sandbox.rs` (`sandbox::Game`, `store_game`), `crates/live/bots/src/cache.rs` (nav keys), `crates/apps/studio/src/api/tag_search.rs` and `crates/apps/studio/src/app/imports.rs` (identity, slice 6). Tests: `crates/engine/game-registry/src/tests.rs`, `crates/tools/workspace/src/sandbox_dual_wield_tests.rs`, each manifest crate's `answers_keep_the_rules`, `sim_objects::movement::tests` (the vehicle route table), `sim_objects::bridge::check_table` run by each seam's `*_routes_by_the_shared_table` test, `sim_objects::native::tests`, `game-core` `health/tests.rs` (`the_health_word_picks_the_model_whatever_the_hud`), `hud.rs`, `hud_swap_tests.rs`; for identity `game-registry` `a_site_finds_a_game_by_its_folder_words_levels_and_models` and `explain_names_the_store`, `game-core` `sandbox::tests::a_loaded_level_is_its_guest_games_and_the_store_takes_the_registrys_places` and `campaign_cache::tests`, `workspace` `sandbox_tests.rs` and `onto::tests`, `bots` `cache::tests::same_stem_maps_of_different_games_get_different_files`, Studio `tag_search::tests` and `level_catalog_tests`.
Switch: none.

Every game, Halo 2 included, registers a **manifest** that answers every
**capability** in the engine's catalogue: what the game has, and for what it
lacks, how its content gets it. The build picks one **bridge** per object and
capability from those answers and the match's wants. The running game runs
the recorded bridge. The rule that must hold: no object reaches a capability
except through its game's bridge, Halo 2's own included, and no route falls
back in silence.

```
 capability catalogue (engine; a closed enum, names no game)
   vehicle.drive · weapon.dual_wield · unit.animation · unit.health · hud · …
                 │  every game answers every row (no wildcard arm)
   ┌─────────────┼───────────────┬───────────────┬──────────────────┐
   halo2         halo1           halo3           campaign-evolved
   own           own(h1 step)    host            borrow
                 │
 build ─ resolver: match wants × object's game answer ─► one bridge per object × capability
                 │  written to the image beside `homes`; listed by `h2 sandbox explain`
                 ▼
 run ─── one router per capability, keyed by the recorded bridge
         (Halo 2's update is a registered step, not a short-circuit)
```

| | Today | With capabilities |
|---|---|---|
| A game says what it can do | nowhere; inferred from `TagFormat`, path prefixes, sandbox words | its manifest, one answer per capability |
| A new capability | a branch per game that needs it, found by playing | a compile error in every game until each answers |
| Halo 2's content | its vehicles cross Halo 2's registered step (`vehicle::Halo2Step`); its bipeds take Halo 2's update (its step serves none); every other step seam routes it through Halo 2's native or off entry (`sim_objects::native`) | crosses its own bridge like any game's |
| A missing piece | a named gap, then Halo 2's update (vehicles, bipeds, every step seam: `movement::Gaps`, `bridge::gaps`) | a named bridge or a build error, per object |

## Terms

| Term | Meaning |
|---|---|
| Capability | one thing the engine can make an object do, with one canonical form: `vehicle.drive`, `weapon.dual_wield`, `unit.animation`. Coarser than a facet: a capability names the facets it fills and the step that runs them |
| Manifest | a game's registration: its key (`halo1`), its source kinds (the level finder's), and its answer to every capability |
| Answer | what a game says for one capability: `own`, `host`, `derive`, `borrow`, `off` |
| Canonical form | the one shape the engine runs a capability on: Halo 2's tag fields plus meaning-named extension fields ([cross-game-data.md](cross-game-data.md), "The facet") |
| Bridge | the path one object takes into a capability: its game's converter half (build) and step half (run). Halo 2's is identity at build and its own update at run |
| Wants | what a match's Gameplay sandbox asks of each capability: on, off, or a model word |

## The answers

| Answer | The game… | The build | At run | Example |
|---|---|---|---|---|
| `own(step)` | has it, by its own rules | the converter fills the canonical form and the game's extension fields | the game's registered step | Halo 1 `vehicle.drive` (`Halo1Movement`); Halo 2 everything |
| `host` | has it, by Halo 2's rules | the converter fills Halo 2's fields | Halo 2's step, registered under `halo2` | Halo 3 `vehicle.drive` (with `own` for `vehicle.behaviour`) |
| `derive(fn)` | lacks it; makes it from what it has | calls the game's function | as the derived data's model | Halo 1 bipeds' dual modes, retargeted from the Weapons axis player's under a dual-wield set |
| `borrow` | lacks it; the role donor gives it | the facet ladder ([cross-game-data.md](cross-game-data.md), "How the build resolves a mix") | the donor's model | Halo 1 `weapon.hud` today |
| `off` | lacks it, and its objects never do it | clears the canonical flag; lists it once per object | nothing | Halo 1 `weapon.dual_wield`, under decision 2 below |

`off` is an answer, written down and shown in the report. A capability with
no answer does not compile.

## The manifest

Built: `game_registry` (`crates/engine/game-registry`, guest-free, names no
game) and one manifest crate per game, `h1-game`, `h2-game`, `h3-game`,
`campaign-evolved-game`, each answering as today's code behaves.

Campaign Evolved's partial player and weapon fills answer compatible
movement, firing and projectile flight `host/owed`: source tuning fills canonical Halo 2 fields,
while source movement curves, weapon accuracy curves and other unconverted
behaviour remain named gaps. Source geometry, textures, rigs and Blam graphs
use canonical host rendering and animation. FP weapon geometry attaches in
its rest pose; independent UE weapon mechanics remain owed. Damage, effects,
physical routes and HUDs retain declared host dependencies.

No Evolved runtime step is registered.
The E10 world importer answers its object placements by their donor's game:
a placement takes the Halo 1 object its path resolves to
([../games/campaign-evolved/import.md](../games/campaign-evolved/import.md)).

```rust
// engine: game_registry
pub enum Capability { UnitMovement, UnitAnimation, UnitDualWield, UnitHealth, /* … 21 */ }
pub struct Reply { pub answer: Answer, pub state: State, pub note: &'static str }
pub trait Game: Send + Sync {
    fn key(&self) -> &'static str;                       // "halo1": the model word, the sandbox word
    fn name(&self) -> &'static str;                      // "Halo: Combat Evolved"
    fn label(&self) -> &'static str;                     // "Halo 1": lists and notices
    fn level_word(&self) -> &'static str;                // "h1": light and sky packages
    fn words(&self) -> &'static [&'static str] { &[] }   // "ce", "halo 1": typed in a search
    fn store(&self) -> Option<Store>;                    // its place in the level store; None: the host
    fn campaign_levels(&self) -> &'static [&'static str] { &[] } // "a10": its converted campaign levels
    fn answer(&self, capability: Capability) -> Reply;
    fn health(&self) -> Option<Health>;                  // its health model, if it registers one
    fn hud(&self) -> Option<Hud>;                        // its HUD model
    fn hosts(&self) -> bool { false }                    // the host: its models are the fallback
}
pub struct Health { pub body_heals: bool }
pub struct Hud { pub sensor: SensorCentre, pub energy_huds: &'static [&'static str] }
pub enum SensorCentre { Host, Map, Layout }
pub struct Store { pub dir: &'static str, pub key_prefix: &'static str, pub map_prefix: &'static str, pub format: &'static str }

// game: h1_game
impl Game for Halo1 {
    #[deny(clippy::wildcard_enum_match_arm)]
    fn answer(&self, capability: Capability) -> Reply {
        match capability {
            Capability::VehicleDrive => Reply::own("h1-sim steps the h1mv record; drive_facets …"),
            Capability::WeaponDualWield => Reply::off("the set has no dual weapons …"),
            Capability::UnitDualWield => Reply::derive("converted graphs have no dual classes; … retargets …"),
            // … every variant, no `_ =>`
        }
    }
}

// app: boot::register_games (every main: h2, h2studio; register_level_build, the run),
// web-runtime::content::register_games, h2-tools games_cmd::register
h2_game::register(); h1_game::register(); h3_game::register(); campaign_evolved_game::register();
game::sandbox::register_stores(); // boot, web-runtime: the level store's games are the registry's
```

| Part | Holds |
|---|---|
| `Reply::state` | `Built`, or `Owed`: the answer is the design and the note says what runs instead |
| `Capability::chosen_by` | the axis that picks the capability for the whole match, if any ([Match-wide capabilities](#match-wide-capabilities)) |
| `Game::problems` | a required capability answered `off`, an empty note, an `own` built `unit.health` or `hud` (or the host's) with no model registered; `register` panics on any |
| `Registry::register` | refuses a second game that says it hosts (`Refused::SecondHost`), or a second game with one store folder (`Refused::StoreTaken`) |
| `health_model(word)`, `hud_model(word)`, `host()` | a model word's registered model and game; the host |
| `of_store_dir(dir)`, `of_word(word)`, `of_campaign_level(name)`, `of_models(movement, health)`, `stores()` | a game by its store folder, a word a person types, one of its campaign levels, a loaded level's model words (the guest's, else the host); every store place ([Identity](#identity)) |
| `h2 games list`, `h2 games explain [GAME|CAPABILITY]` | the answers, with owed ones marked (`h2-tools` `games_cmd.rs`) |

Halo 2 registers like any other game. Its steps are the engine's native
updates, marked native (`MovementStep::native`) so the router runs them in
place: its vehicle step is built (`sim_objects::vehicle::Halo2Step`, slice
1), and its entries on the other step seams (`sim_objects::native::register`,
slice 5) are native where it has behaviour and off where it has none. The
router treats Halo 2 the same as any other game.

### Health and HUD models

The sandbox file's `health` and `hud` words are game keys. The level
build records them (`game_core::sandbox::Built::{health, hud}`), and
`game-core` resolves each through the registry when the level loads; no
engine or extension code names a game.

| Word resolves to | Read by | What the model holds |
|---|---|---|
| `health_model(word)` | `game_core::health::HealthModel` | `body_heals`: false holds the host's body regeneration back (Halo 1's). The build fits a health meter to the player's HUD (`workspace::sandbox_health`) under the same rule (`sandbox::Game::needs_health_meter`) |
| `hud_model(word)` | `game_core::hud::HudStyle`, `hud_swap` | the sensor centre (`Host`: the executable's table; `Map`: the converted map's measured centre; `Layout`: the word's profile in `content/modes/hud-layouts.yaml`) and the energy weapons' HUDs, before the host's |

| Game | `health` | `hud` |
|---|---|---|
| Halo 2 (the host) | heals | `Host`; `ui\hud\plasma_sword`, `pr_hud`, `pp_test` |
| Halo 1 | does not heal | `Map`; its plasma rifle and pistol HUDs |
| Halo 3 | none: `unit.health` owed | `Layout`; its sword, plasma rifle and pistol HUDs |
| Campaign Evolved | none | none |

A word with no registered model (Halo 3's `health`, an unknown word in an
old image) runs the host's model, with a warning naming the word, at each level load. `H2_HEALTH_MODEL`
takes a registered health word.

Halo 3's own vitality is owed. It runs on Halo 2's damage update with
converted numbers, and what it does differently is converted but not run:
the `hlmt` extension `h3_damage_flags` (shield depletion permanent,
health regrowing while dead, the recharge sound only from empty,
`ignore_force_minimum_transfer`, `ai_do_not_damage_without_player`, written
by `h3-convert` `characters.rs`, read by no step), the `jpt!` spike bump
`h3_area_of_effect_spike_damage_bump`, and damage table element 1 (variant
bit 7). The native damage update (`sim_objects::damage_update`) has no step
keyed by the health model to run them, and which flags Halo 3's
multiplayer bipeds set is not read from the disc.

### Identity

The registry is the list of games. A site that needs a game's folder,
map prefix or words asks it; the answers sit in each game's manifest.

| Game | `label` | `level_word` | `words` | `store` (folder, key prefix, map prefix, format) | `campaign_levels` |
|---|---|---|---|---|---|
| Halo 2 (the host) | Halo 2 | `h2` | `halo 2` | none: the disc's maps | none |
| Halo 1 | Halo 1 | `h1` | `ce`, `halo 1`, `halo ce` | `halo1`, `halo1\`, `halo1_`, `halo1` | `a10` … `d40` (`h1_game::CAMPAIGN_LEVELS`) |
| Halo 3 | Halo 3 | `h3` | `halo 3` | `halo3`, `halo3\`, `halo3_`, `halo3` | none |
| Campaign Evolved | Campaign Evolved | `campaign-evolved` | none | `campaign-evolved`, `campaign-evolved\`, `campaign-evolved_`, `halo2` | none |

| Asks | Site |
|---|---|
| the level store's games | `game::sandbox::register_stores` hands `level_store::key::Game` every store place, and asserts a built-in one agrees with its manifest (boot, web-runtime) |
| a loaded level's game, for sky and light packages | `game_core::sandbox::game_word`: `of_models` over the sandbox's movement and health words, the level word |
| a converted campaign level | `of_campaign_level`: `game_core::campaign_cache`, `workspace::onto`, the film metadata; `h1_game::is_campaign_level` in `h1-runtime` |
| a sandbox's health, HUD, movement and homes words | `workspace::sandbox::Game`, a registered key (a word no game holds does not parse; no `movement` is the host's); the player HUD takes a health meter when the health model's body does not heal (`needs_health_meter`) |
| a sandbox's store game | `Sandbox::store_game`: the store game whose key prefix is the sandbox's; none for another prefix |
| a nav key's game | `bots::cache::{nav_key, nav_key_of, source_key}`: the level store's games and its map names |
| a tag path's game, a search's game word, an import tab's store | Studio: `tag_search::{game_of, game_word}`, `imports::store_game` |

## Match-wide capabilities

Some capabilities are picked once for the whole match by one axis of the
mix, whatever game each object came from. Any game's objects can be in any
match, so every game must support every model of them: `off` is refused at
registration (`Capability::required`).

| Capability | Picked by | So every game must |
|---|---|---|
| `unit.dual_wield`, `hud.dual_wield` | Weapons: the weapon set offers dual wield and is balanced for it (`weapon.dual_wield`, which may be `off`) | let its bipeds hold two and its HUD draw two |
| `unit.health`, `hud.health` | Gameplay (the sandbox's `health` word) | run its bipeds under any health model and show what the model needs (a health meter for a body that does not heal) |
| `vehicle.drive` | Physics (the sandbox's `movement` word) | drive its vehicles under any game's physics, Halo 1's included |
| `unit.movement` | Physics, the same word | move its bipeds under any game's movement |

Halo 2's form is the hub for `vehicle.drive`. A game whose vehicles keep a
record of their own (Halo 1's `h1mv`) registers a reader (its record into
Halo 2's form) and a maker (Halo 2's form into its record) in
`tags::facets`, so every vehicle reaches every physics in at most
two hops and no game's code names another ([cross-game-data.md](cross-game-data.md#vehicledrive)).
A game whose vehicles are in Halo 2's form (`host`, Halo 3's) is covered
both ways with no code.

## What a match wants, and the bridge it gets

The mix's axes state what the match wants of each capability (Weapons for
dual wield, Gameplay for health, Physics for drive and movement). The resolver runs at
the level build (cross-game-data decision 4a), once per object and
capability:

| Match wants | Object's game answers | Bridge |
|---|---|---|
| off | anything | off for the match, listed once |
| model M | `own`, home is M | the object's own step |
| model M | `own`, home is not M, portable facet | the ladder fills from M's donor |
| model M | `own`, home is not M, bound facet | through the hub: the object's reader into Halo 2's form, then M's maker (or Halo 2's step when M is `halo2`). The report names it |
| model M | `host` | M's maker from Halo 2's form, or Halo 2's step |
| model M | `derive` | the game's function, then as above with the derived data's model |
| model M | `borrow` | the ladder |
| model M | `off` | only for a capability no axis picks: the object never does it, listed per object |

The bridge goes into the image beside `ImageEntry::homes`. The router reads
it there and never asks which game a tag came from.

## The step router

Built (slice 5): `sim_objects::bridge`. Every step seam other than movement
and vehicle behaviour is one `bridge::Registry` keyed by model word, and one
router over (capability, model word) routes it. A game registers, per
capability, the entry its manifest answers:

| Entry | Manifest answer | Its objects run |
|---|---|---|
| `Step` | `own`, with a step | the game's step |
| `Native` | `own`, by the engine's update (Halo 2's) | the engine's update in place, no step call |
| `Host` | `host` | the native entry's |
| `Off` | `off` | nothing |

`Registry::route(want, data)` resolves both words through their entries (a
host to the native entry's word) and they meet, or the object is a named gap
(`bridge::note_gap`, listed by `bridge::gaps`), and the engine's own code
runs:

| Wanted | Data | Route |
|---|---|---|
| another word | a game's own step | gap (`Why::Refused`): the match does not enable the object's game; the grenade and weapon routers panic in tests on it (`logging::gap!`) |
| `w` | `w` | `w`'s step, or the native update |
| any | off | nothing |
| `w` | another word | gap: the object lacks `w`'s data |
| off | a word | gap: the match does not run the object's data |
| no entry, or a host with no native entry | any | gap |

The registries are read once per object per seam per tick, so a read takes
no lock: `bridge::Published` holds the registry behind an atomic pointer and
each registration publishes a new one (the old one is leaked; registrations
are a few dozen at startup). The match's movement model is mirrored in
atomics under its lock (`movement::model`, `movement::resolve` once sealed).

| Seam (capability) | Wanted word | Halo 1 | Halo 2 | Halo 3 |
|---|---|---|---|---|
| `DamageStep` (`unit.hit_aftermath`) | the match's | off | off | step |
| `GravityScale` (`object.gravity`) | the match's | step | native | host |
| `FloaterSource` (`object.floating`) | the object's | step | step (`Halo2Floats`) | step |
| `GrenadeStep` (`unit.grenades`) | the match's | host | native | step |
| `LaunchStep` (`grenade.launch`) | the match's | step | native | host |
| `EquipmentStep` (`unit.equipment`) | the match's | off | off | step |
| `WeaponStep` (`weapon.fire`) | the match's | host | native | step |
| `ProjectileStep` (`projectile.flight`) | the match's | host | native | step |
| `DetachRule` (`vehicle.detach`) | the object's | off | off | step |
| `MachineRules` (`device.machines`) | the object's | host | native | step |

The match's word gates a seam (`bridge::gated`) where the data and the match
must both be the game's (decision 1 of [weapon-sim.md](../games/h3/weapon-sim.md)).
The data's word is the definition's home, the game of its format
(`bridge::model_of`); the image records no per-datum bridge yet, and
`model_of` is where it is read once it does. The traits keep `model()` and
their step methods; none has `claims(TagFormat)`. Halo 2 registers its
entries in `sim_objects::native::register`, Halo 1 in
`h1_sim::seam::register_entries` and Halo 3 beside its steps
(`h3_sim::seam::register`), each as its manifest answers.

## The three that hurt most

### Vehicle physics

| | Today | With capabilities |
|---|---|---|
| Halo 2 | `own` (built): Halo 2's update is the `halo2` vehicle step (`sim_objects::vehicle::Halo2Step`, registered by `boot`), a native step that `movement::route` runs in place (`Route::Native`: no call, no allocation, the claim's one lookup); `vehicle_behaviour::for_vehicle` has no Halo 2 arm and Halo 2 registers no behaviour | the same, routed by the recorded bridge |
| Halo 1 | `own`: `Halo1Movement` claims a vehicle by its `h1mv` mark and pins Halo 1's format; the contact filter works out the vehicle's game again | `own`: the step and the contact filter are the bridge's run half, routed by the recorded bridge |
| Halo 3 | `host` (built): its step moves bipeds only, so `MovementSteps::vehicle_claim` hands its vehicles to the native step; `Halo3Vehicle` behaviour layered after Halo 2's physics | `host` for drive, `own` for behaviour |
| Any vehicle, other gameplay | the build refits or makes the drive through the hub (`sandbox_source/vehicle_drive.rs`); at run, `route` picks by `MovementModel` and the data the definition carries; a vehicle lacking the step's data, or whose game has no step, is a named gap (`movement::Gaps`), then Halo 2's update | the same build; at run, the recorded bridge; no quiet fallback |

### Dual wielding

Dual wield is the weapon set's (owner's decision 2). A match dual wields
when its Weapons axis's game answers `weapon.dual_wield` with anything but
`off`; every biped and HUD in it must then hold and draw two.

| | Today | With capabilities |
|---|---|---|
| Halo 1 weapons | no dual: `h1-objects` `arsenal.rs` keeps the low 16 flag bits | `off`, written down: Halo 1's set is balanced single |
| Halo 1 bipeds | `derive` (built): converted graphs have no `dual` classes (`h1-assets` `names.rs`); under a dual-wield set the build retargets the Weapons axis player's (below) | the same, through the recorded bridge |
| Halo 1 HUD | `own`: every weapon panel has an off-hand row, and the crosshair splits into a right and a left half on word A `0x20` (`h1-objects` `h1hud/weapon.rs`) | `own` |
| Halo 3 bipeds | `host`: keeps bits 22 to 27; its dual modes are carried, never played | `host`; owed until played |
| Halo 3 HUD | `own` (built): its converted HUD keeps its wield gates and splits a single crosshair at the aim (`h3-convert` `hud.rs`, [hud.md](../games/h3/hud.md#dual-wielding)) | `own` |
| Bots | pair guns by the flag bits | unchanged: they read the canonical flag |

#### Dual modes at build

`SandboxSource::new` asks the Weapons axis's game for `weapon.dual_wield`
(`sandbox_source::dual_wield::plan`) and records the result in
`Applied::dual_wield`. Under any answer but `off`, each player biped (the
multiplayer and campaign units, the Elite seat) whose graph has no `dual`
class takes the Weapons axis player's:

```
 Weapons axis player (halo2: masterchief, dervish)    biped (halo1: cyborg, elite)
   jmad modes → class "dual" → actions, overlays        jmad modes (no "dual")
                 │  nodes matched by role:                      ▲
                 │  "bip01 l thigh" = "l_thigh"                 │ class pushed into
                 ▼  (pelvis and both hands required)            │ the modes it has
   sample → reduce → retarget to the biped's rest → encode as the biped's format
   aim grids (codec 8): alias the biped's own aim overlay, nearest kind first
```

| Case | The build |
|---|---|
| The set answers `off` (Halo 1's) | nothing: weapons and bipeds stay single |
| The biped's graph has `dual` | nothing (`DualModes::Own`) |
| Its skeleton maps by role | dual classes retargeted into the modes the biped has; donor modes it lacks are listed (`skipped_modes`) |
| A donor node has no counterpart, or parents differ | build error naming the nodes (`map_nodes`) |
| The biped ends without a dual class | build error naming the graph (`SandboxSource::dual_modes`) |
| The unit has no graph | listed (`DualModes::NoGraph`), warned once |

First person needs nothing on the biped: each hand plays its weapon's
first-person `dual` class on the Weapons axis's arms
([../extensions/game/notes/2026-12-03-first-person-rig-facts.md](../extensions/game/notes/2026-12-03-first-person-rig-facts.md), "Dual wield (R15, R16)").
A retargeted clip carries no root motion: the build keeps its frame count and
drops the movement data.

### Animations

`unit.animation`'s answer carries the modes it covers (seats, dual, grenade
throw in a seat, first person). A mode a game lacks gets its own answer:

| Missing mode | Today | Answer |
|---|---|---|
| a seat Halo 2 has, Halo 3 not | the sandbox's `campaign_seats` alias | `borrow` (the alias table moves into the answer) |
| Halo 1 seat grenade throw | removed by the converter (`h1-assets` `jmad/player.rs`) | `off` or `borrow`, stated |
| Halo 1 dual, third person | no `dual` classes (`names.rs`); retargeted at build under a dual-wield set ("Dual modes at build") | `derive` by retarget: `unit.dual_wield` is required |
| Halo 1 dual, first person | the weapon's first-person graph on the Weapons axis's arms | nothing on the biped |

## What it replaces

| Today | Where | Becomes |
|---|---|---|
| `MovementStep` and `VehicleBehaviour` with `claims(TagFormat)` | `sim-objects` `steps`, `vehicle_behaviour` | the step router over the recorded bridge, as the other seams ([The step router](#the-step-router)) |
| `MovementModel::{Halo1,Halo2,Halo3}` | `sim-objects/src/movement.rs` | the manifest's key |
| Halo 1 and Halo 3 behaviour by store game: `level_store::key::Game::Halo1` / `Halo3` compared or owned (`takes_halo3_tags`, the Halo 1 kit's model render and ported weapons, Halo 3's globals sheet, Halo 1's stored sounds and strings) | `workspace` `sandbox.rs`, `sandbox_source.rs`, `sandbox_source/{first_person,templates}.rs`, `sandbox_globals.rs`, `level_sandbox.rs` | an answer in that game's manifest, asked by the store game's key |
| Halo 1 hit aftermath hard-coded to nothing | `damage_steps::branch`, `damage/instance.rs` | an answer in Halo 1's manifest |
| Halo 3 globals read on `model() != Halo3` and `claims(TagFormat::Halo3)` | `sim-bridge/src/sim_biped.rs` | the bridge's step reads its own store |
| Per-crate game enums: `level_store::key::Game`'s built-in `Halo1` and `Halo3` (the store's games come from the registry at boot, `register_stores`, but the built-ins stay for the readers that name them), `map_select::Category` (the map list's tabs: string-table ids sized at compile time, and Live's `MapCategory::HaloCe`), `hs::recording::Game` (the recorded stream's handler table, a format version), `cmd_import::Game` and its TUI's `ui::Game`, Studio's `store_levels::store_game` (which source kinds open from the store) | as named | the registry's list of games |

`TagFormat` stays as provenance for tools and for a shader family's claim. The
simulation stops reading it.

## Adding a game

| Write | Where | Checked by |
|---|---|---|
| the manifest: an answer to every capability, and its names, words, store place and campaign levels ([Identity](#identity)) | `crates/games/<key>-game` | the compiler: a missing arm or method fails; `Registry::register` refuses a store folder another game holds |
| its finder and source kinds | `<key>-game::finder` | `level_catalog_tests` |
| its converter into the canonical forms | `<key>-convert` | the tag round trip |
| a step for each `own` answer | `<key>-sim` | the headless behaviour suite under its gameplay |
| its sandbox file: roles, donors, wants | `content/<key>/sandboxes/` | the mix matrix |

A feature only the new game has (sprint, say) is a new capability. Adding it
fails every other game's build until each answers, most with `off` or
`borrow`.

## Rules

| Rule | Checked by |
|---|---|
| Every game answers every capability | the compiler (`clippy::wildcard_enum_match_arm` denied on `answer`) |
| No game answers `off` to a match-wide capability | `game_registry::register` panics; each manifest crate's `answers_keep_the_rules` |
| No route skips a bridge, Halo 2's included | the router has no game arm; a test registers no games and expects every route to fail |
| Every match × game resolves to a bridge per capability, or fails the build naming object and capability | the mix matrix test (cross-game-data slice 7) |
| Engine crates name no game | `cargo xtask crate-graph layers --check`, the grep of [multi-game.md](multi-game.md) |

## Migration

Each slice lands alone, keeps every sandbox playable and deletes what it
replaces in the same branch. Slices 1 to 4 of cross-game-data.md are
unaffected. This list replaces its slice 5.

| # | Slice | Adds | Deletes | Check |
|---|---|---|---|---|
| 0 | Registry and manifests (built) | `game-registry`, `h1-game`, `h2-game`, `h3-game`, `campaign-evolved-game` answering as today's code behaves; `h2 games list|explain` | nothing | the printed answers match the inventory above |
| 1 | Vehicles (built, but the recorded bridge: the router reads the registered steps) | the `vehicle.drive` and `vehicle.behaviour` routers; Halo 2's registered vehicle step; the recorded bridge | the Halo 2 short-circuit and the quiet vehicle fallback in `movement::route`; `for_vehicle`'s Halo 2 none | the headless behaviour suite per Gameplay |
| 2 | Dual wield (build half and Halo 3's HUD built; the record is not yet in the image) | the Weapons axis's `weapon.dual_wield` read at build and recorded (`Applied::dual_wield`); dual modes for every biped lacking them ("Dual modes at build"); Halo 3's HUD drawing two | nothing: Halo 1's `off` keeps `arsenal.rs` single | `sandbox_dual_wield_tests` per mix; a dual-wield match in game |
| 3 | Animation modes | mode coverage in the answer | `campaign_seats` in the sandbox files | the seat and dual modes per mix |
| 4 | Health and HUD (built) | answers for `unit.health` and `hud`; health and HUD models in the manifest | `HealthModel`, `HudStyle`'s game arms, the `Built` booleans | `hud.render` per mix |
| 5 | The other steps (built, but the recorded bridge and the `sim_biped.rs` globals reads: the router reads the definition's home) | one router over (capability, model word) for damage, grenades, launch, weapons, equipment, projectiles, machines, detach, gravity and floating (`sim_objects::bridge`); Halo 2's entries (`sim_objects::native`) | `claims(TagFormat)` on those traits; `damage_steps::branch`'s Halo 1 and Halo 2 arm; the quiet Halo 2 route of the grenade, weapon, equipment and projectile routers | the route table per seam (`bridge::check_table`); the slice-5 grep of cross-game-data.md |
| 6 | Identity (built in part: every site but the enums named in [What it replaces](#what-it-replaces) asks the registry) | the registry as the list of games: each manifest's label, level word, search words, store place and campaign levels ([Identity](#identity)); the level store's games registered from it | `store_game`'s prefix guess, `game_word`'s game arms, `HALO1_LEVELS`, bots' `QUALIFIED_GAMES`, `sandbox::Game`'s enum and its Halo 1 health meter arm; still to go: the per-crate game enums | `level_catalog_tests`, the bots' tests |

## Not verified

- Slice 1 under each Physics in the headless behaviour suite. The route table and the vehicle update's routes are unit-tested (`sim_objects::movement::tests`, `sim_objects::vehicle::tests`, `h1_sim` `gameplay_and_the_definitions_record_pick_whether_halo_1s_step_moves_a_vehicle`).
- Slice 5 in a running game: the seams' route tables and Halo 2's entries are unit-tested (`sim_objects::bridge`, each seam's `*_routes_by_the_shared_table`, `sim_objects::native::tests`); no match was played. That a gated seam's gaps are rare enough to read: a Halo 2 object under another game's gated seam is a named gap (a Halo 2 weapon, grenade table or projectile under Halo 3's gameplay), and so is a Halo 3 biped hit under Halo 2's or Halo 1's gameplay.
- The owed answers: `h2 games list` counts them per game; each note names what runs instead.
- That the Halo 3 HUD draws two weapons: the wield gates and the crosshair split are unit-tested on invented collections (`h3-convert` `hud_tests.rs`), not run on the disc or rendered. The health meter fit on it is unit-tested (`workspace` `sandbox_health_tests.rs`, `halo1_health_with_the_halo3_hud_wraps_the_band_under_the_shield_border_at_the_shields_scale`).
- Retargeted dual modes in a running game: the build half is tested on fixtures and on the disc store (Blood Gulch under Halo 1 bipeds and Halo 2 weapons: the cyborg takes 56 clips from masterchief, the Elite 93 from dervish; `real_store_dual_wield_follows_the_weapons`, ignored without the store). Playback, the aliased aim overlays and the dropped root motion were not seen.
- Campaign Evolved registers `campaign-evolved-game`, which answers every capability through its manifest.
- Slice 6 in a running game: the registry's lookups, `register_stores` and `game_word` are unit-tested on stand-ins (`game-registry`, `game-core`), the workspace and Studio sites on the real manifests; no level was loaded or built since. A sandbox fixture whose prefix is no store game's (`b\`, `x\`) has no store game: it no longer counts as Halo 1's.

## Decisions

| # | Question | Picked |
|---|---|---|
| 1 | Where a game declares its answers | a Rust `match` in its own crate, no wildcard arm: a new capability fails every game's build until each answers |
| 2 | Dual wielding | the weapon set's: the Weapons axis decides whether a match dual wields, since that is how a set is balanced; every biped and HUD must support it (`unit.dual_wield`, `hud.dual_wield` required) |
| 3 | Health | match-wide like dual wield: the Gameplay axis picks the model; every biped and HUD must support it (`unit.health`, `hud.health` required) |
| 4 | Halo 1's vehicle physics | match-wide: under Halo 1's physics every game's vehicles drive by it, and every biped and loose object moves by it, through the hub (`vehicle.drive` required) |
