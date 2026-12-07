//! Detaching a turret (docs/games/h3/vehicles.md, "Detaching a turret"):
//! Halo 3's machine-gun turret and plasma cannon are vehicles that a
//! player tears off their mount by holding the action button, and carries
//! as a heavy weapon. The rule is the smallest version of it: which turrets
//! detach, which weapon each becomes, how long the action is held, and the
//! rounds the weapon starts with (the turret's). Given to `sim-objects`'s
//! `DetachRule` seam by [`crate::seam::Halo3Detach`].

use sim_objects::detach_rules::{Ammo, Detach};

/// Ticks the action is held before the turret comes off (one second at
/// Halo 2's 30 ticks a second; Halo 3's own hold is not measured).
pub const HOLD_TICKS: u16 = 30;

/// The store's prefix for Halo 3's converted tags.
const PREFIX: &str = "halo3\\";

/// The turrets that detach: the vehicle's path (without the prefix), which
/// is also the path of the `weap` tag it becomes (`halo3.sandbox.yaml`'s
/// `weapon.turret.*` rows share their `vehi` row's path).
pub const TURRETS: &[&str] = &[
    "objects\\weapons\\turret\\machinegun_turret\\machinegun_turret",
    "objects\\weapons\\turret\\plasma_cannon\\plasma_cannon",
];

/// The weapon a turret vehicle whose definition path is `vehicle` becomes,
/// holding the turret's `ammo`. The path is matched without case; a vehicle
/// outside Halo 3's prefix (a Halo 2 turret a sandbox aliased in) or not in
/// [`TURRETS`] does not detach.
pub fn detach(vehicle: &str, ammo: Ammo) -> Option<Detach> {
    let path = vehicle.to_ascii_lowercase();
    let own = path.strip_prefix(PREFIX)?;
    TURRETS.contains(&own).then(|| Detach { weapon: path.clone(), ammo })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMMO: Ammo = Ammo { loaded: 200, reserve: 0 };

    #[test]
    fn a_halo_3_turret_becomes_the_weapon_of_its_own_path_with_its_rounds() {
        for t in TURRETS {
            let got = detach(&format!("halo3\\{t}"), AMMO).expect("detaches");
            assert_eq!(got.weapon, format!("halo3\\{t}"));
            assert_eq!(got.ammo, AMMO);
        }
    }

    #[test]
    fn the_path_matches_without_case() {
        let got = detach("HALO3\\Objects\\Weapons\\Turret\\Plasma_Cannon\\Plasma_Cannon", AMMO).expect("detaches");
        assert_eq!(got.weapon, "halo3\\objects\\weapons\\turret\\plasma_cannon\\plasma_cannon");
    }

    #[test]
    fn a_halo_2_turret_and_other_vehicles_do_not_detach() {
        assert_eq!(detach("objects\\vehicles\\h_turret_ap\\h_turret_ap", AMMO), None);
        assert_eq!(detach("halo3\\objects\\vehicles\\shade\\shade", AMMO), None);
        assert_eq!(detach("halo3\\objects\\vehicles\\warthog\\warthog", AMMO), None);
    }
}
