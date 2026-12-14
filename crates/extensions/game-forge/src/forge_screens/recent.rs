//! The monitor's last six picks. Resolve them against the current menu on
//! each open so costs, available goals and prefab indices stay current.
use super::sheet::{Act, Choice, PickSpec, Sheet, SheetRow};

const LIMIT: usize = 6;

#[derive(PartialEq)]
enum Key {
    // The loaded map owns the palette and kit indices for this whole session.
    Pick(Choice),
    // Saving a prefab can reorder the list.
    Prefab(String),
}

#[derive(Default)]
pub struct Recent(Vec<Key>);

impl Recent {
    pub fn remember(&mut self, choice: &Choice, prefabs: &[forge::Prefab]) {
        let key = match choice {
            Choice::Select(_)
            | Choice::Item(_)
            | Choice::Goal(_)
            | Choice::Spawn(_)
            | Choice::Teleporter(_)
            | Choice::Piece(..)
            | Choice::PlaceBarrier => Key::Pick(choice.clone()),
            Choice::PlacePrefab(i) => {
                let Some(prefab) = prefabs.get(*i) else {
                    return;
                };
                Key::Prefab(prefab.name.clone())
            }
            _ => return,
        };
        self.0.retain(|v| *v != key);
        self.0.insert(0, key);
        self.0.truncate(LIMIT);
    }

    /// Add one picker at the top. The same choice in its own group also
    /// stays focused, so browsing beside the last pick is one step away.
    pub fn add_to(&self, menu: &mut Sheet) {
        let mut recent = PickSpec {
            title: "Recent".into(),
            values: Vec::new(),
            current: 0,
            details: Vec::new(),
            description: String::new(),
            choices: Vec::new(),
            closes: true,
        };
        // Oldest first, so each group's last pick wins.
        for key in self.0.iter().rev() {
            for row in &mut menu.rows {
                let Act::Pick(pick) = &mut row.act else {
                    continue;
                };
                let Some(i) = pick
                    .choices
                    .iter()
                    .zip(&pick.values)
                    .position(|(choice, value)| match key {
                        Key::Pick(c) => c == choice,
                        Key::Prefab(name) => {
                            matches!(choice, Choice::PlacePrefab(_)) && value == name
                        }
                    })
                else {
                    continue;
                };
                pick.current = i;
                recent.values.insert(0, pick.values[i].clone());
                recent
                    .details
                    .insert(0, pick.details.get(i).unwrap_or(&pick.description).clone());
                recent.choices.insert(0, pick.choices[i].clone());
                break;
            }
        }
        if let Some(name) = recent.values.first() {
            let description = format!("Last pick: {name}");
            menu.rows.insert(
                0,
                SheetRow::new("Recent", Act::Pick(recent)).describe(&description),
            );
            menu.focus = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge_screens::{blockout, sheet};

    #[test]
    fn recent_reuses_current_counts_and_skips_choices_missing_from_the_map() {
        let mut recent = Recent::default();
        let ramp = Choice::Piece(forge::Shape::Ramp, 0);
        let kits = sheet::KitMenu {
            spawns_left: 4,
            ..Default::default()
        };
        for choice in [
            ramp.clone(),
            Choice::Spawn(2),
            Choice::Goal(forge::Goal::Hill),
            ramp.clone(),
        ] {
            recent.remember(&choice, &[]);
        }
        let mut menu = blockout::with_groups(Some(sheet::with_kit(None, &kits)));
        recent.add_to(&mut menu);
        let Act::Pick(pick) = &menu.rows[menu.focus].act else {
            panic!()
        };
        assert_eq!(pick.values, ["Ramp", "Yellow start"]);
        assert_eq!(pick.choices, [ramp.clone(), Choice::Spawn(2)]);
        assert_eq!(pick.details[1], "Starting point. 4 more fit.");
        let structure = menu.rows.iter().find(|r| r.label == "Structure").unwrap();
        let Act::Pick(pick) = &structure.act else {
            panic!()
        };
        assert_eq!(pick.choices[pick.current], ramp);
    }

    #[test]
    fn a_prefab_follows_its_name_across_a_library_refresh() {
        let recent = Recent(vec![Key::Prefab("Bridge".into())]);
        let mut menu = sheet::with_prefabs(
            None,
            &[sheet::PrefabItem {
                index: 3,
                name: "Bridge".into(),
                line: "2 parts".into(),
            }],
        )
        .unwrap();
        recent.add_to(&mut menu);
        let Act::Pick(pick) = &menu.rows[0].act else {
            panic!()
        };
        assert_eq!(pick.choices, [Choice::PlacePrefab(3)]);
    }
}
