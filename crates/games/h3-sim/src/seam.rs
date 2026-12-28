//! The movement, damage, weapon and vehicle behaviour seams (docs/dev/multi-game.md, "Seams"): the
//! steps `sim-objects` dispatches to under the `halo3` model word: the
//! movement step and the vehicle behaviour claim a definition by its format
//! ([`crate::lookup`]); the other seams route through the shared router
//! (`sim_objects::bridge`) by the definition's model word. The composition root
//! calls [`register`] once at startup.

use std::sync::Arc;

use crate::hit::Halo3Hit;

use sim_objects::damage_steps::{self, DamageSteps};
use sim_objects::detach_rules::{self, Ammo, Detach, DetachRule};
use sim_objects::bridge::Entry;
use sim_objects::buoyancy::Floater;
use sim_objects::equipment_steps::{self, EquipmentSteps};
use sim_objects::grenade_steps::{self, GrenadeSteps};
use sim_objects::object_floats::{self, Definition, FloaterSource, ObjectKind};
use sim_objects::vehicle_behaviour::{self, Motion, Tick, VehicleBehaviour, VehicleBehaviours};
use sim_objects::weapon_steps::{self, WeaponSteps};
use sim_objects::movement::{Kind, MovementModel};
use sim_objects::steps::{self, MovementStep, MovementSteps, Step, StepHost};
use sim_tags::formats::TagFormat;

/// Halo 3's movement: bipeds only, with no vehicle step. Under Halo 3's
/// physics this step moves players and AI, and Halo 2's stands in for the
/// vehicles, with [`Halo3Vehicle`] on top, until this one serves them
/// (`MovementSteps::whole`, docs/games/h3/vehicles.md).
pub struct Halo3Movement;

impl MovementStep for Halo3Movement {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn serves(&self, kind: Kind) -> bool {
        kind == Kind::Biped
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn globals(&self) -> Option<&'static steps::MovementGlobals> {
        static LAYOUT: std::sync::OnceLock<steps::MovementGlobals> = std::sync::OnceLock::new();
        Some(LAYOUT.get_or_init(|| {
            let globals = h3_convert::player_globals::matg();
            let offset = |name| globals.field(name).expect("matg player field").offset;
            let row = globals.child("h3_biped_movement").expect("matg movement block");
            steps::MovementGlobals {
                format: TagFormat::Halo3,
                table: offset("h3_biped_movement"),
                row_offsets: steps::MovementTable::NAMES.map(|name| row.field(name).expect("matg movement field").offset as usize),
                run_forward: offset("h3_run_forward"),
                airborne_acceleration: offset("h3_airborne_acceleration"),
                stun_movement_penalty: offset("h3_stun_movement_penalty"),
                stun_jumping_penalty: offset("h3_stun_jumping_penalty"),
            }
        }))
    }

    fn step(&self, _: Kind, object: u32, host: &mut dyn StepHost) -> Step {
        let Some(mut motion) = host.motion(object) else {
            return Step::Unported(crate::biped::NO_MOTION);
        };
        let Some(bipd) = host.biped(object) else {
            return Step::Unported(crate::biped::NO_MOTION);
        };
        let contacts = host.contacts(object);
        let Some(store) = host.store(crate::store::KIND) else {
            return Step::Unported(crate::biped::NO_MOTION);
        };
        let Some(h3) = store.as_any_mut().and_then(|a| a.downcast_mut::<crate::H3Store>()) else {
            return Step::Unported(crate::biped::NO_MOTION);
        };
        // The first tick of a biped the store does not hold yet: it starts
        // standing, as at creation (the definition's format claimed it).
        if h3.get(object).is_none() {
            h3.create(object, TagFormat::Halo3);
        }
        let before = motion;
        let answer = match &contacts {
            Some(c) => h3.step_contacts(object, &mut motion, &bipd, c),
            None => h3.step_with(object, &mut motion, &bipd),
        };
        let mode = h3.get(object).map(|o| o.mode);
        if answer == Some(Step::Ran) && mode == Some(crate::state::Mode::Ground)
            && let Some(contacts) = &contacts
        {
            crate::contact::fit_floor(&mut motion, bipd.radius, contacts);
        }
        let after = if answer == Some(Step::Ran) { motion } else { before };
        h3.set_trace(object, crate::trace::of(&before, &after, answer, mode, &crate::ground::Numbers::of(&bipd)));
        if answer == Some(Step::Ran) {
            host.set_motion(object, &motion);
            if mode == Some(crate::state::Mode::Airborne) && motion.velocity[2] < 0.0 {
                host.request(object, steps::Request::CheckTerminalFall);
            }
        }
        answer.unwrap_or(Step::Unported(crate::biped::NO_MOTION))
    }
}

/// Halo 3's vehicle behaviours: the `vehi` extension's, on top of a type's
/// Halo 2 physics, for a definition in Halo 3's format ([`crate::vehicle`]).
pub struct Halo3Vehicle;

impl VehicleBehaviour for Halo3Vehicle {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn applies(&self, word: &dyn Fn(u32) -> u32) -> bool {
        // A Halo 3 vehicle of neither behaviour (its extension at the
        // defaults) has nothing to run.
        // The buoyancy bit is not one of them: the host steps the floater
        // itself ([`Halo3Floats`]).
        crate::vehicle::Extension::read(TagFormat::Halo3, word)
            .is_some_and(|e| e.behaviours & !crate::vehicle::BUOYANT != 0)
    }

    fn step(&self, word: &dyn Fn(u32) -> u32, m: Motion, t: Tick) -> Motion {
        match crate::vehicle::Extension::read(TagFormat::Halo3, word) {
            Some(ext) => crate::vehicle::step(&ext, m, t),
            None => m,
        }
    }
}

/// Halo 3's water values, for a converted vehicle (its `vehi` extension,
/// [`crate::vehicle::Extension::floater`]), biped, crate, scenery, machine,
/// weapon or equipment (their own extension area, [`crate::water::floater`]). Any other definition of the
/// format, and one whose class gave no values (`none`, no water drag, no
/// body), has no lift (`sim_objects::object_floats::Source::Unlifted`).
pub struct Halo3Floats;

impl FloaterSource for Halo3Floats {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn floater(&self, kind: ObjectKind, def: &Definition<'_>) -> Option<Floater> {
        match kind {
            ObjectKind::Vehicle => crate::vehicle::Extension::read(TagFormat::Halo3, def.word).and_then(|e| e.floater()),
            ObjectKind::Biped | ObjectKind::Crate | ObjectKind::Scenery | ObjectKind::Machine | ObjectKind::Item => {
                crate::water::floater(kind, def.word)
            }
        }
    }

    fn kinds(&self) -> &'static [ObjectKind] {
        &[
            ObjectKind::Vehicle,
            ObjectKind::Biped,
            ObjectKind::Crate,
            ObjectKind::Item,
            ObjectKind::Scenery,
            ObjectKind::Machine,
        ]
    }
}

/// Halo 3's turret detach: a placed machine-gun turret or plasma cannon is
/// torn off by a held action and carried as its weapon ([`crate::detach`]).
pub struct Halo3Detach;

impl DetachRule for Halo3Detach {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn hold_ticks(&self) -> u16 {
        crate::detach::HOLD_TICKS
    }

    fn detach(&self, vehicle: &str, ammo: Ammo) -> Option<Detach> {
        crate::detach::detach(vehicle, ammo)
    }
}

/// Registers Halo 3's movement, hit aftermath, weapons and vehicle behaviours in the process's
/// registries ([`sim_objects::steps::register`],
/// [`sim_objects::damage_steps::register`],
/// [`sim_objects::weapon_steps::register`],
/// [`sim_objects::grenade_steps::register`],
/// [`sim_objects::equipment_steps::register`],
/// [`sim_objects::machine_rules::register`],
/// [`sim_objects::vehicle_behaviour::register`]).
pub fn register() {
    // The store the step holds in the world (`sim_objects::steps`: the
    // process holds it, the world saves and hashes it through a proxy).
    steps::register_store(crate::store::KIND, || Box::new(crate::H3Store::new()));
    steps::register_report(crate::store::KIND, crate::report::NAME, crate::report::read);
    steps::register_report(crate::store::KIND, crate::report_weapon::GRENADE, crate::report_weapon::read_grenade);
    steps::register_report(crate::store::KIND, crate::report_equipment::NAME, crate::report_equipment::read);
    steps::register(Arc::new(Halo3Movement));
    damage_steps::register(Arc::new(Halo3Hit));
    weapon_steps::register(Arc::new(crate::weapon::Halo3Weapon));
    grenade_steps::register(Arc::new(crate::grenade::Halo3Grenade));
    equipment_steps::register(Arc::new(crate::equipment::Halo3Equipment));
    sim_objects::projectile_steps::register(Arc::new(crate::projectile::Halo3Projectile));
    sim_objects::machine_rules::register(crate::machine::rules());
    vehicle_behaviour::register(Arc::new(Halo3Vehicle));
    object_floats::register(Arc::new(Halo3Floats));
    detach_rules::register(Arc::new(Halo3Detach));
    // Halo 3's answers with no step of its own (`h3-game`'s manifest): its
    // objects fall at the world's gravity and its grenades leave by Halo
    // 2's release.
    sim_objects::gravity::register_entry(MovementModel::Halo3, Entry::Host);
    grenade_steps::register_launch_entry(MovementModel::Halo3, Entry::Host);
    crate::coop_roster::register();
}

/// Registers Halo 3's turret detach in a registry the host holds.
pub fn register_detach_in(rules: &mut detach_rules::DetachRules) {
    rules.register(Arc::new(Halo3Detach));
}

/// Registers Halo 3's movement in a registry the host holds.
pub fn register_in(steps: &mut MovementSteps) {
    steps.register(Arc::new(Halo3Movement));
}

/// Registers Halo 3's hit aftermath in a registry the host holds.
pub fn register_hit_in(steps: &mut DamageSteps) {
    steps.register(Arc::new(Halo3Hit));
}

/// Registers Halo 3's vehicle behaviours in a registry the host holds.
pub fn register_vehicle_in(behaviours: &mut VehicleBehaviours) {
    behaviours.register(Arc::new(Halo3Vehicle));
}

/// Registers Halo 3's weapons in a registry the host holds.
pub fn register_weapons_in(steps: &mut WeaponSteps) {
    steps.register(Arc::new(crate::weapon::Halo3Weapon));
}

/// Registers Halo 3's grenades in a registry the host holds.
pub fn register_grenades_in(steps: &mut GrenadeSteps) {
    steps.register(Arc::new(crate::grenade::Halo3Grenade));
}

/// Registers Halo 3's equipment in a registry the host holds.
pub fn register_equipment_in(steps: &mut EquipmentSteps) {
    steps.register(Arc::new(crate::equipment::Halo3Equipment));
}

/// Registers Halo 3's machine rules in a registry the host holds.
pub fn register_machines_in(rules: &mut sim_objects::machine_rules::MachineRulesSet) {
    rules.register(crate::machine::rules());
}
