//! The table of the four difficulties: a row for each thing that differs,
//! with the disc's field for each of the four.

/// The four, as the table heads them and as a field's name starts.
pub const FOUR: [(&str, &str); 4] = [("Easy", "easy"), ("Normal", "normal"), ("Heroic", "hard"), ("Legendary", "imposs")];

/// How a cell is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Times what it is by itself.
    Times,
    /// A chance, kept as 0 to 1.
    Percent,
}

/// One row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The end of its four fields' names, and its key.
    pub field: &'static str,
    pub name: &'static str,
    /// What it does, after its cells; "" when the name says it.
    pub does: &'static str,
    /// A whole cell in the status bar, after its number: `times the
    /// weapon's own damage`.
    pub of: &'static str,
    pub said: Said,
}

/// Rows under one heading.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub id: &'static str,
    pub name: &'static str,
    /// Folded until it is opened.
    pub folded: bool,
    pub rows: &'static [Row],
}

const fn times(field: &'static str, name: &'static str, does: &'static str, of: &'static str) -> Row {
    Row { field, name, does, of, said: Said::Times }
}

const fn percent(field: &'static str, name: &'static str, does: &'static str, of: &'static str) -> Row {
    Row { field, name, does, of, said: Said::Percent }
}

pub const GROUPS: &[Group] = &[
    Group {
        id: "damage",
        name: "Damage and shields",
        folded: false,
        rows: &[
            times("enemy_damage", "Enemies hit", "Times the weapon's own damage", "times the weapon's own damage"),
            times("enemy_recharge", "Enemy shields fill", "Times the enemy's own recharge", "times the enemy's own recharge"),
            times("friend_damage", "Allies hit", "Times the weapon's own damage", "times the weapon's own damage"),
        ],
    },
    Group {
        id: "shooting",
        name: "Shooting",
        folded: false,
        rows: &[
            times("rate_of_fire", "Rate of fire", "", "times the weapon's own rate"),
            times("new_target_delay", "Wait for a new target", "Before the first shot at someone new", "times the character's own wait"),
            times("burst_separation", "Wait between bursts", "", "times the character's own wait"),
            times("overcharge_chance", "Overcharged shots", "How often", "times as often as the character does"),
            times("special_fire_delay", "Wait for special fire", "", "times the character's own wait"),
            times("guidance_vs_player", "Shots that follow you", "How hard they turn", "times the shot's own turn"),
        ],
    },
    Group {
        id: "melee",
        name: "Melee and grenades",
        folded: false,
        rows: &[
            times("melee_delay_base", "Wait to hit again", "", "times the character's own wait"),
            times("grenade_chance_scale", "Throws grenades", "How often", "times as often as the character does"),
            times("grenade_timer_scale", "Wait between grenades", "", "times the character's own wait"),
        ],
    },
    Group {
        id: "ranks",
        name: "Higher ranks",
        folded: false,
        rows: &[
            percent("major_upgrade_normal", "In a usual squad", "Come as the next rank up", "come as the next rank up"),
            percent("major_upgrade_few", "In a squad with few", "", "come as the next rank up"),
            percent("major_upgrade_many", "In a squad with many", "", "come as the next rank up"),
        ],
    },
    Group {
        id: "vehicles",
        name: "Vehicles and Flood",
        folded: false,
        rows: &[
            percent("player_vehicle_ram_chance", "Rams you", "With a vehicle", "of the time"),
            times("infection_forms", "Infection forms", "", "times as many as the level asks for"),
        ],
    },
    Group {
        id: "same",
        name: "The same on all four",
        folded: true,
        rows: &[
            times("enemy_vitality", "Enemy health", "", "times the enemy's own health"),
            times("enemy_shield", "Enemy shields", "", "times the enemy's own shield"),
            times("friend_vitality", "Ally health", "", "times the ally's own health"),
            times("friend_shield", "Ally shields", "", "times the ally's own shield"),
            times("friend_recharge", "Ally shields fill", "", "times the ally's own recharge"),
            times("projectile_error", "Shots go wide", "", "times the weapon's own spread"),
            times("burst_error", "Bursts go wide", "", "times the character's own spread"),
            times("target_tracking", "Follows a target", "", "times the character's own"),
            times("target_leading", "Aims ahead", "", "times the character's own"),
            times("melee_delay_scale", "Wait to hit grows", "", "times the character's own"),
        ],
    },
];

pub fn rows() -> impl Iterator<Item = &'static Row> {
    GROUPS.iter().flat_map(|g| g.rows)
}

impl Row {
    /// The field of column `n` of [`FOUR`], in the globals.
    pub fn path(&self, n: usize) -> String {
        format!("difficulty[0].{}_{}", FOUR[n].1, self.field)
    }

    /// `2.00 times the weapon's own damage`, `50% come as the next rank up`.
    pub fn told(&self, value: f32) -> String {
        format!("{} {}", self.shown(value).trim_end_matches('\u{d7}'), self.of)
    }

    /// A cell's words: `2.00×`, `50%`.
    pub fn shown(&self, value: f32) -> String {
        match self.said {
            Said::Times => format!("{value:.2}\u{d7}"),
            Said::Percent => format!("{:.0}%", value * 100.0),
        }
    }
}

/// The end of a row's bars: its largest cell stops just short of it. `None`
/// for a row of nothing, which has no bar.
pub fn bar_end(four: [f32; 4]) -> Option<f32> {
    let most = four.into_iter().fold(0.0, f32::max);
    (most > 0.0).then_some(most / 0.95)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_there_once_and_ten_are_folded() {
        let mut fields: Vec<_> = rows().map(|r| r.field).collect();
        assert_eq!(fields.len(), 27);
        fields.sort_unstable();
        fields.dedup();
        assert_eq!(fields.len(), 27);
        assert_eq!(GROUPS.iter().filter(|g| g.folded).map(|g| g.rows.len()).collect::<Vec<_>>(), [10]);
    }

    #[test]
    fn a_cell_names_its_field_and_says_its_number() {
        let hit = rows().find(|r| r.field == "enemy_damage").unwrap();
        assert_eq!(hit.path(3), "difficulty[0].imposs_enemy_damage");
        assert_eq!(hit.told(2.0), "2.00 times the weapon's own damage");
        let rank = rows().find(|r| r.field == "major_upgrade_normal").unwrap();
        assert_eq!((rank.path(2).as_str(), rank.shown(0.3).as_str()), ("difficulty[0].hard_major_upgrade_normal", "30%"));
    }

    #[test]
    fn the_bars_of_a_row_are_as_long_as_its_largest_cell_lets_them_be() {
        assert!((bar_end([0.1, 0.7, 1.0, 1.9]).unwrap() - 2.0).abs() < 1e-5);
        assert_eq!(bar_end([0.0; 4]), None);
    }
}
