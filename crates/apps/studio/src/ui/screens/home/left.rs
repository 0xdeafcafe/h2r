//! The ways in: something new, something to open, something to read, and
//! at the foot what ick reads from.

use super::levels::Levels;
use super::page::every_level;
use super::parts::{BORDER, LINE};
use crate::app::commands::catalogue;
use crate::app::guide::START;
use crate::app::voices::ANNOUNCER;
use crate::app::{Action, App, frame};
use crate::theme;
use crate::ui::file_dialog::FileDialog;
use crate::ui::file_dialog::NO_WINDOW;
use crate::ui::guide;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Column, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::start::{self, INSET, Link};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{disabled, fill, label, text, touch};
use crate::ui::native_menu::bound;
use crate::ui::screens::game_type::New;
use crate::ui::shell::Cx;

/// What a file dialog offers to bring in.
const FILES: [&str; 7] = ["glb", "gltf", "obj", "yaml", "yml", "png", "wav"];
const NO_DISC: &str = "Add your Halo 2 disc first";
/// Round the foot, and between its two lines.
const FOOT: f32 = BORDER + 2.0 * INSET + 2.0 * LINE + space::WORD;

#[derive(Clone, Copy)]
enum Goes {
    /// A command of the menus.
    Run(&'static str),
    Voice,
    GameType,
    Package,
    Level,
    File,
    Device,
    Guide,
}

/// One way in. Its words are the page's own; a command says itself what it
/// does and why it is off.
struct Way {
    id: &'static str,
    icon: Icon,
    words: &'static str,
    does: &'static str,
    goes: Goes,
    /// There is nothing to do it with before there is a disc.
    disc: bool,
}

const fn way(id: &'static str, icon: Icon, words: &'static str, goes: Goes, does: &'static str) -> Way {
    Way { id, icon, words, does, goes, disc: false }
}

impl Way {
    const fn disc(mut self) -> Self {
        self.disc = true;
        self
    }
}

const MAKE: [Way; 10] = [
    way("home-new-level", Icon::Level, "Level", Goes::Run("new-map"), "").disc(),
    way("home-new-building", Icon::Building, "Building", Goes::Run("building-tool"), "").disc(),
    way("home-new-cinematic", Icon::Film, "Cinematic", Goes::Run("new-cinematic"), "").disc(),
    way("home-new-short-film", Icon::Film, "Short film", Goes::Run("new-short-film"), "").disc(),
    way("home-new-sound", Icon::Sound, "Sound", Goes::Run("new-sound"), ""),
    way("home-new-voice", Icon::Mic, "Voice line", Goes::Voice, "Opens the voice to type the line in"),
    way("home-new-picture", Icon::Picture, "Picture", Goes::Run("new-asset"), ""),
    way("home-new-hud", Icon::Headset, "HUD or menu", Goes::Run("engine-hud"), "").disc(),
    way("home-new-game-type", Icon::Rules, "Game type", Goes::GameType, "Starts from a blank script, or one of the game types there are"),
    way("home-new-package", Icon::Package, "Package", Goes::Package, "Makes a package, and saves what you change to it from now"),
];

const OPEN: [Way; 5] = [
    way("get-started-open", Icon::Level, "A level", Goes::Level, "Every level of your discs and folders, and your packages").disc(),
    way("home-anything", Icon::Search, "Anything, by name", Goes::Run("command-bar"), "").disc(),
    way("home-open-package", Icon::Package, "A package", Goes::Run("open-package"), ""),
    way(
        "start-bring-in",
        Icon::Download,
        "A file from this computer",
        Goes::File,
        "Brings a model, a picture or a sound into the package edits are saved to. Dropping it on the window does the same",
    ),
    way("start-devices", Icon::Device, "A console, phone or headset", Goes::Device, "Builds and starts the game on a phone, an Apple TV, a Quest or an Xbox"),
];

const READ: [Way; 2] = [
    way("home-guide", Icon::Help, "The guide", Goes::Guide, "The first steps, what can be made, and how each editor works"),
    way("home-keys", Icon::Key, "Every key", Goes::Run("cheat-sheet"), ""),
];

const SECTIONS: [(&str, Bound, &[Way]); 3] = [
    ("New", Bound::Panel("Make something new"), &MAKE),
    ("Open", Bound::Panel("Open a level"), &OPEN),
    ("Read", Bound::None, &READ),
];
const WAYS: f32 = (MAKE.len() + OPEN.len() + READ.len()) as f32 * size::MENU_ROW
    + SECTIONS.len() as f32 * (start::SECTION + space::ICON + space::WORD);

/// `no_disc` means there is no source for a level yet.
pub(super) fn draw(cx: &mut Cx<'_, '_>, read: &Levels, new: &mut New, no_disc: bool, area: Area) {
    let ui = cx.ui;
    area.scroll(ui, "##home-ways", |column| {
        let goes = column.band(area.height().max(WAYS + FOOT), |content| {
            let mut dock = Dock::new(ui, content);
            let goes = dock.top(WAYS, |links| links_column(cx, no_disc, links)).flatten();
            dock.bottom(FOOT, |area| foot(cx, read, area));
            goes
        }).flatten();
        if let Some(goes) = goes {
            go(cx, goes, new);
        }
    });
}

fn links_column(cx: &Cx<'_, '_>, no_disc: bool, area: Area) -> Option<Goes> {
    let ui = cx.ui;
    layout::column_wide(ui, area.width(), |column| {
        let mut hit = None;
        for (title, key, all) in SECTIONS {
            column.put(|width| start::section_note(ui, title, &key.chord(), width));
            hit = ways(cx, column, all, no_disc).or(hit);
        }
        hit
    })
}

fn foot(cx: &mut Cx<'_, '_>, read: &Levels, area: Area) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, area);
    dock.cut(Edge::Top, Len::Is(BORDER)).paint(t::LINE);

    // Both controls are centred on the drawing's text lines.
    let inset = INSET - (size::BUTTON - LINE) / 2.0;
    let mut body = Dock::new(ui, dock.rest().pad(Pad::sides(INSET, inset)));
    body.top(size::BUTTON, |area| {
        let games = Button::new("home-games", "Games", "Every disc and folder ick reads from, and what can be brought in").tone(Tone::Link);
        let mut row = Dock::new(ui, area);
        row.gap(space::WORD);
        let icon = row.cut(Edge::Left, Len::Is(size::ICON)).stick(Stick::Centre, [size::ICON, size::ICON]);
        let link = row.cut(Edge::Right, Len::Is(games.natural(ui)));
        let words = row.rest();
        let ([x, y], _) = words.stick(Stick::Left, [words.width(), LINE]).corners();
        icon::draw(ui, Icon::Disc, icon.corners().0);
        text(ui, &theme::paint(), x, y, LINE, words.width(), t::TEXT, &reads(cx.app, read));

        if link.draw(ui, |_| games.show(ui)).unwrap_or(false) {
            cx.app.dispatch(Action::Go(crate::app::shell::Dest::Key("games".into())));
        }
    });
    body.bottom(size::BUTTON, |_| {
        let mut shown = !cx.app.frame.start_hidden;
        let tip = Tip::new("Show Home when ick opens", "Choose Home on an ordinary start. A restart returns to the workspace.");
        if button::check(ui, "start-shown", &tip, &mut shown, false, None) {
            cx.app.frame.start_hidden = !shown;
        }
    });
}

/// The rows of one section. The one pressed.
fn ways(cx: &Cx<'_, '_>, column: &mut Column<'_>, all: &[Way], no_disc: bool) -> Option<Goes> {
    let ui = cx.ui;
    column.space(space::ICON);
    let mut hit = None;
    for way in all {
        let command = if let Goes::Run(id) = way.goes { Some(catalogue::get(id)) } else { None };
        let off = match way.goes {
            _ if way.disc && no_disc => Some(NO_DISC.to_owned()),
            Goes::File if !cx.studio.dialogs => Some(NO_WINDOW.to_owned()),
            _ => command.and_then(|d| catalogue::off(cx.app, d)),
        };
        let does = match way.goes {
            Goes::Device if cx.app.device_build.busy() => "A build is running. Shows how far it is, or stops it",
            _ => command.map_or(way.does, |d| d.explain),
        };
        let key = match way.id {
            "home-guide" => bound(catalogue::get("guide")),
            "home-anything" | "home-keys" => command.map_or(Bound::None, bound),
            _ => Bound::None,
        };
        let link = Link::new(way.id, way.icon, Tip::new(way.words, does).key(key)).off(off.as_deref());
        if column.band(size::MENU_ROW, |row| way_link(ui, link, row)).unwrap_or(false) {
            hit = Some(way.goes);
        }
    }
    column.space(space::WORD);
    hit
}

/// Home uses a 24-point link with no tree indent. The icon shares the
/// section inset and the shortcut lines up with the end of the band.
fn way_link(ui: &dear_imgui_rs::Ui, link: Link<'_>, area: Area) -> bool {
    let _off = disabled::off(ui, link.off);
    let on = touch(ui, &label(link.tip.name, link.id), area.size(), &link.tip);
    let dl = theme::paint();
    let chord = link.tip.key.chord();
    let mut row = Dock::new(ui, area.pad(Pad::sides(INSET, 0.0)));
    row.gap(space::WORD);
    let mark = row.cut(Edge::Left, Len::Is(size::ICON)).stick(Stick::Left, [size::ICON, size::ICON]);
    row.gap(if chord.is_empty() { 0.0 } else { space::WORD });
    let keys = row.cut(Edge::Right, Len::Is(ui.calc_text_size(&chord)[0].ceil()));
    let words = row.rest();

    icon::draw_tool(ui, &dl, link.icon, mark.corners().0, link.off.is_some());
    let ([x, y], _) = words.corners();
    let ink = if link.off.is_some() { t::DISABLED } else { on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS) };
    let used = text(ui, &dl, x, y, words.height(), words.width(), ink, link.tip.name);
    if on.hovered && link.off.is_none() {
        let baseline = on.max[1] - space::ICON;
        fill(&dl, [x, baseline - BORDER], [x + used, baseline], ink);
    }
    let ([x, y], _) = keys.corners();
    text(ui, &dl, x, y, keys.height(), keys.width(), t::DIM, &chord);
    on.ring(ui, &dl, false);
    on.clicked
}

fn go(cx: &mut Cx<'_, '_>, goes: Goes, new: &mut New) {
    let ui = cx.ui;
    match goes {
        Goes::Run(id) => cx.studio.run_command(ui, cx.app, id, cx.actions),
        Goes::Voice => {
            let voice = cx.app.voices.doc.clone().unwrap_or_else(|| ANNOUNCER.to_owned());
            cx.app.open_voice(&voice);
        }
        Goes::GameType => new.open(),
        Goes::Package => cx.app.edits.open_picker(),
        Goes::Level => every_level(cx.app),
        Goes::File => {
            let dialog = FileDialog::new().set_title("Open a model, a picture or a sound").add_filter("Model, picture or sound", &FILES);
            if let Some(path) = dialog.pick_file() {
                cx.app.take_file(path);
            }
        }
        Goes::Device => super::super::devices::open(cx.app),
        Goes::Guide => guide::show(cx.app, START),
    }
}

/// What ick reads the levels from.
fn reads(app: &App, read: &Levels) -> String {
    let file = app.source().and_then(|s| s.path().file_name()).map(|n| n.to_string_lossy().into_owned());
    let levels = frame::plural(read.halo2(), "level", "levels");
    match (read.halo2(), file) {
        (0, None) => "No disc yet".to_owned(),
        (0, Some(file)) => file,
        (_, None) => levels,
        (_, Some(file)) => format!("{file}, {levels}"),
    }
}
