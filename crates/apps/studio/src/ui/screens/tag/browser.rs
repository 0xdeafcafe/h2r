//! What a tag's screen has in the browser where the native build reads the
//! disc's pictures and sounds, or a file: each part says that it is not
//! here, and why, in the place it would be.

use dear_imgui_rs::{ChildFlags, StyleVar, Ui, WindowFlags};

use crate::app::frame::{self, Link};
use crate::app::graph::Address;
use crate::app::shell::kind_here;
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::shell::Cx;
use crate::ui::tags::{facts, grid, keep, keys};

/// Over the fields of a tag whose kind has an editor of its own.
pub(super) fn no_editor(ui: &Ui, t: &TagEntry) {
    let Some(kind) = frame::kind_tab(t.group).filter(|_| !kind_here(t.group)) else { return };
    let words = format!("Not in the browser: the {} editor. These are the fields it changes", kind.label.to_lowercase());
    feedback::message(ui, Level::Info, &words, ui.content_region_avail()[0]);
}

/// A sound: its takes, how loud each is, and the one picked as a wave.
pub(super) fn wave(cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let (ui, room) = (cx.ui, cx.room);
    // Its keys are not the form's.
    cx.studio.tags.data_active = false;
    let _edge = ui.push_style_var(StyleVar::WindowPadding([grid::EDGE; 2]));
    let flags = ChildFlags::NAV_FLATTENED | ChildFlags::ALWAYS_USE_WINDOW_PADDING;
    crate::ui::kit::pane::window::scroll(ui, "##sound-wave-page", room, WindowFlags::empty(), flags, "the sound's page, which scrolls", || {
        crate::ui::sound::page(ui, cx.app, &mut cx.studio.sound, t.id);
    });
}

/// The rows of the whole tag's menu that the page can do, and the ones that
/// need a file. A tag that can be edited has `unsaved` changes.
pub(super) fn whole(ui: &Ui, app: &mut App, l: &Link, t: Option<&TagEntry>, unsaved: Option<usize>, actions: &mut Vec<Action>) {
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
    menu::group(ui, "Make");
    let away = t.is_none().then_some("Open a level that has it first");
    if MenuRow::new("bring-copy", "New from this\u{2026}").does("Copies the tag to a path of its own").icon(Icon::Duplicate).off(away).show(ui) {
        crate::ui::bring::open(app, &tag, true);
    }
    menu::rule(ui);
    menu::group(ui, "Files");
    let files = Some("Not in the browser: a tag's own file is read and written by h2studio");
    MenuRow::new("tag-export", "Take out as a file\u{2026}").does("Writes the tag to a file of its own").icon(Icon::Upload).off(files).show(ui);
    MenuRow::new("tag-import", "Read over this tag\u{2026}").does("Replaces the tag with one from a file").icon(Icon::Download).off(files).show(ui);
    let Some(t) = t else { return };
    if let Some(unsaved) = unsaved {
        menu::rule(ui);
        keep::rows(ui, app, t.id, unsaved);
    }
    menu::rule(ui);
    let (words, _) = facts(app, t);
    menu::group(ui, &format!("{words} \u{b7} {:#010x}", t.id.0));
}

/// The Preview pane's tabs that try the tag in the running game.
pub(in crate::ui::screens) mod try_it {
    pub(in crate::ui::screens) fn targets(_: &crate::app::App, _: Option<TagId>) -> Option<(u64, Vec<u32>)> { None }

    pub(in crate::ui::screens) fn level_point(_: &mut Cx<'_, '_>, _: [f32; 2], _: bool)
        -> Result<Option<[[f32; 3]; 2]>, &'static str> {
        Err("The browser cannot show the running game")
    }

    pub(in crate::ui::screens) fn offer_play(cx: &mut Cx<'_, '_>) {
        let why = "Open this level in desktop Studio to build and reload it";
        Button::new("effect-reload", "Play level", why).off(Some(why)).show(cx.ui);
    }

    use map::TagId;

    use super::{Cx, feedback, Level};
    use crate::ui::kit::button::Button;
    use crate::play::try_it::Kind;

    #[derive(Default)]
    pub(in super::super) struct TrialUi;

    impl TrialUi {
        pub(in super::super) fn switch(&mut self, _: &mut crate::app::App, _: TagId, _: Option<Kind>, _: Option<Kind>) {}
    }

    pub(in super::super) fn draw(
        cx: &mut Cx<'_, '_>, kind: Kind, _: TagId, room: [f32; 2],
        _: &mut TrialUi, still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
    ) {
        let why = "The browser cannot run the game. Open this tag in desktop Studio to try it.";
        let label = match kind {
            Kind::Drive => "Drive",
            Kind::Fire => "Fire",
            Kind::Damage => "Live damage",
        };
        let y = cx.ui.cursor_screen_pos()[1];
        Button::new("tag-try-launch", label, why).off(Some(why)).show(cx.ui);
        feedback::message(cx.ui, Level::Info, why, room[0]);
        let height = (room[1] - (cx.ui.cursor_screen_pos()[1] - y)).max(1.0);
        still(cx, [room[0], height]);
    }
}
