//! A package (docs/apps/studio/design/package.md): what it changes in the
//! game, thing by thing, with before and after above it and the levels it
//! reaches (`super::changes`), and what it is made of as pictures by kind
//! ([`items`]). At the left are the other packages, and at the right its
//! words and marks ([`about`]), which are those of what is picked while
//! something is, and what sharing it takes ([`share`]).
//!
//! Everything it does to the package is a `package.*` call, as the agent
//! API's are.

mod about;
#[cfg(feature = "native")]
mod repository;
mod beside;
#[cfg(not(feature = "native"))]
mod browser;
mod items;
pub(in crate::ui::screens) mod kinds;
#[cfg(feature = "native")]
mod notes;
#[cfg(feature = "native")]
mod send;
mod share;

use std::collections::BTreeSet;

pub(in crate::ui::screens) use beside::Beside;
use dear_imgui_rs::{FocusedFlags, Key};
use serde_json::{Value, json};

use super::changes::Changes;
use crate::app::changes_view::View;
use crate::app::package_doc::method as m;
use crate::app::patch_store::{SCRATCH, UNSORTED_OFF};
use crate::app::shell::{Doc, Page};
use crate::app::{Action, App};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::bar;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};
#[cfg(not(feature = "native"))]
use browser::send;

const EXPORT: &str = "##package-export-list";
const MORE: &str = "##package-more-list";
/// Said where what is found of a package is not in yet.
const WAITS: &str = "Checking the package\u{2026}";

/// How many of its problems the page lists.
const PROBLEMS: usize = 6;
/// Why the browser has no folder of it to give.
const NO_FOLDER: Option<&str> = if cfg!(feature = "native") { None } else { Some("Not in the browser: a page gives out one file at a time") };

/// Run `method` after the frame, as the agent API would.
fn command(cx: &mut Cx<'_, '_>, method: &'static str, params: Value) {
    cx.actions.push(Action::PackageCommand { method, params });
}

/// Whether the keyboard is the Package's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Doc(Doc::Package) && app.package_document.read.is_some()
}

/// The package open in `app`.
fn read(app: &App) -> Option<Value> {
    app.package_document.read.clone()
}

fn name(package: &Value) -> &str {
    package["package"]["name"].as_str().filter(|name| !name.is_empty())
        .or_else(|| package["id"].as_str()).unwrap_or_default()
}

fn selected(app: &App) -> bool {
    app.package_document.read.as_ref().is_some_and(|r| r["editable"] == true)
        && !matches!(app.changes_page.view, View::Files | View::Sharing)
        && app.changes_page.lead().is_some()
}

#[derive(Default)]
pub(in crate::ui) struct Package {
    changes: Changes,
    cards: items::Cards,
    about: about::About,
    #[cfg(feature = "native")]
    repository: repository::Repository,
    #[cfg(feature = "native")]
    notes: notes::Notes,
    send: send::Send,
    /// What the last frame found of sharing it.
    check: Option<share::Check>,
    sharing_shut: BTreeSet<&'static str>,
}

impl Package {
    fn keys(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        let ui = cx.ui;
        let io = ui.io();
        let ours = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        if ours && (io.key_super() || io.key_ctrl()) && !io.key_shift() && ui.is_key_pressed_with_repeat(Key::Enter, false) {
            self.send.go(cx, read);
        }
    }

    fn verbs(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        let (ui, id) = (cx.ui, read["id"].clone());
        let local = read["editable"] == true;
        let unsorted = id == SCRATCH;
        let built_in = (!local).then_some("It comes with the game");
        let target = read["target"] == true;
        let work = Tool::new("package-target", Icon::Pin, "Work on it", "What you save from here on goes in this package");
        if work.on(target).off(built_in).show(ui) && !target {
            command(cx, m::PACKAGE_TARGET, json!({"id": id}));
        }
        bar::next(ui);
        let on = read["on"] == true;
        let switch = Tool::new("package-on", Icon::Show, if on { "On" } else { "Off" }, "Whether the game and the World have it");
        if switch.switch(on).off(built_in).show(ui) {
            command(cx, m::PACKAGE_ENABLE, json!({"id": id, "on": !on}));
        }
        bar::gap(ui);
        let send = Tool::new("package-send", Icon::Play, "Send to a game", "Builds it on a level and plays it, in Studio's own game or the one it is paired with");
        if send.key(Bound::Panel("Send the package to a game")).more().off(send::Send::off(cx.app, read)).show(ui) {
            menu::open_below(ui, send::LIST, false);
        }
        self.send.list(cx, ui, read);
        bar::next(ui);
        let no_dialogs = (!cx.studio.dialogs && NO_FOLDER.is_none()).then_some("File pickers open in the window only");
        let disc = (read["from_disc"] == true).then_some("This package contains geometry from the disc and must stay here");
        let blocked = self.check.as_ref().and_then(share::export_off);
        let off = built_in.or(unsorted.then_some(UNSORTED_OFF)).or(disc).or(blocked).or(no_dialogs);
        if Tool::new("package-export", Icon::Download, "Export", "Writes it to a file to hand on").more().off(off).show(ui) {
            menu::open_below(ui, EXPORT, false);
        }
        self.export(cx, read);
        bar::gap(ui);
        if Tool::new("package-more", Icon::More, "More", "Saves, checks and builds it").more().show(ui) {
            menu::open_below(ui, MORE, false);
        }
        if let Some(_list) = menu::popup(ui, MORE) {
            let saved = (cx.app.unsaved_count() == 0).then_some("Everything is saved");
            if MenuRow::new("package-save", "Save").icon(Icon::Save)
                .does("Saves every open edit into the package you are working on").off(saved).show(ui)
            {
                cx.actions.push(Action::SaveAll);
            }
            if MenuRow::new("package-check", "Check it").icon(Icon::Done).does("Looks for anything in it that would not build").show(ui) {
                command(cx, m::PACKAGE_CHECK, json!({"id": id}));
            }
            #[cfg(feature = "native")]
            let off = cx.app.source().is_none().then_some("Open your disc or a folder of levels first");
            #[cfg(not(feature = "native"))]
            let off = cx.app.package_build_off();
            let build = MenuRow::new("package-build", "Build every level").does("Builds every level it changes, and says which would not");
            if build.off(off).show(ui) {
                command(cx, m::PACKAGE_BUILD, json!({"id": id}));
                // The levels stand there, each to download.
                #[cfg(not(feature = "native"))]
                { cx.app.changes_page.view = View::Sharing; }
            }
        }
    }

    fn export(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        let ui = cx.ui;
        let Some(_list) = menu::popup(ui, EXPORT) else { return };
        let id = read["id"].as_str().unwrap_or_default();
        let disc = (read["from_disc"] == true).then_some("It is built from your disc, so it is never handed on");
        let file = MenuRow::new("package-export-file", "As one file\u{2026}").icon(Icon::Package).does("A .h2pkg that Import package takes");
        let file = file.off(disc).show(ui);
        let folder = MenuRow::new("package-export-folder", "As a folder\u{2026}").icon(Icon::Folder).does("Its files as they are, in a new folder");
        let folder = folder.off(NO_FOLDER.or(disc)).show(ui);
        #[cfg(feature = "native")]
        {
            let to = if file {
                let asked = FileDialog::new().set_title("Export the package").add_filter("Package", &[::workspace::h2pkg::EXT]);
                asked.set_file_name(format!("{id}.{}", ::workspace::h2pkg::EXT)).save_file()
            } else if folder {
                FileDialog::new().set_title("Where the package's folder goes").pick_folder().map(|dir| dir.join(id))
            } else {
                None
            };
            if let Some(out) = to {
                command(cx, m::PACKAGE_EXPORT, json!({"id": id, "out": out}));
            }
        }
        // The page gives its files out as downloads, with no place asked.
        #[cfg(not(feature = "native"))]
        if file || folder {
            command(cx, m::PACKAGE_EXPORT, json!({"id": id}));
        }
    }
}

/// What is wrong with it in a line, over what it changes. Its items have all
/// of it over them.
fn wrong(read: &Value) -> Option<String> {
    let all = read["problems"].as_array()?;
    let first = all.first()?["message"].as_str()?;
    Some(if all.len() == 1 { first.to_owned() } else { format!("{first}, and {} more over what it is made of", all.len() - 1) })
}

/// What is wrong with it, over its cards.
fn problems(cx: &Cx<'_, '_>, read: &Value) {
    let ui = cx.ui;
    let all: Vec<&str> = read["problems"].as_array().into_iter().flatten().filter_map(|p| p["message"].as_str()).collect();
    if all.is_empty() {
        return;
    }
    let more = all.len().saturating_sub(PROBLEMS);
    let rest = format!("and {more} more. Check it lists every one");
    layout::column(ui, |column| column.inset(Pad::all(space::edge()), |column| {
        column.gap(space::icon());
        for words in all.iter().take(PROBLEMS).copied().chain((more > 0).then_some(rest.as_str())) {
            column.put(|width| feedback::explain(ui, Level::Warning, words, width));
        }
    }));
}

impl Screen for Package {
    fn id(&self) -> &'static str {
        "package"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Package)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        crate::ui::interact::panel(cx.ui, crate::ui::interact::Panel::Page);
        let ui = cx.ui;
        cx.app.package_document.cover_target = None;
        cx.app.package_checked();
        let Some(read) = read(cx.app) else {
            self.check = None;
            feedback::empty(ui, "package-closed", Icon::Package, "No package is open", "Home and the Library have every package you have", None, cx.room);
            return;
        };
        let id = read["id"].as_str().unwrap_or_default();
        #[cfg(feature = "native")]
        {
            if let Some(folder) = self.about.repository.take() {
                self.repository.open(cx.app, &folder);
            }
            self.repository.draw(cx);
        }
        self.keys(cx, &read);
        let last = self.check.take();
        self.check = (read["editable"] == true).then(|| share::shown(cx.app, id, last)).flatten();
        self.cards.pictures.turn(cx, id);
        let mut room = cx.room;
        if read["editable"] == true {
            // An item that is asked for is among what it is made of.
            if cx.app.package_document.reveal_item {
                cx.app.changes_page.view = View::Files;
                cx.app.changes_page.find.clear();
            }
            let Some(left) = self.changes.own(cx, room, wrong(&read)) else { return };
            if cx.app.changes_page.view == View::Sharing {
                self.about.listing(cx, &mut self.cards.pictures, &read);
                cx.app.package_document.cover_target = self.about.listing_picture_at(&read, ui.io().mouse_pos()).map(str::to_owned);
                return;
            }
            room = left;
        }
        self.cards.find.clone_from(&cx.app.changes_page.find);
        Area::here(ui, room).scroll(ui, "##package-items", |column| {
            column.put(|_| problems(cx, &read));
            column.put(|_| self.cards.draw(cx, &read));
            // One in a folded group, or gone by now, holds the view no longer.
            cx.app.package_document.reveal_item = false;
        });
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = self.changes.own_panes(app);
        // The list of packages stands at the left with none open too.
        if app.package_document.read.is_none() {
            return panes;
        }
        let editable = app.package_document.read.as_ref().is_some_and(|r| r["editable"] == true);
        let sharing = editable && app.changes_page.view == View::Sharing;
        let picked = selected(app);
        if sharing {
            panes.push(Pane::new("share-items", "What it changes", Icon::List, Place::Foot).size(size::PACKAGE_SHELF));
            panes.push(Pane::new("sharing", "Sharing", Icon::Upload, Place::Right));
        } else {
            panes.push(Pane::new("about", if picked { "Change" } else { "About" }, Icon::Info, Place::Right));
        }
        if sharing || picked {
            panes.push(Pane::new("package-details", "About", Icon::Info, Place::Right));
        }
        if editable {
            #[cfg(feature = "native")]
            panes.push(Pane::new("ai-notes", "AI notes", Icon::Chat, Place::Right));
        }
        panes
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        match id {
            "share-items" | super::changes::COMPARE => {
                let package = app.package_document.read.as_ref()?;
                Some(format!("Changes in {}", name(package)))
            }
            "about" if selected(app) => Some("Selected change".to_owned()),
            crate::app::panes::PACKAGES => Some("Packages".to_owned()),
            _ => None,
        }
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        self.changes.starts_on(place).filter(|_| place != Place::Right).or((place == Place::Right).then_some("about"))
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        #[cfg(not(feature = "native"))]
        let _ = app;
        #[cfg(feature = "native")]
        if id == "ai-notes" {
            let notes = app.assistants.notes(app.package_document.read.as_ref()?["id"].as_str()?).len();
            return (notes > 0).then(|| notes.to_string());
        }
        let stops = share::count(self.check.as_ref().filter(|_| id == "sharing")?);
        (stops > 0).then(|| format!("{stops} to put right"))
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let Some(read) = read(cx.app) else {
            if id == crate::app::panes::PACKAGES {
                self.changes.own_pane(id, cx);
            }
            return;
        };
        self.keys(cx, &read);
        if self.changes.own_pane(id, cx) {
            return;
        }
        match id {
            "about" | "package-details" => self.about.draw(cx, &mut self.cards.pictures, &read),
            #[cfg(feature = "native")]
            "ai-notes" => self.notes.draw(cx, read["id"].as_str().unwrap_or_default()),
            "share-items" => {
                match &self.check {
                    Some(check) => self.cards.sharing(cx, &read, check),
                    None if read["editable"] == true => feedback::quiet(cx.ui, WAITS, cx.room),
                    None => {}
                }
            }
            "sharing" => {
                match &self.check {
                    Some(check) => share::draw(cx, check, &mut self.sharing_shut),
                    None if read["editable"] == true => feedback::quiet(cx.ui, WAITS, cx.room),
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: app.package_document.read.is_some(), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(read) = read(cx.app) else { return };
        let ui = cx.ui;
        let editable = read["editable"] == true;
        let past = if editable { Changes::past_width(ui) + bar::gap_width() } else { 0.0 };
        bar::tools(ui, "package-bar", cx.room[0], past + size::SHELF_SEARCH, |end, _| match end {
            bar::End::Left => {
                if editable {
                    self.changes.own_views(cx);
                    bar::gap(ui);
                }
                self.verbs(cx, &read);
            }
            bar::End::Right => {
                if editable {
                    self.changes.past_button(cx);
                    bar::gap(ui);
                }
                bar::centred(ui, size::SEARCH, || {
                    let tip = Tip::new("Find in the package", "Shows only what has these words, by name, kind or tag");
                    // One search for its changes, its levels and its items.
                    search(ui, "package-find", tip, "Find in the package", &mut cx.app.changes_page.find, size::SHELF_SEARCH);
                });
            }
        });
    }

    fn status(&self, app: &App) -> Status {
        let Some(read) = &app.package_document.read else { return Status::default() };
        let place = if read["editable"] == true { name(read) } else { "Comes with the game" };
        let mut cells = vec![Cell { id: "place", words: place.to_owned(), does: "The package in this document", acts: false }];
        if app.changes_page.view != View::Sharing && let Some(goes) = self.check.as_ref().map(share::goes).filter(|words| !words.is_empty()) {
            cells.insert(0, Cell { id: "size", words: goes, does: "What goes when it is shared", acts: true });
        }
        // What the last thing done here did, or why it was refused.
        let refused = app.package_document.result.as_ref().and_then(|(_, r)| r.as_ref().err());
        let mut hint = refused.or(app.package_document.receipt.as_ref()).cloned();
        if read["checking"] == true {
            hint = hint.or_else(|| Some(WAITS.to_owned()));
        }
        if read["editable"] == true {
            let changes = self.changes.status(app);
            cells.splice(0..0, changes.cells);
            hint = hint.or(Some(changes.hint));
        }
        Status { hint: hint.unwrap_or_default(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "size" {
            cx.app.changes_page.view = View::Sharing;
        }
        self.changes.pressed(id, cx);
    }
}

#[cfg(test)]
mod tests;
