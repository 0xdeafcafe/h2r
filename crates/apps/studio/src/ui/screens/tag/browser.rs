//! What a tag's screen has in the browser where the native build reads the
//! disc's pictures and sounds, or a file: each part says that it is not
//! here, and why, in the place it would be.

use dear_imgui_rs::Ui;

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
use crate::ui::tags::{facts, keep, keys};

/// Over the fields of a tag whose kind has an editor of its own.
pub(super) fn no_editor(ui: &Ui, t: &TagEntry) {
    let Some(kind) = frame::kind_tab(t.group).filter(|_| !kind_here(t.group) && !matches!(&t.group.0, b"sky " | b"clds")) else { return };
    let words = format!("Not in the browser: the {} editor. These are the fields it changes", kind.label.to_lowercase());
    feedback::message(ui, Level::Info, &words, ui.content_region_avail()[0]);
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
    let files = Some(concat!("Use the ", crate::product!(), " desktop app to read or write a tag file"));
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

    pub(in crate::ui::screens) fn picture(_: &mut Cx<'_, '_>, _: [f32; 2], _: bool)
        -> Result<Option<(dear_imgui_rs::TextureId, [f32; 2])>, String> {
        Err("The browser cannot show the running game".to_owned())
    }

    pub(in crate::ui::screens) fn level_point(_: &mut Cx<'_, '_>, _: [f32; 2], _: bool)
        -> Result<Option<[[f32; 3]; 2]>, &'static str> {
        Err("The browser cannot show the running game")
    }

    pub(in crate::ui::screens) fn offer_play(cx: &mut Cx<'_, '_>) {
        let why = concat!("Open this level in the ", crate::product!(), " desktop app to build and reload it");
        Button::new("effect-reload", "Play level", "").off(Some(why)).show(cx.ui);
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
        let label = match kind {
            Kind::Drive => "Drive",
            Kind::Fire => "Fire",
            Kind::Damage => "Live damage",
        };
        use crate::ui::kit::{layout::{Area, Dock}, tokens::size};
        let ui = cx.ui;
        let mut page = Dock::new(ui, Area::here(ui, room));
        let why = format!("Use the {} desktop app to try {} in a running game.", crate::brand::PRODUCT, label.to_lowercase());
        page.top(size::row(), |line| feedback::message(ui, Level::Info, &why, line.width()));
        page.fill(|body| still(cx, body.size()));
    }
}
