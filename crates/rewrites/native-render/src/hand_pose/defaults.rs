//! Root-local measurements in centimetres at scale 1, from
//! docs/extensions/game/notes/2026-12-03-first-person-rig-facts.md.
//! Resolve the full weap path at map load; two tags can share a basename.
use std::collections::HashMap;
use std::sync::Mutex;

use super::Grip;

/// The grips the loaded `content/vr` package names, by lowercased weapon
/// path (docs/extensions/game/vr-head-look.md, "Editing the grip live").
static PACKAGED: Mutex<Option<HashMap<String, Grip>>> = Mutex::new(None);

/// Makes `grips` the stock for the weapons they name. The map loader calls
/// it once per load, before the weapons are resolved; an empty set leaves
/// every weapon on its measured grip.
pub fn set_packaged_grips(grips: impl IntoIterator<Item = (String, Grip)>) {
    let grips = grips
        .into_iter()
        .map(|(path, grip)| (path.to_ascii_lowercase(), grip))
        .collect();
    *PACKAGED.lock().unwrap_or_else(|e| e.into_inner()) = Some(grips);
}

/// The stock grip of `weapon`: the packaged item's, else the measured
/// default ([`measured_grip`]).
pub fn stock_grip(weapon: &str) -> Option<Grip> {
    let packaged = PACKAGED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|g| g.get(&weapon.to_ascii_lowercase()).copied());
    packaged.or_else(|| measured_grip(weapon))
}

/// Every weapon path [`measured_grip`] names: the items of `content/vr`
/// (`weapon_paths_each_have_a_measured_grip` keeps the two in step).
pub const MEASURED_WEAPONS: [&str; 20] = [
    r"objects\weapons\rifle\battle_rifle\battle_rifle",
    r"objects\weapons\pistol\magnum\magnum",
    r"objects\weapons\pistol\needler\needler",
    r"objects\weapons\pistol\plasma_pistol\plasma_pistol",
    r"objects\weapons\support_high\rocket_launcher\rocket_launcher",
    r"objects\weapons\rifle\shotgun\shotgun",
    r"objects\weapons\rifle\smg\smg",
    r"objects\weapons\rifle\sniper_rifle\sniper_rifle",
    r"objects\weapons\rifle\plasma_rifle\plasma_rifle",
    r"objects\weapons\rifle\brute_plasma_rifle\brute_plasma_rifle",
    r"objects\weapons\rifle\covenant_carbine\covenant_carbine",
    r"objects\weapons\support_low\brute_shot\brute_shot",
    r"objects\weapons\rifle\beam_rifle\beam_rifle",
    r"objects\characters\sentinel_aggressor\weapons\beam\sentinel_aggressor_beam",
    r"objects\weapons\support_high\flak_cannon\flak_cannon",
    r"objects\weapons\melee\jackal_shield\jackal_shield",
    r"objects\weapons\melee\energy_blade\energy_blade",
    r"objects\weapons\multiplayer\flag\flag",
    r"objects\weapons\multiplayer\ball\ball",
    r"objects\weapons\multiplayer\assault_bomb\assault_bomb",
];

pub fn measured_grip(weapon: &str) -> Option<Grip> {
    let (fist_cm, muzzle_cm) = match weapon {
        r"objects\weapons\rifle\battle_rifle\battle_rifle" => ([1, -4, 2], Some([59, 0, 14])),
        r"objects\weapons\pistol\magnum\magnum" => ([1, -4, -2], Some([17, 0, 8])),
        r"objects\weapons\pistol\needler\needler" => ([1, -3, 0], Some([32, 0, 0])),
        r"objects\weapons\pistol\plasma_pistol\plasma_pistol" => ([-12, -4, -8], Some([18, 0, 0])),
        r"objects\weapons\support_high\rocket_launcher\rocket_launcher" => {
            ([32, -5, -9], Some([86, -4, 11]))
        }
        r"objects\weapons\rifle\shotgun\shotgun" => ([-33, -4, -11], Some([52, 0, -1])),
        r"objects\weapons\rifle\smg\smg" => ([-1, -4, -3], Some([31, 0, 8])),
        r"objects\weapons\rifle\sniper_rifle\sniper_rifle" => ([-20, -5, -11], Some([120, 0, 2])),
        r"objects\weapons\rifle\plasma_rifle\plasma_rifle"
        | r"objects\weapons\rifle\brute_plasma_rifle\brute_plasma_rifle" => {
            ([-1, -3, 0], Some([32, 0, 6]))
        }
        r"objects\weapons\rifle\covenant_carbine\covenant_carbine" => {
            ([-2, -5, -11], Some([88, 0, -5]))
        }
        r"objects\weapons\support_low\brute_shot\brute_shot" => ([-2, 0, 8], Some([75, 7, 0])),
        r"objects\weapons\rifle\beam_rifle\beam_rifle" => ([2, -4, 5], Some([139, 0, 0])),
        r"objects\characters\sentinel_aggressor\weapons\beam\sentinel_aggressor_beam" => {
            ([-42, -3, -8], Some([13, -4, 13]))
        }
        r"objects\weapons\support_high\flak_cannon\flak_cannon" => {
            ([18, -5, -19], Some([78, 0, 2]))
        }
        r"objects\weapons\melee\jackal_shield\jackal_shield" => ([-12, -4, -8], None),
        r"objects\weapons\melee\energy_blade\energy_blade" => ([-1, -4, 0], None),
        r"objects\weapons\multiplayer\flag\flag" => ([-2, -3, 52], None),
        r"objects\weapons\multiplayer\ball\ball"
        | r"objects\weapons\multiplayer\assault_bomb\assault_bomb" => ([-1, -11, -6], None),
        _ => return None,
    };
    let world = |v: [i16; 3]| v.map(|c| f32::from(c) / 304.8);
    Some(Grip {
        point: world(fist_cm),
        tip: muzzle_cm.map(world),
        ..Grip::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_paths_each_have_a_measured_grip() {
        for path in MEASURED_WEAPONS {
            assert!(measured_grip(path).is_some(), "{path}");
        }
        assert!(measured_grip(r"objects\weapons\rifle\nothing").is_none());
    }
}
