//! Xbox Live's playlists (docs/apps/studio/design/playlists.md): the 16 of
//! a file at the left, what the one in front plays as pictures
//! ([`entries`]), and at the right its words and sizes ([`about`]) and how
//! it stands against what Live serves ([`live`]).
//!
//! Text, weights and sizes are written as they are typed or dragged, a run
//! of them one undo step ([`Writing`]). Everything else is a
//! [`PlaylistEdit`], as the agent API's are.

mod about;
mod entries;
mod live;
mod pick;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use dear_imgui_rs::{FocusedFlags, Key, PopupQueryFlags};
use hopper_edit::model::{self, EditHopper};
use hopper_edit::players;
use live_proto::hopper::{HOPPERS, MAX_RECORDS};

use crate::app::commands::playlist_title;
use crate::app::live_account::{LiveAction, PLAYLISTS_NOT_ADMIN};
use crate::app::patch_store::package_label;
use crate::app::playlist_live::PlaylistLiveAction;
use crate::app::shell::{Doc, Page};
use crate::app::{Action, App, PlaylistEdit, PlaylistPlace};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::{CARD, Card};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const OPEN: &str = "##playlist-open-list";
const ADD: &str = "##playlist-add-list";
const GAP: f32 = space::WORD;
const FULL: &str = "A playlist holds no more maps";
const LAST: &str = "A playlist keeps one map";

/// Whether the keyboard is the Playlists'.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Doc(Doc::Playlists) && app.hoppers.is_open()
}

/// Where a copy of the playlist file goes.
pub(in crate::ui) fn save_dialog(dialogs: bool, app: &App) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    let name = app.hoppers.path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    FileDialog::new()
        .set_title("Export the playlists")
        .add_filter("Playlists", &["dat"])
        .set_file_name(name.unwrap_or_else(|| "multiplayer_hopper.dat".into()))
        .save_file()
}

/// The playlist in front, by number.
fn at(app: &App) -> usize {
    app.hopper_selected.min(HOPPERS - 1)
}

fn shown(app: &App) -> Option<EditHopper> {
    app.hoppers.hoppers()?.get(at(app)).cloned()
}

fn edit(cx: &mut Cx<'_, '_>, edit: PlaylistEdit) {
    cx.actions.push(Action::EditPlaylist(edit));
}

/// A field that is being typed in or dragged: what it writes is one undo
/// step until nobody is in it.
#[derive(Default)]
struct Writing(bool);

impl Writing {
    /// Change the playlist in front. `field` names what is written.
    fn write(&mut self, app: &mut App, field: impl Hash, change: impl FnOnce(&mut EditHopper)) {
        let at = at(app);
        let mut run = DefaultHasher::new();
        ("playlists", at, field).hash(&mut run);
        app.hoppers.edit_with(|all, _| {
            change(&mut all[at]);
            ((), Some(run.finish()))
        });
        self.0 = true;
    }

    /// Once a frame.
    fn settle(&mut self, cx: &mut Cx<'_, '_>) {
        if self.0 && !cx.ui.is_any_item_active() {
            self.0 = false;
            cx.app.hoppers.seal();
        }
    }
}

/// A playlist's name in the list.
fn name(h: &EditHopper) -> String {
    if model::is_unused(h) && !h.clear { "Unused".to_owned() } else { playlist_title(h) }
}

/// Where the open playlists can come from.
#[derive(Clone, Copy)]
enum Origin {
    Live,
    Lineup,
    File,
    Blank,
}

impl Origin {
    const ALL: [Origin; 4] = [Origin::Live, Origin::Lineup, Origin::File, Origin::Blank];

    /// Its key, what it is, the words under it and what a press does.
    fn says(self) -> (&'static str, &'static str, &'static str, &'static str, Icon) {
        match self {
            Origin::Live => ("live", "On Live now", "What everyone plays", "Opens the playlists Live serves", Icon::Download),
            Origin::Lineup => ("lineup", "The built-in ones", "What Live starts with", "Opens the playlists Live serves until any are published", Icon::Playlist),
            Origin::File => ("file", "A file\u{2026}", "multiplayer_hopper.dat", "Opens the file a console keeps or Live serves", Icon::FolderOpen),
            Origin::Blank => ("blank", "Blank", "Sixteen unused", "Starts with every playlist unused", Icon::New),
        }
    }

    fn go(self, cx: &mut Cx<'_, '_>) {
        cx.actions.push(match self {
            Origin::Live => Action::PlaylistLive(PlaylistLiveAction::Open),
            Origin::Lineup => Action::NewDefaultHopper,
            Origin::Blank => Action::NewHopper,
            Origin::File => {
                let asked = FileDialog::new().set_title("Open playlists").add_filter("Playlists", &["dat"]);
                let Some(path) = asked.pick_file() else { return };
                Action::OpenHopper(path)
            }
        });
    }

    fn off(self, dialogs: bool) -> Option<&'static str> {
        (matches!(self, Origin::File) && !dialogs).then_some("File pickers open in the window only")
    }
}

#[derive(Default)]
pub(in crate::ui) struct Playlists {
    entries: entries::Entries,
    about: about::About,
    writing: Writing,
    adding: String,
    /// The list of levels to add was asked for by its key.
    add: bool,
    /// Where Save writes, by the package and the file it was read for.
    place: Option<(String, Result<PlaylistPlace, String>)>,
    /// How many playlists are not as Live has them, once that was read.
    differ: Option<usize>,
}

impl Playlists {
    /// What the page keeps of the frame, read before it is drawn.
    fn turn(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        self.writing.settle(cx);
        self.entries.fit(h);
        let of = format!("{:?}|{:?}", cx.app.edit_target(), cx.app.hoppers.path());
        if self.place.as_ref().is_none_or(|(k, _)| *k != of) {
            self.place = Some((of, cx.app.playlist_save_place()));
        }
        self.differ = cx.app.playlist_live.read().then(|| cx.app.playlist_changes().len());
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        let ui = cx.ui;
        let io = ui.io();
        let ours = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        if !ours || io.want_text_input() || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) || model::is_unused(h) {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        let (command, shift) = (io.key_super() || io.key_ctrl(), io.key_shift());
        if io.key_alt() && !command {
            for (key, by) in [(Key::UpArrow, -1), (Key::DownArrow, 1)] {
                if ui.is_key_pressed(key) {
                    self.entries.shift(cx, h, by);
                }
            }
        } else if command && !shift && pressed(Key::D) {
            self.entries.copy(cx, h);
        } else if !command && !shift && !io.key_alt() {
            if pressed(Key::Delete) || pressed(Key::Backspace) {
                self.entries.take_out(cx, h);
            } else if pressed(Key::N) {
                self.add = true;
            } else if let Some(ask) = [(Key::L, about::Ask::Level), (Key::G, about::Ask::Game)].into_iter().find(|(k, _)| pressed(*k))
                && self.entries.on(h).is_some()
            {
                self.about.ask = Some(ask.1);
                cx.show_pane("about");
            }
        }
    }

    /// The 16 of the file.
    fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(all) = cx.app.hoppers.hoppers().map(<[_]>::to_vec) else { return };
        let errors = cx.app.hoppers.errors();
        scroll(ui, "##playlist-list", cx.room, || {
            for h in &all {
                let n = h.index;
                let unused = model::is_unused(h);
                let wrong = errors.iter().find(|e| e.starts_with(&format!("Playlist {}:", n + 1)));
                let does = match (wrong, h.clear, unused) {
                    (Some(why), ..) => why.clone(),
                    (_, true, _) => "It is taken off when the file is saved".to_owned(),
                    (_, _, true) => "Nothing is here. Pick it to make a playlist".to_owned(),
                    _ => format!("{}, {}", players::sort(h), players::of(h).map(|p| p.words()).unwrap_or_default()),
                };
                let note = match (h.clear, unused) {
                    (true, _) => "taken off".to_owned(),
                    (_, true) => String::new(),
                    _ => h.records.len().to_string(),
                };
                let id = format!("playlist-{n}");
                let name = format!("{}  {}", n + 1, name(h));
                let icon = if wrong.is_some() { Icon::Warning } else { Icon::Playlist };
                let row = Row::new(&id, &name).list().icon(icon).dim(unused).note(&note).does(&does);
                let hit = row.selected(at(cx.app) == n, cx.focused).show(ui);
                if hit.clicked || hit.opened {
                    cx.app.hopper_selected = n;
                }
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    if h.clear {
                        if MenuRow::new("playlist-back", "Bring it back").icon(Icon::Undo).does("The playlist as it was, its maps too").show(ui) {
                            edit(cx, PlaylistEdit::Restore { playlist: n });
                        }
                    } else {
                        let off = unused.then_some("There is no playlist here");
                        let row = MenuRow::new("playlist-off", "Take it off").icon(Icon::Remove).does("Takes the playlist off when the file is saved");
                        if row.danger().off(off).show(ui) {
                            edit(cx, PlaylistEdit::Clear { playlist: n });
                        }
                    }
                }
            }
        });
    }

    /// The page with nothing open: where playlists can come from.
    fn closed(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let wide = Origin::ALL.len() as f32 * (CARD[0] + GAP) - GAP;
        let top = (cx.room[1] * 0.35).min(200.0);
        feedback::empty(ui, "playlist-closed", Icon::Playlist, "Open some playlists", "They say what Xbox Live finds matches for", None, [cx.room[0], top]);
        let across = if wide + 2.0 * GAP <= cx.room[0] { Origin::ALL.len() } else { 2 };
        let left = x + ((cx.room[0] - across as f32 * (CARD[0] + GAP) + GAP) * 0.5).max(GAP);
        for (n, from) in Origin::ALL.into_iter().enumerate() {
            let (id, words, note, does, icon) = from.says();
            let cell = [(n % across) as f32, (n / across) as f32];
            ui.set_cursor_screen_pos([left + cell[0] * (CARD[0] + GAP), y + top + cell[1] * (CARD[1] + GAP)]);
            let id = format!("playlist-from-{id}");
            let card = Card { id: &id, tip: Tip::new(words, does), note, picture: None, icon, selected: false, off: from.off(cx.studio.dialogs) };
            if card.show(ui).clicked {
                from.go(cx);
            }
        }
        end_at(ui, [x, y + cx.room[1]]);
    }

    /// The levels to add, while their list is open. It stays open, so that
    /// several can be added one after another.
    fn add_list(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        let ui = cx.ui;
        let Some(_list) = menu::popup(ui, ADD) else { return };
        let has: Vec<u32> = h.records.iter().map(|r| r.id).collect();
        if h.records.len() >= MAX_RECORDS {
            feedback::empty(ui, "playlist-full", Icon::Playlist, FULL, "", None, [pick::LIST_W, 80.0]);
        } else if let Some(map) = pick::levels(cx, "playlist-add", &mut self.adding, &has) {
            edit(cx, PlaylistEdit::Add { playlist: h.index, map: Some(map) });
            self.entries.next(h, h.records.len());
        }
    }
}

impl Screen for Playlists {
    fn id(&self) -> &'static str {
        "playlists"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Playlists)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.app.live_account.is_admin() {
            let act = Some(("The Live menu", "Opens the Live menu, where you sign in"));
            let words = PLAYLISTS_NOT_ADMIN.split(':').next().unwrap_or(PLAYLISTS_NOT_ADMIN);
            if feedback::empty(ui, "playlist-not-admin", Icon::Lock, words, "Sign in to Live as an admin to change them", act, cx.room) {
                cx.actions.push(Action::Live(LiveAction::Menu));
            }
            return;
        }
        let Some(h) = shown(cx.app) else {
            self.differ = None;
            return self.closed(cx);
        };
        self.turn(cx, &h);
        self.keys(cx, &h);
        let room = cx.room;
        scroll(ui, "##playlist-entries", room, || self.entries.draw(cx, &h, &mut self.writing));
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if !app.hoppers.is_open() || !app.live_account.is_admin() {
            return Vec::new();
        }
        vec![
            Pane::new("list", "Playlists", Icon::Playlist, Place::Left),
            Pane::new("about", "Playlist", Icon::Info, Place::Right),
            Pane::new("live", "Live", Icon::Upload, Place::Right),
        ]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("list"),
            Place::Right => Some("about"),
            _ => None,
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        match self.differ.filter(|_| id == "live")? {
            0 => None,
            1 => Some("1 change".to_owned()),
            n => Some(format!("{n} changes")),
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let Some(h) = shown(cx.app) else { return };
        match id {
            "list" => self.list(cx),
            "about" => {
                let on = self.entries.on(&h);
                self.about.draw(cx, &h, on, &mut self.writing);
            }
            "live" => live::draw(cx),
            _ => {}
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: app.hoppers.is_open() && app.live_account.is_admin(), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(h) = shown(cx.app) else { return };
        let ui = cx.ui;
        let saved = (!cx.app.hoppers.is_dirty() && cx.app.hoppers.path().is_some()).then_some("Everything is saved");
        if Tool::new("playlist-save", Icon::Save, "Save", "Saves them into the package you are working on. Live is not changed").off(saved).show(ui) {
            cx.actions.push(Action::SaveHopper);
        }
        bar::next(ui);
        if Tool::new("playlist-open", Icon::Open, "Open", "Opens other playlists: Live's, the built-in ones or a file's").more().show(ui) {
            menu::open_below(ui, OPEN, false);
        }
        if let Some(_list) = menu::popup(ui, OPEN) {
            for from in Origin::ALL {
                let (id, words, _, does, icon) = from.says();
                if MenuRow::new(&format!("playlist-open-{id}"), words).icon(icon).does(does).off(from.off(cx.studio.dialogs)).show(ui) {
                    from.go(cx);
                }
            }
        }
        bar::next(ui);
        let no_dialogs = (!cx.studio.dialogs).then_some("File pickers open in the window only");
        if Tool::new("playlist-export", Icon::Download, "Export", "Writes them to a file of their own").off(no_dialogs).show(ui)
            && let Some(path) = save_dialog(cx.studio.dialogs, cx.app)
        {
            cx.actions.push(Action::ExportPlaylist(path));
        }
        bar::gap(ui);
        let unused = model::is_unused(&h).then_some("There is no playlist here yet");
        let full = (h.records.len() >= MAX_RECORDS).then_some(FULL);
        let add = Tool::new("playlist-add", Icon::Add, "Add a map", "Adds a map, played as the last one is").key(Bound::Panel("Add a map"));
        let clicked = add.more().off(unused.or(full)).show(ui);
        if clicked || (std::mem::take(&mut self.add) && unused.or(full).is_none()) {
            menu::open_below(ui, ADD, false);
        }
        self.add_list(cx, &h);
        let none = self.entries.on(&h).is_none().then_some("Pick a map of the playlist first");
        bar::next(ui);
        if Tool::new("playlist-copy", Icon::Duplicate, "Duplicate", "The same again after it, to give another game type").off(unused.or(none).or(full)).show(ui) {
            self.entries.copy(cx, &h);
        }
        bar::next(ui);
        let last = (h.records.len() <= 1).then_some(LAST);
        if Tool::new("playlist-out", Icon::Remove, "Take out", "Takes the picked map out of the playlist").off(unused.or(none).or(last)).show(ui) {
            self.entries.take_out(cx, &h);
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(h) = shown(app).filter(|_| app.live_account.is_admin()) else { return Status::default() };
        let mut cells = Vec::new();
        match &self.differ {
            Some(0) => cells.push(Cell { id: "live", words: "As Live has them".into(), does: "Live serves these playlists", acts: true }),
            Some(_) => cells.push(Cell { id: "live", words: "Not as Live has them".into(), does: "Shows what Live would change to", acts: true }),
            None => {}
        }
        if let Some((_, place)) = &self.place {
            let words = match place {
                Ok(p) if p.own => format!("{} in {}", p.file, package_label(&p.package)),
                Ok(p) => format!("Saves to {} in {}", p.file, package_label(&p.package)),
                Err(why) => why.clone(),
            };
            cells.push(Cell { id: "place", words, does: "Where Save writes the playlists", acts: false });
        }
        let hint = match self.entries.on(&h) {
            Some(_) => "L picks another level, G another game type, Delete takes it out",
            None if model::is_unused(&h) => "Pick what kind of playlist to make here",
            None => "Pick a map to change it, or press N to add one",
        };
        Status { hint: hint.to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "live" {
            cx.show_pane("live");
        }
    }
}

#[cfg(test)]
mod tests;
