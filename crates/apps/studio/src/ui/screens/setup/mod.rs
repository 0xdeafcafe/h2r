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

use super::parts::{fact, words_in};
use crate::app::game_setup::{Resolve, SaveAs, Saved, SetupAction};
use crate::app::patch_store::package_label;
use crate::app::shell::Page;
use crate::app::{Action, App, Doc};
use crate::ui::controls;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::words::paragraph;
use crate::ui::shell::Cx;

/// Whether the keyboard is the Campaigns page's.
pub(in crate::ui) fn has_campaign_keys(app: &App) -> bool {
    app.front_page() == Page::Doc(Doc::Campaigns)
}

fn send(cx: &mut Cx<'_, '_>, action: SetupAction) {
    cx.actions.push(Action::GameSetup(action));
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

/// A button on a line of a pane, no wider than the pane.
fn button(ui: &Ui, button: Button<'_>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    let hit = button.width(button.natural(ui).min(room.max(1.0))).show(ui);
    end_at(ui, [x, y + space::ICON + size::BUTTON + space::ICON]);
    hit
}

/// A message in a pane, as long as it needs to be.
fn says(ui: &Ui, level: Level, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    ui.group(|| feedback::explain(ui, level, words, room.max(40.0)));
    end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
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
        controls::dialog(ui, self.popup, &mut want, [400.0, 140.0], [560.0, 280.0], || {
            let width = ui.content_region_avail()[0];
            match self.refusal {
                None => paragraph(ui, &format!("{} has unsaved changes. Save them before it is put away?", self.name), t::TEXT, width),
                Some(why) => {
                    paragraph(ui, &format!("{} has unsaved changes, and can't be saved yet.", self.name), t::TEXT, width);
                    feedback::explain(ui, Level::Error, &sentence(why), width);
                }
            }
            ui.dummy([0.0, space::EDGE]);
            let first = match self.refusal {
                None => ("save", "Save", "Saves it, then opens the other", Resolve::Save),
                Some(_) => ("fix", self.fix, "Goes back to it as it is", Resolve::Cancel),
            };
            let discard = ("discard", "Discard", "Lets the changes go and opens the other", Resolve::Discard);
            let cancel = ("cancel", "Cancel", "Keeps it open as it is", Resolve::Cancel);
            let choices = [(first, Tone::Primary, Bound::Own("Return")), (discard, Tone::Danger, Bound::None), (cancel, Tone::Plain, Bound::Own("Escape"))];
            // Going back is Cancel already.
            let shown = if self.refusal.is_some() { 2 } else { 3 };
            for ((id, words, does, resolve), tone, key) in choices.into_iter().take(shown) {
                let id = format!("{}-{id}", self.id);
                if Button::new(&id, words, does).tone(tone).key(key).dialog(ui).show(ui) {
                    answer = Some(resolve);
                }
                ui.same_line_with_spacing(0.0, space::EDGE);
            }
            ui.new_line();
            if answer.is_none() && crate::theme::posed().is_none() && controls::enter_pressed(ui) {
                answer = Some(first.3);
            }
            answer.is_some()
        });
        if answer.is_none() && !want && self.waiting {
            answer = Some(Resolve::Cancel);
        }
        answer
    }
}

/// A saved one in the list at the left: its name, a count, and where it is.
fn saved_row(cx: &Cx<'_, '_>, id: &str, name: &str, count: &str, (package, path): (&str, &str), open: bool) -> bool {
    let does = if open { "It is open".to_owned() } else { format!("Opens it: {path} in {}", package_label(package)) };
    let hit = Row::new(id, name).list().icon(Icon::Flag).note(count).does(&does).selected(open, cx.focused).show(cx.ui);
    (hit.clicked || hit.opened) && !open
}

/// The list at the left with nothing in it.
fn none_saved(ui: &Ui) {
    words_in(ui, "None in your packages yet.");
}

fn many(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

#[cfg(test)]
mod tests;
