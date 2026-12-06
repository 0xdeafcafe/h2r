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
        .map(|(path, grip)| (key(&path), grip))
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
        .and_then(|g| g.get(&key(weapon)).copied());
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

/// Weapons whose first-person model is a variant of a measured one: they
/// take its grip. Not measured themselves (the silenced SMG's tag is the
/// SMG's rig with a suppressor on the barrel), so they have no package item.
pub const ALIASED_WEAPONS: [(&str, &str); 1] = [(
    r"objects\weapons\rifle\smg_silenced\smg_silenced",
    r"objects\weapons\rifle\smg\smg",
)];

/// Weapons a host setting can give that have no first-person measurement:
/// the gravity hammer and the spiker of `variants::ext_weapons`. They take
/// [`typical_grip`] until a package item names them.
pub const UNMEASURED_WEAPONS: [&str; 2] = [
    r"objects\weapons\melee\gravity_hammer\gravity_hammer",
    r"objects\weapons\rifle\spiker\spiker",
];

/// The fist, in node 0's frame (cm), of a weapon with no measured grip: the
/// median of the guns measured (x -1, y -4, z -3; the right hand's fist
/// sits 3 to 5 cm off node 0 on all but the brute shot and the ball). Node 0
/// itself is the fist on only half the models.
/// Set by `hand_pose.typical_fist_cm` of `frame_types::vr_tuning`; its default is
/// the median of the measured guns, which `a_weapon_with_no_entry_takes_the_typical_grip_not_node_zero` checks.
fn typical_fist_cm() -> [i16; 3] {
    frame_types::vr_tuning::get().hand_pose.typical_fist_cm
}

fn world_cm(v: [i16; 3]) -> [f32; 3] {
    v.map(|c| f32::from(c) / 304.8)
}

/// The grip of a weapon no table names: `typical_fist_cm()`, the barrel
/// along node 0's +x, no muzzle point.
pub fn typical_grip() -> Grip {
    Grip {
        point: world_cm(typical_fist_cm()),
        ..Grip::default()
    }
}

/// [`stock_grip`], or [`typical_grip`] for a weapon neither the package nor
/// the measured table names.
pub fn stock_or_typical(weapon: &str) -> Grip {
    stock_grip(weapon).unwrap_or_else(typical_grip)
}

/// A weapon tag path as the tables key it: backslashes, lowercase (a map's
/// tag names keep the case their author gave them).
fn key(weapon: &str) -> String {
    weapon.trim().replace('/', "\\").to_ascii_lowercase()
}

// A load without loose content still has the shipped supports. Parse once.
fn shipped_support(weapon: &str) -> Option<agent_proto::vr_grip::VrGripSupport> {
    use std::sync::OnceLock;
    static SUPPORTS: OnceLock<HashMap<String, agent_proto::vr_grip::VrGripSupport>> = OnceLock::new();
    SUPPORTS.get_or_init(|| {
        [
            include_str!("../../../../../content/vr/grips/battle_rifle.grip.yaml"),
            include_str!("../../../../../content/vr/grips/shotgun.grip.yaml"),
            include_str!("../../../../../content/vr/grips/covenant_carbine.grip.yaml"),
            include_str!("../../../../../content/vr/grips/sniper_rifle.grip.yaml"),
            include_str!("../../../../../content/vr/grips/beam_rifle.grip.yaml"),
            include_str!("../../../../../content/vr/grips/rocket_launcher.grip.yaml"),
            include_str!("../../../../../content/vr/grips/flak_cannon.grip.yaml"),
            include_str!("../../../../../content/vr/grips/brute_shot.grip.yaml"),
            include_str!("../../../../../content/vr/grips/sentinel_aggressor_beam.grip.yaml"),
        ].into_iter().filter_map(|text| match super::package::parse_item(text) {
            Ok((weapon, grip)) => grip.support.map(|support| (key(&weapon), support)),
            Err(why) => {
                logging::error_once!(target: "native_render", "shipped VR grip refused: {why}");
                None
            }
        }).collect()
    }).get(weapon).copied()
}

pub fn measured_grip(weapon: &str) -> Option<Grip> {
    let weapon = key(weapon);
    let weapon = ALIASED_WEAPONS
        .iter()
        .find(|(alias, _)| *alias == weapon)
        .map_or(weapon.as_str(), |(_, measured)| *measured);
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
    Some(Grip {
        point: world_cm(fist_cm),
        tip: muzzle_cm.map(world_cm),
        support: shipped_support(weapon),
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

    #[test]
    fn a_path_matches_in_any_case_and_either_slash() {
        let want = measured_grip(r"objects\weapons\rifle\shotgun\shotgun");
        assert!(want.is_some());
        assert_eq!(measured_grip("Objects/Weapons/Rifle/Shotgun/SHOTGUN"), want);
    }

    #[test]
    fn a_variant_of_a_measured_model_takes_its_grip() {
        let smg = measured_grip(r"objects\weapons\rifle\smg\smg");
        assert!(smg.is_some());
        for (alias, of) in ALIASED_WEAPONS {
            assert!(MEASURED_WEAPONS.contains(&of), "{of}");
            assert!(!MEASURED_WEAPONS.contains(&alias), "{alias}");
            assert_eq!(measured_grip(alias), measured_grip(of));
        }
        assert_eq!(
            measured_grip("Objects/Weapons/Rifle/SMG_Silenced/smg_silenced"),
            smg
        );
    }

    #[test]
    fn a_weapon_with_no_entry_takes_the_typical_grip_not_node_zero() {
        for w in UNMEASURED_WEAPONS {
            assert!(measured_grip(w).is_none(), "{w}");
            assert_eq!(stock_or_typical(w), typical_grip());
        }
        assert_ne!(typical_grip().point, [0.; 3]);
        assert_eq!(typical_grip().tip, None);
        // The typical fist is the median of the guns' (those with a muzzle).
        let mut axes = [vec![], vec![], vec![]];
        for w in MEASURED_WEAPONS {
            let g = measured_grip(w).unwrap();
            if g.tip.is_some() {
                for (axis, v) in axes.iter_mut().zip(g.point) {
                    axis.push((v * 304.8).round() as i16);
                }
            }
        }
        for (axis, want) in axes.iter_mut().zip(frame_types::vr_tuning::HandPose::default().typical_fist_cm) {
            axis.sort_unstable();
            let (lo, hi) = (axis[(axis.len() - 1) / 2], axis[axis.len() / 2]);
            assert!((lo..=hi).contains(&want), "{axis:?} vs {want}");
        }
    }
}
