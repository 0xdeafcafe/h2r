//! The bar over a tag (docs/apps/studio/design/tags.md, "The bar"). At the
//! left the tag and the way down to the selected field ([`super::path`]). At
//! the right **Edits apply to** (this level alone, or every level), **Find
//! a field**, what the form shows, the switch between the form and the
//! bytes, and what can be done with the whole tag.

use dear_imgui_rs::Ui;
use map::TagId;
use tags::repo::TagKey;

use super::{View, bytes::Bytes, path};
use crate::app::frame::{self, Link, Scope};
use crate::app::graph::Address;
use crate::app::level_values::Reach;
use crate::app::tag_doc::Access;
use crate::app::tag_view::FindMode;
use crate::app::App;
use crate::app::shell::LinkPage;
use crate::fields::form::Expand;
use crate::fields::Compare;
use crate::theme;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Change, Combo, search};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as k, size, space};
use crate::ui::kit::tabs;
use crate::ui::kit::touch::{mid, text};
use crate::ui::shell::Cx;
use crate::ui::tags::{TagsUi, class, keys};
use crate::ui::interact;

/// The room the parts at the bar's right take, and how little the crumbs
/// are left before the words by the level choice go.
const FIND_W: f32 = 180.0;
const REACH_W: f32 = 180.0;
pub(in crate::ui::screens) const REACH_WORDS: &str = "Edits apply to";
const CRUMBS_LEAST: f32 = 260.0;
/// Under this the views are one list, and the rest keep their icons: how
/// wide each is then.
const NARROW: f32 = 520.0;
const NARROW_VIEWS_W: f32 = 68.0;
const NARROW_FIND_W: f32 = 64.0;
const NARROW_REACH_W: f32 = 44.0;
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
    let kind = frame::kind_tab_of(&link.address);
    // Few of the kinds' editors are in the browser (`form` says so).
    #[cfg(not(feature = "native"))]
    let kind = kind.filter(|_| matches!(&link.address, Address::Tag { key, .. } if crate::app::shell::kind_here(key.group)));
    if let Some(k) = kind {
        let at = usize::from(k.lens != "primary");
        out.insert(at, (k.label, "Shows the tag in the editor for its kind", k.lens));
        // No headset is beside the page.
        let sound = matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"snd!");
        let more = if cfg!(feature = "native") || sound { k.views } else { &[] };
        for (n, (lens, words)) in more.iter().skip(1).enumerate() {
            let does = if *lens == "mouth" { "Shows the words of a line, and the mouth that says them" } else { "Shows how it is held in a headset" };
            out.insert(at + 1 + n, (*words, does, *lens));
        }
    }
    if link.lens == View::Live.id() {
        out.push(("Game", "What the running game holds of the tag", View::Live.id()));
    }
    out
}

/// Draw the bar for tag `id` of `link`, at the cursor a tool sits at.
pub(super) fn draw(cx: &mut Cx<'_, '_>, link: &Link, id: Option<TagId>, view: View, bytes: &mut Bytes) {
    let ui = cx.ui;
    let [x0, y0] = ui.cursor_screen_pos();
    let width = cx.room[0] - 2.0 * space::ICON;
    let level = |h: f32| mid(y0, size::TOOL, h);
    let mut right = x0 + width - size::TOOL;

    // From the right: the whole tag's menu, the views, then what the form
    // alone has.
    ui.set_cursor_screen_pos([right, y0]);
    whole(cx, link, id);
    let views = views(link);
    let words: Vec<(&str, &str)> = views.iter().map(|(w, does, _)| (*w, *does)).collect();
    let on = views.iter().position(|(.., lens)| *lens == link.lens);
    let on = on.or_else(|| views.iter().position(|(.., lens)| *lens == view.id())).unwrap_or(0);
    let narrow = width < NARROW;
    let picked = if narrow {
        right -= space::ICON + NARROW_VIEWS_W;
        ui.set_cursor_screen_pos([right, y0]);
        let names: Vec<&str> = words.iter().map(|(w, _)| *w).collect();
        let tip = Tip::new("Shown as", "The tag's fields by name, or its bytes");
        Combo::new("tag-lens", tip, names[on], NARROW_VIEWS_W).bar().choose(ui, &names, on)
    } else {
        right -= space::ICON + tabs::switch_width(ui, &words);
        ui.set_cursor_screen_pos([right, y0]);
        tabs::switch(ui, "tag-lens", &words, on)
    };
    if let Some(n) = picked.filter(|n| *n != on) {
        super::show(cx.app, views[n].2);
    }
    let Some(id) = id else { return };
    let (app, st) = (&mut *cx.app, &mut cx.studio.tags);
    if matches!(view, View::Form | View::Bytes) {
        right -= space::ICON + size::TOOL;
        ui.set_cursor_screen_pos([right, y0]);
        match view {
            View::Bytes => bytes.find_menu(ui, app),
            _ => view_menu(ui, app, st, id),
        }
        let find_w = if narrow { NARROW_FIND_W } else { FIND_W.min(width * 0.2) };
        right -= space::ICON + find_w;
        ui.set_cursor_screen_pos([right, level(size::SEARCH)]);
        match view {
            View::Bytes => bytes.find_box(ui, app.shown_tags(), id, find_w),
            _ => find(ui, st, find_w),
        }
    }
    let reach_w = if narrow { NARROW_REACH_W } else { REACH_W.min(width * 0.2) };
    right -= space::WORD + reach_w;
    ui.set_cursor_screen_pos([right, y0]);
    reach(ui, app, st, id, reach_w);
    let words_w = ui.calc_text_size(REACH_WORDS)[0].ceil() + space::FIELD;
    if right - words_w - x0 >= CRUMBS_LEAST {
        right -= words_w;
        text(ui, &theme::paint(), right, y0, size::TOOL, words_w, k::DIM, REACH_WORDS);
    }

    let mut x = x0;
    if let Some(entry) = app.shown_tags().tag(id).filter(|_| !narrow) {
        icon::draw(ui, class::icon(entry.group), [x, level(size::ICON)]);
        x += size::ICON + space::ICON;
    }
    ui.set_cursor_screen_pos([x, level(size::BUTTON)]);
    let room = (right - space::WORD - x).max(1.0);
    path::draw(ui, app, st, id, room, cx.actions);
    let live = &mut cx.app.tag_views.live;
    live.drawn.path_bar = Some([x0, y0, x0 + width, y0 + size::TOOL]);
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
    if super::view_of(app).is_some() {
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

/// **Edits apply to**: this level alone, or every level that has the tag.
pub(in crate::ui::screens) fn reach(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, width: f32) {
    let Some((key, access)) = app.shown_tags().tag(id).map(|t| (TagKey::new(t.group, &t.name), t.access.clone())) else { return };
    let address = Address::tag(&key);
    let browsed = app.browsing().map(str::to_owned);
    let set = app.frame.chain.current().filter(|l| l.address == address).map(|l| l.scope.clone());
    let scope = match &browsed {
        Some(map) => Scope::Level(map.clone()),
        None => set.unwrap_or_else(|| app.loaded_map().map_or(Scope::Everywhere, |m| Scope::Level(m.to_owned()))),
    };
    let level = match &scope {
        Scope::Level(map) => Some(map.clone()),
        Scope::Everywhere => app.loaded_map().map(str::to_owned),
    };
    let mut names = vec!["Every level".to_owned()];
    if let Some(map) = &level {
        names.push(format!("Only {}", app.name_of_map(map)));
    }
    let options: Vec<&str> = names.iter().map(String::as_str).collect();
    // The last choice made for the level holds for every tag of it.
    let tag = crate::app::edit_lines::tag_ref(app.shown_tags(), id).unwrap_or_default();
    let only = level.is_some() && app.reach_in_force(app.shown_of(), &tag) == Reach::Level;
    let on = usize::from(only);
    let off = match &access {
        Access::Read(why) | Access::None(why) => Some(&**why),
        Access::Edit if browsed.is_some() => Some("A tag of a level that is not open is kept for that level alone"),
        Access::Edit if level.is_none() => Some("Open a level to keep an edit to it alone"),
        Access::Edit => None,
    };
    let tip = Tip::new(REACH_WORDS, "Which levels the edits you save to this tag change");
    let picked = Combo::new("tag-reach", tip, options[on], width)
        .bar()
        .icon(if only { Icon::Level } else { Icon::Package })
        .change(if only { Change::Level } else { Change::None })
        .off(off)
        .choose(ui, &options, on);
    let (reach, to) = match (picked, level) {
        (Some(0), _) => (Reach::Everywhere, Scope::Everywhere),
        (Some(_), Some(map)) => (Reach::Level, Scope::Level(map)),
        _ => return,
    };
    if let Err(why) = app.set_reach(reach) {
        st.panel.problem = Some(why);
    }
    if to != scope {
        st.set_scope(app, &key, to);
    }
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
