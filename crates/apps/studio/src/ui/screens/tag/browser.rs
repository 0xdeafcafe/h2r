//! What a tag's screen has in the browser where the native build reads the
//! disc's pictures and sounds, the packages or a file: each part says that
//! it is not here, and why, in the place it would be.

use dear_imgui_rs::Ui;

use crate::app::frame::{self, Link};
use crate::app::graph::Address;
use crate::app::shell::kind_here;
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App};
use crate::ui::interact;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::shell::Cx;
use crate::ui::tags::{facts, keys};

/// Over the fields of a tag whose kind has an editor of its own.
pub(super) fn no_editor(ui: &Ui, t: &TagEntry) {
    let Some(kind) = frame::kind_tab(t.group).filter(|_| !kind_here(t.group)) else { return };
    let words = format!("Not in the browser: the {} editor. These are the fields it changes", kind.label.to_lowercase());
    feedback::message(ui, Level::Info, &words, ui.content_region_avail()[0]);
}

/// The rows of the whole tag's menu that the page can do, and the ones that
/// need a file or a package.
pub(super) fn whole(ui: &Ui, app: &App, l: &Link, t: Option<&TagEntry>, actions: &mut Vec<Action>) {
    let Address::Tag { key, .. } = &l.address else { return };
    let tag = key.to_string();
    let copy = |text: &str| interact::set_system_text(ui, text);
    menu::group(ui, "Open");
    if let Some(t) = t
        && MenuRow::new("tag-act-new-tab", "Open in a new tab").does("Keeps this one too").icon(Icon::New).key(keys::bound("open_new_tab")).show(ui)
    {
        actions.push(Action::OpenTagBeside(t.id));
    }
    menu::rule(ui);
    menu::group(ui, "Copy");
    if MenuRow::new("tag-act-copy-path", "Copy path").does("Copies its class and its path").icon(Icon::Copy).show(ui) {
        copy(&tag);
    }
    if let Some(t) = t
        && MenuRow::new("tag-act-copy-id", "Copy tag id").does("Copies the number the level knows it by").icon(Icon::Copy).show(ui)
    {
        copy(&format!("{:#010x}", t.id.0));
    }
    if MenuRow::new("tag-act-copy-ref", "Copy as reference").does("Copies it to paste into a field that takes a tag").icon(Icon::Reference).show(ui) {
        copy(&crate::app::interact::Clip::TagPath(format!("tag:{tag}")).to_text());
    }
    menu::rule(ui);
    menu::group(ui, "Files");
    let files = Some("Not in the browser: a tag's own file is read and written by h2studio");
    MenuRow::new("tag-export", "Take out as a file\u{2026}").does("Writes the tag to a file of its own").icon(Icon::Upload).off(files).show(ui);
    MenuRow::new("tag-import", "Read over this tag\u{2026}").does("Replaces the tag with one from a file").icon(Icon::Download).off(files).show(ui);
    let kept = Some("Not in the browser: kept points are files of h2studio's");
    MenuRow::new("tag-act-checkpoint", "Keep it as it is\u{2026}").does("Names the tag as it is now, to come back to").icon(Icon::Pin).off(kept).show(ui);
    let Some(t) = t else { return };
    menu::rule(ui);
    let (words, _) = facts(app, t);
    menu::group(ui, &format!("{words} \u{b7} {:#010x}", t.id.0));
}

/// The Preview pane.
pub(super) mod preview {
    use map::FourCC;

    use super::{Cx, Icon, TagEntry, feedback};
    use crate::ui::tags::preview::{PeekKind, peek_kind};

    #[derive(Default)]
    pub(in super::super) struct Preview;

    pub(in super::super) fn has(group: FourCC) -> bool {
        peek_kind(group) != PeekKind::Info
    }

    pub(in super::super) fn draw(cx: &mut Cx<'_, '_>, _st: &mut Preview, t: &TagEntry) {
        let why = match peek_kind(t.group) {
            PeekKind::Sound { .. } => "The page is sent a map's tags without its sounds",
            PeekKind::Stage => "An effect is drawn by the game's renderer, which the page has not got",
            PeekKind::Picture | PeekKind::Texture | PeekKind::Info => "The page is sent a map's tags without its models and pictures",
        };
        feedback::empty(cx.ui, "tag-preview-none", Icon::Show, "Not in the browser", why, None, cx.room);
    }
}

/// The dialog that says which levels a package's change is for.
pub(super) mod levels {
    use dear_imgui_rs::Ui;

    use crate::app::App;

    pub(in super::super) enum Levels {}

    impl Levels {
        pub(in super::super) fn of(_app: &App, _package: &str, _id: &str, _words: &str) -> Result<Self, String> {
            Err("Not in the browser: the page has no packages".to_owned())
        }
    }

    pub(in super::super) fn draw(_ui: &Ui, _app: &mut App, _ask: &mut Option<Levels>) {}
}

/// The History pane.
pub(super) mod history {
    use super::{Cx, Icon, TagEntry, feedback};

    #[derive(Default)]
    pub(in super::super) struct History;

    pub(in super::super) fn draw(cx: &mut Cx<'_, '_>, _st: &mut History, _t: &TagEntry) {
        let why = "It lists what packages saved, and the page has none. Undo takes back what you did here";
        feedback::empty(cx.ui, "tag-history-none", Icon::Clock, "Not in the browser", why, None, cx.room);
    }
}
