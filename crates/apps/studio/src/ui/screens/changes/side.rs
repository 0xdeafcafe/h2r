//! Properties: what is picked, whole, and what can be done with it. With
//! nothing picked, the package.

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, Ui};

use super::command::{Ask, EXPORTS, MOVE, OUT, Picked, TAKE_OUT, TURN, UNDO, UNDOES};
use super::packages::{no_export, switch};
use super::parts::{NONE, Pack, band, below, counted, fact};
use crate::app::changes_history::{Entry, author};
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::{Part, Saved};
use crate::app::{App, dates};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::model::parts::words_in;
use crate::ui::screens::package::kinds;
use crate::ui::shell::Cx;

/// Why no folder can be shown.
const NO_FOLDERS: Option<&str> = if cfg!(feature = "native") { None } else { Some("A page has no folder to show. Export gives you its file") };

/// A change's name while it is typed: it is given once.
struct Named {
    package: String,
    id: String,
    was: String,
    words: String,
}

#[derive(Default)]
pub(super) struct Side {
    shut: BTreeSet<&'static str>,
    name: Option<Named>,
    /// The entry that could not be undone, and why.
    pub(super) refused: Option<(String, String)>,
}

impl Side {
    /// What is picked: of the changes, or with `entries` of the history.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack, entries: bool) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let mut ask = None;
        scroll(ui, "##changes-side", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if entries {
                ask = match cx.app.changes_entry() {
                    Some(entry) => self.entry(cx, pack, &entry),
                    None => self.package(cx, pack),
                };
                return;
            }
            let picked = Picked::of(cx);
            ask = match picked.keys.as_slice() {
                [] => self.package(cx, pack),
                [one] => self.one(cx, one, &picked),
                _ => self.many(cx, &picked),
            };
        });
        self.settle(cx.app, ui);
        ask
    }

    fn package(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack) -> Option<Ask> {
        let ui = cx.ui;
        if !band(ui, &mut self.shut, "changes-pack-band", &pack.name, "") {
            return None;
        }
        if let Some(why) = &pack.why {
            said(ui, Level::Warning, why);
        }
        fact(ui, "changes-pack-in", "In the game", "Whether the game has it", if pack.fixed { "Always" } else if pack.on { "Yes" } else { "No, it is off" });
        if pack.local {
            fact(ui, "changes-pack-count", "Changes", "How many it holds", &pack.changes.to_string());
            let held = cx.app.changes_held();
            let beaten = held.parts.iter().flat_map(|p| &p.saved).filter(|s| s.beaten()).count();
            if beaten > 0 {
                fact(ui, "changes-pack-beaten", "Overridden", "Changes a package that loads later sets too", &beaten.to_string());
            }
            fact(ui, "changes-pack-release", "Released", "The version others can get", pack.release.as_deref().unwrap_or("Not yet"));
            let working = cx.app.working_summary().name;
            fact(ui, "changes-pack-saves", "Saves go to", "The package that gets what you save", &working);
        } else {
            words_in(ui, "It comes with the game. Its files are not here, so what it changes is not listed.");
        }
        let mut ask = None;
        if does(ui, "changes-open-page", Icon::Open, "Open its page", "Shows what is in it, its words and its picture", None) {
            ask = Some(Ask::Page(pack.id.clone()));
        }
        let off = pack.why_fixed().or(pack.working.then_some("Saves go here already"));
        if does(ui, "changes-here", Icon::Pin, "Save here", "What you save from here on goes in this package", off) {
            ask = Some(Ask::SaveHere(pack.id.clone()));
        }
        let (words, turns) = switch(pack);
        if does(ui, "changes-pack-switch", Icon::Show, words, turns, pack.fixed.then_some("The game always has it")) {
            ask = Some(Ask::Switch(pack.id.clone(), !pack.on));
        }
        if does(ui, "changes-export", Icon::Download, "Export", EXPORTS, no_export(pack)) {
            ask = Some(Ask::Export(pack.id.clone()));
        }
        let folder = cx.app.changes_folder().filter(|_| pack.local);
        let off = NO_FOLDERS.or(folder.is_none().then_some("It has no folder here"));
        if does(ui, "changes-folder", Icon::FolderOpen, "Show its folder", "Shows its files outside Studio", off)
            && let Some(dir) = folder
        {
            super::command::reveal(cx, &dir);
        }
        ask
    }

    fn one(&mut self, cx: &mut Cx<'_, '_>, key: &RowKey, picked: &Picked) -> Option<Ask> {
        let ui = cx.ui;
        let held = cx.app.changes_held();
        if let Some((part, saved)) = held.saved(key) {
            self.saved(cx, part, saved);
        } else if let Some(item) = held.item(key)
            && band(ui, &mut self.shut, "changes-file-band", &item.name, "")
        {
            fact(ui, "changes-file-kind", "What it is", "What the game makes of it", kinds::words_of(&item.kind).0);
            fact(ui, "changes-file-levels", "Levels", "Where it is used", &item.maps);
        }
        self.acts(ui, key, picked)
    }

    fn saved(&mut self, cx: &mut Cx<'_, '_>, part: &Part, saved: &Saved) {
        let ui = cx.ui;
        let row = &saved.row;
        if band(ui, &mut self.shut, "changes-tag-band", &part.name, "") {
            fact(ui, "changes-tag", "Tag", "The tag it changes", &part.tag);
            if let Some(label) = &row.label {
                fact(ui, "changes-label", "Label", "What it was called when it was saved", label);
            }
            fact(ui, "changes-on", "In the game", "Whether the game gets it", if row.on { "Yes" } else { "No, it is off" });
            fact(ui, "changes-levels", "Levels", "The levels it is for", &saved.levels);
            let pkg = cx.app.changes_package();
            if cx.app.changes_waits(&pkg, &saved.key()) {
                said(ui, Level::Info, "The game that runs gets it when its level is loaded again.");
            }
        }
        if band(ui, &mut self.shut, "changes-sets", "What it sets", &saved.lines.len().to_string()) {
            for (n, l) in saved.lines.iter().enumerate() {
                let own = l.package.as_deref().unwrap_or(NONE);
                let words = l.game.as_ref().map_or_else(|| own.to_owned(), |game| format!("{game} \u{2192} {own}"));
                fact(ui, &format!("changes-set-{n}"), &l.words, l.path.as_deref().unwrap_or("The game's value, then the package's"), &words);
            }
        }
        if !saved.over.is_empty() && band(ui, &mut self.shut, "changes-over", "Set by others too", &saved.over.len().to_string()) {
            for (n, o) in saved.over.iter().enumerate() {
                let words = if o.wins { format!("this one, not {}", o.package) } else { o.package.clone() };
                fact(ui, &format!("changes-over-{n}"), &o.field, "The package whose value the game gets: the last to load", &words);
            }
        }
        if !saved.skipped.is_empty() && band(ui, &mut self.shut, "changes-skips", "Levels that skip it", &saved.skipped.len().to_string()) {
            for (map, why) in &saved.skipped {
                words_in(ui, &format!("{}: {why}", cx.app.name_of_map(map)));
            }
        }
    }

    fn many(&mut self, cx: &mut Cx<'_, '_>, picked: &Picked) -> Option<Ask> {
        let ui = cx.ui;
        let held = cx.app.changes_held();
        if band(ui, &mut self.shut, "changes-many", &format!("{} picked", counted(picked.keys.len(), "change")), "") {
            let on = picked.switched.iter().filter(|k| held.saved(k).is_some_and(|(_, s)| s.row.on)).count();
            let tags: BTreeSet<&str> = picked.switched.iter().filter_map(|k| held.saved(k)).map(|(p, _)| p.tag.as_str()).collect();
            fact(ui, "changes-many-tags", "Tags", "How many tags they are of", &tags.len().to_string());
            fact(ui, "changes-many-on", "In the game", "How many of them the game gets", &format!("{on} of {}", picked.switched.len()));
        }
        let lead = cx.app.changes_page.lead().cloned()?;
        self.acts(ui, &lead, picked)
    }

    /// What can be done with what is picked.
    fn acts(&mut self, ui: &Ui, lead: &RowKey, picked: &Picked) -> Option<Ask> {
        if !band(ui, &mut self.shut, "changes-acts", "Actions", "") {
            return None;
        }
        let mut ask = None;
        if does(ui, "changes-go", Icon::Open, "Open where it is edited", "Goes to the field, or to the file, on a level that has it", None) {
            ask = Some(Ask::Open(lead.clone()));
        }
        if does(ui, "changes-move-row", Icon::Package, "Move to\u{2026}", MOVE, None) {
            ask = Some(Ask::Move(picked.keys.clone()));
        }
        let (words, _) = picked.switch();
        if does(ui, "changes-turn-row", Icon::Show, words, TURN, picked.switch_off()) {
            ask = Some(Ask::Turn(picked.switched.clone(), !picked.on));
        }
        if does(ui, "changes-out-row", Icon::Delete, "Take out", if picked.keys.len() > 1 { OUT } else { TAKE_OUT }, None) {
            ask = Some(Ask::TakeOut(picked.keys.clone()));
        }
        ask
    }

    /// An entry of the history.
    fn entry(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack, entry: &Entry) -> Option<Ask> {
        let ui = cx.ui;
        let c = &entry.change;
        let mut ask = None;
        if !band(ui, &mut self.shut, "changes-entry-band", "Change", &c.id) {
            return None;
        }
        let mut words = self.name.as_ref().filter(|n| n.id == c.id && n.package == pack.id).map_or_else(|| c.name.clone(), |n| n.words.clone());
        let tip = Tip::new("Name", "What it is called here and to those who get the package");
        let mut typed = false;
        Property { id: "changes-entry-name", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            typed = TextField::new("changes-entry-name-field", tip, "Name", w).show(ui, &mut words);
        });
        if typed {
            self.name = Some(Named { package: pack.id.clone(), id: c.id.clone(), was: c.name.clone(), words });
        }
        fact(ui, "changes-entry-by", "Made by", "Who saved it", author(&c.by));
        fact(ui, "changes-entry-at", "Made", "When it was saved", &dates::date_line(entry.ms));
        fact(ui, "changes-entry-levels", "Levels", "The levels it reaches", &entry.levels);
        fact(ui, "changes-entry-rows", "Rows", "How many things it changed", &c.rows.len().to_string());
        for (id, name, tip, other) in [
            ("changes-entry-from", "Moved from", "The package these were in", &c.moved_from),
            ("changes-entry-to", "Moved to", "The package these went to", &c.moved_to),
        ] {
            if let Some(other) = other {
                fact(ui, id, name, tip, &cx.app.changes_name(other));
            }
        }
        // The change it undoes, or the one that undid it.
        let all = cx.app.changes_history();
        let named = |id: &str| all.iter().flatten().find(|e| e.change.id == id).map(|e| (e.change.id.clone(), e.change.name.clone()));
        let undoes = c.reverts.as_deref().and_then(named);
        let undone = all.iter().flatten().find(|e| e.change.reverts.as_deref() == Some(c.id.as_str())).map(|e| (e.change.id.clone(), e.change.name.clone()));
        for (id, words, other) in [("changes-entry-undoes", "Undoes", undoes), ("changes-entry-undone", "Undone by", undone)] {
            if let Some((other, name)) = other
                && does(ui, id, Icon::Undo, &format!("{words} {name}"), "Goes to that change", None)
            {
                cx.app.changes_enter(&other);
            }
        }
        below(ui);
        if does(ui, "changes-entry-undo", Icon::Undo, UNDO, UNDOES, pack.why_fixed()) {
            self.refused = None;
            ask = Some(Ask::Undo(c.id.clone()));
        }
        if let Some((_, why)) = self.refused.as_ref().filter(|(id, _)| *id == c.id) {
            said(ui, Level::Error, why);
        }
        ask
    }

    /// Gives a change the name that was typed, once its field is left.
    fn settle(&mut self, app: &mut App, ui: &Ui) {
        if ui.is_any_item_active() {
            return;
        }
        let Some(n) = self.name.take() else { return };
        if n.words.trim() != n.was
            && let Err(why) = app.change_rename(&n.package, &n.id, &n.words)
        {
            app.error(why);
        }
    }
}

/// Something to do, as a row of the pane.
fn does(ui: &Ui, id: &str, icon: Icon, words: &str, does: &str, off: Option<&str>) -> bool {
    Row::new(id, words).icon(icon).does(does).off(off).show(ui).clicked
}

/// Words that stand out, in the pane's edges.
fn said(ui: &Ui, level: Level, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    feedback::explain(ui, level, words, ui.content_region_avail()[0] - space::EDGE);
    end_at(ui, [x, ui.cursor_screen_pos()[1] + space::ICON]);
}
