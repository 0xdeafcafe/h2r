//! What a row of a level's entries says, which a search names, how the rows
//! fold by the tag they place, and what a click on one selects. Both builds
//! list with it (docs/apps/studio-web/viewport-desk.md, "The shell").
use scenario_edit::{BlockKind, Scenario};

pub(in crate::ui) use crate::app::tag_api::placement_label as label;
pub(in crate::ui) use crate::app::word_match::placement_matches as matches;

fn instance_int(scene: &Scenario, kind: BlockKind, index: usize, field: &str) -> Option<i64> {
    scene.get(kind, index, field).ok().and_then(scenario_edit::Value::as_int)
}

fn instance_type(scene: &Scenario, kind: BlockKind, index: usize) -> Option<String> {
    use crate::app::kinds::{group_id, group_word};
    let int = |field| instance_int(scene, kind, index, field);
    match scene.object_tag(kind, index).filter(|r| !r.is_none()) {
        Some(r) => Some(scene.tag_name(r.id)
            .and_then(crate::app::tag_api::path_leaf)
            .or_else(|| group_word(r.group))
            .map(str::to_owned)
            .unwrap_or_else(|| group_id(r.group))),
        None if kind == BlockKind::NetgameFlags => int("type").map(|v| {
            scenario_edit::geometry::flag_type_name(v).map(str::to_owned).unwrap_or_else(|| format!("Flag {v}"))
        }),
        None if kind == BlockKind::StartingLocations => int("player type").map(|v| v.to_string()),
        None => None,
    }
}

pub(in crate::ui) fn instance_columns(scene: &Scenario, kind: BlockKind, index: usize) -> (String, String) {
    let ty = instance_type(scene, kind, index).unwrap_or_else(|| "—".into());
    let team = match scene.block(kind).def.field("team").and_then(|_| instance_int(scene, kind, index, "team")) {
        Some(8) => "Neutral".into(),
        Some(raw) => raw.to_string(),
        None => "—".into(),
    };
    (ty, team)
}

/// Searches match script names, palette paths, instance types and indices.
/// Whether the outliner's filter `query` names a placement row; the
/// viewport draws the rows it names filtered in (`viewport/gameplay.rs::filtered`).
pub(crate) fn placement_matches(query: &str, scene: &Scenario, kind: BlockKind, index: usize) -> bool {
    if query.is_empty() { return true; }
    let block = scene.block(kind).def.label;
    let name = label(scene, kind, index);
    let palette = scene.object_tag(kind, index).and_then(|r| scene.tag_name(r.id)).unwrap_or("");
    let ty = instance_type(scene, kind, index).unwrap_or_default();
    matches(query, block, &format!("{name} {palette} {ty}"), index)
}

/// The shown rows folded by the tag each places, in first-seen order:
/// a tag placed many times is one fold. A row with no tag is a fold alone.
pub fn folds<K: Eq + std::hash::Hash + Copy>(shown: &[usize], tag: impl Fn(usize) -> Option<K>) -> Vec<(Option<K>, Vec<usize>)> {
    let mut out: Vec<(Option<K>, Vec<usize>)> = Vec::new();
    let mut at: std::collections::HashMap<K, usize> = std::collections::HashMap::new();
    for &i in shown {
        match tag(i) {
            Some(k) => match at.get(&k) {
                Some(&f) => out[f].1.push(i),
                None => {
                    at.insert(k, out.len());
                    out.push((Some(k), vec![i]));
                }
            },
            None => out.push((None, vec![i])),
        }
    }
    out
}

/// What a click on entry `(kind, index)` selects: Ctrl/Cmd adds or takes
/// it away, Shift takes the run from the primary selection to it (in the
/// same block, the shown entries only), anything else selects it alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    One((BlockKind, usize)),
    Toggle((BlockKind, usize)),
    Many(Vec<(BlockKind, usize)>),
}

pub fn click(
    entry: (BlockKind, usize),
    toggle: bool,
    range: bool,
    primary: Option<(BlockKind, usize)>,
    shown: &[usize],
) -> Click {
    if toggle {
        return Click::Toggle(entry);
    }
    match primary {
        Some((kind, from)) if range && kind == entry.0 => {
            let Some(a) = shown.iter().position(|&i| i == from) else { return Click::One(entry) };
            let Some(b) = shown.iter().position(|&i| i == entry.1) else { return Click::One(entry) };
            let mut run: Vec<_> = shown[a.min(b)..=a.max(b)]
                .iter()
                .copied()
                .map(|i| (kind, i))
                .collect();
            // The clicked entry becomes the primary.
            run.retain(|e| *e != entry);
            run.insert(0, entry);
            Click::Many(run)
        }
        _ => Click::One(entry),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objective_instances_show_the_maps_flag_type_and_team() {
        let (_dir, session) = crate::play::testing::session("hierarchy-cells");
        let s = session.scenario().unwrap();
        let flags = BlockKind::NetgameFlags;
        let (ty, team) = instance_columns(s, flags, 0);
        assert_eq!((ty.as_str(), team.as_str()), ("Bomb spawn", "1"));
        assert!(placement_matches("bomb spawn #0", s, flags, 0));

        let weapons = BlockKind::Weapons;
        let (ty, team) = instance_columns(s, weapons, 0);
        let tag = s.object_tag(weapons, 0).unwrap();
        assert_eq!(Some(ty.as_str()), s.tag_name(tag.id).and_then(crate::app::tag_api::path_leaf));
        assert_eq!(team, "—");
    }

    #[test]
    fn every_word_must_match_somewhere() {
        assert!(matches("", "Weapons", "0: battle_rifle", 0));
        assert!(matches("rifle", "Weapons", "0: battle_rifle", 0));
        assert!(matches("WEAP rifle", "Weapons", "0: battle_rifle", 0));
        assert!(!matches("weap sniper", "Weapons", "0: battle_rifle", 0));
        assert!(matches("#12", "Netgame flags", "12", 12));
        assert!(!matches("#12", "Netgame flags", "3", 3));
    }

    #[test]
    fn one_tag_placed_many_times_folds_and_a_named_placement_keeps_its_row() {
        let tags = [Some(7), Some(7), None, Some(3), Some(7)];
        let f = folds(&[0, 1, 2, 3, 4], |i| tags[i]);
        assert_eq!(f, vec![(Some(7), vec![0, 1, 4]), (None, vec![2]), (Some(3), vec![3])]);
        // The tree folds only unnamed placements (a named one has no key),
        // so fleet01 and fleet02 keep their rows beside the fold.
        let named = [false, true, false, false, false];
        let f = folds(&[0, 1, 2, 3, 4], |i| tags[i].filter(|_| !named[i]));
        assert_eq!(f, vec![(Some(7), vec![0, 4]), (None, vec![1]), (None, vec![2]), (Some(3), vec![3])]);
        // A filter folds what it shows: one match left is a row alone.
        assert_eq!(folds(&[4], |i| tags[i]), vec![(Some(7), vec![4])]);
    }

    #[test]
    fn a_sorted_range_follows_display_order_and_never_uses_a_hidden_anchor() {
        let w = |i| (BlockKind::Weapons, i);
        for (anchor, to, result) in [
            (7, 5, Click::Many(vec![w(5), w(7), w(2)])),
            (5, 7, Click::Many(vec![w(7), w(2), w(5)])),
            (3, 5, Click::One(w(5))),
        ] {
            assert_eq!(click(w(to), false, true, Some(w(anchor)), &[7, 2, 5, 6]), result);
        }
    }

    #[test]
    fn clicks_select_one_toggle_or_take_a_run() {
        let w = |i| (BlockKind::Weapons, i);
        assert_eq!(click(w(3), false, false, Some(w(1)), &[]), Click::One(w(3)));
        assert_eq!(
            click(w(3), true, false, Some(w(1)), &[]),
            Click::Toggle(w(3))
        );
        // Shift: the run between, as shown (a filter hides 2).
        assert_eq!(
            click(w(4), false, true, Some(w(1)), &[0, 1, 3, 4, 5]),
            Click::Many(vec![w(4), w(1), w(3)])
        );
        // Upward too.
        assert_eq!(
            click(w(0), false, true, Some(w(2)), &[0, 1, 2]),
            Click::Many(vec![w(0), w(1), w(2)])
        );
        // Another block, or nothing selected: just the one.
        let s = (BlockKind::Scenery, 0);
        assert_eq!(click(s, false, true, Some(w(1)), &[0]), Click::One(s));
        assert_eq!(click(s, false, true, None, &[0]), Click::One(s));
    }
}
