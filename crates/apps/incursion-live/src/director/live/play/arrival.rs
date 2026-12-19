//! A single secondary weapon on the launch pad. Keep the variant loadout,
//! scenario spawns and both vehicles intact. The game owns any accepted delivery.
use super::{GameLink, Place, Shared, driver, json};
use crate::director::obs::ClientLink;
use crate::director::obs::Game;
use std::time::Duration;

const SMG: &str = r"objects\weapons\rifle\smg\smg";
const PLASMA: &str = r"objects\weapons\rifle\plasma_rifle\plasma_rifle";
const CARBINE: &str = r"objects\weapons\rifle\covenant_carbine\covenant_carbine";
const NEEDLER: &str = r"objects\weapons\pistol\needler\needler";
const PISTOL: &str = r"objects\weapons\pistol\plasma_pistol\plasma_pistol";

// The pad already carries a battle rifle. Offer close-range options in
// the hall, a shield breaker by the overlook, mobile fire on the strand,
// and sights for the long approach through the meadow.
fn choices(profile: &str, seed: u32) -> Option<[&'static str; 4]> {
    let mut order = match profile {
        "facility" => [SMG, PLASMA, NEEDLER, PISTOL],
        "terrace" => [PISTOL, CARBINE, PLASMA, NEEDLER],
        "beach" => [NEEDLER, SMG, PISTOL, PLASMA],
        "alpine" => [CARBINE, PLASMA, PISTOL, SMG],
        _ => return None,
    };
    if seed.count_ones() % 2 == 1 {
        order.swap(0, 1);
    }
    Some(order)
}

/// `seed` picks the weapon; `delivery` carries the seed bits for the flight,
/// with any forced Pelican, Warthog or Marine set.
pub(super) fn supply(endpoint: &Game, shared: &Shared, place: &Place, epoch: u64, seed: u32, delivery: u32) {
    let Some(profile) = place.report["opening"].as_str() else {
        return;
    };
    let Some(order) = choices(profile, seed) else {
        return;
    };
    let active = || shared.lock().unwrap().active();
    if !active() {
        return;
    }
    // A cold optional spawn must not expire the Director's main socket.
    // No polling, flight choreography or dependence on a later tick.
    let attempt = || {
        let (mut link, _) = ClientLink::incursion(endpoint, Duration::from_secs(1))?;
        link.discover()?;
        for method in [
            "edit.map",
            "edit.tags",
            "sim.objects",
            "world.patch.at",
        ] {
            if !link.has(method) {
                return Err(format!("missing {method}"));
            }
        }
        driver::starter_supply(&mut link, epoch, &order, delivery, active)
    };
    let pickup = attempt().unwrap_or_else(|reason| json!({"skipped":reason}));
    shared.lock().unwrap().record(json!({
        "kind":"arrival","opening":profile,"seed":seed,"pickup":pickup
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_arrivals_vary_the_secondary_without_spending_room_rewards() {
        for (profile, first) in [
            ("facility", SMG),
            ("terrace", PISTOL),
            ("beach", NEEDLER),
            ("alpine", CARBINE),
        ] {
            let kit = choices(profile, 42).unwrap();
            assert_eq!(kit, choices(profile, 42).unwrap());
            assert_eq!(choices(profile, 0).unwrap()[0], first);
            assert_ne!(kit[0], first);
            assert!(
                kit.iter()
                    .all(|path| [SMG, PLASMA, CARBINE, NEEDLER, PISTOL].contains(path))
            );
        }
        assert!(choices("unshaped", 0).is_none());
    }
}
