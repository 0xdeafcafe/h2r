//! Game setup's own pages (docs/apps/studio/game-setup.md): the skull set
//! ([`skulls`]) and the campaign ([`campaign`]). Each is one thing that is
//! open, a list of the saved ones at its left, and its words with what is
//! picked at its right. What both of them have is here: where Save writes,
//! and the question an unsaved one waits on.
//!
//! Every control sends an [`Action::GameSetup`]; the agent API's `skulls.*`
//! and `campaign.*` make the same edits.

mod campaign;
mod missions;
mod skulls;

use dear_imgui_rs::Ui;

pub(super) use campaign::Campaigns;
pub(super) use skulls::Skulls;

use super::parts::{button, fact, says, words_in};
use crate::app::game_setup::{Resolve, SaveAs, Saved, SetupAction};
use crate::app::patch_store::package_label;
use crate::app::shell::Page;
use crate::app::{Action, App, Doc};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{CARD, Card, PicturedChoice, Shown};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

/// Whether the keyboard is the Campaigns page's.
pub(in crate::ui) fn has_campaign_keys(app: &App) -> bool {
    app.front_page() == Page::Doc(Doc::Campaigns)
}

fn send(cx: &mut Cx<'_, '_>, action: SetupAction) {
    cx.actions.push(Action::GameSetup(action));
}

/// How often what the packages hold has changed.
#[cfg(feature = "native")]
fn packages_read(app: &App) -> u64 {
    app.game_setup.written
}

/// The browser's packages come in after the page does.
#[cfg(not(feature = "native"))]
fn packages_read(app: &App) -> u64 {
    app.game_setup.written.wrapping_add(app.package_sets.rev())
}

/// Something read from the packages, read again when what it was read for
/// changes.
struct Kept<T>(Option<(String, T)>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Kept<T> {
    fn fit(&mut self, key: String, read: impl FnOnce() -> T) {
        if self.0.as_ref().is_none_or(|(k, _)| *k != key) {
            self.0 = Some((key, read()));
        }
    }

    fn get(&self) -> Option<&T> {
        self.0.as_ref().map(|(_, v)| v)
    }
}

/// Where Save writes, and what is saved there already.
struct Destination {
    package: String,
    path: String,
    /// The name of another one saved there, and the free name a copy of
    /// this one would have.
    taken: Option<(String, String)>,
}

impl Destination {
    /// In words, for the status bar.
    fn words(&self) -> String {
        format!("Saves to {} in {}", self.path, package_label(&self.package))
    }
}

/// A property of a pane.
fn property<'a>(id: &'a str, tip: Tip<'a>) -> Property<'a> {
    Property { id, tip, fixed: true, ..Property::default() }
}

/// A sentence with its first letter large.
fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// Where Save writes the open one, under its words. `wrong` is why it
/// can't be saved yet. When another one is saved there Save leaves it
/// alone, and the choice is here: a copy beside it, or its place.
fn saves(cx: &mut Cx<'_, '_>, id: &str, what: Saved, place: Option<&Destination>, wrong: Option<&str>) {
    let ui = cx.ui;
    if let Some(why) = wrong {
        says(ui, Level::Warning, &sentence(why));
    }
    let Some(place) = place else { return };
    fact(ui, &format!("{id}-path"), "Saves to", &format!("Save writes {} in the package", place.path), &place.path);
    fact(ui, &format!("{id}-package"), "Package", "The package you are working on, which Save writes into", package_label(&place.package));
    let Some((name, copy)) = &place.taken else { return };
    says(ui, Level::Warning, &format!("{name} is saved there. Save this one as a copy, or put it in the place of {name}."));
    let (copy_id, words) = (format!("{id}-copy"), format!("Save as {copy}"));
    if button(ui, Button::new(&copy_id, &words, "Saves it under a name that is free, and leaves the other one alone").tone(Tone::Primary)) {
        send(cx, SetupAction::SaveAs(what, SaveAs::Copy));
    }
    let (over_id, words) = (format!("{id}-replace"), format!("Replace {name}"));
    if button(ui, Button::new(&over_id, &words, "Saves over the other one, which is lost").tone(Tone::Danger)) {
        send(cx, SetupAction::SaveAs(what, SaveAs::Replace));
    }
}

/// The question New or another saved one waits on while the open one has
/// unsaved changes.
struct Question<'a> {
    /// Its window, `Title###id`.
    popup: &'a str,
    id: &'a str,
    /// What is open.
    name: &'a str,
    waiting: bool,
    /// Why it can't be saved, as the page knows it
    /// (`App::setup_save_refusal`), and what goes back to put it right.
    refusal: Option<&'a str>,
    fix: &'a str,
}

impl Question<'_> {
    /// Save, Discard or Cancel. Closing it is Cancel, which keeps the open
    /// one and what is picked in it. While Save can't work it says why, and
    /// its first choice goes back to the page.
    fn ask(&self, ui: &Ui) -> Option<Resolve> {
        let mut want = self.waiting;
        if !want && !ui.is_popup_open(self.popup) {
            return None;
        }
        let mut answer = None;
        crate::ui::kit::dialog::Dialog::new(self.popup).show(ui, &mut want, |d| {
            use crate::ui::kit::dialog::Foot;
            d.body(|| {
                let detail = self.refusal.map(|why| sentence(why)).unwrap_or_else(|| "Save them before continuing?".into());
                d.ask(&format!("{} has unsaved changes.", self.name), &detail);
            });
            let (suffix, label, tip, next) = if self.refusal.is_some() {
                ("fix", self.fix, "Goes back to it as it is", Resolve::Cancel)
            } else {
                ("save", "Save", "Saves it, then opens the other", Resolve::Save)
            };
            let ids = [format!("{}-{suffix}", self.id), format!("{}-discard", self.id), format!("{}-cancel", self.id)];
            let buttons = [
                (Foot::Does, Button::new(&ids[0], label, tip).tone(Tone::Primary)),
                (Foot::Other, Button::new(&ids[1], "Discard", "Lets the changes go and opens the other").tone(Tone::Danger)),
                (Foot::Leaves, Button::new(&ids[2], "Cancel", "Keeps it open as it is")),
            ];
            answer = d.buttons(&buttons[..if self.refusal.is_some() { 2 } else { 3 }]).map(|hit| match hit {
                Foot::Does => next, Foot::Other => Resolve::Discard, Foot::Leaves => Resolve::Cancel,
            });
            answer.is_some()
        });
        if answer.is_none() && !want && self.waiting {
            answer = Some(Resolve::Cancel);
        }
        answer
    }
}

/// A saved one in the list at the left: its name, a count, and where it is.
fn saved_row(cx: &Cx<'_, '_>, id: &str, name: &str, count: &str, (package, path): (&str, &str), open: bool, picture: Option<Shown>) -> bool {
    let does = if open { "It is open".to_owned() } else { format!("Opens it: {path} in {}", package_label(package)) };
    let icon = picture.map(|p| p.0);
    let card = Card { id, tip: Tip::new(name, &does).note(count).picture(icon), note: count, picture: icon, icon: Icon::Flag, selected: open, off: None };
    let format = PicturedChoice::CampaignSaved;
    let room = [cx.ui.content_region_avail()[0], format.height()];
    card.pictured(cx.ui, room, format, picture).clicked && !open
}

/// A starting point for an empty page, with its source cards beneath the heading.
pub(super) fn origin_cards(ui: &Ui, area: Area, (id, icon, title, hint): (&str, Icon, &str, &str), cards: &[Card<'_>]) -> Option<usize> {
    let mut dock = Dock::new(ui, area);
    dock.cut(Edge::Top, Len::Part { share: 0.35, least: 0.0, most: size::SCREEN_STRIP[1] })
        .draw(ui, |head| feedback::empty(ui, id, icon, title, hint, None, head.size()));
    let body = dock.rest().pad(Pad::all(space::WORD));
    let full = cards.len() as f32 * (CARD[0] + space::WORD) - space::WORD;
    let mut picked = None;
    body.stick(Stick::Top, [full, body.height()]).scroll(ui, &format!("##{id}-origins"), |column| {
        column.put(|width| layout::tiles(ui, width, CARD, space::WORD, cards.len(), |n, cell| {
            let card = &cards[n];
            let hit = if cell.width() >= CARD[0] {
                cell.stick(Stick::Top, CARD).draw(ui, |_| card.show(ui))
            } else {
                cell.draw(ui, |cell| card.choice(ui, cell.width()))
            };
            if hit.is_some_and(|on| on.clicked) {
                picked = Some(n);
            }
        }));
    });
    picked
}

/// The list at the left with nothing in it.
fn none_saved(ui: &Ui) {
    words_in(ui, "None in your packages yet.");
}

fn many(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

#[cfg(all(test, feature = "native"))]
mod tests;
