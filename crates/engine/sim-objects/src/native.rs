//! Halo 2's registrations behind the engine's seams (docs/dev/game-capabilities.md,
//! "The manifest"): Halo 2 registers like any other game, under its model
//! word. Where it has behaviour its entry is native: the engine's own update,
//! which the router hands back to the caller to run in place
//! ([`crate::bridge::Route::Native`], [`crate::movement::Route::Native`]).
//! Where it has none its entry is off. The answers are `h2-game`'s
//! manifest's:
//!
//! | Capability | Halo 2's entry |
//! |---|---|
//! | `vehicle.drive` | [`crate::vehicle::Halo2Step`], a native movement step |
//! | `unit.hit_aftermath` | off: nothing after its damage |
//! | `object.gravity` | native: the world's gravity |
//! | `object.floating` | [`crate::phmo_floats::Halo2Floats`], in every process's base sources |
//! | `unit.grenades` | native: its two slots |
//! | `grenade.launch` | native: its release |
//! | `unit.equipment` | off: no deployable equipment |
//! | `weapon.fire` | native: its weapon update |
//! | `projectile.flight` | native: its projectile update |
//! | `vehicle.detach` | off: no detachable turrets |
//! | `device.machines` | native: its device update |
//!
//! A process that registers no game routes every object to a named gap,
//! Halo 2's included.

use crate::bridge::{Capability, Entry};
use crate::movement::MovementModel;

/// Halo 2's model word.
const HALO2: MovementModel = MovementModel::Halo2;

/// Halo 2's entry kind for each step seam ([`crate::bridge::SEAMS`]),
/// the table [`register`] fills. Floating's is its base source.
pub const ENTRIES: [(Capability, crate::bridge::Kind); 10] = {
    use crate::bridge::Kind::{Native, Off, Step};
    [
        (Capability::UnitHitAftermath, Off),
        (Capability::Gravity, Native),
        (Capability::Floating, Step),
        (Capability::Grenades, Native),
        (Capability::GrenadeLaunch, Native),
        (Capability::Equipment, Off),
        (Capability::WeaponFire, Native),
        (Capability::Projectiles, Native),
        (Capability::VehicleDetach, Off),
        (Capability::Machines, Native),
    ]
};

/// Registers Halo 2's steps and entries in the process's registries (the
/// composition root, before the other games').
pub fn register() {
    crate::vehicle::register();
    crate::damage_steps::register_entry(HALO2, Entry::Off);
    crate::gravity::register_entry(HALO2, Entry::Native);
    crate::object_floats::register(std::sync::Arc::new(crate::phmo_floats::Halo2Floats));
    crate::grenade_steps::register_entry(HALO2, Entry::Native);
    crate::grenade_steps::register_launch_entry(HALO2, Entry::Native);
    crate::equipment_steps::register_entry(HALO2, Entry::Off);
    crate::weapon_steps::register_entry(HALO2, Entry::Native);
    crate::projectile_steps::register_entry(HALO2, Entry::Native);
    crate::detach_rules::register_entry(HALO2, Entry::Off);
    crate::machine_rules::register_entry(HALO2, Entry::Native);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{Kind, SEAMS};

    #[test]
    fn halo_2_answers_every_step_seam_once() {
        let seams: Vec<_> = ENTRIES.iter().map(|(c, _)| *c).collect();
        assert_eq!(seams, SEAMS);
    }

    #[test]
    fn halo_2s_registrations_route_its_objects_to_its_own_update() {
        register();
        let h2 = HALO2;
        let kind = |c: Capability| ENTRIES.iter().find(|(e, _)| *e == c).map(|(_, k)| *k);
        let want = |c: Capability, route: &str| {
            let k = kind(c).unwrap();
            let expect = match k {
                Kind::Native => format!("Native({h2})"),
                Kind::Off => "Off".to_string(),
                Kind::Step => format!("Step({h2})"),
                Kind::Host => unreachable!(),
            };
            assert_eq!(route, expect, "{}", c.word());
        };
        want(Capability::UnitHitAftermath, &format!("{:?}", crate::damage_steps::registered().route(h2, h2)));
        want(Capability::Gravity, &format!("{:?}", crate::gravity::registered().route(h2, h2)));
        want(Capability::Floating, &format!("{:?}", crate::object_floats::registered().route(h2, h2)));
        want(Capability::Grenades, &format!("{:?}", crate::grenade_steps::registered().route(h2, h2)));
        want(Capability::GrenadeLaunch, &format!("{:?}", crate::grenade_steps::launches().route(h2, h2)));
        want(Capability::Equipment, &format!("{:?}", crate::equipment_steps::registered().route(h2, h2)));
        want(Capability::WeaponFire, &format!("{:?}", crate::weapon_steps::registered().routes().route(h2, h2)));
        want(Capability::Projectiles, &format!("{:?}", crate::projectile_steps::registered().route(h2, h2)));
        want(Capability::VehicleDetach, &format!("{:?}", crate::detach_rules::registered().route(h2, h2)));
        want(Capability::Machines, &format!("{:?}", crate::machine_rules::registered().route(h2, h2)));
    }
}
