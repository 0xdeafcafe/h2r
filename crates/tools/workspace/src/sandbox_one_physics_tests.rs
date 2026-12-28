//! One choice of physics moves everything in a match, whatever was chosen,
//! whichever game the level is and wherever a thing came from
//! (docs/games/h1/physics.md, "One physics for the match"). The choice goes
//! the way a match's does: the sandbox mix, the level build's drives, then
//! the movement registry. Every tag is invented.

use std::sync::Arc;

use sim_objects::gravity::GravityScales;
use sim_objects::grenade_steps;
use sim_objects::movement::{Claim, Data, Kind, MovementModel, Route, route};
use sim_objects::steps::{MovementStep, MovementSteps, Step, StepHost};
use vfs::level_map::NATIVE;

use super::*;

/// Halo 3's step as it is registered: it moves bipeds and no vehicle.
struct BipedsOnly;

impl MovementStep for BipedsOnly {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }
    fn serves(&self, kind: Kind) -> bool {
        kind == Kind::Biped
    }
    fn claims(&self, format: sim_tags::formats::TagFormat) -> bool {
        format == sim_tags::formats::TagFormat::Halo3
    }
    fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
        Step::Unported("not stepped here")
    }
}

fn steps() -> MovementSteps {
    let mut steps = MovementSteps::default();
    h1_sim::seam::register_in(&mut steps);
    steps.register(Arc::new(sim_objects::vehicle::Halo2Step));
    steps.register(Arc::new(BipedsOnly));
    steps
}

fn model(game: &TableGame) -> MovementModel {
    MovementModel::from_word(game.movement).unwrap()
}

/// The game whose update moves a biped of `own`'s, with its record of the
/// physics' game or without one (an actor the level build made none for).
fn biped(steps: &MovementSteps, physics: MovementModel, own: &TableGame, record: bool) -> MovementModel {
    use sim_tags::formats::TagFormat as Format;
    let format = match model(own) {
        MovementModel::Halo1 => Format::Halo1,
        MovementModel::Halo2 => Format::Halo2,
        MovementModel::Halo3 => Format::Halo3,
    };
    let claim = steps.claim(physics, Kind::Biped, format);
    match route(physics, Kind::Biped, Data { claim, globals: record, native: false }) {
        Route::Halo2 => MovementModel::Halo2,
        // A gap under physics that needs records holds the biped still: it
        // is never handed to another game's update.
        Route::Gap(m) => {
            assert!(claim == Claim::Lacks && steps.for_model(m).unwrap().requires_records(), "{m}: another game's update runs");
            m
        }
        Route::Registered(m) | Route::Native(m) => m,
    }
}

/// The game whose drive the level build leaves on `own`'s vehicle of
/// `role`; `None` for a turret, which has no drive in any game.
fn drive(games: &[TableGame], tags: &[LooseTag], m: &Mix, own: &TableGame, role: &'static str) -> Option<MovementModel> {
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let physics = games.iter().find(|g| g.id == m.physics).unwrap();
    let mut set = vec![physics.sandbox(None)];
    if own.id != physics.id {
        set.push(own.sandbox(Some(role)));
    }
    let mut resolved = resolve(set, &held).unwrap();
    resolved.add_mix(m).unwrap();
    assert_eq!(resolved.get(&m.id()).unwrap().movement.word(), physics.movement, "{}", m.id());
    let (_, path, kind, ..) = own.vehicles.iter().find(|v| v.0 == role).unwrap();
    let (scnr, matg) = (k(b"scnr", r"levels\test\test"), k(b"matg", r"globals\globals"));
    let source = SandboxSource::new_with_drives(Mem(tags.to_vec()), resolved, &m.id(), scnr, matg, table_drives()).unwrap();
    let outcome = source.drive_outcome(&k(b"vehi", path));
    if *kind == 6 {
        assert!(outcome.as_deref().is_none_or(|o| o.contains("a turret")), "{path}: {outcome:?}");
        return None;
    }
    match outcome.as_deref() {
        // At home: Halo 1's own record, or Halo 2's form, Halo 3's vehicles'.
        None if model(own) == MovementModel::Halo1 => Some(MovementModel::Halo1),
        None => Some(MovementModel::Halo2),
        Some(o) if o.starts_with("refit") => Some(MovementModel::Halo2),
        Some(o) if o.starts_with("made") => Some(MovementModel::Halo1),
        Some(o) => panic!("{path} under {}: {o}", m.id()),
    }
}

/// (chosen game) x (level's game) x (thing's game) x (what it is): every
/// row runs the one physics. Halo 3's moves its bipeds by its own step and,
/// until `h3-sim` moves vehicles, everything else by Halo 2's.
#[test]
fn every_thing_in_a_match_runs_one_games_physics() {
    const DRIVEN: [(&str, &str); 5] = [
        ("tracks", "vehicle.scorpion"),
        ("wheels", "vehicle.warthog"),
        ("hover", "vehicle.ghost"),
        ("flying", "vehicle.banshee"),
        ("turret", "vehicle.turret.shade"),
    ];
    let games = games();
    let tags: Vec<LooseTag> = games.iter().flat_map(TableGame::tags).collect();
    let steps = steps();
    let mut gravity = GravityScales::default();
    gravity.register(Arc::new(h1_sim::gravity::Halo1Gravity));
    let halo1_falls = gravity.factor(MovementModel::Halo1);
    assert_ne!(halo1_falls, 1.0, "Halo 1's gravity is told from the world's");
    grenade_steps::register_launch(Arc::new(h1_sim::grenade::Halo1Launch));

    let (mut rows, mut wrong) = (0, Vec::new());
    for chosen in [NATIVE, "h1", "h2", "h3"] {
        for level in &games {
            let asked = if chosen == NATIVE { level } else { games.iter().find(|g| g.id == chosen).unwrap() };
            let physics = steps.whole(model(asked));
            assert_eq!(physics, model(asked), "the one word every mover reads");
            let rest = if physics == MovementModel::Halo3 { MovementModel::Halo2 } else { physics };
            for own in &games {
                // Everything but the physics is the thing's own game's.
                let m = Mix {
                    hud: own.id.into(),
                    weapons: own.id.into(),
                    vehicles: own.id.into(),
                    bipeds: own.id.into(),
                    characters: own.id.into(),
                    gameplay: own.id.into(),
                    campaign: own.id.into(),
                    physics: chosen.into(),
                    ..mix()
                }
                .resolve_native(level.id);
                let mut row = |thing: &str, want: MovementModel, runs: MovementModel| {
                    rows += 1;
                    if runs != want {
                        wrong.push(format!("chosen {chosen}, level {}, {thing} of {}: {runs}, not {want}", level.id, own.id));
                    }
                };
                row("player", physics, biped(&steps, physics, own, true));
                // Halo 3's numbers come with the match, for every biped.
                row("AI", physics, biped(&steps, physics, own, physics == MovementModel::Halo3));
                for (thing, role) in DRIVEN {
                    row(thing, rest, drive(&games, &tags, &m, own, role).unwrap_or(rest));
                }
                let launch = grenade_steps::launch_for(physics).map_or(MovementModel::Halo2, |l| l.model());
                row("grenade", rest, launch);
                let falls = gravity.factor(physics);
                row("crate", rest, if falls == halo1_falls { MovementModel::Halo1 } else { MovementModel::Halo2 });
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(rows, 4 * 3 * 3 * 9);
}
