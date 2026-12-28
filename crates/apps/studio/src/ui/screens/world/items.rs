//! How Level, Properties and the picture describe multiplayer spawns.
//! A collection is a tag shared by several placements. Its path alone
//! cannot identify an individual placement.
use scenario_edit::{BlockKind, Scenario, Value};
use scenario_edit::BlockKind::{NetgameEquipment as Items, NetgameFlags as Flags};
use crate::app::{App, tag_api};
use crate::ui::kit::icon::Icon;

pub(super) const CLASSES: [&str; 10] = [
    "Weapon", "Light land vehicle", "Light vehicle", "Heavy land vehicle", "Flying vehicle",
    "Vehicle (5)", "Vehicle (6)", "Vehicle (7)", "Grenade", "Powerup",
];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind { Vehicle, Weapon, Grenade, Powerup, Item }

impl Kind {
    pub(super) fn of(s: &Scenario, i: usize) -> Self {
        match s.get(Items, i, "type").ok().and_then(Value::as_int) {
            Some(1..=7) => Self::Vehicle,
            Some(0) => Self::Weapon,
            Some(8) => Self::Grenade,
            Some(9) => Self::Powerup,
            _ => Self::Item,
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Vehicle => "Vehicle",
            Self::Weapon => "Weapon",
            Self::Grenade => "Grenade",
            Self::Powerup => "Powerup",
            Self::Item => "Item",
        }
    }

    pub(super) fn icon(self) -> Icon {
        match self {
            Self::Vehicle => Icon::Vehicle,
            Self::Weapon => Icon::Weapon,
            Self::Grenade => Icon::Grenade,
            Self::Powerup => Icon::Star,
            Self::Item => Icon::Weapon,
        }
    }
}

pub(super) fn named(kind: BlockKind) -> bool {
    matches!(kind, Items | BlockKind::Weapons | BlockKind::Vehicles | BlockKind::Equipment)
}

pub(super) fn title(kind: BlockKind, scenario: &Scenario, index: usize) -> &'static str {
    match kind {
        Items => Kind::of(scenario, index).title(),
        BlockKind::Vehicles => "Vehicle",
        BlockKind::Weapons => "Weapon",
        _ => "Equipment",
    }
}

fn base(s: &Scenario, i: usize) -> Option<(i64, [f32; 3])> {
    let get = |field: &str| s.get(Flags, i, field).ok();
    // Only CTF flag spawns and returns identify a team's base.
    if !matches!(get("type")?.as_int()?, 0 | 1) {
        return None;
    }
    let team = get("team")?.as_int()?;
    (team == 0 || team == 1).then_some((team, get("position")?.as_vec3()?))
}

fn side(at: [f32; 3], bases: &[(i64, [f32; 3])]) -> Option<&'static str> {
    let mut nearest = [f32::INFINITY; 2];
    for &(team, p) in bases {
        let d = (0..3).map(|k| (at[k] - p[k]).powi(2)).sum::<f32>();
        nearest[team as usize] = nearest[team as usize].min(d);
    }
    match nearest {
        [red, blue] if !red.is_finite() || !blue.is_finite() => None,
        [red, blue] if red < blue => Some("red"),
        [red, blue] if blue < red => Some("blue"),
        _ => None,
    }
}

/// Number repeated pieces on a side only when the side alone is ambiguous.
pub(super) fn names(app: &App, s: &Scenario, kind: BlockKind) -> Vec<String> {
    use std::collections::BTreeMap;
    let bases: Vec<_> = (0..s.block(Flags).len()).filter_map(|i| base(s, i)).collect();
    let items = s.block(kind);
    let mut totals = BTreeMap::new();
    let mut entries = Vec::with_capacity(items.len());
    for i in 0..items.len() {
        let piece = s.object_tag(kind, i).and_then(|r| s.tag_name(r.id)).and_then(tag_api::path_leaf)
            .map(str::to_owned).unwrap_or_else(|| title(kind, s, i).to_lowercase());
        let team = s.get(kind, i, "position").ok().and_then(Value::as_vec3).and_then(|p| side(p, &bases));
        let key = (team, piece);
        let number = totals.entry(key.clone()).or_insert(0);
        *number += 1;
        entries.push((key, *number));
    }
    entries.into_iter().enumerate().map(|(i, (key, n))| {
        if let Some(name) = tag_api::placement_name(s, kind, i) {
            return name.to_owned();
        }
        if kind == Items && let Some(id) = items.placement_id(i)
            && let Some(name) = app.world.spawn_names.get(&(app.session.world_rev(), id))
        {
            return name.clone();
        }
        let count = totals[&key];
        let (team, piece) = key;
        match team {
            Some(side) if count == 1 => format!("{side}_base_{piece}"),
            Some(side) => format!("{side}_base_{piece}_{n}"),
            None => format!("{piece} {n}"),
        }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pickups_have_distinct_tree_and_reference_icons() {
        assert_eq!(Kind::Grenade.icon(), Icon::Grenade);
        assert_ne!(Kind::Grenade.icon(), Kind::Weapon.icon());
        assert_ne!(Kind::Grenade.icon(), Kind::Powerup.icon());
    }

    #[test]
    fn only_a_clear_side_gets_a_base_name() {
        let both = [(0, [-2.0, 0.0, 0.0]), (1, [2.0, 0.0, 0.0])];
        assert_eq!(side([1.0; 3], &both), Some("blue"));
        assert_eq!(side([-1.0; 3], &both), Some("red"));
        assert_eq!(side([0.0; 3], &both), None);
        assert_eq!(side([1.0; 3], &both[..1]), None);
    }
}
