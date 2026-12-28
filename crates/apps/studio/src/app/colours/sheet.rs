//! Data for the kit's many-colours sheet, shared by the desktop and browser.

use std::collections::BTreeMap;

use super::found::{Found, Place};
use crate::app::App;
use crate::app::edit_target::TagsOf;
use crate::ui::kit::colour::Colour;
use crate::ui::kit::colour::many::Item;

/// Whether a name tells a team apart: `mp_sphere_red`.
pub(super) fn of_a_team(name: &str) -> bool {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("red") || w.eq_ignore_ascii_case("blue"))
}

pub(super) fn items(app: &App, of: TagsOf, items: &[Found]) -> Vec<Item> {
    let notes = app.colour_notes(of, items);
    items
        .iter()
        .zip(notes)
        .enumerate()
        .map(|(n, (f, note))| Item {
            key: n.to_string(),
            name: f.name.clone(),
            group: f.group.clone(),
            team: of_a_team(&f.name),
            note,
            colour: f.colour,
            most: f.most,
            ..Item::default()
        })
        .collect()
}

/// Resolves the kit's keys against the sheet that supplied them.
pub(super) fn colours<'a>(
    items: &'a [Found],
    to: &[(String, Colour)],
    back: &[String],
) -> Vec<(&'a Found, Colour)> {
    let item = |key: &str| key.parse::<usize>().ok().and_then(|n| items.get(n));
    let to = to.iter().filter_map(|(key, c)| Some((item(key)?, *c)));
    let back = back
        .iter()
        .filter_map(|key| item(key).map(|f| (f, f.colour)));
    to.chain(back).collect()
}

/// A staged sheet only writes changed rows. A row outside the selection
/// has never been written, so it needs no restore.
#[cfg(any(not(feature = "native"), test))]
pub(super) fn picked_changes<'a>(
    items: &'a [Found],
    to: &[(String, Colour)],
) -> Vec<(&'a Found, Colour)> {
    colours(items, to, &[])
        .into_iter()
        .filter(|(found, colour)| found.colour != *colour)
        .collect()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Which tag each is in, and how many things in the level have it.
    fn colour_notes(&self, of: TagsOf, items: &[Found]) -> Vec<String> {
        let mut stands: BTreeMap<u32, usize> = BTreeMap::new();
        if of == TagsOf::Open {
            for object in self.session.markers().iter().filter_map(|m| m.object) {
                *stands.entry(object.0).or_default() += 1;
            }
        }
        let doc = self.tags_of(of);
        let note = |f: &Found| match &f.place {
            Place::Field { tag, .. } | Place::Stop { tag, .. } => {
                let name = doc.tag(*tag).map(|t| t.name.clone()).unwrap_or_default();
                match stands.get(&tag.0) {
                    Some(1) => format!("{name}, once in the level"),
                    Some(n) => format!("{name}, {n} times in the level"),
                    None => name,
                }
            }
            _ => "The level's own".into(),
        };
        items.iter().map(note).collect()
    }
}
