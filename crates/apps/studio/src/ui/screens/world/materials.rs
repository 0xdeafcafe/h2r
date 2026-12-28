//! What a layer of the ground is made of, picked by its picture: the
//! materials in groups by country, and a search over their names, kinds and
//! levels.

use dear_imgui_rs::Key;
use ground_edit::materials::{Biome, source};

use super::paint::texture;
use crate::app::terrain::coat::material_words;
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::field::{self, Combo, TagField, TagHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::{find, menu};
use crate::ui::shell::Cx;

const ACROSS: usize = 4;
const GAP: f32 = space::ICON;
/// The list's width, with room for its scroll bar, and its height.
const LIST: [f32; 2] = [ACROSS as f32 * (SMALL[0] + GAP) + GAP + size::ICON, 3.0 * (SMALL[1] + size::LINK_ROW)];
/// The group of what is of no level.
const OTHER: &str = "Forerunner";

/// The words of a material's kind: `Forerunner floor`, `Grass`.
fn kind(name: &str) -> String {
    let mut letters = source(name).map_or("", |s| s.kind.words()).chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// The places in `offers` of those that fit what is typed, by country.
fn groups(offers: &[String], typed: &str) -> Vec<(&'static str, Vec<usize>)> {
    let typed = typed.trim();
    let country = |name: &str| source(name).map_or(OTHER, |s| s.biome.words());
    let takes = |name: &str| {
        let map = source(name).map_or("", |s| s.map);
        typed.is_empty() || find::fits(&format!("{} {} {} {map}", material_words(name), kind(name), country(name)), typed).is_some()
    };
    let titles = Biome::ALL.map(Biome::words).into_iter().chain([OTHER]);
    let here = |title: &str| -> Vec<usize> { (0..offers.len()).filter(|n| country(&offers[*n]) == title && takes(&offers[*n])).collect() };
    titles.map(|title| (title, here(title))).filter(|(_, of)| !of.is_empty()).collect()
}

/// The search of whichever list is open.
#[derive(Default)]
pub(super) struct Materials {
    find: String,
}

impl Materials {
    /// Draws `field`, whose list is `offers`; `on` is the one in effect.
    /// The place of the one picked. Return picks the first.
    pub(super) fn pick(&mut self, cx: &mut Cx<'_, '_>, id: &str, field: &Combo<'_>, offers: &[String], on: Option<&str>) -> Option<usize> {
        let mut picked = None;
        field.list(cx.ui, || picked = self.rows(cx, id, offers, on));
        picked
    }

    /// [`Self::pick`] from a tag's field, which can open the tag and leave
    /// it out as well.
    pub(super) fn browse(&mut self, cx: &mut Cx<'_, '_>, field: &TagField<'_>, name: &str, offers: &[String], on: &str) -> (Option<TagHit>, Option<usize>) {
        let mut picked = None;
        let hit = field.list_named(cx.ui, name, || picked = self.rows(cx, field.id, offers, Some(on)));
        (hit, picked)
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, id: &str, offers: &[String], on: Option<&str>) -> Option<usize> {
        let ui = cx.ui;
        let mut picked = None;
        let opening = ui.is_window_appearing();
        if opening {
            self.find.clear();
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find a material", "By its name, its kind, or the country or level it is from");
        field::search(ui, &format!("{id}-find"), tip, "Find a material", &mut self.find, LIST[0]);
        let found = groups(offers, &self.find);
        if !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)) {
            picked = found.first().map(|(_, of)| of[0]);
        }
        Area::here(ui, LIST).scroll(ui, &format!("##{id}-found"), |column| {
            if found.is_empty() {
                column.put(|_| menu::group(ui, "No material by that name"));
            }
            for (title, of) in &found {
                column.put(|_| menu::group(ui, title));
                column.inset(Pad { top: 0.0, ..Pad::all(GAP) }, |group| {
                    group.put(|width| layout::flow(ui, width, [GAP; 2], &vec![SMALL; of.len()], |at, tile| {
                        let n = of[at];
                        let name = &offers[n];
                        // Only what is on screen is drawn off the disc.
                        let picture = if ui.is_rect_visible(tile.size()) { cx.app.material_picture(name) } else { None };
                        let picture = texture(cx, name, picture);
                        let (words, kind) = (material_words(name), kind(name));
                        let tip = Tip::new(&words, "Makes the layer of this").note(name);
                        let card = Card { id: name, tip, note: &kind, picture, icon: Icon::Material, selected: on == Some(name.as_str()), off: None };
                        if card.small(ui, tile.width(), "").clicked {
                            picked = Some(n);
                        }
                    }));
                });
            }
        });
        if picked.is_some() {
            ui.close_current_popup();
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use ground_edit::Kind;
    use ground_edit::materials::SOURCES;

    use super::*;

    fn offers() -> Vec<String> {
        SOURCES.iter().map(|s| s.name()).chain(["starter/forerunner_floor".to_owned()]).collect()
    }

    #[test]
    fn every_material_is_in_one_group_and_no_group_is_empty() {
        let offers = offers();
        let found = groups(&offers, " ");
        let mut all: Vec<usize> = found.iter().flat_map(|(_, of)| of.clone()).collect();
        all.sort_unstable();
        assert_eq!(all, (0..offers.len()).collect::<Vec<_>>());
        assert!(found.iter().all(|(_, of)| !of.is_empty()));
        assert_eq!(found.last(), Some(&(OTHER, vec![offers.len() - 1])));
    }

    #[test]
    fn a_material_is_found_by_its_kind_and_its_level() {
        let offers = offers();
        let found = |typed: &str| -> Vec<usize> { groups(&offers, typed).into_iter().flat_map(|(_, of)| of).collect() };
        let dirt = SOURCES.iter().position(|s| s.kind == Kind::Dirt).unwrap();
        assert!(found("dirt").contains(&dirt));
        assert!(found(&format!("dirt {}", SOURCES[dirt].map)).contains(&dirt));
        assert!(found("no such ground").is_empty());
        assert_eq!(kind(&offers[dirt]), "Dirt");
        assert_eq!(kind("dev"), "");
    }
}
