//! The ways in: something new, something to open, something to read, and
//! at the foot what ick reads from.

use super::levels::Levels;
use super::page::every_level;
use super::parts::{BORDER, LINE, Pen};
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
use crate::ui::kit::start::{self, INSET, Link};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{disabled, end_at, fill, label, mid, text, tight, touch};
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

const MAKE: [Way; 9] = [
    way("home-new-level", Icon::Level, "Level", Goes::Run("new-map"), "").disc(),
    way("home-new-building", Icon::Building, "Building", Goes::Run("building-tool"), "").disc(),
    way("home-new-cinematic", Icon::Film, "Cinematic", Goes::Run("new-cinematic"), "").disc(),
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

/// `no_disc` means there is no source for a level yet.
pub(super) fn draw(cx: &mut Cx<'_, '_>, read: &Levels, new: &mut New, no_disc: bool, tall: f32) {
    let ui = cx.ui;
    let [x, top] = ui.cursor_screen_pos();
    let mut pen = Pen::here(ui);
    let mut goes = None;
    pen.put(ui, |w| start::section_note(ui, "New", &Bound::Panel("Make something new").chord(), w));
    goes = ways(cx, &mut pen, &MAKE, no_disc).or(goes);
    pen.put(ui, |w| start::section_note(ui, "Open", &Bound::Panel("Open a level").chord(), w));
    goes = ways(cx, &mut pen, &OPEN, no_disc).or(goes);
    pen.put(ui, |w| start::section_note(ui, "Read", "", w));
    goes = ways(cx, &mut pen, &READ, no_disc).or(goes);

    // At the foot, or under the rest where the column is too low.
    pen.y = (top + tall - FOOT).max(pen.y);
    let dl = theme::paint();
    fill(&dl, [x, pen.y], [x + pen.w, pen.y + BORDER], t::LINE);
    let mut foot = pen.inside(INSET);
    foot.gap(BORDER + INSET);
    let games = Button::new("home-games", "Games", "Every disc and folder ick reads from, and what can be brought in").tone(Tone::Link);
    let right = foot.x + foot.w - games.natural(ui);
    let left = foot.x + size::ICON + space::WORD;
    icon::draw(ui, Icon::Disc, [foot.x, foot.y]);
    text(ui, &dl, left, foot.y, LINE, right - space::WORD - left, t::TEXT, &reads(cx.app, read));
    ui.set_cursor_screen_pos([right, mid(foot.y, LINE, size::BUTTON)]);
    if tight(ui, || games.show(ui)) {
        cx.app.dispatch(Action::Go(crate::app::shell::Dest::Key("games".into())));
    }
    foot.y = mid(foot.y + LINE + space::WORD, LINE, size::BUTTON);
    let mut shown = !cx.app.frame.start_hidden;
    let tip = Tip::new("Show Home when ick opens", "Choose Home on an ordinary start. A restart returns to the workspace.");
    if foot.put(ui, |_| button::check(ui, "start-shown", &tip, &mut shown, false, None)) {
        cx.app.frame.start_hidden = !shown;
    }
    end_at(ui, [x, pen.y + FOOT]);
    if let Some(goes) = goes {
        go(cx, goes, new);
    }
}

/// The rows of one section. The one pressed.
fn ways(cx: &mut Cx<'_, '_>, pen: &mut Pen, all: &[Way], no_disc: bool) -> Option<Goes> {
    let ui = cx.ui;
    let mut list = *pen;
    list.gap(space::ICON);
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
        if list.put(ui, |w| way_link(ui, link, w)) {
            hit = Some(way.goes);
        }
    }
    pen.y = list.y + space::WORD;
    hit
}

/// Home uses a 24-point link with no tree indent. The icon shares the
/// section inset and the shortcut lines up with the end of the band.
fn way_link(ui: &dear_imgui_rs::Ui, link: Link<'_>, width: f32) -> bool {
    let _off = disabled::off(ui, link.off);
    let on = touch(ui, &label(link.tip.name, link.id), [width, size::MENU_ROW], &link.tip);
    let dl = theme::paint();
    let x = on.min[0] + INSET;
    let y = on.min[1];
    icon::draw_tool(ui, &dl, link.icon, [x, mid(y, size::MENU_ROW, size::ICON)], link.off.is_some());
    let chord = link.tip.key.chord();
    let keys = ui.calc_text_size(&chord)[0].ceil();
    let right = on.max[0] - INSET - keys;
    let left = x + size::ICON + space::WORD;
    let ink = if link.off.is_some() { t::DISABLED } else { on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS) };
    let room = right - left - if chord.is_empty() { 0.0 } else { space::WORD };
    let used = text(ui, &dl, left, y, size::MENU_ROW, room, ink, link.tip.name);
    if on.hovered && link.off.is_none() {
        let baseline = on.max[1] - space::ICON;
        fill(&dl, [left, baseline - BORDER], [left + used, baseline], ink);
    }
    text(ui, &dl, right, y, size::MENU_ROW, keys, t::DIM, &chord);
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
