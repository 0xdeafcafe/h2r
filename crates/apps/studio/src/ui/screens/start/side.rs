//! The left column: what ick reads from, the ways in, and what was open
//! last.

use super::{EDGE, Pen, every_level, levels::Levels};
use crate::app::App;
use crate::app::commands::catalogue;
use crate::app::graph::Address;
use crate::app::shell::LinkPage;
use crate::app::{frame, kinds};
use crate::brand;
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::start::Link;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::words::Words;
use crate::ui::native_menu::bound;
use crate::ui::shell::Cx;
use crate::ui::shell::doc_tabs::link_icon;
use crate::ui::tags::class;
use crate::ui::games_page;

/// How many of the last documents are listed.
const LAST: usize = 6;
/// What a file dialog offers to bring in.
const FILES: [&str; 7] = ["glb", "gltf", "obj", "yaml", "yml", "png", "wav"];

pub(super) fn draw(cx: &mut Cx<'_, '_>, read: &Levels, refused: &mut Option<String>, tall: f32) {
    let ui = cx.ui;
    let fonts = cx.studio.fonts;
    let [x, top] = ui.cursor_screen_pos();
    let mut pen = Pen { x: x + EDGE, y: top + EDGE, w: (ui.content_region_avail()[0] - 2.0 * EDGE).max(1.0) };
    pen.say(ui, &fonts, Words::Hero, brand::PRODUCT);
    pen.tell(ui, Words::Dim, &reads(cx.app, read));
    pen.gap(EDGE);
    pen.say(ui, &fonts, Words::Strong, "Start");
    pen.gap(space::ICON);
    ways_in(cx, &mut pen);
    let last = last_open(cx.app);
    if !last.is_empty() {
        pen.gap(EDGE);
        pen.say(ui, &fonts, Words::Strong, "Last open");
        pen.gap(space::ICON);
        let mut open = None;
        for (n, doc) in last.iter().enumerate() {
            let id = format!("start-last-{n}");
            let tip = Tip::new(&doc.words, "Opens it, with the level it was in").note(&doc.whole);
            if pen.put(ui, |w| Link::new(&id, doc.icon, tip).off(doc.off).show(ui, w)) {
                open = Some(doc);
            }
        }
        if let Some(doc) = open {
            go(cx.app, doc, refused);
        }
    }
    // At the foot, or under the rest where the column is too low.
    pen.y = (top + tall - EDGE - size::ROW).max(pen.y + EDGE);
    let mut shown = !cx.app.frame.start_hidden;
    let tip = Tip::new("Show this page when ick opens", "Off, ick opens on the last level with its tabs. After a run that did not end this page shows all the same");
    if pen.put(ui, |_| button::check(ui, "start-shown", &tip, &mut shown, false, None)) {
        cx.app.frame.start_hidden = !shown;
    }
    end_at(ui, [x, pen.y + space::WORD]);
}

/// What ick reads the levels from.
fn reads(app: &App, read: &Levels) -> String {
    let file = app.source().and_then(|s| s.path().file_name()).map(|n| n.to_string_lossy().into_owned());
    match (read.halo2, file) {
        (0, None) => "No disc yet".to_owned(),
        (0, Some(file)) => file,
        (n, file) => {
            let levels = format!("Halo 2, {}", frame::plural(n, "level", "levels"));
            file.map_or(levels.clone(), |file| format!("{levels} on {file}"))
        }
    }
}

fn ways_in(cx: &mut Cx<'_, '_>, pen: &mut Pen) {
    let ui = cx.ui;
    let window = (!cx.studio.dialogs).then_some(games_page::NO_WINDOW);
    let tip = Tip::new("New level, tag or game type", "Lists what can be made");
    pen.put(ui, |w| {
        let open = Link::new("get-started-new", Icon::New, tip).show(ui, w);
        button::fly_out(ui, "start-new", open, || cx.studio.new_rows(ui, cx.app, cx.actions));
    });
    let tip = Tip::new("Open a level or a package", "Every level of your discs and folders, and your packages").key(bound(catalogue::get("maps")));
    if pen.put(ui, |w| Link::new("get-started-open", Icon::Open, tip).show(ui, w)) {
        every_level(cx.app);
    }
    let tip = Tip::new("Bring in a model, picture or sound", "Picks a file for the package edits are saved to. Dropping a file on the window does the same");
    if pen.put(ui, |w| Link::new("start-bring-in", Icon::Download, tip).off(window).show(ui, w))
        && let Some(path) = FileDialog::new().set_title("Bring in a model, a picture or a sound").add_filter("Model, picture or sound", &FILES).pick_file()
    {
        cx.app.take_file(path);
    }
    let does = if cx.app.device_build.busy() { "A build is running. See how far it is, or stop it" } else { "Builds and starts the game on a phone, an Apple TV, a Quest or an Xbox" };
    if pen.put(ui, |w| Link::new("start-devices", Icon::Device, Tip::new("Connect a device", does)).show(ui, w)) {
        cx.studio.workspace.device_builds(cx.app);
    }
}

/// A document that was open.
struct Doc {
    words: String,
    whole: String,
    icon: Icon,
    kept: Kept,
    off: Option<&'static str>,
}

/// Where it is known from.
enum Kept {
    /// Its place in the held session.
    Held(usize),
    /// The chain of this run.
    Now(Address, String),
}

/// The documents open last, the newest first: this run's, and before
/// anything is open those of the session held.
fn last_open(app: &App) -> Vec<Doc> {
    let held = app.continue_check();
    let off = held.as_ref().filter(|plan| !plan.ok()).map(|_| "The last session cannot be opened. The page says why");
    let mut links: Vec<(Address, Kept, Option<&'static str>)> =
        app.frame.chain.links.iter().map(|l| (l.address.clone(), Kept::Now(l.address.clone(), l.lens.clone()), None)).collect();
    if held.is_some() {
        links.splice(0..0, app.held_links().into_iter().map(|(n, address, _)| (address, Kept::Held(n), off)));
    }
    let mut out: Vec<Doc> = Vec::new();
    for (address, kept, off) in links.into_iter().rev() {
        let whole = address.to_string();
        if LinkPage::of(&address) == Some(LinkPage::Home) || out.iter().any(|d| d.whole == whole) {
            continue;
        }
        let (words, icon) = named(&address);
        out.push(Doc { words, whole, icon, kept, off });
        if out.len() == LAST {
            break;
        }
    }
    out
}

/// A document's name and icon, as its tab has them.
fn named(address: &Address) -> (String, Icon) {
    let short = frame::short_name(address);
    match address {
        Address::Tag { key, .. } => (kinds::file_name(&short, key.group), class::icon(key.group)),
        Address::Map(_) => (short, Icon::Level),
        Address::Raw(_) => (short, Icon::Bytes),
        Address::Other { .. } => match LinkPage::of(address) {
            // A package is named, not its page.
            Some(LinkPage::Packages) => (short, Icon::Package),
            Some(page) => (page.title().to_owned(), link_icon(page)),
            None => (short, Icon::Label),
        },
    }
}

fn go(app: &mut App, doc: &Doc, refused: &mut Option<String>) {
    match &doc.kept {
        Kept::Held(n) => *refused = app.continue_at(*n).err(),
        Kept::Now(address, lens) => app.hop_to(address.clone(), lens),
    }
}
