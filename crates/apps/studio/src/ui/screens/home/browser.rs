//! The page in the browser (docs/apps/studio-web/viewport-desk.md, "The
//! shell"): a disc image or a game folder to open, and the levels of the
//! one that is open, and the maps made here.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::made::{MadeHere, NO_DISC};
use super::parts::{self, LEFT, Pen};
use crate::app::App;
use crate::app::guide::START;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::ui::guide;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row;
use crate::ui::kit::layout::{Column, Pad, across, Len, column_wide};
use crate::ui::kit::start::{self, INSET, Link, STEP_WORDS, Stage};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{feedback, field, find};
use crate::ui::shell::{Cx, Screen, Status, level_drag};
use crate::web::shell::DiscMap;
use crate::web::start::Ask;

/// The search over the levels, and the least it is.
const FIND: [f32; 2] = [180.0, 80.0];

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
    ("Open a level", "Its tags open first, then the level itself."),
    ("Change something", "Pick a rock and drag it, or change a field of a tag."),
    ("Save it", "Cmd+S keeps your changes in a package in this browser. File, then Save patched copy, downloads the map with them in it."),
];

const FACTS: [&str; 3] =
    ["Your disc stays on this computer. Nothing is uploaded.", "Nothing you change goes into it.", "Your packages and the maps you make stay in this browser. Playing the game is in ick for the computer."];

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
        let ([x, y], [middle, h], right) = parts::frame(ui, cx.room);
        let beside = right > 0.0;
        scroll(ui, "##home-ways", [LEFT - parts::BORDER, h], || ways(ui, cx.app));
        ui.set_cursor_screen_pos([x + LEFT, y]);
        let focused = cx.focused;
        scroll(ui, "##home-page", [middle, h], || {
            let mut pen = Pen::here(ui);
            let left = pen.x;
            pen.put(ui, |w| column_wide(ui, w, |col| reading(ui, cx.app, col)));
            choose_disc(ui, cx.app, &mut pen, &mut self.change_place);
            disc_storage(ui, cx.app, &mut pen, &mut self.change_place);
            if cx.app.start.disc.is_some() {
                current_level(cx, &mut pen);
                let open = Button::new("home-steps-open", "Open", "Opens Getting started");
                let browse = Button::new("home-browse-levels", "Browse levels", "Goes to the levels on this disc").tone(Tone::Link);
                let open = open.tone(Tone::Link);
                let next = browse.natural(ui) + space::WORD;
                let (guide, browse) = pen.put(ui, |w| {
                    start::section(ui, "Getting started", w, [next + open.natural(ui), size::BUTTON], || {
                        let [x, y] = ui.cursor_screen_pos();
                        let browse = browse.show(ui);
                        ui.set_cursor_screen_pos([x + next, y]);
                        (open.show(ui), browse)
                    })
                });
                if guide {
                    guide::show(cx.app, START);
                }
                show_topics(cx, &mut pen);
                self.made.draw(ui, cx.app, &mut pen, focused);
                if browse {
                    ui.set_scroll_from_pos_y(pen.y - ui.window_pos()[1], 0.0);
                }
                pen.put(ui, |w| column_wide(ui, w, |col| self.maps.draw(ui, cx.app, col, focused)));
            } else {
                first(ui, cx, &mut pen);
                self.made.draw(ui, cx.app, &mut pen, focused);
            }
            if !beside {
                parts::good_to_know(ui, &mut pen, &FACTS);
            }
            end_at(ui, [left, pen.y]);
        });
        if beside {
            ui.set_cursor_screen_pos([x + LEFT + middle + parts::BORDER, y]);
            scroll(ui, "##home-side", [right - parts::BORDER, h], || {
                let mut pen = Pen::here(ui);
                let left = pen.x;
                parts::good_to_know(ui, &mut pen, &FACTS);
                end_at(ui, [left, pen.y]);
            });
        }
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

/// The ways in, at the left.
fn ways(ui: &Ui, app: &mut App) {
    let busy = busy(app);
    let mut pen = Pen::here(ui);
    let left = pen.x;
    let mut asked = None;
    pen.put(ui, |w| start::section_note(ui, "Open", "", w));
    let mut list = pen;
    list.gap(space::ICON);
    if let Some(name) = &app.start.remembered
        && app.start.disc_storage.isos.is_empty()
    {
        let load = &app.start.disc_storage.load;
        let words = if load.is_empty() { format!("Continue with {name}") } else { load.clone() };
        let tip = Tip::new(&words, "Opens the disc or folder this site remembers");
        if list.put(ui, |w| Link::new("start-last", Icon::Refresh, tip).off(busy).show(ui, w)) {
            asked = Some(Ask::Last);
        }
    }
    for (id, icon, words, does, ask) in WAYS {
        let key = if ask == Ask::Disc { Bound::Shell(Command::OpenSource) } else { Bound::None };
        if list.put(ui, |w| Link::new(id, icon, Tip::new(words, does).key(key)).off(busy).show(ui, w)) {
            asked = Some(ask);
        }
    }
    let games = Tip::new("Games", "The disc that is open, and what the browser does with it");
    if list.put(ui, |w| Link::new("home-games", Icon::Disc, games).show(ui, w)) {
        app.open_tool_page(LinkPage::Games);
    }
    pen.y = list.y + space::WORD;
    pen.put(ui, |w| start::section_note(ui, "Carry on", "", w));
    let mut list = pen;
    list.gap(space::ICON);
    let tip = Tip::new("New level\u{2026}", "Builds a map of your own out of the disc: ground to shape, a sky and its spawns");
    let off = app.start.disc.is_none().then_some(NO_DISC);
    if list.put(ui, |w| Link::new("home-new-map", Icon::Add, tip).off(off).show(ui, w)) {
        app.dialogs.new_map.get_or_insert_default();
    }
    let tip = Tip::new("Your packages", "What each one changes, and the order they load in");
    if list.put(ui, |w| Link::new("home-packages", Icon::Package, tip).show(ui, w)) {
        app.open_working_package();
    }
    pen.y = list.y + space::WORD;
    pen.put(ui, |w| start::section_note(ui, "Read", "", w));
    let mut list = pen;
    list.gap(space::ICON);
    if list.put(ui, |w| {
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
    if list.put(ui, |w| Link::new("start-keys", Icon::Key, tip).show(ui, w)) {
        app.open_tool_page(LinkPage::Shortcuts);
    }
    end_at(ui, [left, list.y + space::WORD]);
    if let Some(ask) = asked {
        app.start.ask(ask);
    }
}

fn choose_disc(ui: &Ui, app: &mut App, pen: &mut Pen, change: &mut bool) {
    let source = &app.start.disc_storage;
    if source.note.is_empty() {
        return;
    }
    let off = busy(app);
    let mut inner = pen.inside(INSET);
    inner.put(ui, |w| start::outcome(ui, Icon::Disc, &source.note, "", w));
    let mut ask = None;
    for (index, path) in source.isos.iter().enumerate() {
        let id = format!("disc-iso-{index}");
        if inner.put(ui, |w| Link::new(&id, Icon::Disc, Tip::new(path, "Loads this ISO on later visits")).off(off).show(ui, w)) {
            ask = Some(Ask::DiscIso(path.clone()));
        }
    }
    if source.load == "Try again"
        && inner.buttons(ui, &[Button::new("disc-choose-another", "Choose another place", "Opens the disc settings below")]).is_some()
    {
        *change = true;
    }
    if let Some(ask) = ask {
        app.start.ask(ask);
    }
    pen.y = inner.y + INSET;
}

fn disc_storage(ui: &Ui, app: &mut App, pen: &mut Pen, change: &mut bool) {
    let storage = &app.start.disc_storage;
    if !storage.handles && storage.keep.is_empty() && storage.remove.is_empty() && storage.progress.is_none() && storage.message.is_empty() {
        return;
    }
    let off = busy(app);
    pen.put(ui, |w| start::section_note(ui, "Disc settings", "", w));
    let mut inner = pen.inside(INSET);
    if !storage.message.is_empty() {
        inner.tell(ui, t::TEXT, &storage.message);
    }
    let mut ask = None;
    if storage.handles {
        if !storage.place.is_empty() {
            inner.put(ui, |w| start::outcome(ui, Icon::Disc, &storage.place, "", w));
            let buttons = [
                Button::new("disc-place-change", "Change", "Choose a file or directory").off(off),
                Button::new("disc-place-forget", "Forget", "Stop loading from this place").off(off),
            ];
            match inner.buttons(ui, &buttons) {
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
                if inner.put(ui, |w| Link::new(id, Icon::Disc, Tip::new(label, "Reads from disk on later visits")).off(off).show(ui, w)) {
                    *change = false;
                    ask = Some(request);
                }
            }
        }
    }
    if !storage.keep_note.is_empty() {
        inner.tell(ui, t::DIM, &storage.keep_note);
    }
    if let Some(percent) = storage.progress {
        let words = format!("Copying the disc ({percent}%)");
        inner.put(ui, |w| start::outcome(ui, Icon::Disc, &words, "", w));
        inner.put(ui, |w| feedback::progress(ui, w, Some(percent as f32 / 100.0)));
        if inner.buttons(ui, &[Button::new("disc-copy-cancel", "Cancel", "Stops writing the copy")]).is_some() {
            ask = Some("cancelDiscCopy");
        }
    }
    if !storage.keep.is_empty() && inner.buttons(ui, &[Button::new("disc-copy-keep", &storage.keep, "Saves the disc for either page").tone(if storage.handles { Tone::Plain } else { Tone::Primary })]).is_some() {
        ask = Some("keepDisc");
    }
    if !storage.copy_name.is_empty() {
        inner.put(ui, |w| start::outcome(ui, Icon::Disc, &storage.copy_name, "", w));
    }

    if !storage.remove.is_empty() && inner.buttons(ui, &[Button::new("disc-copy-remove", &storage.remove, "Deletes the copy in this browser")]).is_some() {
        ask = Some("removeDiscCopy");
    }
    pen.y = inner.y + INSET;
    if let Some(kind) = ask {
        app.start.ask(Ask::DiscStorage(kind));
    }
}

/// What is being read, over the rest of the page.
pub(in crate::ui::screens) fn reading(ui: &Ui, app: &mut App, column: &mut Column<'_>) {
    let Some(name) = &app.start.reading else { return };
    column.inset(Pad::all(INSET), |inner| {
    inner.put(|w| start::outcome(ui, Icon::Refresh, &format!("Reading {name}"), "", w));
    inner.space(space::WORD);
    inner.put(|w| feedback::progress(ui, w, None));
    if app.start.can_cancel_read {
        inner.space(space::WORD);
        if inner.put(|_| Button::new("web-read-cancel", "Cancel", "Stops reading the disc or level").show(ui)) {
            app.start.cancel_read();
        }
    }
    });
    column.put(|w| start::rule(ui, w));
}

/// Before there is a disc: what to do, the first step open, and what can
/// be made.
fn first(ui: &Ui, cx: &mut Cx<'_, '_>, pen: &mut Pen) {
    let app = &mut *cx.app;
    pen.put(ui, |w| start::section_note(ui, "Getting started", "", w));
    pen.put(ui, |w| start::step_open(ui, 0, Stage::Next, STEPS[0].0, STEPS[0].1, w));
    let mut inner = Pen { x: pen.x + STEP_WORDS, w: (pen.w - STEP_WORDS - INSET).max(1.0), ..*pen };
    let ids = WAYS.each_ref().map(|(id, ..)| format!("{id}-step"));
    let buttons: Vec<Button<'_>> = WAYS
        .iter()
        .zip(&ids)
        .enumerate()
        .map(|(n, ((_, _, words, does, _), id))| Button::new(id, words, does).tone(if n == 0 { Tone::Primary } else { Tone::Plain }).off(busy(app)))
        .collect();
    if let Some(n) = inner.buttons(ui, &buttons) {
        app.start.ask(WAYS[n].4.clone());
    }
    pen.y = inner.y + INSET;
    pen.put(ui, |w| start::rule(ui, w));
    for (n, (name, about)) in STEPS.iter().enumerate().skip(1) {
        pen.put(ui, |w| start::step(ui, n, Stage::Later, name, about, w));
    }
    pen.put(ui, |w| start::section_note(ui, "What can be made", "", w));
    show_topics(cx, pen);
}

fn show_topics(cx: &mut Cx<'_, '_>, pen: &mut Pen) {
    let ui = cx.ui;
    if let Some(topic) = parts::topics(ui, pen, |level| level_picture(cx, level)) {
        guide::show_topic(cx.app, topic);
    }
}

fn level_picture(cx: &mut Cx<'_, '_>, level: &str) -> Option<crate::ui::kit::card::Shown> {
    let picture = cx.app.campaign_level_picture("halo2", level).or_else(|| cx.app.test_level_picture(level))?;
    let texture = cx.studio.map_list.picture(cx.gpu, &format!("home-browser-{level}"), &picture)?;
    Some((texture, [picture.width, picture.height]))
}

/// The browser can return to the level it has open.
fn current_level(cx: &mut Cx<'_, '_>, pen: &mut Pen) {
    let Some(map) = cx.app.loaded_map().map(str::to_owned) else { return };
    let ui = cx.ui;
    let title = cx.app.name_of_map(&map);
    let picture = level_picture(cx, &map);
    let open = Button::new("home-resume-level", "Carry on", "Returns to the open level").tone(Tone::Primary);
    pen.put(ui, |w| start::section_note(ui, "Where you were", "", w));
    let shot = crate::ui::kit::card::Shot {
        id: "home-current-level",
        tip: Tip::new(&title, "Returns to the open level").key(Bound::Focused("Return")),
        picture, icon: Icon::Level, note: "", off: None,
    };
    let (on, mut words) = parts::lead(ui, pen, &shot, &title, "Open now, as you left it.");
    words.y = (words.y + space::WORD).max(on.max[1] - size::BUTTON);
    let carry = words.put(ui, |_| open.show(ui));
    parts::finish_lead(ui, pen, words.y);
    if (carry || on.clicked || on.key(ui, Key::Enter)) && let Err(why) = cx.app.open_page("world") {
        cx.app.error(why);
    }
}

impl Maps {
    pub(in crate::ui::screens) fn draw(&mut self, ui: &Ui, app: &mut App, column: &mut Column<'_>, focused: bool) {
        let Some(disc) = &app.start.disc else { return };
        let shown: Vec<&DiscMap> = disc.maps.iter().filter(|m| find::fits(&format!("{} {} {}", m.name, m.file(), m.kind), &self.find).is_some()).collect();
        let picked = shown.iter().find(|m| Some(&m.path) == self.picked.as_ref());
        let words = picked.map_or_else(|| "Open".to_owned(), |m| format!("Open {}", m.name));
        let why = busy(app).or(picked.is_none().then_some("Pick a level first"));
        let open = Button::new("start-open", &words, "Reads the level's tags, then the level").tone(Tone::Primary).off(why);
        let open_w = open.natural(ui);
        let title = format!("{}, {} levels", disc.name, disc.maps.len());
        let find_w = (column.width() - start::title_width(ui, &title) - open_w - 3.0 * INSET - space::WORD).clamp(FIND[1], FIND[0]);
        let mut ask = column.put(|w| {
            start::section(ui, &title, w, [find_w + space::WORD + open_w, size::SEARCH], || {
                let mut hit = false;
                across(ui, [find_w + space::WORD + open_w, size::SEARCH], &[Len::REST, Len::Is(open_w)], space::WORD, |n, cell| {
                    if n == 0 {
                        let tip = Tip::new("Find a level", "Lists only those with these words in their name or kind");
                        field::search(ui, "start-find", tip, "Find a level", &mut self.find, cell.width());
                    } else {
                        hit = open.beside_field().width(cell.width()).show(ui);
                    }
                });
                hit.then(|| picked.map(|m| m.path.clone())).flatten()
            })
        });
        if shown.is_empty() {
            column.band(size::ROW * 10.0, |a| feedback::empty(ui, "start-none", Icon::Search, "No level matches", "Try part of its name", None, a.size()));
            return;
        }
        let columns = [("Level", 0.0), ("File", 180.0), ("Kind", 110.0), ("Size", 72.0)].map(|(title, width)| row::Column { title, width, right: title == "Size" });
        let mut to = None;
        column.put(|_| {
            row::table_head(ui, "start-maps", &columns, None);
            for m in &shown {
                let here = app.start.file.as_deref() == Some(m.file());
                let icon = if here { Icon::Done } else { Icon::Level };
                let bytes = megabytes(m.bytes);
                let cells = [m.name.as_str(), m.file(), m.kind.as_str(), bytes.as_str()];
                let on = row::table_row_with(ui, &format!("start-map-{}", m.path), Some(icon), &columns, &cells, self.picked.as_ref() == Some(&m.path), focused, None);
                if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, Key::Enter) {
                    ask = Some(m.path.clone());
                }
                if on.clicked {
                    to = Some(m.path.clone());
                }
                level_drag::carry(ui, &on, &m.name, None, || busy(app).map_or_else(|| Ok(Ask::Map(m.path.clone())), |why| Err(why.to_owned())));
            }
        });
        self.picked = to.or(self.picked.take());
        if let Some(path) = ask.filter(|_| app.start.reading.is_none()) {
            app.start.ask(Ask::Map(path));
        }
    }
}
