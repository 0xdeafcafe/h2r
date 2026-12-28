//! Xbox Live's playlists (docs/apps/studio/design/playlists.md): the 16 of
//! a file at the left, what the one in front plays as pictures
//! ([`entries`]), and at the right its words and sizes ([`about`]) and how
//! it stands against what Live serves ([`live`]).
//!
//! Descriptions, weights and sizes are written as they are typed or dragged, a run
//! of them one undo step ([`Writing`]). Everything else is a
//! [`PlaylistEdit`], as the agent API's are.

mod about;
mod entries;
#[cfg(feature = "native")]
mod live;
mod pick;
/// What each build has of its own.
#[cfg_attr(feature = "native", path = "native.rs")]
#[cfg_attr(not(feature = "native"), path = "web.rs")]
mod own;

use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::{FocusedFlags, Key, PopupQueryFlags};
use hopper_edit::model::{self, EditHopper};
use hopper_edit::players;
use live_proto::hopper::{HOPPERS, HopperType, MAX_RECORDS};

use crate::app::patch_store::package_label;
use crate::app::playlist_edit::playlist_title;
use crate::app::shell::{Doc, Page};
use crate::app::{Action, App, PlaylistEdit, PlaylistPlace};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::{self, Card};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, group};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::field::search;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const OPEN: &str = "##playlist-open-list";
const ADD: &str = "##playlist-add-list";
const FULL: &str = "A playlist holds no more maps";
const LAST: &str = "A playlist keeps one map";

/// Whether the keyboard is the Playlists'.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Doc(Doc::Playlists) && app.hoppers.is_open()
}

#[cfg(feature = "native")]
pub(in crate::ui) use own::save_dialog;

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

/// Slot numbers belong to the file. Group only the displayed rows, using
/// the descriptor rather than guessing which slots the server fills with bots.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Ranked,
    Unranked,
    Other,
    Free,
}

impl Section {
    fn of(h: &EditHopper) -> Self {
        if model::is_unused(h) {
            return Self::Free;
        }
        match HopperType::from_raw(h.hopper_type) {
            Some(kind) if kind.ranked() => Self::Ranked,
            Some(_) => Self::Unranked,
            None => Self::Other,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Ranked => "Ranked",
            Self::Unranked => "Unranked",
            Self::Other => "Other",
            Self::Free => "Unused slots",
        }
    }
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
            Origin::Lineup => ("lineup", "Built-in playlists", "Default rotation", "Open the playlists Live uses before the first publication", Icon::Playlist),
            Origin::File => ("file", "A file\u{2026}", "multiplayer_hopper.dat", "Opens the file a console keeps or Live serves", Icon::FolderOpen),
            Origin::Blank => ("blank", "New playlists", "16 empty slots", "Start with a blank set of playlists", Icon::New),
        }
    }

    fn go(self, cx: &mut Cx<'_, '_>) {
        match self {
            Origin::Live => own::open_live(cx),
            Origin::Lineup => own::open_built_in(cx),
            Origin::Blank => own::open_blank(cx),
            Origin::File => own::open_file(cx),
        }
    }

    fn off(self, dialogs: bool) -> Option<&'static str> {
        match self {
            Origin::Live => own::LIVE_OFF,
            Origin::File if !dialogs => Some("File pickers open in the window only"),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct Playlists {
    entries: entries::Entries,
    about: about::About,
    writing: Writing,
    adding: String,
    find: String,
    rotation: String,
    slot: Option<usize>,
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
        if self.slot != Some(h.index) {
            self.rotation.clear();
            self.slot = Some(h.index);
        }
        self.entries.fit(h);
        let of = format!("{:?}|{:?}", cx.app.edit_target(), cx.app.hoppers.path());
        if self.place.as_ref().is_none_or(|(k, _)| *k != of) {
            self.place = Some((of, cx.app.playlist_save_place()));
        }
        self.differ = own::differ(cx.app);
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
        let Some(mut all) = cx.app.hoppers.hoppers().map(<[_]>::to_vec) else { return };
        let errors = cx.app.hoppers.errors();
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.gap(space::EDGE);
        dock.top(size::SEARCH, |bar| {
            search(ui, "playlist-find", Tip::new("Find a playlist", "Searches slot numbers and titles"), "Find a playlist", &mut self.find, bar.width());
        });
        let query = self.find.trim().to_lowercase();
        all.retain(|h| query.is_empty() || format!("{} {}", h.index + 1, name(h)).to_lowercase().contains(&query));
        if all.is_empty() {
            let reset = ("Show all playlists", "Clear the slot search");
            if dock.fill(|room| feedback::empty(ui, "playlist-find-reset", Icon::Search, "No matching playlists",
                "Try a title or slot number.", Some(reset), room.size())).unwrap_or(false)
            {
                self.find.clear();
            }
            return;
        }
        all.sort_by_key(Section::of);
        dock.rest().scroll(ui, "##playlist-list", |_| {
            group(ui, "Slot      Playlist");
            let mut last = None;
            for h in &all {
                let n = h.index;
                let section = Section::of(h);
                if last != Some(section) {
                    group(ui, section.title());
                    last = Some(section);
                }
                let unused = model::is_unused(h);
                let wrong = errors.iter().find(|e| e.starts_with(&format!("Playlist {}:", n + 1)));
                let does = match (wrong, h.clear, unused) {
                    (Some(why), ..) => why.clone(),
                    (_, true, _) => "It is taken off when the file is saved".to_owned(),
                    (_, _, true) => "Nothing is here. Pick it to make a playlist".to_owned(),
                    _ => format!("{}, {}", players::sort(h), players::of(h).map(|p| p.words()).unwrap_or_default()),
                };
                let id = format!("playlist-{n}");
                let name = format!("{:02}   {}", n + 1, name(h));
                let icon = if wrong.is_some() { Icon::Warning } else if unused { Icon::Add } else { Icon::Playlist };
                let does = if unused { does } else {
                    let entries = h.records.len();
                    let entry = if entries == 1 { "entry" } else { "entries" };
                    format!("{does}. {entries} {entry}")
                };
                let row = Row::new(&id, &name).list().pitch(size::PLAYLIST_SLOT).icon(icon)
                    .note(if h.clear { "Taken off" } else { "" }).does(&does);
                let hit = row.selected(at(cx.app) == n, cx.focused).show(ui);
                if hit.clicked || hit.opened {
                    self.rotation.clear();
                    cx.app.hopper_selected = n;
                }
                let mut rename = hit.rename && !h.clear && !unused;
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    if h.clear {
                        if MenuRow::new("playlist-back", "Bring it back").icon(Icon::Undo).does("The playlist as it was, its maps too").show(ui) {
                            edit(cx, PlaylistEdit::Restore { playlist: n });
                        }
                    } else {
                        let off = unused.then_some("There is no playlist here");
                        rename |= MenuRow::new("playlist-rename", "Rename").icon(Icon::Label).does("Changes its title in Properties").key(Bound::Own("F2")).off(off).show(ui);
                        let row = MenuRow::new("playlist-off", "Take it off").icon(Icon::Remove).does("Takes the playlist off when the file is saved");
                        if row.danger().off(off).show(ui) {
                            edit(cx, PlaylistEdit::Clear { playlist: n });
                        }
                    }
                }
                if rename {
                    cx.app.hopper_selected = n;
                    self.about.rename(h);
                    cx.show_pane("about");
                }
            }
        });
    }

    /// The page with nothing open: where playlists can come from.
    fn closed(&mut self, cx: &mut Cx<'_, '_>) {
        let labels = Origin::ALL.map(|from| format!("playlist-from-{}", from.says().0));
        let cards: Vec<_> = Origin::ALL.into_iter().zip(&labels).map(|(from, id)| {
            let (_, words, note, does, icon) = from.says();
            Card { id, tip: Tip::new(words, does), note, picture: None, icon, selected: false, off: from.off(cx.studio.dialogs) }
        }).collect();
        let head = ("playlist-closed", Icon::Playlist, "Choose a starting point", "Set which levels and game types appear in matchmaking.");
        let ui = cx.ui;
        if let Some(n) = super::setup::origin_cards(ui, Area::here(ui, cx.room), head, &cards) {
            Origin::ALL[n].go(cx);
        }
    }

    /// The levels to add, while their list is open. It stays open, so that
    /// several can be added one after another.
    fn add_list(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        let ui = cx.ui;
        let Some(_list) = menu::popup(ui, ADD) else { return };
        let has: Vec<u32> = h.records.iter().map(|r| r.id).collect();
        if h.records.len() >= MAX_RECORDS {
            feedback::empty(ui, "playlist-full", Icon::Playlist, FULL, "", None, [pick::LIST_W, card::SMALL[1]]);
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
        if !own::may(cx.app) {
            return own::refused(cx);
        }
        own::read(cx.app);
        let Some(h) = shown(cx.app) else {
            self.differ = None;
            return self.closed(cx);
        };
        self.turn(cx, &h);
        self.entries.filter(cx.app, &h, &self.rotation);
        self.keys(cx, &h);
        Area::here(ui, cx.room).scroll(ui, "##playlist-entries", |_| {
            self.entries.draw(cx, &h, &mut self.writing, &mut self.rotation, &mut self.add);
        });
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if !app.hoppers.is_open() || !own::may(app) {
            return Vec::new();
        }
        vec![
            Pane::new("list", "Playlists", Icon::Playlist, Place::Left),
            Pane::new("about", "Properties", Icon::Info, Place::Right),
            Pane::new("live", "Live", Icon::Upload, Place::Foot).size(size::SCREEN_STRIP[0] + size::FOOT_TAB),
        ]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("list"),
            Place::Right => Some("about"),
            Place::Foot => Some("live"),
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

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        (id == "live").then_some(())?;
        let playlist = app.hoppers.hoppers()?.get(at(app))?;
        Some(format!("Live comparison · {}", name(playlist)))
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let Some(h) = shown(cx.app) else { return };
        match id {
            "list" => self.list(cx),
            "about" => {
                let on = self.entries.on(&h);
                self.about.draw(cx, &h, on, &mut self.writing);
                if let Some((slot, key)) = self.about.jump.take() {
                    self.find.clear();
                    self.rotation.clear();
                    cx.app.hopper_selected = slot;
                    self.entries.jump(key);
                }
            }
            "live" => own::live(cx),
            _ => {}
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: app.hoppers.is_open() && own::may(app), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(h) = shown(cx.app) else { return };
        let ui = cx.ui;
        bar::tools(ui, "playlist-tools-more", cx.room[0], (cx.room[0] * 0.32).min(260.0), |end, w| match end {
            bar::End::Right => {
                let label = "Rotation";
                let label_width = ui.calc_text_size(label)[0].ceil() + 2.0 * space::icon();
                let w = if w >= label_width + size::FORM_INLINE_MIN {
                    bar::word(ui, label);
                    w - label_width
                } else {
                    w
                };
                search(ui, "playlist-filter", Tip::new("Find in rotation", "Filter by level or game type. Chances still use the full playlist"),
                    "Find a level or game type", &mut self.rotation, w);
            }
            bar::End::Left => self.actions(cx, &h),
        });
    }

    fn status(&self, app: &App) -> Status {
        self.footer(app)
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "live" {
            cx.show_pane("live");
        }
    }
}

impl Playlists {
    fn actions(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        let ui = cx.ui;
        let unused = model::is_unused(h).then_some("There is no playlist here yet");
        let full = (h.records.len() >= MAX_RECORDS).then_some(FULL);
        let add = Button::new("playlist-add", "Add level…", "Use the last entry's game type for a new level").item_label("##playlist-add")
            .key(Bound::Panel("Add a map")).off(unused.or(full));
        bar::centred(ui, size::button(), || {
            if add.show(ui) || (std::mem::take(&mut self.add) && unused.or(full).is_none()) {
                menu::open_below(ui, ADD, false);
            }
        });
        self.add_list(cx, h);
        let none = self.entries.on(h).is_none().then_some("Pick a map of the playlist first");
        bar::next(ui);
        let copy = Button::new("playlist-copy", "Duplicate", "The same again after it, to give another game type").item_label("##playlist-copy")
            .off(unused.or(none).or(full));
        if bar::centred(ui, size::button(), || copy.show(ui)) {
            self.entries.copy(cx, h);
        }
        bar::next(ui);
        let last = (h.records.len() <= 1).then_some(LAST);
        let out = Button::new("playlist-out", "Take out", "Takes the picked map out of the playlist").item_label("##playlist-out")
            .off(unused.or(none).or(last));
        if bar::centred(ui, size::button(), || out.show(ui)) {
            self.entries.take_out(cx, h);
        }
        bar::gap(ui);
        let no_dialogs = (!cx.studio.dialogs).then_some("File pickers open in the window only");
        let (export, does) = own::EXPORT;
        let export = Button::new("playlist-export", export, does).item_label("##playlist-export").off(no_dialogs);
        if bar::centred(ui, size::button(), || export.show(ui)) {
            own::export(cx);
        }
        bar::gap(ui);
        if Tool::new("playlist-open", Icon::Open, "Source", "Choose Live, the built-in playlists, a file or a blank set").more().show(ui) {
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
    }

    fn footer(&self, app: &App) -> Status {
        let Some(h) = shown(app).filter(|_| own::may(app)) else { return Status::default() };
        let mut cells = Vec::new();
        if !model::is_unused(&h) {
            let total: u64 = h.records.iter().map(|r| u64::from(r.weight())).sum();
            cells.push(Cell { id: "weight", words: format!("Total weight {total}"), does: "All entries count, including those hidden by search", acts: false });
        }
        match &self.differ {
            Some(0) => cells.push(Cell { id: "live", words: "Matches Live".into(), does: "Show the comparison with Live", acts: true }),
            Some(_) => cells.push(Cell { id: "live", words: "Compare with Live".into(), does: "Show the changes that would be published", acts: true }),
            None => {}
        }
        if let Some((_, place)) = &self.place {
            let words = match place {
                Ok(p) if p.own => format!("{} in {}", p.file, package_label(&p.package)),
                Ok(p) => format!("Saves to {} in {}", p.file, package_label(&p.package)),
                Err(_) => "Choose a package to save to".to_owned(),
            };
            cells.push(Cell { id: "place", words, does: "Where Save writes the playlists", acts: false });
        }
        let hint = match self.entries.on(&h) {
            Some(_) => "Drag a bar to change its weight. L changes the level and G changes the game type.",
            None if model::is_unused(&h) => "Pick what kind of playlist to make here",
            None => "Pick a map to change it, or press N to add one",
        };
        Status { hint: hint.to_owned(), cells }
    }

}

#[cfg(test)]
mod tests;
