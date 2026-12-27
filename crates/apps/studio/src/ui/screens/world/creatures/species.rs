//! What a flock is of, picked by its picture: the creatures of the open
//! level, then those of the other levels on the player's disc, which come
//! over when one is picked (docs/apps/studio/creatures.md, "What they are").

use ::content::creatures_doc::CREATURE;
use dear_imgui_rs::Key;
#[cfg(feature = "native")]
use level_palettes::Source;

use crate::app::App;
use crate::app::creatures::plain;
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::field::{self, Combo};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{find, menu};
use crate::ui::shell::Cx;

const ACROSS: usize = 4;
const GAP: f32 = space::ICON;
/// The list's width, with room for its scroll bar, and its height.
const LIST: [f32; 2] = [ACROSS as f32 * (SMALL[0] + GAP) + GAP + 16.0, 3.0 * (SMALL[1] + size::MENU_ROW)];

/// A creature that can be picked.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    /// `crea:<path>`.
    id: String,
    name: String,
    /// The levels it is in, for one that is not in this.
    from: String,
    here: bool,
}

impl Offer {
    fn fits(&self, typed: &str) -> bool {
        typed.is_empty() || find::fits(&format!("{} {} {}", self.name, self.id, self.from), typed).is_some()
    }
}

/// What there is to pick: the level's own first, each once.
#[cfg(feature = "native")]
fn offers(app: &App) -> Vec<Offer> {
    let known = app.palettes.known();
    let named = |id: &str| known.and_then(|c| c.entries.iter().find(|e| e.id().strip_prefix("tag:") == Some(id))).map(|e| e.own_name().to_owned());
    let mut out: Vec<Offer> = app
        .species()
        .into_iter()
        .map(|s| Offer { name: named(&s.id).unwrap_or(s.name), from: String::new(), here: true, id: s.id })
        .collect();
    for e in known.into_iter().flat_map(|c| &c.entries) {
        let Source::Tag { group, path } = &e.source else { continue };
        let id = format!("{group}:{path}");
        if group == "crea" && !out.iter().any(|o| o.id == id) {
            out.push(Offer { name: e.own_name().to_owned(), from: e.maps.join(", "), here: false, id });
        }
    }
    out
}

/// What there is to pick: the level's own.
#[cfg(not(feature = "native"))]
fn offers(app: &App) -> Vec<Offer> {
    let own = app.species().into_iter();
    own.map(|s| Offer { id: s.id, name: s.name, from: String::new(), here: true }).collect()
}

/// What a flock's creature is called.
pub(super) fn called(id: &str) -> String {
    let name = plain(id.strip_prefix(CREATURE).unwrap_or(id));
    if name.is_empty() { "None".into() } else { name }
}

/// The search of the list.
#[derive(Default)]
pub(super) struct Picker {
    find: String,
    /// Why the other levels were not read, until the list is opened again.
    why: Option<String>,
}

impl Picker {
    /// Draws `field`, whose list is the creatures there are; `on` is the one
    /// in effect. The one picked, as a flock names it. Return picks the
    /// first.
    pub(super) fn pick(&mut self, cx: &mut Cx<'_, '_>, id: &str, field: &Combo<'_>, on: &str) -> Option<String> {
        let ui = cx.ui;
        let mut picked = None;
        field.list(ui, || {
            let opening = ui.is_window_appearing();
            if opening {
                self.find.clear();
                self.why = None;
                ui.set_keyboard_focus_here();
            }
            let tip = Tip::new("Find a creature", "By its name or the level it is in");
            field::search(ui, &format!("{id}-find"), tip, "Find a creature", &mut self.find, LIST[0]);
            // The others' come from the disc's palettes, read once.
            #[cfg(feature = "native")]
            let mut reading = None;
            #[cfg(feature = "native")]
            if cx.app.palettes.known().is_none() && self.why.is_none() {
                match cx.app.palettes_stand() {
                    Ok((_, at)) => reading = Some(at.unwrap_or_default()),
                    Err(why) => self.why = Some(why),
                }
            }
            let typed = self.find.trim();
            let found: Vec<Offer> = offers(cx.app).into_iter().filter(|o| o.fits(typed)).collect();
            if !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)) {
                picked = found.first().map(|o| o.id.clone());
            }
            scroll(ui, &format!("##{id}-found"), LIST, || {
                for (title, here) in [("In this level", true), ("From other levels", false)] {
                    let of: Vec<&Offer> = found.iter().filter(|o| o.here == here).collect();
                    if of.is_empty() && !(here && typed.is_empty()) {
                        continue;
                    }
                    menu::group(ui, if of.is_empty() { "This level has none of its own" } else { title });
                    if let Some(id) = cards(cx, &of, on) {
                        picked = Some(id);
                    }
                }
                let none = found.is_empty() && !typed.is_empty();
                #[cfg(not(feature = "native"))]
                {
                    if none {
                        menu::group(ui, "No creature by that name");
                    }
                    menu::group(ui, "Not in the browser: a creature of another level, which a package brings in");
                }
                #[cfg(feature = "native")]
                if let Some(at) = &reading {
                    menu::group(ui, &format!("Reading the other levels off the disc: {} of {}", at.done, at.of));
                    crate::perf::keep_drawing("palettes");
                } else if let Some(why) = &self.why {
                    menu::group(ui, &format!("The other levels were not read: {why}"));
                } else if none {
                    menu::group(ui, "No creature by that name");
                }
            });
            if picked.is_some() {
                ui.close_current_popup();
            }
        });
        picked
    }
}

/// The cards of `of`, [`ACROSS`] to a row. The one pressed.
fn cards(cx: &mut Cx<'_, '_>, of: &[&Offer], on: &str) -> Option<String> {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let mut picked = None;
    for (at, offer) in of.iter().enumerate() {
        ui.set_cursor_screen_pos([x + GAP + (at % ACROSS) as f32 * (SMALL[0] + GAP), y + (at / ACROSS) as f32 * (SMALL[1] + GAP)]);
        // Only what is on screen is drawn off the disc.
        let picture = if ui.is_rect_visible(SMALL) { super::picture(cx, &offer.id) } else { None };
        let does = if offer.here { "Makes the flock of this" } else { "Brings it into this level, and makes the flock of it" };
        let tip = Tip::new(&offer.name, does).note(&offer.id);
        let card = Card { id: &offer.id, tip, note: &offer.from, picture, icon: Icon::Creature, selected: offer.id == on, off: None };
        if card.small(ui, SMALL[0], "").clicked {
            picked = Some(offer.id.clone());
        }
    }
    end_at(ui, [x, y + of.len().div_ceil(ACROSS) as f32 * (SMALL[1] + GAP)]);
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_creature_is_found_by_its_name_and_its_level() {
        let deer = Offer { id: r"crea:a\red_deer".into(), name: "Red deer".into(), from: "valley".into(), here: false };
        assert!(deer.fits("") && deer.fits("deer") && deer.fits("valley"));
        assert!(!deer.fits("gull"));
        assert_eq!((called(&deer.id), called("")), ("Red deer".to_owned(), "None".to_owned()));
    }
}
