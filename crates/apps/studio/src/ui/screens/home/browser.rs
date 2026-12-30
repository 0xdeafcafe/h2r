//! The page in the browser (docs/apps/studio-web/viewport-desk.md, "The
//! shell"): a disc image or a game folder to open, and the levels of the
//! one that is open, and the maps made here.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::made::{MadeHere, NO_DISC, section_actions};
use super::parts;
use crate::app::App;
use crate::app::frame::plural;
use crate::app::guide::START;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::ui::guide;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Column, Len, Pad, across, solve};
use crate::ui::kit::row;
use crate::ui::kit::start::{self, INSET, Link, STEP_WORDS, Stage};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{feedback, field, find, form::Property, words};
use crate::ui::screens::parts::buttons;
use crate::ui::shell::{Cx, Screen, Status, level_drag};
use crate::web::start::{Ask, Listed};

/// The search over the levels, and the least it is.
const FIND: [f32; 2] = [size::HOME_SEARCH, 4.0 * size::ROW];

/// The ways to give it a disc or a package: the id, the icon, the words, what it does
/// and what it asks the page for.
const WAYS: [(&str, Icon, &str, &str, Ask); 4] = [
    ("start-disc", Icon::Disc, "A disc image\u{2026}", "An .iso or .xiso of Halo 2", Ask::Disc),
    ("start-folder", Icon::FolderOpen, "A game folder\u{2026}", "A folder with the game's maps in it", Ask::Folder),
    ("start-files", Icon::Level, "Map files\u{2026}", "One or more .map files, with their shared maps beside them", Ask::Files),
    ("start-package", Icon::Package, "A package\u{2026}", "A .h2pkg file. What it holds is shown before anything is kept", Ask::Package),
];

/// What there is to do here, from the disc to what somebody takes away.
const STEPS: [(&str, &str); 4] = [
    ("Add your Halo 2 disc", "A disc image, or a folder with the game's maps in it. It is read where it is, a few kilobytes at a time, and never changed."),
    ("Open a level", "It comes to the front once it is read. You can look at other pages until then."),
    ("Change something", "Pick a rock and drag it, or change a field of a tag."),
    ("Save it", "Cmd+S keeps your changes in a package in this browser. File, then Save patched copy, downloads the map with them in it."),
];

const FACTS: [&str; 3] =
    ["Your disc stays on this computer. Nothing is uploaded.", "Nothing you change goes into it.", "Your packages and the maps you make stay in this browser. Play makes the game from your disc the first time, here too."];

#[derive(Default)]
pub(in crate::ui::screens) struct Home {
    maps: Maps,
    made: MadeHere,
    change_place: bool,
}

/// The levels of the disc that is open, to find one and open it. Games
/// has them too.
#[derive(Default)]
pub(in crate::ui::screens) struct Maps {
    find: String,
    /// The map picked, by its path.
    picked: Option<String>,
}

/// A map's size, in the units a disc is sold in.
fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

/// Why nothing can be opened now.
pub(in crate::ui::screens) fn busy(app: &App) -> Option<&'static str> {
    app.start.reading.is_some().then_some("Something is being read")
}

impl Screen for Home {
    fn id(&self) -> &'static str {
        "home"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Home)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [left, middle, right] = parts::frame(ui, cx.room);
        left.scroll(ui, "##home-ways", |col| ways(ui, cx.app, col));
        middle.scroll(ui, "##home-page", |col| {
            self.body(cx, col);
            if right.is_empty() {
                parts::good_to_know(ui, col, &FACTS);
            }
        });
        right.scroll(ui, "##home-side", |col| parts::good_to_know(ui, col, &FACTS));
    }

    fn status(&self, app: &App) -> Status {
        let hint = match (&app.start.disc, &app.start.file) {
            (None, _) => "Open your Halo 2 disc or its folder, or drop it on the window.",
            (Some(_), None) => "Pick a level, then press Return to open it.",
            (Some(_), Some(_)) => "The level that is open stays open while another is picked.",
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}

impl Home {
    fn body(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>) {
        let ui = cx.ui;
        let focused = cx.focused;
        reading(ui, cx.app, col);
        choose_disc(ui, cx.app, col, &mut self.change_place);
        disc_storage(ui, cx.app, col, &mut self.change_place);
        if cx.app.start.disc.is_none() {
            first(ui, cx, col);
            self.made.draw(ui, cx.app, col, focused);
            return;
        }

        current_level(cx, col);
        let actions = [
            Button::new("home-browse-levels", "Browse levels", "Goes to the levels on this disc").tone(Tone::Link),
            Button::new("home-steps-open", "Open", "Opens Getting started").tone(Tone::Link),
        ];
        let pressed = section_actions(ui, col, "Getting started", size::BUTTON, &actions);
        if pressed == Some(1) {
            guide::show(cx.app, START);
        }
        show_topics(cx, col);
        self.made.draw(ui, cx.app, col, focused);
        self.maps.draw_levels(ui, cx.app, col, focused, pressed == Some(0));
    }
}

/// The ways in, at the left.
fn ways(ui: &Ui, app: &mut App, col: &mut Column<'_>) {
    let busy = busy(app);
    let mut asked = None;
    col.put(|w| start::section_note(ui, "Open", "", w));
    col.space(space::ICON);
    if let Some(name) = &app.start.remembered
        && app.start.disc_storage.isos.is_empty()
    {
        let load = &app.start.disc_storage.load;
        let words = if load.is_empty() { format!("Continue with {name}") } else { load.clone() };
        let tip = Tip::new(&words, "Opens the disc or folder this site remembers");
        if col.put(|w| Link::new("start-last", Icon::Refresh, tip).off(busy).show(ui, w)) {
            asked = Some(Ask::Last);
        }
    }
    for (id, icon, words, does, ask) in WAYS {
        let key = if ask == Ask::Disc { Bound::Shell(Command::OpenSource) } else { Bound::None };
        if col.put(|w| Link::new(id, icon, Tip::new(words, does).key(key)).off(busy).show(ui, w)) {
            asked = Some(ask);
        }
    }
    let games = Tip::new("Games", "The disc that is open, and what the browser does with it");
    if col.put(|w| Link::new("home-games", Icon::Disc, games).show(ui, w)) {
        app.open_tool_page(LinkPage::Games);
    }
    col.space(space::WORD);
    col.put(|w| start::section_note(ui, "Carry on", "", w));
    col.space(space::ICON);
    let tip = Tip::new("New level\u{2026}", "Builds a map of your own out of the disc: ground to shape, a sky and its spawns");
    let off = app.start.disc.is_none().then_some(NO_DISC);
    if col.put(|w| Link::new("home-new-map", Icon::Add, tip).off(off).show(ui, w)) {
        app.dialogs.new_map.get_or_insert_default();
    }
    let tip = Tip::new("Your packages", "What each one changes, and the order they load in");
    if col.put(|w| Link::new("home-packages", Icon::Package, tip).show(ui, w)) {
        app.open_working_package();
    }
    col.space(space::WORD);
    col.put(|w| start::section_note(ui, "Read", "", w));
    col.space(space::ICON);
    if col.put(|w| {
        Link::new(
            "home-guide",
            Icon::Help,
            Tip::new("The guide", "The first steps, what can be made, and how each editor works").key(Bound::Shell(Command::Row("guide"))),
        )
        .show(ui, w)
    }) {
        guide::show(app, START);
    }
    let tip = Tip::new("Every key", "Every key, and where it works").key(Bound::Shell(Command::CheatSheet));
    if col.put(|w| Link::new("start-keys", Icon::Key, tip).show(ui, w)) {
        app.open_tool_page(LinkPage::Shortcuts);
    }
    col.space(space::WORD);
    if let Some(ask) = asked {
        app.start.ask(ask);
    }
}

fn choose_disc(ui: &Ui, app: &mut App, col: &mut Column<'_>, change: &mut bool) {
    let source = &app.start.disc_storage;
    if source.note.is_empty() {
        return;
    }
    let off = busy(app);
    let ask = col.inset(Pad { top: 0.0, ..Pad::all(INSET) }, |inner| {
        inner.put(|w| start::outcome(ui, Icon::Disc, &source.note, "", w));
        let mut ask = None;
        for (index, path) in source.isos.iter().enumerate() {
            let id = format!("disc-iso-{index}");
            if inner.put(|w| Link::new(&id, Icon::Disc, Tip::new(path, "Loads this ISO on later visits")).off(off).show(ui, w)) {
                ask = Some(Ask::DiscIso(path.clone()));
            }
        }
        if source.load == "Try again"
            && buttons(ui, inner, &[Button::new("disc-choose-another", "Choose another place", "Opens the disc settings below")]).is_some()
        {
            *change = true;
        }
        ask
    });
    if let Some(ask) = ask {
        app.start.ask(ask);
    }
}

fn disc_storage(ui: &Ui, app: &mut App, col: &mut Column<'_>, change: &mut bool) {
    let storage = &app.start.disc_storage;
    if !storage.handles && storage.keep.is_empty() && storage.remove.is_empty() && storage.progress.is_none() && storage.message.is_empty() {
        return;
    }
    let off = busy(app);
    col.put(|w| start::section_note(ui, "Disc settings", "", w));
    let location = |id, name, value: &str| {
        let tip = Tip::new(name, value);
        Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
            field::Shown::new(id, tip, value, width).show(ui);
        });
    };
    let ask = col.inset(Pad::all(INSET), |inner| {
        if !storage.message.is_empty() {
            inner.put(|w| words::paragraph(ui, &storage.message, t::TEXT, w));
            inner.space(space::WORD);
        }
        let mut ask = None;
        if storage.handles {
            if !storage.place.is_empty() {
                inner.put(|_| location("disc-remembered-location", "Location", &storage.place));
                let actions = [
                    Button::new("disc-place-change", "Change", "Choose a file or directory").off(off),
                    Button::new("disc-place-forget", "Forget", "Stop loading from this place").off(off),
                ];
                match buttons(ui, inner, &actions) {
                    Some(0) => *change = !*change,
                    Some(1) => {
                        *change = false;
                        ask = Some("forgetDiscPlace");
                    }
                    _ => {}
                }
            }
            if *change || storage.place.is_empty() {
                for (id, label, request) in [
                    ("disc-use-iso", "Always load the ISO from this file", "pickDisc"),
                    ("disc-use-iso-folder", "Always load the ISO from this directory", "pickIsoFolder"),
                    ("disc-use-folder", "Always load the files from this directory", "pickFolder"),
                ] {
                    if inner.put(|w| Link::new(id, Icon::Disc, Tip::new(label, "Reads from disk on later visits")).off(off).show(ui, w)) {
                        *change = false;
                        ask = Some(request);
                    }
                }
            }
        }
        if !storage.keep_note.is_empty() {
            inner.put(|w| words::paragraph(ui, &storage.keep_note, t::DIM, w));
            inner.space(space::WORD);
        }
        if let Some(percent) = storage.progress {
            let words = format!("Copying the disc ({percent}%)");
            inner.put(|w| start::outcome(ui, Icon::Disc, &words, "", w));
            inner.put(|w| feedback::progress(ui, w, Some(percent as f32 / 100.0)));
            if buttons(ui, inner, &[Button::new("disc-copy-cancel", "Cancel", "Stops writing the copy")]).is_some() {
                ask = Some("cancelDiscCopy");
            }
        }
        if !storage.keep.is_empty() {
            let keep = Button::new("disc-copy-keep", &storage.keep, "Saves the disc for either page")
                .tone(if storage.handles { Tone::Plain } else { Tone::Primary });
            if buttons(ui, inner, &[keep]).is_some() {
                ask = Some("keepDisc");
            }
        }
        if !storage.copy_name.is_empty() {
            inner.put(|_| location("disc-browser-copy", "Browser copy", &storage.copy_name));
        }
        if !storage.remove.is_empty() && buttons(ui, inner, &[Button::new("disc-copy-remove", &storage.remove, "Deletes the copy in this browser")]).is_some() {
            ask = Some("removeDiscCopy");
        }
        ask
    });
    if let Some(kind) = ask {
        app.start.ask(Ask::DiscStorage(kind));
    }
}

/// What is being read, over the rest of the page.
pub(in crate::ui::screens) fn reading(ui: &Ui, app: &mut App, col: &mut Column<'_>) {
    let Some(name) = &app.start.reading else { return };
    let title = format!("Reading {name}");
    col.inset(Pad::all(INSET), |inner| {
        inner.gap(space::WORD);
        inner.put(|w| start::outcome(ui, Icon::Refresh, &title, "", w));
        inner.put(|w| feedback::progress(ui, w, None));
        if app.start.can_cancel_read
            && inner.put(|_| Button::new("web-read-cancel", "Cancel", "Stops reading the disc or level").show(ui))
        {
            app.start.cancel_read();
        }
    });
    col.put(|w| start::rule(ui, w));
}

/// Before there is a disc: what to do, the first step open, and what can
/// be made.
fn first(ui: &Ui, cx: &mut Cx<'_, '_>, col: &mut Column<'_>) {
    let app = &mut *cx.app;
    col.put(|w| start::section_note(ui, "Getting started", "", w));
    col.put(|w| start::step_open(ui, 0, Stage::Next, STEPS[0].0, STEPS[0].1, w));
    let off = busy(app);
    let pad = Pad { left: STEP_WORDS, right: INSET, bottom: INSET, ..Pad::default() };
    let ask = col.inset(pad, |inner| inner.put(|_| {
        use crate::ui::kit::{button, menu::MenuRow};
        let open = Button::new("start-choose", "Choose…", "Choose a disc image, a game folder, map files or a package")
            .tone(Tone::Primary).off(off).show(ui);
        let mut picked = None;
        button::fly_out(ui, "start-choose-source", open, || {
            for (id, icon, name, does, ask) in WAYS {
                let label = format!("{name}###{id}-step");
                if MenuRow::from_label(&label).icon(icon).does(does).off(off).show(ui) {
                    picked = Some(ask);
                }
            }
        });
        picked
    }));
    if let Some(ask) = ask {
        app.start.ask(ask);
    }
    col.put(|w| start::rule(ui, w));
    for (n, (name, about)) in STEPS.iter().enumerate().skip(1) {
        col.put(|w| start::step(ui, n, Stage::Later, name, about, w));
    }
    col.put(|w| start::section_note(ui, "What can be made", "", w));
    show_topics(cx, col);
}

fn show_topics(cx: &mut Cx<'_, '_>, col: &mut Column<'_>) {
    let ui = cx.ui;
    if let Some(topic) = parts::topics(ui, col, |level| level_picture(cx, level)) {
        guide::show_topic(cx.app, topic);
    }
}

fn level_picture(cx: &mut Cx<'_, '_>, level: &str) -> Option<crate::ui::kit::card::Shown> {
    cx.studio.map_list.level_picture(cx.gpu, cx.app, level)
}

/// The browser can return to the level it has open.
fn current_level(cx: &mut Cx<'_, '_>, col: &mut Column<'_>) {
    let Some(map) = cx.app.loaded_map().map(str::to_owned) else { return };
    let ui = cx.ui;
    let title = cx.app.name_of_map(&map);
    let picture = level_picture(cx, &map);
    let open = Button::new("home-resume-level", "Carry on", "Returns to the open level").tone(Tone::Primary);
    col.put(|w| start::section_note(ui, "Where you were", "", w));
    let shot = crate::ui::kit::card::Shot {
        id: "home-current-level",
        tip: Tip::new(&title, "Returns to the open level").key(Bound::Focused("Return")),
        picture, icon: Icon::Level, note: "", off: None,
    };
    let (on, carry) = parts::lead(ui, col, &shot, &title, "Open now, as you left it.", |words: &mut Column<'_>| {
        words.put(|_| open.show(ui))
    });
    if (carry || on.clicked || on.key(ui, Key::Enter)) && let Err(why) = cx.app.open_page("world") {
        cx.app.error(why);
    }
}

impl Maps {
    pub(in crate::ui::screens) fn draw(&mut self, ui: &Ui, app: &mut App, col: &mut Column<'_>, focused: bool) {
        self.draw_levels(ui, app, col, focused, false);
    }

    fn draw_levels(&mut self, ui: &Ui, app: &mut App, col: &mut Column<'_>, focused: bool, reveal: bool) {
        let Some(disc) = &app.start.disc else { return };
        let levels = app.listed_levels();
        let fits = |l: &&Listed| find::fits(&format!("{} {} {}", l.title, l.map.file(), l.map.kind), &self.find).is_some();
        let shown: Vec<&Listed> = levels.iter().filter(fits).collect();
        let picked = shown.iter().find(|l| Some(&l.map.path) == self.picked.as_ref());
        let words = picked.map_or_else(|| "Open".to_owned(), |l| format!("Open {}", l.title));
        let why = busy(app).or(picked.is_none().then_some("Pick a level first"));
        let open = Button::new("start-open", &words, "Reads the level's tags, then the level").tone(Tone::Primary).off(why);
        let title = format!("{}, {}", disc.name, plural(levels.len(), "level", "levels"));
        let mut ask = if self.head(ui, col, &title, open, reveal) { picked.map(|l| l.map.path.clone()) } else { None };
        if shown.is_empty() {
            col.band(size::ROW * 10.0, |a| feedback::empty(ui, "start-none", Icon::Search, "No level matches", "Try part of its name", None, a.size()));
            return;
        }

        let (to, go) = self.list(ui, app, col, &shown, focused);
        ask = go.or(ask);
        self.picked = to.or(self.picked.take());
        if let Some(path) = ask.filter(|_| app.start.reading.is_none()) {
            app.start.ask(Ask::Map(path));
        }
    }

    fn head(&mut self, ui: &Ui, col: &mut Column<'_>, title: &str, open: Button<'_>, reveal: bool) -> bool {
        let open_w = open.natural(ui);
        let fixed = start::title_width(ui, title) + open_w + 3.0 * INSET + space::WORD;
        let find_w = solve(&[Len::Is(fixed), Len::REST], col.width(), 0.0)[1].1.min(FIND[0]);
        let mut search = |w| {
            let tip = Tip::new("Find a level", "Lists only those with these words in their name or kind");
            field::search(ui, "start-find", tip, "Find a level", &mut self.find, w);
            if reveal {
                ui.set_scroll_here_y(0.0);
            }
        };
        if find_w < FIND[1] {
            col.put(|w| start::section_note(ui, title, "", w));
            return col.inset(Pad::sides(INSET, space::ICON), |inner| {
                inner.put(&mut search);
                inner.space(space::WORD);
                buttons(ui, inner, &[open]).is_some()
            });
        }

        let controls = [find_w + space::WORD + open_w, size::SEARCH];
        col.put(|w| {
            start::section(ui, title, w, controls, || {
                let mut hit = false;
                across(ui, controls, &[Len::REST, Len::Is(open_w)], space::WORD, |n, cell| {
                    if n == 0 {
                        search(cell.width());
                    } else {
                        hit = open.beside_field().width(cell.width()).show(ui);
                    }
                });
                hit
            })
        })
    }

    fn list(&self, ui: &Ui, app: &App, col: &mut Column<'_>, shown: &[&Listed], focused: bool) -> (Option<String>, Option<String>) {
        let columns = [("Level", 0.0), ("File", 9.0 * size::ROW), ("Kind", 5.0 * size::PROPERTY), ("Size", size::VALUE_ROW_NUMBER)]
            .map(|(title, width)| row::Column { title, width, right: title == "Size" });
        col.put(|_| row::table_head(ui, "start-maps", &columns, None));
        let (mut to, mut go) = (None, None);
        for Listed { map: m, title } in shown {
            let here = app.start.file.as_deref() == Some(m.file());
            let icon = if here { Icon::Done } else { Icon::Level };
            let bytes = megabytes(m.bytes);
            let cells = [title.as_str(), m.file(), m.kind.as_str(), bytes.as_str()];
            col.put(|_| {
                let on = row::table_row_with(ui, &format!("start-map-{}", m.path), Some(icon), &columns, &cells, self.picked.as_ref() == Some(&m.path), focused, None);
                if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, Key::Enter) {
                    go = Some(m.path.clone());
                }
                if on.clicked {
                    to = Some(m.path.clone());
                }
                level_drag::carry(ui, &on, title, None, || busy(app).map_or_else(|| Ok(Ask::Map(m.path.clone())), |why| Err(why.to_owned())));
            });
        }
        (to, go)
    }
}
