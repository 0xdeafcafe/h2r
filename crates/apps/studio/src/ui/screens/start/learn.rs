//! The guides, and what is new: short lists of pages to read. The guides
//! are the project's own, on the web.

use super::Pen;
use crate::app::commands::catalogue;
use crate::theme;
use crate::ui::kit::button::open_web;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::start::{GUIDE, Link};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::words::Words;
use crate::ui::native_menu::bound;
use crate::ui::shell::Cx;

/// How wide a guide is, and what is between two of them.
const WIDE: f32 = 340.0;
const APART: f32 = 24.0;

/// Where the guides are, and every change made.
macro_rules! repo {
    ($path:literal) => {
        concat!("https://github.com/0xdeafcafe/h2r/", $path)
    };
}

/// The guides: each its name, its line and its page.
const GUIDES: [(&str, Icon, &str, &str); 7] = [
    ("The window", Icon::Home, "Documents, panes and what they keep", repo!("blob/master/docs/apps/studio/guide/editor-guide.md#3-the-window")),
    ("Make a level", Icon::Level, "Place things, shape the ground, light it", repo!("blob/master/docs/apps/studio/guide/editor-guide-maps.md")),
    ("Make a weapon", Icon::Weapon, "From a copy to one you can play with", repo!("blob/master/docs/apps/studio/guide/editor-guide.md#a-new-weapon")),
    ("Make a game type", Icon::Rules, "Write the rules, test them, play them", repo!("blob/master/docs/apps/studio/guide/editor-guide-variants.md")),
    ("Tags, screens and the HUD", Icon::Label, "Every field of a tag, and the game's own menus", repo!("blob/master/docs/apps/studio/guide/editor-guide-content.md")),
    ("Where files go", Icon::Folder, "Packages, the tags read and your changes", repo!("blob/master/docs/apps/studio/guide/editor-guide.md#11-where-files-go")),
    ("When something is wrong", Icon::Help, "What to look at first", repo!("blob/master/docs/apps/studio/guide/editor-guide-troubleshooting.md")),
];

/// The pages of the window itself, by their commands.
const HERE: [(&str, Icon, &str); 2] = [
    ("cheat-sheet", Icon::Key, "Every key, and what has it"),
    ("command-bar", Icon::Search, "Goes to anything and runs anything by its name"),
];

/// What this version has that the last had not.
const NEW: [(&str, &str); 6] = [
    ("A Start Page", "The last level, the ones before it, and what needs you, in one place."),
    ("Panes that stay where they are put", "Each kind of document keeps its own panes, their places and their sizes."),
    ("One form for every tag", "Changed values are marked, and a tag of one level says so."),
    ("Sounds on tracks", "Cut, fade and mix sounds, and hear them where they are in the level."),
    ("Everything by the keyboard", "Every part can be reached and worked without the pointer."),
    ("Search or run anything", "One field finds levels, tags, settings and commands."),
];

pub(super) fn guides(cx: &mut Cx<'_, '_>, pen: &mut Pen) {
    let ui = cx.ui;
    let fonts = cx.studio.fonts;
    pen.say(ui, &fonts, Words::Title, "Learn");
    pen.gap(space::ICON);
    pen.tell(ui, Words::Dim, "Each guide opens in your browser.");
    pen.gap(16.0);
    let across = (((pen.w + APART) / (WIDE + APART)) as usize).clamp(1, 2);
    let top = pen.y;
    for (n, (name, icon, line, url)) in GUIDES.iter().enumerate() {
        let id = format!("start-guide-{n}");
        let mut at = Pen { x: pen.x + (n % across) as f32 * (WIDE + APART), y: top + (n / across) as f32 * (GUIDE + space::WORD), w: WIDE.min(pen.w) };
        if at.put(ui, |w| Link::new(&id, *icon, Tip::new(name, url)).line(line).show(ui, w)) {
            open_web(ui, url);
        }
    }
    pen.y = top + GUIDES.len().div_ceil(across) as f32 * (GUIDE + space::WORD) + 16.0;
    pen.say(ui, &fonts, Words::Strong, "In ick");
    pen.gap(space::WORD);
    for (id, icon, line) in HERE {
        let d = catalogue::get(id);
        let name = d.label.trim_end_matches("...");
        let tip = Tip::new(name, d.explain).key(bound(d));
        if pen.put(ui, |w| Link::new(&format!("start-{id}"), icon, tip).line(line).show(ui, w.min(WIDE))) {
            cx.studio.run_command(ui, cx.app, id, cx.actions);
        }
        pen.gap(space::WORD);
    }
}

pub(super) fn news(cx: &mut Cx<'_, '_>, pen: &mut Pen) {
    let ui = cx.ui;
    let fonts = cx.studio.fonts;
    pen.w = pen.w.min(2.0 * WIDE + APART);
    pen.say(ui, &fonts, Words::Title, &format!("{} {}", crate::brand::PRODUCT, env!("CARGO_PKG_VERSION")));
    pen.gap(space::ICON);
    let build = ::app::BuildInfo::baked();
    pen.tell(ui, Words::Dim, &format!("Built from {} of {}", build.sha, build.branch));
    pen.gap(16.0);
    for (name, line) in NEW {
        {
            let _bold = theme::push_bold(ui);
            pen.tell(ui, Words::Body, name);
        }
        pen.tell(ui, Words::Dim, line);
        pen.gap(12.0);
    }
    pen.gap(space::WORD);
    let url = repo!("commits/master");
    if pen.put(ui, |_| Link::new("start-changes", Icon::Clock, Tip::new("Every change", url)).show(ui, WIDE)) {
        open_web(ui, url);
    }
}
