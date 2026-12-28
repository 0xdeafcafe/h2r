//! The bar over a tag (docs/apps/studio/design/tags.md, "The bar"). At the
//! left the tag and the way down to the selected field ([`super::path`]). At
//! the right **Edits apply to** ([`super::reach`]), **Find a field**, what
//! the form shows, the switch between the form and the bytes, and what can
//! be done with the whole tag.

use dear_imgui_rs::Ui;
use map::TagId;

use super::{View, bytes::Bytes, path, reach};
use crate::app::frame::{self, Link};
use crate::app::graph::Address;
use crate::app::tag_doc::Access;
use crate::app::tag_view::FindMode;
use crate::app::App;
use crate::app::shell::LinkPage;
use crate::fields::form::Expand;
use crate::fields::Compare;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::tabs;
use crate::ui::shell::Cx;
use crate::ui::tags::{TagsUi, keys};
use crate::ui::interact;

const VIEW_LIST: &str = "##tag-view-list";
const MORE_LIST: &str = "##tag-head-more-list";

/// The views the switch offers, the one the tag opens on first: its words,
/// what it shows and the lens of the link that shows it. What the game
/// holds is one of them only while it is shown.
fn views(link: &Link) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut out = vec![
        ("Form", "Every field of the tag, by its name. \u{21e7}\u{2318}B", View::Form.id()),
        ("Bytes", "The same field in the bytes the game reads. \u{21e7}\u{2318}B", View::Bytes.id()),
    ];
    // The globals' form is every field there is, beside the ones in words.
    #[cfg(feature = "native")]
    if matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"matg") {
        out[0].0 = "All fields";
    }
    let kind = frame::kind_tab_of(&link.address);
    // Few of the kinds' editors are in the browser (`form` says so).
    #[cfg(not(feature = "native"))]
    let kind = kind.filter(|_| matches!(&link.address, Address::Tag { key, .. } if crate::app::shell::kind_here(key.group)));
    if let Some(k) = kind {
        let at = usize::from(k.lens != "primary");
        let label = if matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"sbsp") { "Structure" } else { k.label };
        out.insert(at, (label, "Shows the tag in the editor for its kind", k.lens));
        // No headset is beside the page.
        let sound = matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"snd!");
        let more = if cfg!(feature = "native") || sound { k.views } else { &[] };
        for (n, (lens, words)) in more.iter().skip(1).enumerate() {
            let does = match *lens {
                "mouth" => "Shows the words of a line, and the mouth that says them",
                // The browser reads no camera.
                "face" if cfg!(not(feature = "native")) => continue,
                "face" => "Puts your own lips on a line, from a camera or a video",
                _ => "Shows how it is held in a headset",
            };
            out.insert(at + 1 + n, (*words, does, *lens));
        }
    }
    if link.lens == View::Live.id() {
        out.push(("Game", "What the running game holds of the tag", View::Live.id()));
    }
    out
}

/// Object editors have their own screens. Keep the two views of the
/// fields together and offer the other screens in the document menu.
fn object_editor(link: &Link, lens: &str) -> bool {
    matches!(&link.address, Address::Tag { key, .. } if matches!(&key.group.0, b"vehi" | b"bipd" | b"weap"))
        && matches!(lens, "model" | "vr")
}

/// Draw the bar for tag `id` of `link`, at the cursor a tool sits at.
pub(super) fn draw(cx: &mut Cx<'_, '_>, link: &Link, id: Option<TagId>, view: View, bytes: &mut Bytes) {
    let ui = cx.ui;
    let bar = Area::here(ui, [cx.room[0], size::TOOL])
        .pad(Pad { right: space::icon() + space::icon(), ..Pad::default() });
    let views = views(link);
    let narrow = bar.width() < size::RIGHT.1[1];
    let order: Vec<_> = (0..views.len()).filter(|&n| narrow || !matches!(view, View::Form | View::Bytes) || !object_editor(link, views[n].2)).collect();
    let words: Vec<_> = order.iter().map(|&n| (views[n].0, views[n].1)).collect();
    let on = views.iter().position(|(.., lens)| *lens == link.lens)
        .or_else(|| views.iter().position(|(.., lens)| *lens == view.id())).unwrap_or(0);
    let mut dock = Dock::new(ui, bar);
    dock.gap(space::icon());
    let more = dock.cut(Edge::Right, Len::Is(size::TOOL));
    let switch = dock.cut(Edge::Right, Len::Is(if narrow { size::VALUE_ROW_NUMBER } else { tabs::switch_width(ui, &words) }));
    // The values have no choice of what a search looks in.
    let values = super::by_value(cx.app);
    let search = (id.is_some() && (values || matches!(view, View::Form | View::Bytes))).then(|| {
        let options = dock.cut(Edge::Right, Len::Is(if values { 0.0 } else { size::TOOL }));
        let width = if narrow { size::VALUE_ROW_INLINE } else { size::TAG_SEARCH };
        (dock.cut(Edge::Right, Len::Is(width)), options)
    });
    if let Some(id) = id {
        let width = if narrow {
            size::DIALOG_FOOT
        } else if view == View::Bytes || cx.app.tag_views.live.drawn.found.is_some() {
            size::TAG_SCOPE_SHORT
        } else {
            size::TAG_SCOPE
        };
        let choice = dock.cut(Edge::Right, Len::Is(width));
        let head = dock.rest();
        let label = ui.calc_text_size(reach::WORDS)[0].ceil() + 2.0 * space::icon();
        let mut path_bar = Dock::new(ui, head);
        let scope_label = (head.width() >= label + size::DIALOG_CAP).then(|| path_bar.cut(Edge::Right, Len::Is(label)));
        let trail = path_bar.rest();
        trail.stick(Stick::Left, [trail.width(), size::BUTTON]).draw(ui, |area| {
            #[cfg(feature = "native")]
            if view == View::Values {
                return super::values::crumbs(cx, area);
            }
            path::draw(ui, cx.app, &mut cx.studio.tags, id, area.width(), cx.actions);
        });
        let (app, st) = (&mut *cx.app, &mut cx.studio.tags);
        if let Some(label) = scope_label {
            label.draw(ui, |_| bar::word(ui, reach::WORDS));
        }
        choice.draw(ui, |area| reach::draw(ui, app, st, id, area.width(), keys::bound("scope"), cx.actions));
        if let Some((well, options)) = search {
            if view == View::Bytes {
                well.draw(ui, |area| bytes.find_box(ui, app.shown_tags(), id, area.width()));
                options.draw(ui, |_| bytes.find_menu(ui, app));
            } else if values {
                #[cfg(feature = "native")]
                well.draw(ui, |area| find_value(ui, &mut app.globals.find, area.width()));
            } else {
                well.draw(ui, |area| find(ui, st, area.width()));
                options.draw(ui, |_| view_menu(ui, app, st, id));
            }
        }
        app.tag_views.live.drawn.path_bar = Some(super::form::bounds(bar));
    }
    let switch = if narrow { switch } else { switch.stick(Stick::Centre, [switch.width(), size::field()]) };
    let picked = switch.draw(ui, |area| {
        if narrow {
            let names: Vec<_> = words.iter().map(|(w, _)| *w).collect();
            let tip = Tip::new("Shown as", "The tag's fields by name, or its bytes");
            Combo::new("tag-lens", tip, names[on], area.width()).bar().choose(ui, &names, on)
        } else {
            let keys: Vec<_> = order.iter().map(|i| format!("tag-lens-{i}")).collect();
            let ids: Vec<_> = keys.iter().map(String::as_str).collect();
            let active = order.iter().position(|&n| n == on).unwrap_or_default();
            tabs::named(ui, "tag-lens", &ids, &words, active).map(|i| order[i])
        }
    }).flatten();
    if let Some(n) = picked.filter(|n| *n != on) {
        super::show(cx.app, views[n].2);
    }
    more.draw(ui, |_| whole(cx, link, id));
}

/// The menu of what can be done with the tag as a whole.
pub(in crate::ui::screens) fn whole(cx: &mut Cx<'_, '_>, link: &Link, id: Option<TagId>) {
    let ui = cx.ui;
    if Tool::new("tag-head-more", Icon::More, "The whole tag", "Copy it, bring it in, take it out as a file, keep it as it is").show(ui) {
        menu::open_below(ui, MORE_LIST, false);
    }
    let entry = id.and_then(|id| cx.app.shown_tags().tag(id).cloned());
    #[cfg(not(feature = "native"))]
    if let Some(_list) = menu::popup(ui, MORE_LIST) {
        shown_as(ui, cx.app, link);
        let unsaved = match &entry {
            Some(t) if t.access == Access::Edit => Some(crate::ui::tags::changes::unsaved(cx.app, &mut cx.studio.tags.changes, t.id)),
            _ => None,
        };
        super::browser::whole(ui, cx.app, link, entry.as_ref(), unsaved, cx.actions);
    }
    #[cfg(feature = "native")]
    if let Some(_list) = menu::popup(ui, MORE_LIST) {
        shown_as(ui, cx.app, link);
        let maps = cx.app.index().ok().and_then(|ix| ix.reach(&link.address)).map(|m| m.len());
        let unsaved = match &entry {
            Some(t) if t.access == Access::Edit => crate::ui::tags::changes::unsaved(cx.app, &mut cx.studio.tags.changes, t.id),
            _ => 0,
        };
        cx.studio.tag_actions(ui, cx.app, link, entry.as_ref(), unsaved, maps, cx.actions);
    }
}

/// The views of the tag, on the page of its kind: that page has no switch
/// back to the form.
fn shown_as(ui: &Ui, app: &mut App, link: &Link) {
    if matches!(super::view_of(app), Some(View::Form | View::Bytes)) {
        for (n, (words, does, lens)) in views(link).into_iter().enumerate() {
            if object_editor(link, lens) && MenuRow::from_label(&format!("{words}###tag-lens-{n}")).does(does).show(ui) {
                super::show(app, lens);
            }
        }
        return;
    }
    if super::view_of(app).is_some() || matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"sbsp") {
        return;
    }
    menu::group(ui, "Shown as");
    for (words, does, lens) in views(link) {
        if MenuRow::new(&format!("tag-act-as-{lens}"), words).does(does).radio(lens == link.lens).show(ui) {
            super::show(app, lens);
        }
    }
    menu::rule(ui);
}

/// **Find a field**, focused when its key is pressed.
fn find(ui: &Ui, st: &mut TagsUi, width: f32) {
    let mut settings = st.panel.settings.clone();
    if interact::find_asked(interact::Panel::TagData) {
        ui.set_keyboard_focus_here();
    }
    let tip = Tip::new("Find a field", "Shows only the fields with these words, in every list of the tag").key(keys::bound("find"));
    if search(ui, "field-search", tip, "Find a field", &mut settings.search, width) {
        st.panel.set_settings(settings);
    }
    // Its text is the one box of the bar's window. Back in it, the list it
    // made is there again.
    let typing = ui.is_window_focused() && ui.io().want_text_input();
    if typing && !st.found.typing {
        st.found.shown_again = true;
    }
    st.found.typing = typing;
}

/// **Find a value** of the globals, focused when its key is pressed.
#[cfg(feature = "native")]
fn find_value(ui: &Ui, words: &mut String, width: f32) {
    if interact::find_asked(interact::Panel::TagData) {
        ui.set_keyboard_focus_here();
    }
    let tip = Tip::new("Find a value", "Shows the values with these words, whichever area they are in").key(keys::bound("find"));
    search(ui, "globals-find", tip, "Find a value", words, width);
}

/// What the form shows and what it is set beside, and the ways about it.
fn view_menu(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId) {
    let mut settings = st.panel.settings.clone();
    let on = settings.changed || settings.unnamed || settings.compare != Compare::Off || app.tag_views.live.find.mode != FindMode::Names;
    if Tool::new("tag-view", Icon::Filter, "What the form shows", "Changed fields only, fields with no name, what a search looks in").switch(on).more().show(ui) {
        menu::open_below(ui, VIEW_LIST, false);
    }
    let Some(_list) = menu::popup(ui, VIEW_LIST) else { return };
    if MenuRow::new("tag-view-changed", "Changed fields only").does("Only the fields that differ from the saved tag, those in lists too").check(settings.changed).show(ui) {
        settings.changed = !settings.changed;
    }
    if MenuRow::new("tag-view-unnamed", "Fields with no name").does("Shows the fields the definition does not name, and the padding").check(settings.unnamed).show(ui) {
        settings.unnamed = !settings.unnamed;
    }
    menu::rule(ui);
    menu::group(ui, "Find a field looks in");
    for (mode, row, words, does) in [
        (FindMode::Names, "tag-find-names", "Names and values", "The fields' names first, then what they hold"),
        (FindMode::Values, "tag-find-values", "Values", "What the fields hold, not their names"),
        (FindMode::Refs, "tag-find-refs", "References", "The tags the fields name"),
    ] {
        let find = &mut app.tag_views.live.find;
        if MenuRow::new(row, words).does(does).radio(find.mode == mode).show(ui) {
            find.mode = mode;
        }
    }
    menu::rule(ui);
    menu::group(ui, "Set each value beside");
    for (compare, row, words, does) in [
        (Compare::Off, "tag-compare-off", "Nothing", "Only a changed field shows what it was"),
        (Compare::Saved, "tag-compare-saved", "The saved tag", "Every field that differs from the tag as it was last saved says so"),
        (Compare::Disc, "tag-compare-disc", "The disc's tag", "Every field that differs from the tag as the game shipped says so"),
    ] {
        if MenuRow::new(row, words).does(does).radio(settings.compare == compare).show(ui) {
            settings.compare = compare;
        }
    }
    menu::rule(ui);
    let own_first = &mut app.tag_views.live.own_first;
    if MenuRow::new("tag-own-first", "Its own fields first").does("Vehicle over Unit and Object, which it is built on").check(*own_first).show(ui) {
        *own_first = !*own_first;
    }
    let none = (!st.panel.expandable(id)).then_some("This tag has no lists");
    if MenuRow::new("tag-expand-all", "Open every list").does("Opens each list of the tag at the entry it shows").off(none).show(ui) {
        st.panel.apply_expand(id, &mut settings, Expand::All);
    }
    if MenuRow::new("tag-collapse-all", "Fold every list").does("Leaves each list as one line").off(none).show(ui) {
        st.panel.apply_expand(id, &mut settings, Expand::None);
    }
    st.panel.set_settings(settings);
    menu::rule(ui);
    let (path, selected) = path::shown_path(app, st, id);
    let nothing = (!selected || path.is_empty()).then_some("Pick a field first");
    if MenuRow::new("tag-path-copy", "Copy the field's path").does("Copies the path the agent API and a script name the field by").icon(Icon::Copy).off(nothing).show(ui) {
        interact::set_system_text(ui, &path);
    }
    if MenuRow::new("tag-jump", "Jump to a section or field\u{2026}").does("Finds a section or a field and goes to it").key(keys::bound("jump")).show(ui) {
        st.jump.open = true;
    }
    if MenuRow::new("tag-keys", "Every key\u{2026}").does("Opens the page of every key there is").key(keys::bound("help")).show(ui) {
        app.open_tool_page(LinkPage::Shortcuts);
    }
}
