//! The weapon range's plan: which weapons go on the floor, where, and
//! which enemies stand down the range. Pure: the caller reads the game
//! (`edit.tags`, `world.query`, `sim.ai.squads`) and acts on the plan
//! (`sim.spawn`, `sim.ai.place`), docs/extensions/game/vr-head-look.md,
//! "The weapon range".

/// The distance between two weapons on the floor (world units).
pub const SPACING: f64 = 0.6;
/// How far ahead of the player the row of weapons lies.
pub const ROW_AHEAD: f64 = 2.0;
/// How far above the player's origin a weapon is dropped from, so it
/// settles on the floor.
pub const DROP: f64 = 0.25;
/// The distances ahead at which the enemy squads stand (15 to 25).
pub const ENEMY_AHEAD: [f64; 4] = [15.0, 18.0, 21.0, 25.0];
/// Sideways offsets of those squads (positive is the player's right).
pub const ENEMY_SIDE: [f64; 4] = [-6.0, 2.0, -2.0, 6.0];
/// Actors placed per squad, and the disc they spread over.
pub const ENEMY_COUNT: u16 = 2;
pub const ENEMY_SPREAD: f64 = 3.0;

/// A weapon tag the loaded map holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weapon {
    /// The datum (`0xe1230045`) as `edit.tags` gives it.
    pub tag: String,
    pub name: String,
}

/// One row of `edit.tags`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRow {
    pub tag: String,
    pub group: String,
    pub name: String,
    pub defined: bool,
}

/// The player's place: the unit's position and the facing yaw in degrees
/// about +z from +x, as `world.query` reports them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub pos: [f64; 3],
    pub yaw: f64,
}

/// Every `weap` tag, once by name, in name order. A tag the map names but
/// does not define cannot be made, so it is left out.
pub fn weapon_list(rows: &[TagRow]) -> Vec<Weapon> {
    let mut weapons: Vec<Weapon> = rows
        .iter()
        .filter(|r| r.group == "weap" && r.defined)
        .map(|r| Weapon { tag: r.tag.clone(), name: r.name.clone() })
        .collect();
    weapons.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.tag.cmp(&b.tag)));
    weapons.dedup_by(|a, b| a.name == b.name);
    weapons
}

/// The forward and right unit vectors on the floor plane for `yaw`.
fn axes(yaw: f64) -> ([f64; 2], [f64; 2]) {
    let (s, c) = yaw.to_radians().sin_cos();
    ([c, s], [s, -c])
}

/// A point `ahead` in front of the player and `side` to their right.
fn at(p: &Pose, ahead: f64, side: f64, z: f64) -> [f64; 3] {
    let (f, r) = axes(p.yaw);
    [
        p.pos[0] + f[0] * ahead + r[0] * side,
        p.pos[1] + f[1] * ahead + r[1] * side,
        p.pos[2] + z,
    ]
}

/// Where each of `n` weapons goes: one row across the player's view
/// [`ROW_AHEAD`] ahead, [`SPACING`] apart, centred, the first at the left.
pub fn weapon_places(p: &Pose, n: usize) -> Vec<[f64; 3]> {
    let half = n.saturating_sub(1) as f64 * SPACING / 2.0;
    (0..n)
        .map(|i| at(p, ROW_AHEAD, i as f64 * SPACING - half, DROP))
        .collect()
}

/// One squad of `sim.ai.squads`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Squad {
    pub index: u16,
    pub name: String,
    pub team: u16,
    /// The character palette row, -1 for none.
    pub character: i16,
    pub character_name: Option<String>,
    pub starts: u16,
}

/// The team ids of the player's own side (the player team and the human
/// allies) and of the default team: their squads are no enemies.
const NOT_ENEMY: [u16; 3] = [0, 1, 2];
/// The Covenant team, tried first.
const COVENANT: u16 = 3;

/// A squad to place and where.
#[derive(Debug, Clone, PartialEq)]
pub struct EnemyPlace {
    pub squad: u16,
    pub label: String,
    pub pos: [f64; 3],
}

/// Up to four enemy squads, one per character palette row, each standing
/// at its place from [`ENEMY_AHEAD`]. A squad needs a character and a
/// starting location (the game places actors at one); Covenant squads come
/// first, then the other enemy teams, each in the scenario's order.
pub fn enemy_places(p: &Pose, squads: &[Squad]) -> Vec<EnemyPlace> {
    let mut usable: Vec<&Squad> = squads
        .iter()
        .filter(|s| s.character >= 0 && s.starts > 0 && !NOT_ENEMY.contains(&s.team))
        .collect();
    usable.sort_by_key(|s| (s.team != COVENANT, s.index));
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for s in usable {
        if out.len() >= ENEMY_AHEAD.len() {
            break;
        }
        if seen.contains(&s.character) {
            continue;
        }
        seen.push(s.character);
        let i = out.len();
        out.push(EnemyPlace {
            squad: s.index,
            label: s.character_name.clone().unwrap_or_else(|| s.name.clone()),
            pos: at(p, ENEMY_AHEAD[i], ENEMY_SIDE[i], 0.0),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(tag: &str, group: &str, name: &str, defined: bool) -> TagRow {
        TagRow { tag: tag.into(), group: group.into(), name: name.into(), defined }
    }

    fn squad(index: u16, team: u16, character: i16, starts: u16) -> Squad {
        Squad { index, name: format!("s{index}"), team, character, character_name: None, starts }
    }

    fn facing(yaw: f64) -> Pose {
        Pose { pos: [10.0, 20.0, 1.0], yaw }
    }

    #[test]
    fn the_list_is_weapons_only_once_each_in_name_order() {
        let rows = [
            row("0x2", "weap", "objects\\weapons\\rifle\\plasma_rifle", true),
            row("0x1", "weap", "objects\\weapons\\pistol\\magnum", true),
            row("0x9", "mode", "objects\\weapons\\pistol\\magnum", true),
            row("0x3", "weap", "objects\\weapons\\pistol\\magnum", true),
            row("0x4", "weap", "objects\\weapons\\gone", false),
        ];
        let got: Vec<_> = weapon_list(&rows).into_iter().map(|w| (w.tag, w.name)).collect();
        assert_eq!(
            got,
            [
                ("0x1".to_string(), "objects\\weapons\\pistol\\magnum".to_string()),
                ("0x2".to_string(), "objects\\weapons\\rifle\\plasma_rifle".to_string()),
            ]
        );
    }

    #[test]
    fn no_tags_no_weapons_no_places() {
        assert!(weapon_list(&[]).is_empty());
        assert!(weapon_places(&facing(0.0), 0).is_empty());
    }

    #[test]
    fn the_row_is_ahead_centred_and_spaced() {
        // Facing +x: forward is +x, the player's right is -y.
        let places = weapon_places(&facing(0.0), 5);
        assert_eq!(places.len(), 5);
        for (i, p) in places.iter().enumerate() {
            assert!((p[0] - (10.0 + ROW_AHEAD)).abs() < 1e-9);
            assert!((p[2] - (1.0 + DROP)).abs() < 1e-9);
            // Left to right: +y down to -y, centred on the player's y.
            assert!((p[1] - (20.0 + 2.0 * SPACING - i as f64 * SPACING)).abs() < 1e-9);
        }
        for pair in places.windows(2) {
            let d = (pair[0][1] - pair[1][1]).hypot(pair[0][0] - pair[1][0]);
            assert!((d - SPACING).abs() < 1e-9);
        }
    }

    #[test]
    fn the_row_turns_with_the_player() {
        // Facing +y: ahead is +y.
        let places = weapon_places(&facing(90.0), 1);
        assert!((places[0][0] - 10.0).abs() < 1e-9);
        assert!((places[0][1] - (20.0 + ROW_AHEAD)).abs() < 1e-9);
    }

    #[test]
    fn a_single_weapon_is_straight_ahead() {
        let places = weapon_places(&facing(0.0), 1);
        assert!((places[0][1] - 20.0).abs() < 1e-9);
    }

    #[test]
    fn enemies_are_one_per_character_covenant_first_and_never_friends() {
        let squads = [
            squad(0, 1, 0, 1),  // the player's team
            squad(1, 2, 1, 1),  // allies
            squad(2, 4, 2, 1),  // flood
            squad(3, 3, 3, 1),  // covenant
            squad(4, 3, 3, 2),  // the same character again
            squad(5, 3, -1, 1), // no character
            squad(6, 3, 4, 0),  // no starting location
            squad(7, 3, 5, 1),
        ];
        let ids: Vec<_> = enemy_places(&facing(0.0), &squads).iter().map(|e| e.squad).collect();
        assert_eq!(ids, [3, 7, 2]);
    }

    #[test]
    fn enemies_stand_fifteen_to_twenty_five_ahead_and_at_most_four() {
        let squads: Vec<_> = (0..9).map(|i| squad(i, 3, i as i16, 1)).collect();
        let places = enemy_places(&facing(0.0), &squads);
        assert_eq!(places.len(), 4);
        for (e, want) in places.iter().zip(ENEMY_AHEAD) {
            assert!((e.pos[0] - (10.0 + want)).abs() < 1e-9);
            assert!((15.0..=25.0).contains(&(e.pos[0] - 10.0)));
        }
    }

    #[test]
    fn a_map_with_no_enemy_squads_places_none() {
        assert!(enemy_places(&facing(0.0), &[squad(0, 1, 0, 1)]).is_empty());
    }
}
