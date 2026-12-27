//! The ways in: something new, something to open, something to read, and
//! at the foot what ick reads from.

use super::levels::Levels;
use super::page::every_level;
use super::parts::Pen;
use crate::app::commands::catalogue;
use crate::app::guide::START;
use crate::app::voices::ANNOUNCER;
use crate::app::{Action, App, frame};
use crate::ui::file_dialog::FileDialog;
use crate::ui::games_page;
use crate::ui::guide;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::start::{self, INSET, Link};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, tight};
use crate::ui::native_menu::bound;
use crate::ui::screens::game_type::New;
use crate::ui::shell::Cx;

/// What a file dialog offers to bring in.
const FILES: [&str; 7] = ["glb", "gltf", "obj", "yaml", "yml", "png", "wav"];
const NO_DISC: &str = "Add your Halo 2 disc first";
/// Round the foot, and between its two lines.
const FOOT: f32 = 12.0;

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
    way("home-anything", Icon::Search, "Anything, by name", Goes::Run("command-bar"), ""),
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

/// `make` is the key of New: its list opens under its title. `no_disc` is
/// nothing to open at all.
pub(super) fn draw(cx: &mut Cx<'_, '_>, read: &Levels, new: &mut New, make: bool, no_disc: bool, tall: f32) {
    let ui = cx.ui;
    let [x, top] = ui.cursor_screen_pos();
    let mut pen = Pen::here(ui);
    let mut goes = None;
    pen.put(ui, |w| start::section_note(ui, "New", &Bound::Panel("Make something new").chord(), w));
    pen.put(ui, |_| button::fly_out(ui, "home-new", make, || cx.studio.new_rows(ui, cx.app, cx.actions)));
    goes = ways(cx, &mut pen, &MAKE, no_disc).or(goes);
    pen.put(ui, |w| start::section_note(ui, "Open", &Bound::Panel("Open a level").chord(), w));
    goes = ways(cx, &mut pen, &OPEN, no_disc).or(goes);
    pen.put(ui, |w| start::section_note(ui, "Read", "", w));
    goes = ways(cx, &mut pen, &READ, no_disc).or(goes);

    // At the foot, or under the rest where the column is too low.
    pen.y = (top + tall - 2.0 * FOOT - 2.0 * size::ROW - space::WORD).max(pen.y);
    pen.put(ui, |w| start::rule(ui, w));
    let mut foot = pen.inside(INSET);
    foot.gap(FOOT);
    let games = Button::new("home-games", "Games", "Every disc and folder ick reads from, and what can be brought in").tone(Tone::Link);
    let games_w = games.natural(ui);
    let y = foot.y;
    foot.put(ui, |w| start::fact(ui, Icon::Disc, &reads(cx.app, read), w - games_w - space::WORD));
    ui.set_cursor_screen_pos([foot.x + foot.w - games_w, mid(y, size::ROW, size::BUTTON)]);
    if tight(ui, || games.show(ui)) {
        cx.app.dispatch(Action::OpenPage("games".into()));
    }
    foot.gap(space::WORD);
    let mut shown = !cx.app.frame.start_hidden;
    let tip = Tip::new("Show Home when ick opens", "Off, ick opens on the last level with its tabs. After a run that did not end Home shows all the same");
    if foot.put(ui, |_| button::check(ui, "start-shown", &tip, &mut shown, false, None)) {
        cx.app.frame.start_hidden = !shown;
    }
    end_at(ui, [x, foot.y + FOOT]);
    if let Some(goes) = goes {
        go(cx, goes, new);
    }
}

/// The rows of one section. The one pressed.
fn ways(cx: &mut Cx<'_, '_>, pen: &mut Pen, all: &[Way], no_disc: bool) -> Option<Goes> {
    let ui = cx.ui;
    let mut list = pen.inside(INSET);
    list.gap(space::ICON);
    let mut hit = None;
    for way in all {
        let command = if let Goes::Run(id) = way.goes { Some(catalogue::get(id)) } else { None };
        let off = match way.goes {
            _ if way.disc && no_disc => Some(NO_DISC.to_owned()),
            Goes::File if !cx.studio.dialogs => Some(games_page::NO_WINDOW.to_owned()),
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
        if list.put(ui, |w| Link::new(way.id, way.icon, Tip::new(way.words, does).key(key)).off(off.as_deref()).show(ui, w)) {
            hit = Some(way.goes);
        }
    }
    pen.y = list.y + space::WORD;
    hit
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
        Goes::Device => cx.studio.workspace.device_builds(cx.app),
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
