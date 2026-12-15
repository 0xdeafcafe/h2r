# Game capabilities: what each game declares, and the bridge every object crosses

Status: Design. Nothing is built. It takes over slice 5 of [cross-game-data.md](cross-game-data.md) ("Model words and one router") and extends it to Halo 2 and to features that are not facets (dual wielding, animation modes).
Code: none yet. Today's dispatch is listed under "What it replaces".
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
   ┌─────────────┼───────────────┬───────────────┬──────────────┐
   halo2         halo1           halo3           the next game
   own           own(h1 step)    host            …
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
| Halo 2's content | skips the path (`movement::route` returns `Route::Halo2` first) | crosses its own bridge like any game's |
| A missing piece | quietly Halo 2's update (vehicles), or a gap (bipeds) | a named bridge or a build error, per object |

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
| `derive(fn)` | lacks it; makes it from what it has | calls the game's function | as the derived data's model | Halo 1 dual first-person animations retargeted from its single ones |
| `borrow` | lacks it; the role donor gives it | the facet ladder ([cross-game-data.md](cross-game-data.md), "How the build resolves a mix") | the donor's model | Halo 1 `weapon.hud` today |
| `off` | lacks it, and its objects never do it | clears the canonical flag; lists it once per object | nothing | Halo 1 `weapon.dual_wield`, under decision 2 below |

`off` is an answer, written down and shown in the report. A capability with
no answer does not compile.

## The manifest

```rust
// engine: crates/engine/game-registry (new, guest-free; names no game)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Capability { VehicleDrive, VehicleBehaviour, WeaponDualWield, UnitAnimation,
                      UnitHealth, UnitMovement, Hud, Grenades, Equipment, /* … */ }

pub trait Game: Send + Sync {
    fn key(&self) -> &'static str;                 // "halo1": the model word
    fn answer(&self, capability: Capability) -> Answer;
    fn register(&self, seams: &mut Seams);         // steps, families, finders
}

// game: crates/games/h1-game
impl Game for Halo1 {
    fn key(&self) -> &'static str { "halo1" }
    #[deny(clippy::wildcard_enum_match_arm)]
    fn answer(&self, capability: Capability) -> Answer {
        match capability {
            Capability::VehicleDrive => Answer::Own(&h1_sim::seam::VEHICLE),
            Capability::WeaponDualWield => Answer::Off,
            Capability::UnitAnimation => Answer::Own(&h1_sim::seam::ANIMATION)
                .missing_modes(&[(Mode::Dual, Answer::Off), (Mode::SeatGrenade, Answer::Borrow)]),
            // … every variant, no `_ =>`
        }
    }
}

// app: crates/apps/boot
let games: &[&dyn Game] = &[&h2_game::Halo2, &h1_game::Halo1, &h3_game::Halo3];
```

Halo 2's manifest lives in `crates/games/h2-game`. Every answer is `own`. Its
steps wrap the engine's native updates, so the router treats Halo 2 the same
as any other game.

## What a match wants, and the bridge it gets

The Gameplay sandbox states what the match wants of each capability
(`dual_wield: off` under Halo 1 gameplay, `vehicle.drive: halo2`). The
resolver runs at the level build (cross-game-data decision 4a), once per
object and capability:

| Match wants | Object's game answers | Bridge |
|---|---|---|
| off | anything | off for the match, listed once |
| model M | `own`, home is M | the object's own step |
| model M | `own`, home is not M, portable facet | the ladder fills from M's donor |
| model M | `own`, home is not M, bound facet | the object's game's translation into M if it registers one, else `host`: Halo 2's step on the Halo 2 fields its converter filled (cross-game-data decision 2a). Either way the report names it |
| model M | `host` | Halo 2's step |
| model M | `derive` | the game's function, then as above with the derived data's model |
| model M | `borrow` | the ladder |
| model M | `off` | the object cannot; listed per object (a Halo 1 pistol stays single in a dual-wield match) |

The bridge goes into the image beside `ImageEntry::homes`. The router reads
it there and never asks which game a tag came from.

## The three that hurt most

### Vehicle physics

| | Today | With capabilities |
|---|---|---|
| Halo 2 | `movement::route` short-circuits to `Route::Halo2` (`sim-objects/src/movement.rs`); `vehicle_behaviour::for_vehicle` returns none | `own`: Halo 2's update registered as the `halo2` vehicle step |
| Halo 1 | `Halo1Movement` claims `TagFormat::Halo1`, then reads the `H1MV` mark; the contact filter works out the vehicle's game again | `own`: the step and the contact filter are the bridge's run half, routed by the recorded bridge |
| Halo 3 | no step; `Halo3Vehicle` behaviour layered after Halo 2's physics | `host` for drive, `own` for behaviour |
| Halo 1 Warthog, Halo 2 gameplay | Halo 2's update on Halo 2 fields the converter left without drive, friction or hover points, silently | `host` through a named translation that fills those fields; what it approximates is listed in the report |

### Dual wielding

| | Today | With capabilities |
|---|---|---|
| Halo 1 | refused by accident: `h1-objects` `arsenal.rs` keeps the low 16 flag bits, so bits 22 and 23 never set | an answer: `off`, or `derive` (flags, error profile, first-person modes), decision 2 |
| Halo 3 | keeps bits 22 to 27; Halo 2's code runs it; its dual animation modes never played | `host` for the weapon; `unit.animation` lists whether its dual modes are covered |
| Bots | pair guns by the flag bits | unchanged: they read the canonical flag, which the bridge set |

### Animations

`unit.animation`'s answer carries the modes it covers (seats, dual, grenade
throw in a seat, first person). A mode a game lacks gets its own answer:

| Missing mode | Today | Answer |
|---|---|---|
| a seat Halo 2 has, Halo 3 not | the sandbox's `campaign_seats` alias | `borrow` (the alias table moves into the answer) |
| Halo 1 seat grenade throw | removed by the converter (`h1-assets` `jmad/player.rs`) | `off` or `borrow`, stated |
| Halo 1 first-person dual | no `dual` classes (`names.rs`) | follows `weapon.dual_wield`: `off`, or `derive` by retarget |

## What it replaces

| Today | Where | Becomes |
|---|---|---|
| 11 step traits with `model()` and `claims(TagFormat)`, about 5 copies of the route | `sim-objects` `steps`, `damage_steps`, `grenade_steps`, `weapon_steps`, `equipment_steps`, `vehicle_behaviour`, `gravity`, `detach_rules`, projectile and machine routes | one router per capability over the recorded bridge; the traits keep only their step method |
| `MovementModel::{Halo1,Halo2,Halo3}` | `sim-objects/src/movement.rs` | the manifest's key |
| `sandbox::Game`, `HudStyle`, `HealthModel`, the `halo1_health`, `halo1_hud`, `halo3_hud` booleans of `Built` | `workspace/src/sandbox.rs`, `game-core/src/{hud,health,sandbox}.rs` | the resolved bridges for `hud` and `unit.health` |
| Halo 1 hit aftermath hard-coded to nothing | `damage_steps::branch`, `damage/instance.rs` | an answer in Halo 1's manifest |
| Halo 3 globals read on `model() != Halo3` and `claims(TagFormat::Halo3)` | `sim-bridge/src/sim_biped.rs` | the bridge's step reads its own store |
| Game guessed from paths and words: `store_game`, `game_word`, `HALO1_LEVELS`, bots' `QUALIFIED_GAMES` | `workspace`, `game-core`, `live/bots` | the manifest's source kinds and key |
| Per-crate game enums: `level_store::key::Game`, `map_select::Category`, `hs::recording::Game`, `cmd_import::Game` | as named | the registry's list of games |

`TagFormat` stays as provenance for tools and for a shader family's claim. The
simulation stops reading it.

## Adding a game

| Write | Where | Checked by |
|---|---|---|
| the manifest: an answer to every capability | `crates/games/<key>-game` | the compiler: a missing arm fails |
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
| No route skips a bridge, Halo 2's included | the router has no game arm; a test registers no games and expects every route to fail |
| Every match × game resolves to a bridge per capability, or fails the build naming object and capability | the mix matrix test (cross-game-data slice 7) |
| Engine crates name no game | `cargo xtask crate-graph layers --check`, the grep of [multi-game.md](multi-game.md) |

## Migration

Each slice lands alone, keeps every sandbox playable and deletes what it
replaces in the same branch. Slices 1 to 4 of cross-game-data.md are
unaffected. This list replaces its slice 5.

| # | Slice | Adds | Deletes | Check |
|---|---|---|---|---|
| 0 | Registry and manifests | `game-registry`, `h1-game`, `h2-game`, `h3-game` answering as today's code behaves; `h2 games explain <key>` | nothing | the printed answers match the inventory above |
| 1 | Vehicles | the `vehicle.drive` and `vehicle.behaviour` routers; Halo 2's registered vehicle step; the recorded bridge | the Halo 2 short-circuit and the quiet vehicle fallback in `movement::route`; `for_vehicle`'s Halo 2 none | the headless behaviour suite per Gameplay |
| 2 | Dual wield | the capability, the Gameplay want, Halo 1's answer | the accidental refusal in `arsenal.rs` | a dual-wield mix under each Gameplay |
| 3 | Animation modes | mode coverage in the answer | `campaign_seats` in the sandbox files | the seat and dual modes per mix |
| 4 | Health and HUD | answers for `unit.health` and `hud` | `HealthModel`, `HudStyle`'s game arms, the `Built` booleans | `hud.render` per mix |
| 5 | The other steps | routers for damage, grenades, launch, weapons, equipment, projectiles, machines, detach, gravity | every `claims(TagFormat)` | the slice-5 grep of cross-game-data.md |
| 6 | Identity | the registry as the list of games | `store_game`, `game_word`, `HALO1_LEVELS`, the per-crate game enums | `level_catalog_tests`, the bots' tests |

## Not verified

- That Halo 2's native vehicle update can be wrapped as a step without a frame-time cost. It runs from the recompiled code today.
- Which capabilities beyond the nine named belong in the first catalogue. The facet catalogue (`workspace/src/facets.yaml`) is the starting list.
- That a Halo 1 to Halo 2 drive translation can fill the friction and hover points the converter drops. [physics.md](../games/h1/physics.md) lists them as lost.
- What Halo: Campaign Evolved's source files are and which capabilities it brings. Its manifest is where that gets written down.
