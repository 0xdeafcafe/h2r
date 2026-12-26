//! The bar over a tag (docs/apps/studio/design/tags.md, "The bar"). At the
//! left the tag and the way down to the selected field
//! (`warthog › Vehicle › Seats 3 › 2 warthog_d › Flags`), each level in the
//! colour of its rail in the form. A press goes there; an element's opens
//! the list of its fellows; with no room the middle ones fold to `…`. At
//! the right **Edits apply to** (this level alone, or every level), **Find
//! a field**, what the form shows, the switch between the form and the
//! bytes, and what can be done with the whole tag.

use dear_imgui_rs::{ListClipper, StyleVar, Ui};
use map::TagId;
use tags::repo::TagKey;

use super::View;
use crate::app::frame::{self, Link, Scope};
use crate::app::graph::Address;
use crate::app::level_values::Reach;
use crate::app::tag_doc::{Access, TagDoc};
use crate::app::{Action, App, tag_api};
use crate::fields::form::Expand;
use crate::fields::{Compare, row};
use crate::theme;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Change, Combo, search};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as k, size, space};
use crate::ui::kit::touch::{mid, scroll, text};
use crate::ui::kit::{form, tabs};
use crate::ui::shell::Cx;
use crate::ui::tags::{TagsUi, class, go_to, keys, outline};
use crate::ui::{controls, interact};

/// Elements an element crumb's picker lists before it asks for a filter.
const PICKER_ROWS: usize = 12;

/// What a crumb names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrumbKind {
    /// The section the row sits in, by its name in the layout (`Item`).
    Section { name: String },
    /// A list, by its `tag.set` path (`parts`).
    Block { path: String },
    /// Element `index` of the list at `list`, of `count`.
    Element { list: String, index: u32, count: u32 },
    /// The row itself.
    Field,
    /// The tag itself, alone while nothing is selected.
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crumb {
    pub text: String,
    pub kind: CrumbKind,
}

/// The element a field's `tag.set` path is in (`parts[1].bones[0].name`
/// is in `parts[1].bones[0]`; `flags` in the root, `""`).
pub fn element_of(path: &str) -> &str {
    let mut depth = 0;
    let mut cut = None;
    for (i, c) in path.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '.' if depth == 0 => cut = Some(i),
            _ => {}
        }
    }
    cut.map_or("", |i| &path[..i])
}

/// The crumbs of the row at `path` of `tag`: its section when it is in
/// one, each list and element it is under, then the row.
pub fn crumbs(doc: &TagDoc, tag: TagId, path: &str) -> Vec<Crumb> {
    let mut out = Vec::new();
    let steps = tag_api::element_steps(doc, tag, element_of(path)).unwrap_or_default();
    // The section of the root field the row is under.
    let root = steps.first().map(|s| &s.field);
    let field = tag_api::resolve(doc, tag, path).ok().map(|(_, _, f)| f);
    let section_of = root.or(field.as_ref()).map(|f| f.section.clone());
    if let (Some(section), Some(layout)) = (section_of, doc.layout(tag)) {
        let text = match doc.tag(tag) {
            Some(t) if section.is_empty() => row::kind_name(doc, t.group),
            _ => row::section_label(doc, layout, &section),
        };
        out.push(Crumb { text, kind: CrumbKind::Section { name: section } });
    }
    let mut up = doc.tag(tag).map(|t| t.address);
    for s in &steps {
        let list = s.path.rsplit_once('[').map_or(s.path.clone(), |(l, _)| l.to_owned());
        let count = match (&s.field.kind, up) {
            (tags::registry::Kind::Block(child), Some(at)) => doc.block(tag, at + s.field.offset, child).map_or(0, |(n, _)| n),
            _ => 0,
        };
        out.push(Crumb { text: format!("{} {count}", row::label(&s.field)), kind: CrumbKind::Block { path: list.clone() } });
        let title = row::element_title(doc, tag, s.at, &s.layout);
        out.push(Crumb {
            text: row::element_text(s.index, title.as_deref()),
            kind: CrumbKind::Element { list, index: s.index, count },
        });
        up = Some(s.at);
    }
    if let Some(f) = field.filter(|f| !matches!(f.kind, tags::registry::Kind::Block(_))) {
        out.push(Crumb { text: row::label(&f), kind: CrumbKind::Field });
    }
    out
}

/// The path the bar names, and whether the author selected it: the
/// selected field's path, else the form's top row (whose crumbs stop
/// before the field, [`trail`]).
pub fn shown_path(app: &App, st: &TagsUi, id: TagId) -> (String, bool) {
    match st.panel.selected.as_ref().filter(|s| s.tag == id) {
        Some(s) => (s.path.clone(), true),
        None => (app.tag_views.live.top_row.clone().unwrap_or_default(), false),
    }
}

/// The crumbs the bar shows for `path`: the tag's own name, then every one
/// down to a field the author selected. With nothing selected the name
/// stands alone, never a place nobody picked.
pub fn trail(doc: &TagDoc, tag: TagId, path: &str, selected: bool) -> Vec<Crumb> {
    let mut out = vec![Crumb { text: tag_api::display_name(doc, tag), kind: CrumbKind::Tag }];
    if selected {
        out.extend(crumbs(doc, tag, path));
    }
    out
}

/// The colour of each crumb: its level's rail in the form beside it.
fn inks(doc: &TagDoc, tag: TagId, list: &[Crumb], own_first: bool) -> Vec<[f32; 4]> {
    let mut rail = form::top_rail(0);
    list.iter()
        .map(|c| match &c.kind {
            CrumbKind::Tag | CrumbKind::Field => k::TEXT,
            CrumbKind::Section { name } => {
                let order = doc.layout(tag).map(|l| outline::section_order(&l.fields, own_first)).unwrap_or_default();
                rail = form::top_rail(order.iter().position(|s| s == name).unwrap_or(0));
                rail
            }
            CrumbKind::Block { .. } => {
                rail = form::rail_in(Some(rail));
                rail
            }
            CrumbKind::Element { .. } => rail,
        })
        .collect()
}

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
const PICK_LIST: &str = "##tag-path-picker";
const MORE_LIST: &str = "##tag-head-more-list";

/// The views the switch offers: the kind's own editor where it has one the
/// screen does not draw, then the form and the bytes, each with the lens
/// of the link that shows it.
fn views(link: &Link) -> Vec<(&'static str, &'static str, &'static str)> {
    let kind = frame::kind_tab_of(&link.address).map(|k| (k.label, "Shows the tag in the editor for its kind", "primary"));
    kind.into_iter()
        .chain([
            ("Form", "Every field of the tag, by its name. \u{21e7}\u{2318}B", View::Form.lens()),
            ("Bytes", "The same field in the bytes the game reads. \u{21e7}\u{2318}B", View::Bytes.lens()),
        ])
        .collect()
}

/// Draw the bar for tag `id` of `link`, at the cursor a tool sits at.
pub(super) fn draw(cx: &mut Cx<'_, '_>, link: &Link, id: Option<TagId>, view: View) {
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
    let on = views.iter().position(|(.., lens)| *lens == view.lens()).unwrap_or(0);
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
    if view == View::Form {
        right -= space::ICON + size::TOOL;
        ui.set_cursor_screen_pos([right, y0]);
        view_menu(ui, app, st, id);
        let find_w = if narrow { NARROW_FIND_W } else { FIND_W.min(width * 0.2) };
        right -= space::ICON + find_w;
        ui.set_cursor_screen_pos([right, level(size::SEARCH)]);
        find(ui, st, find_w);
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
    crumb_bar(ui, app, st, id, room, cx.actions);
    let live = &mut cx.app.tag_views.live;
    live.drawn.path_bar = Some([x0, y0, x0 + width, y0 + size::TOOL]);
}

/// The tag, and the way down to the field selected in it.
fn crumb_bar(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, room: f32, actions: &mut Vec<Action>) {
    let (path, selected) = shown_path(app, st, id);
    let list = trail(app.shown_tags(), id, &path, selected);
    app.tag_views.live.path_bar = list.iter().map(|c| c.text.clone()).collect();
    let inks = inks(app.shown_tags(), id, &list, app.tag_views.live.own_first);
    let words: Vec<(&str, [f32; 4])> = list.iter().zip(inks).map(|(c, ink)| (c.text.as_str(), ink)).collect();
    if let Some(form::CrumbHit { step, at, .. }) = form::crumb_row(ui, "tag-path", &words, None, room) {
        match &list[step].kind {
            CrumbKind::Tag => form::to_top("tag-form"),
            CrumbKind::Section { name } => {
                let first = app.shown_tags().layout(id).and_then(|l| l.fields.iter().find(|f| f.section == *name)).map(|f| f.name.clone());
                if let Some(first) = first {
                    go_to(app, id, &first, actions);
                }
            }
            CrumbKind::Block { path } => go_to(app, id, path, actions),
            CrumbKind::Field => go_to(app, id, &path, actions),
            CrumbKind::Element { .. } => {
                st.picking = Some(step);
                controls::popup_anchor::open_popup_from(ui, PICK_LIST, at);
            }
        }
    }
    if let Some(_list) = menu::popup(ui, PICK_LIST)
        && let Some(CrumbKind::Element { list: block, index, count }) = st.picking.and_then(|n| list.get(n)).map(|c| &c.kind)
        && let Some(k) = element_picker(ui, app.shown_tags(), id, block, *index, *count)
    {
        pick(app, st, id, block, k, actions);
        ui.close_current_popup();
    }
}

/// The menu of what can be done with the tag as a whole.
fn whole(cx: &mut Cx<'_, '_>, link: &Link, id: Option<TagId>) {
    let ui = cx.ui;
    if Tool::new("tag-head-more", Icon::More, "The whole tag", "Copy it, bring it in, take it out as a file, keep it as it is").show(ui) {
        menu::open_below(ui, MORE_LIST, false);
    }
    let entry = id.and_then(|id| cx.app.shown_tags().tag(id).cloned());
    if let Some(_list) = menu::popup(ui, MORE_LIST) {
        let maps = cx.app.index().ok().and_then(|ix| ix.reach(&link.address)).map(|m| m.len());
        let unsaved = match &entry {
            Some(t) if t.access == Access::Edit => crate::ui::tags::changes::unsaved(cx.app, &mut cx.studio.tags.changes, t.id),
            _ => 0,
        };
        cx.studio.tag_actions(ui, cx.app, link, entry.as_ref(), unsaved, maps, cx.actions);
    }
    // The bar has no inset; a dialog has the usual one.
    let _inset = ui.push_style_var(StyleVar::WindowPadding(theme::space().window_padding));
    crate::ui::bring::dialog(ui, cx.app);
    cx.studio.tag_action_dialogs(ui, cx.app, entry.as_ref(), cx.actions);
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
        names.push(format!("Only {}", app.halo2_card(map).map_or(map.as_str(), |card| card.name.as_str())));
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
    let on = settings.changed || settings.unnamed || settings.compare != Compare::Off;
    if Tool::new("tag-view", Icon::Filter, "What the form shows", "Changed fields only, fields with no name, what the values are set beside").switch(on).more().show(ui) {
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
    if MenuRow::new("tag-own-first", "Its own fields first").does("The sections of the tag's own class over those it shares, or as the file stores them").check(*own_first).show(ui) {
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
    let (path, selected) = shown_path(app, st, id);
    let nothing = (!selected || path.is_empty()).then_some("Pick a field first");
    if MenuRow::new("tag-path-copy", "Copy the field's path").does("Copies the path the agent API and a script name the field by").icon(Icon::Copy).off(nothing).show(ui) {
        interact::set_system_text(ui, &path);
    }
    if MenuRow::new("tag-jump", "Jump to a section or field\u{2026}").does("Finds a section or a field and goes to it").key(keys::bound("jump")).show(ui) {
        st.jump.open = true;
    }
    if MenuRow::new("tag-keys", "Every key\u{2026}").does("Lists the keys that work on a tag's form").key(keys::bound("help")).show(ui) {
        st.shortcut_sheet = true;
    }
}

/// The elements of the list at `list` to pick from, the one shown marked.
fn element_picker(ui: &Ui, doc: &TagDoc, id: TagId, list: &str, on: u32, count: u32) -> Option<u32> {
    let Ok((at, _, f)) = tag_api::resolve(doc, id, list) else { return None };
    let tags::registry::Kind::Block(child) = &f.kind else { return None };
    let (_, first) = doc.block(id, at + f.offset, child)?;
    let mut picked = None;
    let rows = (count as usize).min(PICKER_ROWS) as f32;
    scroll(ui, "##tag-path-entries", [320.0, rows * size::MENU_ROW], || {
        if ui.is_window_appearing() {
            ui.set_scroll_y((on as f32 - 2.0).max(0.0) * size::MENU_ROW);
        }
        for i in ListClipper::new(count as usize).begin(ui).iter() {
            let i = i as u32;
            let title = row::element_title(doc, id, first + i * child.size, child);
            let words = row::element_text(i, title.as_deref());
            if MenuRow::new(&format!("element-{i}"), &words).does("Shows this entry of the list").radio(i == on).show(ui) {
                picked = Some(i);
            }
        }
    });
    picked
}

/// Show element `index` of the list at `list`, and take the form there.
fn pick(app: &mut App, st: &mut TagsUi, id: TagId, list: &str, index: u32, actions: &mut Vec<Action>) {
    let mut settings = st.panel.settings.clone();
    settings.form.set_open(id, list, true);
    settings.form.set_element(id, list, index);
    st.panel.set_settings(settings);
    go_to(app, id, list, actions);
}

/// One search for the outline's heads and the schema's fields, including
/// those in folded sections and in the first element of nested lists.
#[derive(Default)]
pub(in crate::ui) struct Jump {
    pub open: bool,
    query: String,
    index: usize,
    entries: Vec<(String, String)>,
}

pub(super) fn jump(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, actions: &mut Vec<Action>) {
    let Jump { open, query, index, entries } = &mut st.jump;
    let mut go = None;
    controls::dialog(ui, "Jump to###tag-jump", open, [440.0, 360.0], [680.0, 520.0], || {
        let opening = ui.is_window_appearing();
        if opening {
            query.clear();
            *index = 0;
            entries.clear();
            let empty = std::collections::BTreeSet::new();
            let ask = outline::Ask {
                own_first: app.tag_views.live.own_first,
                flipped: &empty,
                shown: &st.panel.settings.form,
            };
            for node in outline::nodes(app.shown_tags(), id, &ask) {
                if node.depth == 0 && let outline::Target::Field(path) = node.target {
                    entries.push((format!("{} · Section", node.label), path));
                }
            }
            let schema = crate::fields::find::Schema::of(app.shown_tags(), id, &[]);
            for f in schema.fields {
                if let Some(path) = f.first {
                    let label = if f.lists.is_empty() { f.label } else { format!("{} › {}", f.lists.join(" › "), f.label) };
                    entries.push((label, path));
                }
            }
        }
        let width = ui.content_region_avail()[0];
        if theme::search_focus(ui, "##jump-filter", "Section, field or path", query, width, opening) {
            *index = 0;
        }
        let search = query.to_lowercase();
        let hits: Vec<_> = entries.iter().filter(|(label, path)| {
            let words = format!("{label} {path}").to_lowercase();
            search.split_whitespace().all(|word| words.contains(word))
        }).collect();
        if hits.is_empty() {
            ui.text_disabled("No matching section or field");
            return false;
        }
        let up = ui.is_key_pressed(dear_imgui_rs::Key::UpArrow);
        let down = ui.is_key_pressed(dear_imgui_rs::Key::DownArrow);
        *index = index.saturating_sub(usize::from(up)).saturating_add(usize::from(down)).min(hits.len() - 1);
        let enter = ui.is_key_pressed(dear_imgui_rs::Key::Enter);
        theme::fixed_pane(ui, "##jump-list", [0.0, 0.0], || {
            for (i, (label, path)) in hits.into_iter().enumerate() {
                let current = *index == i;
                if controls::list_row(ui, &format!("{label}##jump-{i}"), current) || (current && enter) {
                    go = Some(path.clone());
                }
                if current && (up || down) {
                    ui.set_scroll_here_y(0.5);
                }
            }
        });
        go.is_some()
    });
    if let Some(path) = go {
        app.tag_views.live.find.hidden = true;
        go_to(app, id, &path, actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_in_the_element_its_path_names() {
        assert_eq!(element_of("parts[1].bones[0].name"), "parts[1].bones[0]");
        assert_eq!(element_of("flags"), "");
        assert_eq!(element_of("modes[0].classes[0].types[0].actions[0]"), "modes[0].classes[0].types[0]");
        assert_eq!(element_of(""), "");
    }

    #[test]
    fn a_row_in_a_list_names_its_list_and_element() {
        use crate::app::tag_tests;
        let dir = std::env::temp_dir().join(format!("h2-path-bar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let list = crumbs(&app.tags, weap, "parts[1].item");
        let kinds: Vec<&CrumbKind> = list.iter().map(|c| &c.kind).collect();
        assert!(matches!(kinds[0], CrumbKind::Section { .. }), "{list:?}");
        assert!(matches!(kinds[1], CrumbKind::Block { path } if path == "parts"), "{list:?}");
        assert!(matches!(kinds[2], CrumbKind::Element { index: 1, .. }), "{list:?}");
        assert!(list[1].text.starts_with("Parts "), "the list's count beside its name: {list:?}");
        // The tag leads them, and each level wears its own rail's colour.
        let whole = trail(&app.tags, weap, "parts[1].item", true);
        assert_eq!(whole[0].kind, CrumbKind::Tag);
        assert_eq!(whole[1..], list[..]);
        let inks = inks(&app.tags, weap, &whole, false);
        assert_eq!((inks[2], inks[3]), (form::rail_in(Some(inks[1])), inks[2]));
        assert_ne!(inks[1], inks[2]);
        assert_eq!(trail(&app.tags, weap, "parts[1].item", false).len(), 1, "nothing picked: the tag alone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
