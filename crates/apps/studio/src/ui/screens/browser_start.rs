//! Home in the browser (docs/apps/studio-web/viewport-desk.md, "The
//! shell"): a disc image or a game folder to open, and the maps of the one
//! that is open. The native Home lists levels from every source on the
//! computer and recent work, which a page has none of. The visitor's
//! packages are on the Changes page, which it opens.

use dear_imgui_rs::{Key, MouseButton, Ui};

use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::start::{self, Link};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{feedback, field, find};
use crate::ui::shell::{Cx, Screen, Status};
use crate::web::shell::DiscMap;
use crate::web::start::Ask;

/// Round the page, and between its two columns.
const MARGIN: f32 = 24.0;
/// How wide the commands are.
const SIDE: f32 = 280.0;
/// The least room the maps have beside the commands; under it they stand
/// below them.
const MAPS: f32 = 380.0;

#[derive(Default)]
pub(super) struct BrowserStart {
    find: String,
    /// The map picked, by its path.
    picked: Option<String>,
}

fn heading(ui: &Ui, words: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let _bold = theme::push_bold(ui);
    text(ui, &theme::paint(), x, y, size::FORM_ROW, width, t::TEXT, words);
    end_at(ui, [x, y + size::FORM_ROW]);
}

/// A map's size, in the units a disc is sold in.
fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

impl Screen for BrowserStart {
    fn id(&self) -> &'static str {
        "start"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Home)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = [cx.room[0] - 2.0 * MARGIN, cx.room[1] - 2.0 * MARGIN];
        let top = [x + MARGIN, y + MARGIN];
        ui.set_cursor_screen_pos(top);
        let beside = w >= SIDE + MARGIN + MAPS;
        commands(ui, cx.app, if beside { SIDE } else { w.max(1.0) });
        let (at, width) = if beside { ([top[0] + SIDE + MARGIN, top[1]], w - SIDE - MARGIN) } else { ([top[0], ui.cursor_screen_pos()[1] + MARGIN], w.max(1.0)) };
        ui.set_cursor_screen_pos(at);
        self.maps(ui, cx.app, [width, (top[1] + h - at[1]).max(size::ROW * 6.0)], cx.focused);
    }

    fn status(&self, app: &App) -> Status {
        let hint = match (&app.start.disc, &app.start.file) {
            (None, _) => "Open a disc image or a game folder, or drop one on the window",
            (_, None) => "Double click a map, or press Return on it, to open it",
            _ => "Double click a map to open it in place of this one",
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}

/// What there is to open, and what is said of it.
fn commands(ui: &Ui, app: &mut App, width: f32) {
    heading(ui, "Open", width);
    let mut asked = None;
    let busy = app.start.reading.is_some().then_some("Something is being read");
    if let Some(name) = &app.start.remembered {
        let words = format!("Continue with {name}");
        if Link::new("start-last", Icon::Refresh, Tip::new(&words, "Opens the disc or folder this site remembers")).off(busy).show(ui, width) {
            asked = Some(Ask::Last);
        }
    }
    for (id, icon, words, does, key, ask) in [
        ("start-disc", Icon::Disc, "Open a disc image\u{2026}", "An .iso or .xiso of Halo 2", Bound::Shell(Command::OpenSource), Ask::Disc),
        ("start-folder", Icon::FolderOpen, "Open a game folder\u{2026}", "A folder with the game's maps in it", Bound::None, Ask::Folder),
        ("start-files", Icon::Level, "Open map files\u{2026}", "One or more .map files, with their shared maps beside them", Bound::None, Ask::Files),
    ] {
        if Link::new(id, icon, Tip::new(words, does).key(key)).off(busy).show(ui, width) {
            asked = Some(ask);
        }
    }
    if let Some(ask) = asked {
        app.start.ask(ask);
    }
    if let Some(name) = &app.start.reading {
        ui.dummy([1.0, space::EDGE]);
        start::work(ui, "start-reading", &format!("Reading {name}"), "", None, None, width);
    }
    ui.dummy([1.0, space::EDGE]);
    let kept = "Your disc stays on this computer. It is read where it is, a few kilobytes at a time, and nothing is uploaded.";
    paragraph(ui, kept, t::DIM, width);
    ui.dummy([1.0, space::EDGE]);
    if Link::new("start-packages", Icon::Package, Tip::new("Your packages", "What each one changes, and the order they load in. They stay in this browser")).show(ui, width) {
        app.open_tool_page(LinkPage::Packages);
    }
    if Link::new("start-package", Icon::FolderOpen, Tip::new("Open a package\u{2026}", "A .h2pkg file: what it holds is shown before anything is kept")).show(ui, width) {
        app.start.ask(Ask::Package);
    }
    if Link::new("start-keys", Icon::Key, Tip::new("Keyboard shortcuts", "Every key, and where it works").key(Bound::Shell(Command::CheatSheet))).show(ui, width) {
        app.open_tool_page(LinkPage::Shortcuts);
    }
}

impl BrowserStart {
    /// The disc's maps, or what happens once there is one.
    fn maps(&mut self, ui: &Ui, app: &mut App, [w, h]: [f32; 2], focused: bool) {
        let Some(disc) = &app.start.disc else {
            heading(ui, "What happens next", w);
            let steps = [
                "Open your Halo 2 disc image or game folder, or drop it on the window",
                "Pick a map: its tags open first, then its level",
                "Change what you like, then File > Save patched copy downloads the map with your changes in it",
            ];
            start::steps(ui, &steps, w);
            return;
        };
        let [x, y] = ui.cursor_screen_pos();
        heading(ui, &format!("{}, {} maps", disc.name, disc.maps.len()), w);
        let shown: Vec<&DiscMap> = disc.maps.iter().filter(|m| find::fits(&format!("{} {} {}", m.name, m.file(), m.kind), &self.find).is_some()).collect();
        let picked = shown.iter().find(|m| Some(&m.path) == self.picked.as_ref());
        let words = picked.map_or_else(|| "Open".to_owned(), |m| format!("Open {}", m.name));
        let why = match (&app.start.reading, picked) {
            (Some(_), _) => Some("Something is being read"),
            (_, None) => Some("Pick a map first"),
            _ => None,
        };
        let open = Button::new("start-open", &words, "Reads the map's tags, then its level").tone(Tone::Primary).off(why);
        let open_w = open.natural(ui);
        let line = ui.cursor_screen_pos()[1];
        let tip = Tip::new("Find a map", "Lists only the maps with these words in their name or kind");
        field::search(ui, "start-find", tip, "Find a map", &mut self.find, (w - open_w - space::WORD).max(1.0));
        ui.set_cursor_screen_pos([x + w - open_w, line]);
        let mut ask = open.show(ui).then(|| picked.map(|m| m.path.clone())).flatten();
        end_at(ui, [x, line + size::SEARCH.max(size::BUTTON) + space::ICON]);
        if shown.is_empty() {
            feedback::empty(ui, "start-none", Icon::Search, "No map matches", "Try part of its name", None, [w, h * 0.5]);
            return;
        }
        let columns = [("Map", 0.0), ("File", 180.0), ("Kind", 110.0), ("Size", 72.0)].map(|(title, width)| Column { title, width, right: title == "Size" });
        let top = ui.cursor_screen_pos()[1];
        let mut to = None;
        scroll(ui, "##start-maps", [w, (y + h - top).max(size::ROW)], || {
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
            }
        });
        self.picked = to.or(self.picked.take());
        if let Some(path) = ask.filter(|_| app.start.reading.is_none()) {
            app.start.ask(Ask::Map(path));
        }
    }
}
