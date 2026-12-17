//! The Tags tool's field and resource windows: the Bench's tag sheet (a
//! read-only band when due, the form, the preview and Links) and its Bytes lens. Actions go through the same navigation and
//! editing commands as the scene inspector.
use std::{collections::{HashMap, HashSet}, path::PathBuf};

use dear_imgui_rs::{ChildFlags, ListClipper, StyleVar, Ui, WindowFlags};
use editor_core::tag_bundle;
use map::{FourCC, TagId};
use serde_json::Value;
use tags::repo::TagKey;

use crate::app::tag_bundle::ImportOptions;
use crate::app::tag_doc::{Access, TagDoc, TagEntry};
use crate::app::frame::{Scope, TabOpen};
use crate::app::graph::Address;
use crate::app::tag_tree;
use crate::app::disc::DiscAction;
use crate::app::shell::Dest;
use crate::app::{Action, App, NavAction, TagAction, tag_api};
use crate::fields::{self, PanelState};
use crate::play::issues::IssueIndex;
use crate::play::pair::Request;
use super::inspector;
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, Fonts, icon};
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

#[path = "disc.rs"]
mod disc;
#[path = "tag_preview.rs"]
pub(crate) mod preview;
mod aside;
pub(crate) mod changes;
pub(in crate::ui) mod drawer;
pub(crate) mod grid;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod outline;
mod path_bar;
pub(in crate::ui) mod receipt;
pub(crate) mod search;
pub(crate) mod status;

/// The form of a tag whose group has no layout here: what it says, once.
const NO_LAYOUT: (&str, &str) = ("ick has no field names for this tag", "Bytes shows it raw.");

/// Resources the inspector lists at most.
const RESOURCES_SHOWN: usize = 200;

/// The rows a Links group shows before **Show all**: beside the form, and
/// stacked above it.
const LINK_ROWS: (usize, usize) = (8, 4);

/// The tool's UI-only state.
#[derive(Default)]
pub struct TagsUi {
    browser: disc::Browser,
    pub panel: PanelState,
    pub(super) data_active: bool,
    shortcut_sheet: bool,
    jump: path_bar::Jump,
    reference_sound: preview::Sound,
    /// The navigation's field last focused in the panel.
    focus: Option<(String, TagId, String)>,
    /// The header facts from the last frame (`tag.view`'s `header`).
    pub header: Vec<String>,
    /// Export the tags the selected one references too.
    pub export_dependencies: bool,
    /// Export raw resources (pixels, geometry) as blobs.
    pub export_resources: bool,
    /// The Shader tab's state: the preview shape, its picture and the
    /// bitmap picker (docs/apps/studio/rich-editors.md, "Shaders").
    pub shader: fields::shader::ShaderUi,
    /// The effects family's views' state (rich-editors.md, "Effects,
    /// particles, decals and sky").
    pub fx: fields::fx::FxUi,
    /// The Model tab's window state (`fields::model_view`).
    pub model: fields::model_view::ModelUi,
    /// The Clouds editor's state: the `clds` tab's and its window's
    /// (`super::clouds_editor`).
    pub clouds: super::clouds_editor::CloudsEditorUi,
    /// The Bytes lens's state (`super::bytes_view`).
    pub bytes: super::bytes_view::BytesView,
    visual: preview::Visual,
    sound: preview::Sound,
    links: Option<(Address, Option<Value>)>,
    /// The tag the Links section's choices below are for.
    links_for: Option<Address>,
    /// The Links group its chip narrows to; none is All.
    links_only: Option<&'static str>,
    /// The Links groups opened past their first rows.
    links_open: HashSet<&'static str>,
    scopes: HashMap<(TagKey, String), Scope>,
    /// The folded lists' facts for the tag in front (`more`).
    more: Option<MoreFacts>,
    /// The Bench head drew the page's tabs this frame (`frame::tag_tabs`),
    /// so the sheet leaves out its own tab bar of tag views. The sheet
    /// takes it each frame.
    pub(in crate::ui) in_head: bool,
    /// The page's place, tab (its lens) and the sheet's tag view as the
    /// Bench last kept them in step (`frame::sync_sheet_tab`).
    pub(in crate::ui) sheet_tab: Option<(String, String, String)>,
    /// Where the last frame drew the page's parts.
    pub drawn: SheetDrawn,
    /// Frames left to put a view brought back to the front at its
    /// scroll ([`TagsUi::show_view`]).
    restore: u8,
    /// The second pane's occupant ([`second_pane`]).
    second: Option<Box<dyn SecondPane>>,
    /// The Changes accounts read this frame (`changes::records`).
    pub(in crate::ui) changes: changes::Cache,
    /// The Changes lens's and drawer's choices.
    pub(in crate::ui) changes_view: changes::View,
    /// Where the field search drew its results (`search::Drawn`).
    pub search_drawn: search::Drawn,
    /// The bands over the form: the receipt closed, the shared answer
    /// asked (`receipt`).
    pub(in crate::ui) bands: receipt::Bands,
    /// The tag the second pane's Changes are of.
    second_tag: Option<TagId>,
}

/// Where the last frame drew a tag page's parts, in screen points: what
/// its layout tests read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetDrawn {
    /// The head's top edge: the page's top.
    pub top: f32,
    /// The head's bottom edge.
    pub bottom: f32,
    /// The write chip's rectangle (`[x0, y0, x1, y1]`) and its words.
    pub chip: Option<([f32; 4], String)>,
    /// The top of the form's first row, or of the first hit of a search.
    pub first_row: Option<f32>,
}

impl TagsUi {
    /// The user has chosen where this tag's edits go on the open map (a
    /// level scope, or every map), not just been handed the default.
    pub(super) fn scope_chosen(&self, key: &TagKey, package: &str, map: Option<&str>) -> bool {
        self.scopes.get(&(key.clone(), package.to_owned())).is_some_and(|scope| {
            matches!(scope, Scope::Everywhere) || matches!(scope, Scope::Level(m) if map == Some(m.as_str()))
        })
    }

    /// A scope picked in the head's scope menu: the link in front takes `scope`, and the
    /// tag keeps it for the package while the map is open.
    pub(in crate::ui) fn set_scope(&mut self, app: &mut App, key: &TagKey, scope: Scope) {
        let address = Address::tag(key);
        if let Some(link) = app.frame.chain.cursor.and_then(|i| app.frame.chain.links.get_mut(i))
            && link.address == address
        {
            link.scope = scope.clone();
        }
        self.scopes.insert((key.clone(), app.patch_package(None)), scope);
    }

    /// A scope chosen for this tag before (the head's scope menu)
    /// comes back with the tag's link: reopened, it edits where it did.
    fn keep_scope(&self, app: &mut App, key: &TagKey) {
        let package = app.patch_package(None);
        let loaded = app.loaded_map().map(str::to_owned);
        let Some(scope) = self.scopes.get(&(key.clone(), package)).filter(|scope| {
            matches!(scope, Scope::Everywhere) || matches!(scope, Scope::Level(m) if loaded.as_deref() == Some(m.as_str()))
        }) else {
            return;
        };
        let address = Address::tag(key);
        if let Some(link) = app.frame.chain.cursor.and_then(|i| app.frame.chain.links.get_mut(i))
            && link.address == address
            && link.scope != *scope
        {
            link.scope = scope.clone();
        }
    }
}

fn group_text(g: FourCC) -> String {
    tags::defs::fourcc_text(g)
}

fn clipped_rows(ui: &Ui, len: usize, mut draw: impl FnMut(usize)) {
    for i in ListClipper::new(len).begin(ui).iter() {
        draw(i);
    }
}

/// The sheet's width from which the aside (preview, Links, history)
/// stands beside the form; under it the aside's parts open in a drawer
/// over the form (`layout::Class`).
pub(in crate::ui) const WIDE: f32 = layout::MEDIUM_FROM;

/// Frames a view brought back to the front sets its panes' scroll for:
/// a pane's scroll is clamped to the last frame's content, which was the
/// other tab's.
const RESTORE_FRAMES: u8 = 3;

/// What fills the second pane of a page 1700 points wide and up: Compare,
/// the Changes table or a pinned tag (docs/apps/studio/tag-editing.md,
/// "The tag sheet"). The page hosts it; the lanes that build those fill it.
pub trait SecondPane {
    /// Its id in `tag.view`'s panes.
    fn id(&self) -> &'static str;
    fn draw(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>);
    /// The occupant asked to leave (its **Hide**).
    fn closed(&self) -> bool {
        false
    }
}

/// The Changes pane beside the form on a wide page
/// (`changes::Beside`): there while the tag has changes, unless the tab
/// hid it; **Show beside** in the Changes lens brings it back. Another
/// occupant keeps its place.
fn place_changes(app: &mut App, st: &mut TagsUi, id: TagId, wide: bool) {
    let ours = st.second.as_ref().is_none_or(|s| s.id() == "changes");
    if !ours {
        return;
    }
    let want = wide
        && match app.tag_views.live.changes_beside {
            Some(on) => on,
            None => changes::unsaved(app, &mut st.changes, id) > 0,
        };
    if !want {
        st.second = None;
        return;
    }
    let here = st.second.as_ref().is_some_and(|_| st.second_tag == Some(id));
    if !here {
        st.second = Some(Box::new(changes::Beside::new(id)));
        st.second_tag = Some(id);
    }
}

/// The second pane's occupant for the tab in front; none leaves the room
/// to the form.
pub fn second_pane(st: &mut TagsUi) -> Option<&mut (dyn SecondPane + 'static)> {
    st.second.as_deref_mut()
}

impl TagsUi {
    /// Bring the view of the tag at `address` to the front: the view in
    /// front is parked with its tab (its search, open bars, selection and
    /// open elements), and the tag's own view is put back, or a fresh one
    /// for a tag not seen (`app::tag_view`). Called by the head and the
    /// page each frame; only a change of tag does anything.
    pub(in crate::ui) fn show_view(&mut self, app: &mut App, address: &str) {
        if app.tag_views.live.address == address {
            return;
        }
        self.panel.store(app);
        let out = (app.tag_fields.take_view(), self.panel.take_view(), self.focus.take());
        let Some((settings, panel, focus)) = app.tag_views.switch(address, out) else { return };
        app.tag_fields.put_view(settings);
        self.panel.put_view(panel);
        self.panel.reread_settings(app);
        self.focus = focus;
        self.restore = RESTORE_FRAMES;
    }
}

/// Take the form to the field or list at `path` of `id`: through the
/// navigation on the open map, the Disc browser on a browsed one.
pub(in crate::ui) fn go_to(app: &App, id: TagId, path: &str, actions: &mut Vec<Action>) {
    match app.browsing() {
        Some(map) => actions.push(Action::Disc(DiscAction::Open { map: map.to_owned(), tag: id, field: Some(path.to_owned()) })),
        None => actions.push(Action::Navigate(NavAction::Go { tag: id, path: Some(path.to_owned()), element: None })),
    }
}

/// A vertical grip `h` high at screen `[x, y]` between two panes: a
/// [`layout::GRIP`] line, its drag target [`layout::GRIP_HIT`] wide and
/// centred on it, the pointer's x while it is dragged. The target is a
/// child window of its own, drawn after the panes so it lies over their
/// edges.
fn grip(ui: &Ui, id: &str, [x, y]: [f32; 2], h: f32) -> Option<f32> {
    let mid = (x + layout::GRIP * 0.5).round();
    let hit = [(mid - layout::GRIP_HIT * 0.5).round(), y];
    let mut out = None;
    let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    theme::placed_pane(ui, id, hit, [layout::GRIP_HIT, h.max(1.0)], WindowFlags::NO_SCROLLBAR | WindowFlags::NO_BACKGROUND, ChildFlags::NONE, || {
        ui.set_cursor_screen_pos(hit);
        ui.invisible_button("##grip", [layout::GRIP_HIT, h.max(1.0)]);
        let active = ui.is_item_active();
        let hot = active || ui.is_item_hovered();
        if hot {
            ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
        }
        let draw = ui.get_window_draw_list();
        theme::splitter_line(&draw, [mid, y], [mid, y + h], hot, active);
        out = (active && ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left)).then(|| ui.io().mouse_pos()[0]);
    });
    out
}

/// The words of the path bar's crumbs for `path` (`path_bar::trail`).
#[cfg(test)]
pub(crate) fn path_bar_trail(doc: &TagDoc, tag: TagId, path: &str, selected: bool) -> Vec<String> {
    path_bar::trail(doc, tag, path, selected).into_iter().map(|c| c.text).collect()
}

/// One pane of the page at screen `at`, `size`, scrolling on its own: its
/// scroll is put back while `restore` and kept in `scroll` otherwise. A
/// pane has no inset: its first row's top and its text's left stand on
/// the document grid (`grid`), as every other pane's do.
fn pane(ui: &Ui, id: &str, at: [f32; 2], size: [f32; 2], restore: bool, scroll: &mut f32, body: impl FnOnce()) {
    placed_pane(ui, id, at, size, WindowFlags::empty(), restore, scroll, body)
}

/// [`pane`] with the window's own flags. The form's rows own Tab, Enter
/// and the arrows (`fields::cursor`), so its pane takes no Dear ImGui
/// navigation inputs: Dear ImGui's own Tab would move the keys into the
/// first text box it finds as well.
#[allow(clippy::too_many_arguments)]
fn placed_pane(
    ui: &Ui, id: &str, at: [f32; 2], size: [f32; 2], flags: WindowFlags, restore: bool, scroll: &mut f32,
    body: impl FnOnce(),
) {
    theme::placed_pane(ui, id, at, size, flags, ChildFlags::NONE, || {
        if restore {
            ui.set_scroll_y(*scroll);
        }
        body();
        if !restore {
            *scroll = ui.scroll_y();
        }
    });
}

/// The tooltip of the side panel's fold and unfold, with their key.
const FOLD_TIP: &str = "Fold the side panel to its rail (Alt+Cmd+0)";
const UNFOLD_TIP: &str = "Show the side panel (Alt+Cmd+0)";

/// The side panel's head at screen `at`, `w` wide, on the grid's top edge
/// as the outline's head is: its first part's title, a hairline and the
/// fold at the right (`##tag-aside-fold`). Its height, the row and the gap
/// under it.
fn aside_head(ui: &Ui, app: &mut App, at: [f32; 2], w: f32, sound: bool) -> f32 {
    let h = theme::control_h();
    let (at, w) = grid::side_head(at, w, h);
    let title = if sound { "Sound" } else { "Preview" };
    let title_w = {
        let _medium = theme::push_medium(ui);
        ui.calc_text_size(title)[0]
    };
    let place = crate::ui::controls::sheet::HeadPlace::measured(at, w, h, title_w, 0.0, ui.text_line_height());
    ui.set_cursor_screen_pos(place.title);
    {
        let _medium = theme::push_medium(ui);
        ui.text(title);
    }
    let [x0, _, y] = place.rule;
    let x1 = place.dots[0] - crate::ui::controls::sheet::GAP;
    if x1 > x0 {
        ui.get_window_draw_list().add_line([x0, y], [x1, y], theme::RULE).build();
    }
    ui.set_cursor_screen_pos(place.dots);
    if theme::chevron_button(ui, "tag-aside-fold", FOLD_TIP, theme::Chevron::Right) {
        app.frame.aside_folded = true;
    }
    grid::HEAD_H + grid::ASIDE_SECTION_GAP
}

/// The folded side panel: a rail ([`layout::RAIL`]) at screen `at`, `h`
/// tall, on the rail's surface with a hairline down its left edge, the
/// unfold centred in its first tab's place (`##tag-aside-unfold`) and one
/// tab for each part under it; any of them opens the panel again. The
/// parts are the aside's (`aside::draw`): the preview (a sound's player),
/// Links and History.
fn aside_rail(ui: &Ui, app: &mut App, [x, y]: [f32; 2], w: f32, h: f32, sound: bool) {
    let dl = ui.get_window_draw_list();
    dl.add_rect([x, y], [x + w, y + h], theme::RAIL_BG).rounding(theme::pane_r()).filled(true).build();
    dl.add_line([x + 0.5, y], [x + 0.5, y + h], theme::RULE).build();
    let left = x + ((w - theme::RAIL_ICON) * 0.5).round();
    // The chevron is a control: centred where a tab's glyph sits.
    let fold = (theme::RAIL_ICON - theme::control_h()) * 0.5;
    ui.set_cursor_screen_pos([(left + fold).round(), y + theme::RAIL_INSET + fold]);
    let mut open = theme::chevron_button(ui, "tag-aside-unfold", UNFOLD_TIP, theme::Chevron::Left);
    let preview = if sound { (icon::SOUND, "rail-preview", "Sound: its player") } else { (icon::EYE, "rail-preview", "Preview") };
    for (i, (glyph, id, tip)) in [preview, (icon::TREE, "rail-links", "Links"), (icon::SCROLL, "rail-history", "History")]
        .into_iter()
        .enumerate()
    {
        ui.set_cursor_screen_pos([left, y + theme::RAIL_INSET + theme::RAIL_STEP * (i + 1) as f32]);
        open |= theme::rail_tab(ui, &format!("{glyph}###tag-{id}"), (glyph, theme::TEXT), false);
        ui.set_item_tooltip(tip);
    }
    if open {
        app.frame.aside_folded = false;
    }
}

/// The selected tag's sheet (docs/apps/studio/tag-editing.md, "The tag
/// sheet"). The Bench head names the tag, says where edits go on its write
/// chip, and holds the view switch, the one search and the **Tag actions**
/// menu (`frame::tag_header`). Under it the path bar names where the form
/// is, pinned, then the body by the page's width (`layout`): the outline,
/// the form, the second pane and the aside, each scrolling on its own; on
/// a narrow page the form alone, the aside's parts in a drawer over its
/// right edge. A tag that cannot be edited here says why, whole, on a band
/// above the form. A group with a tag view draws it in place of the form
/// when the view switch picks it (`fields::rich`), with the GPU for its
/// pictures. Each tab keeps its own view (`TagsUi::show_view`).
#[allow(clippy::too_many_arguments)]
pub fn fields(
    ui: &Ui,
    app: &mut App,
    st: &mut TagsUi,
    fonts: &Fonts,
    dialogs: bool,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    actions: &mut Vec<Action>,
) {
    let in_head = std::mem::take(&mut st.in_head);
    st.drawn.first_row = None;
    let doc = app.shown_tags();
    let Some(id) = doc.selected else {
        states::panel(ui, app, Panel::Inspector);
        if app.browsing().is_none() && doc.is_open() {
            import_button(ui, None, dialogs, actions);
        }
        return;
    };
    let Some(t) = doc.tag(id).cloned() else { return };
    let mut heading = TagHeader::new(app, &t);
    // The window's count is the Changes account's, the write chip's number.
    let mut changed = 0;
    if app.browsing().is_none() && t.access == Access::Edit {
        changed = changes::unsaved(app, &mut st.changes, id);
        heading.unsaved = fields::row::unsaved_words(Some(changed));
    }
    st.header = heading.probe_lines();
    let key = TagKey::new(t.group, &t.name);
    let address = Address::tag(&key);
    st.show_view(app, &address.to_string());
    if t.access == Access::Edit && app.browsing().is_none() {
        st.keep_scope(app, &key);
    }
    let width = ui.content_region_avail()[0];
    access_band(ui, app, &t);
    // Under the head: the last Save's receipt, a draft a run left, the
    // answer shared data asks for (`receipt`).
    receipt::bands(ui, app, st, &t, actions);
    let sound = matches!(&t.group.0, b"snd!" | b"lsnd");
    // The outline and the path bar follow the field form, not a group's
    // own editor or a tag with no layout.
    let form = !matches!(t.access, Access::None(_))
        && coverage(app.shown_tags(), id).is_some()
        && fields::rich::tag_view(t.group, fields::rich::tab(t.group, &st.panel.settings.tab)).is_none();
    st.data_active = form;
    st.panel.block_keys |= app.tag_views.live.drawer.is_some() || fields::curve::is_open(&st.panel);
    if form && !st.panel.block_keys && !ui.io().want_text_input()
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
    {
        match keys::pressed(ui) {
            Some("help") => st.shortcut_sheet = true,
            // A jump from the keyboard lands on a row: it wears the outline.
            Some("jump") => {
                st.jump.open = true;
                st.panel.cursor_from_keys();
            }
            // Space is the outlined row's (a switch, a sound). With no row
            // outlined the pointer drives the page: Space peeks the row under
            // it, the chip under the mouse everywhere else.
            Some("play") if !st.panel.cursor_by_keys() => {
                let (hovered, current) =
                    (app.frame.hovered_before.clone(), app.frame.chain.current().map(|l| l.address.clone()));
                crate::app::frame::peek_toggle(&mut app.frame, hovered, current, ui.io().mouse_pos());
            }
            _ => {}
        }
    }
    if form {
        keys::sheet(ui, &mut st.shortcut_sheet);
        path_bar::jump(ui, app, st, id, actions);
    }
    let restore = st.restore > 0;
    st.restore = st.restore.saturating_sub(1);
    place_changes(app, st, id, form && width >= layout::WIDE_FROM);
    let ask = layout::Ask {
        widths: app.tag_views.live.widths,
        aside: !app.frame.aside_folded,
        second: st.second.is_some(),
        // An open curve editor takes the drawer on a narrow page.
        drawer: app.tag_views.live.drawer.is_some() || fields::curve::is_open(&st.panel),
    };
    let mut panes = layout::panes(width, ask);
    // No outline where it has nowhere to go (one section, no list): the
    // form takes its column.
    let has_outline = form && outline::navigable(app.shown_tags(), id);
    if !has_outline && let Some(o) = panes.outline.take() {
        panes.form = layout::Span { x: 0.0, w: panes.form.end() - o.x };
    }
    let narrow = panes.class == layout::Class::Narrow;
    // The curve editor is a panel beside the form (the aside, or the
    // drawer on a narrow page), never a dialog over it.
    st.panel.curve_docked = panes.aside.is_some() || narrow;
    let mut drawn = crate::app::tag_view::PaneRects::default();
    if form {
        // Band C: the tab's tools, on the grid's edge.
        let [x, y] = ui.cursor_screen_pos();
        let row = theme::control_h();
        ui.set_cursor_screen_pos([x, y + ((grid::TOOLBAR_H - row) * 0.5).round()]);
        let extra = toolbar(ui, app, st, id, width);
        let help_y = y + grid::TOOLBAR_H + extra;
        let _caption = theme::push_caption(ui);
        ui.set_cursor_screen_pos([x, help_y + ((grid::HELP_H - ui.text_line_height()) * 0.5).round()]);
        let line = &st.panel.help_line;
        let shown = super::controls::fit_text(ui, line, width);
        ui.text_colored(theme::DIM, &shown);
        if shown != *line {
            ui.set_item_tooltip(line);
        }
        ui.set_cursor_screen_pos([x, help_y + grid::HELP_H]);
    }
    if form {
        let [x, y] = ui.cursor_screen_pos();
        let row = theme::control_h();
        ui.set_cursor_screen_pos([x, y + ((layout::PATH_BAR_H - row) * 0.5).round()]);
        path_bar::draw(ui, app, st, id, narrow && has_outline, actions);
        drawn.path_bar = Some([x, y, x + width, y + layout::PATH_BAR_H]);
        ui.set_cursor_screen_pos([x, y + layout::PATH_BAR_H]);
    }
    let [ox, oy] = ui.cursor_screen_pos();
    let height = (ui.content_region_avail()[1] - 1.0).max(ui.text_line_height_with_spacing() * 8.0);
    let rect = |s: layout::Span| [ox + s.x, oy, ox + s.end(), oy + height];
    // The hit list stands in the outline column while it has one (the
    // seam the field search fills, `outline::results`), else in the form.
    let filtering = !st.panel.settings.search.is_empty() || st.panel.settings.changed;
    let hits_in_form = filtering && panes.outline.is_none();
    if filtering && matches!(keys::pressed(ui), Some("find_next" | "find_previous")) {
        app.tag_views.live.find.hidden = false;
    }
    let mut scroll = app.tag_views.live.scroll;
    if let Some(o) = panes.outline {
        theme::panel_rect([ox + o.x, oy], [o.w, height], false);
        pane(ui, "##tag-outline", [ox + o.x, oy], [o.w, height], restore, &mut scroll.outline, || {
            if !outline::results(ui, app, st, id, actions) {
                outline::draw(ui, app, st, id, actions);
            }
        });
        drawn.outline = Some(rect(o));
    }
    if form && fields::rich::tab(t.group, &st.panel.settings.tab) == "data" {
        grid::fit_form(&mut panes);
        let picture = if matches!(&t.group.0, b"weap" | b"bipd") {
            st.visual.summary_model(app, &key, gpu, pictures, panes.aside.is_some())
        } else {
            None
        };
        st.panel.prepare_summary(id, changed, picture);
    }
    let f = panes.form;
    placed_pane(ui, "##tag-form", [ox + f.x, oy], [f.w, height], WindowFlags::NO_NAV_INPUTS, restore, &mut scroll.form, || {
        let _quiet = (!form).then(|| theme::quiet_fields(ui));
        // A narrow page has no outline column: the results stand in the
        // form, under the toolbar's search.
        let find = &app.tag_views.live.find;
        if hits_in_form && (!find.hidden || find.last_query != st.panel.settings.search) {
            st.drawn.first_row = Some(ui.cursor_screen_pos()[1]);
            if search::results(ui, app, st, id, actions) {
                return;
            }
        }
        tag_fields(ui, fonts, app, st, dialogs, gpu, pictures, in_head, actions);
        if st.panel.summary_changed_clicked() {
            let find = &mut app.tag_views.live.find;
            find.hidden = false;
            find.scope = crate::app::tag_view::FindScope::Tag;
            find.selected = None;
        }
    });
    if let Some(target) = st.panel.play_reference.take() {
        let looping = app.shown_tags().tag(target).is_some_and(|t| &t.group.0 == b"lsnd");
        st.reference_sound.load(app, target, looping);
        st.reference_sound.toggle(app);
    }
    drawn.form = Some(rect(f));
    if let Some(s) = panes.second
        && let Some(second) = second_pane(st)
    {
        theme::placed_pane(ui, "##tag-second", [ox + s.x, oy], [s.w, height], WindowFlags::empty(), ChildFlags::ALWAYS_USE_WINDOW_PADDING, || {
            second.draw(ui, app, actions);
        });
        drawn.second = Some(rect(s));
        if second.closed() {
            app.tag_views.live.changes_beside = Some(false);
            st.second = None;
        }
    }
    if let Some(a) = panes.aside {
        // The head stays put over the aside's scroll, its fold on the
        // panel's top edge.
        theme::panel_rect([ox + a.x, oy], [a.w, height], false);
        let head = aside_head(ui, app, [ox + a.x, oy], a.w, sound);
        let inset = grid::EDGE;
        let size = [(a.w - 2.0 * inset).max(1.0), (height - head).max(1.0)];
        pane(ui, "##tag-aside", [ox + a.x + inset, oy + head], size, restore, &mut scroll.aside, || {
            fields::curve::panel(ui, app.shown_tags(), &mut st.panel, actions);
            aside::draw(ui, app, st, &t, &key, gpu, pictures, sound, LINK_ROWS.0, actions);
        });
        drawn.aside = Some(rect(a));
    }
    if let Some(r) = panes.rail {
        theme::panel_rect([ox + r.x, oy], [r.w, height], false);
        aside_rail(ui, app, [ox + r.x, oy], r.w, height, sound);
        drawn.rail = Some(rect(r));
    }
    // The grips go after the panes: their targets lie over the panes' edges.
    if let Some(o) = panes.outline
        && let Some(x) = grip(ui, "##tag-outline-grip", [ox + o.end(), oy], height)
    {
        let (lo, hi) = layout::OUTLINE_RANGE;
        app.tag_views.live.widths.outline = Some((x - ox).clamp(lo, hi));
    }
    if let Some(a) = panes.aside
        && let Some(x) = grip(ui, "##tag-aside-grip", [ox + a.x - layout::GRIP, oy], height)
    {
        let (lo, hi) = layout::ASIDE_RANGE;
        app.tag_views.live.widths.aside = Some((ox + width - x).clamp(lo, hi));
    }
    let curve = fields::curve::is_open(&st.panel);
    if let Some(d) = panes.drawer
        && (curve || app.tag_views.live.drawer.is_some())
    {
        theme::placed_pane(ui, "##tag-drawer", [ox + d.x, oy], [d.w, height], WindowFlags::empty(), ChildFlags::ALWAYS_USE_WINDOW_PADDING | ChildFlags::BORDERS, || {
            let _face = theme::panel_face(ui, true);
            if curve {
                fields::curve::panel(ui, app.shown_tags(), &mut st.panel, actions);
            } else if let Some(part) = app.tag_views.live.drawer {
                drawer::draw(ui, app, st, part, &t, &key, gpu, pictures, sound, actions);
            }
        });
        drawn.drawer = Some(rect(d));
        if ui.is_key_pressed(dear_imgui_rs::Key::Escape) && !ui.io().want_text_input() {
            app.tag_views.live.drawer = None;
        }
    }
    // Where the form is: its topmost visible row, for the path bar, and
    // the selection's address (`tag.view`).
    let region = st.panel.selected.as_ref().map(|s| crate::app::byte_map::region_of(app.shown_tags(), s.tag));
    let view = &mut app.tag_views.live;
    if !restore {
        view.scroll = scroll;
    }
    view.drawn = drawn;
    view.class = panes.class.id();
    if form && !hits_in_form {
        let top = st
            .panel
            .drawn_y
            .iter()
            .position(|y| *y >= oy - 1.0)
            .and_then(|i| st.panel.drawn.get(i))
            .map(|d| d.path.clone());
        if top.is_some() || st.panel.drawn.is_empty() {
            view.top_row = top;
        }
    }
    view.selected = st.panel.selected.as_ref().map(|s| {
        let len = s.layout.fields.iter().find(|g| s.at + g.offset == s.address).map_or(0, |g| g.kind.width());
        crate::app::field_addr::FieldAddr {
            tag: s.tag,
            path: crate::app::field_addr::FieldPath::new(s.path.clone()),
            region: region.unwrap_or_default(),
            at: s.address,
            len,
        }
    });
}

/// Why this tag cannot be edited here, whole on a band over the form (the
/// head's write chip says **Read only** and keeps the reason in its
/// tooltip). A browsed map's tags are edited as the open map's are.
fn access_band(ui: &Ui, app: &mut App, t: &TagEntry) {
    match &t.access {
        Access::Edit => {}
        Access::Read(why) => {
            super::controls::view_state(ui, super::controls::ViewState::ReadOnly, "Read only here", why, None);
            if *why == crate::app::tag_doc::TOO_SHORT {
                related_editable(ui, app, t);
            }
        }
        Access::None(why) => {
            super::controls::view_state(ui, super::controls::ViewState::ReadOnly, "Not editable here", why, None);
        }
    }
}

/// Whether `other` sits beside `this` by path: the same leaf name, a leaf
/// that extends it (`flag_base_bump`), or the same folder. Where to edit an
/// object whose own layout blocks it: its model, shaders and bitmaps.
pub(crate) fn related_path(this: &str, other: &str) -> bool {
    fn split(p: &str) -> (&str, &str) {
        p.rsplit_once('\\').unwrap_or(("", p))
    }
    let ((dir, leaf), (other_dir, other_leaf)) = (split(this), split(other));
    let (leaf, other_leaf) = (leaf.to_ascii_lowercase(), other_leaf.to_ascii_lowercase());
    other_leaf == leaf
        || other_leaf.starts_with(&format!("{leaf}_"))
        || (!dir.is_empty() && other_dir.eq_ignore_ascii_case(dir))
}

/// The most related tags the band lists.
const RELATED_SHOWN: usize = 8;

/// Under a band whose reason is the layout (`tag_doc::TOO_SHORT`): the
/// editable tags beside this one by path (`related_path`), each opening
/// as a tag list's click does.
fn related_editable(ui: &Ui, app: &mut App, t: &TagEntry) {
    let related: Vec<(String, String)> = app
        .shown_tags()
        .tags()
        .iter()
        .filter(|o| o.id != t.id && o.access == Access::Edit && !o.name.starts_with('#') && related_path(&t.name, &o.name))
        .take(RELATED_SHOWN)
        .map(|o| (Address::tag(&TagKey::new(o.group, &o.name)).to_string(), format!("{}  \u{b7}  {}", o.group_label(), o.name)))
        .collect();
    if related.is_empty() {
        return;
    }
    super::controls::note(ui, "Editable tags beside it:", None);
    let mut open = None;
    for (i, (address, label)) in related.iter().enumerate() {
        if ui.selectable_config(format!("{label}##tag-related-{i}")).build() {
            open = Some(address.clone());
        }
    }
    if let Some(address) = open {
        let map = crate::app::places::here_map(app);
        super::library::open_editor(app, &address, map.as_deref());
    }
}

/// The tag's facts for the foot of the head's **Tag actions** menu: its size and its
/// BSP, and the developer facts for that line's tooltip (the datum, the
/// address and the layout's coverage).
pub(in crate::ui) fn facts(app: &App, t: &TagEntry) -> (String, String) {
    let mut words = vec![crate::app::map_tags::size_text(t.size)];
    words.extend(tag_tree::bsp_label(t));
    let mut dev = format!("Datum {:#010x}, at {:#010x}, {} bytes", t.id.0, t.address, t.size);
    if let Some(line) = coverage(app.shown_tags(), t.id) {
        dev = format!("{dev} \u{b7} {line}");
    }
    (words.join(" \u{b7} "), dev)
}

/// What the sheet's folded lists hold for the tag in front.
struct MoreFacts {
    key: (TagId, String, Option<String>, std::path::PathBuf, u64),
    history: aside::TagHistory,
    resources: bool,
}

/// History and Resources in the aside, read once per tag and package revision.
fn more(ui: &Ui, app: &mut App, st: &mut TagsUi, t: &TagEntry, actions: &mut Vec<Action>) {
    let map = app.shown_map_name().or_else(|| app.session.map_name()).map(str::to_owned);
    let tag = ::workspace::edits::key_text(&TagKey::new(t.group, t.name.clone()));
    let key = (t.id, tag.clone(), map, app.data_root(), app.package_sets.rev());
    if st.more.as_ref().is_none_or(|m| m.key != key) {
        let history = if t.name.starts_with('#') {
            aside::TagHistory::default()
        } else {
            aside::TagHistory::read(app, &tag)
        };
        let resources = tag_api::resources(app.shown_tags(), t.id)
            .is_ok_and(|res| ["data", "raw"].iter().any(|k| res[*k].as_array().is_some_and(|a| !a.is_empty())));
        st.more = Some(MoreFacts { key, history, resources });
    }
    let Some(facts) = &st.more else { return };
    if facts.history.is_empty() && !facts.resources {
        return;
    }
    theme::section_gap(ui);
    if !facts.history.is_empty()
        && let Some(_history) = crate::theme::tree_node(ui, "tag-history", "History", dear_imgui_rs::TreeNodeFlags::empty())
    {
        facts.history.draw(ui, app, actions);
    }
    if facts.resources
        && let Some(_resources) = crate::theme::tree_node(ui, "tag-resources", "Resources", dear_imgui_rs::TreeNodeFlags::empty())
    {
        resource_list(ui, app.shown_tags(), t.id);
    }
}

/// Whether a tag's leaf name is only its id (eight hex digits).
fn is_tag_id(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where a Links row goes.
enum LinkTarget {
    /// A tag of a map the reference graph read, and the field to focus.
    Disc { map: String, tag: u32, field: Option<String> },
    /// A node of the Index: a tag, a map, a placement.
    Node(Address),
}

/// One Links row: the target's glyph and name, and the field the link
/// goes through (or the target's type).
struct LinkRow {
    glyph: theme::type_glyph::Glyph,
    name: String,
    note: Option<String>,
    tip: String,
    target: LinkTarget,
    /// The links this row stands for: the same tag through the same field
    /// is one row ([`merge_same`]).
    times: usize,
}

/// One kind of link, with the count the Index or graph has for it.
struct LinkGroup {
    id: &'static str,
    label: &'static str,
    count: usize,
    rows: Vec<LinkRow>,
}

/// The Index's rows of `edges`, and their count.
fn index_rows(groups: &[Value], edges: &[&str], doc: &TagDoc) -> (usize, Vec<LinkRow>) {
    let mut count = 0;
    let mut rows = Vec::new();
    for g in groups.iter().filter(|g| g["edge"].as_str().is_some_and(|e| edges.contains(&e))) {
        count += g["count"].as_u64().unwrap_or(0) as usize;
        for item in g["items"].as_array().into_iter().flatten() {
            let Some(target) = item["address"].as_str().and_then(|s| Address::parse(s).ok()) else { continue };
            let name = crate::app::frame::short_name(&target);
            let unnamed = is_tag_id(&name);
            let (glyph, note) = match &target {
                Address::Tag { key, .. } => (theme::type_glyph::tag(key.group), Some(fields::row::kind_name(doc, key.group))),
                Address::Map(_) => ((icon::MAP, theme::DIM), None),
                _ => ((icon::FILE, theme::DIM), None),
            };
            rows.push(LinkRow {
                glyph,
                name: if unnamed { format!("Unnamed {name}") } else { name },
                note,
                tip: target.to_string(),
                target: LinkTarget::Node(target),
                times: 1,
            });
        }
    }
    (count, rows)
}

/// One row for the links that reach the same tag through the same field
/// (the same tip): the row counts them instead of repeating its line.
fn merge_same(rows: Vec<LinkRow>) -> Vec<LinkRow> {
    let mut out: Vec<LinkRow> = Vec::with_capacity(rows.len());
    for row in rows {
        if let Some(same) = out.iter_mut().find(|r| r.tip == row.tip) {
            same.times += row.times;
        } else {
            out.push(row);
        }
    }
    out
}

/// One row per destination: the links that reach the same tag through
/// different fields stand on one row, its fields joined under it
/// (`predicted_resources[1, 5, 9]`, `aside::join_paths`).
fn by_destination(rows: Vec<LinkRow>) -> Vec<LinkRow> {
    let key = |t: &LinkTarget| match t {
        LinkTarget::Disc { map, tag, .. } => format!("{map}#{tag}"),
        LinkTarget::Node(a) => a.to_string(),
    };
    let mut out: Vec<(String, LinkRow, Vec<String>)> = Vec::with_capacity(rows.len());
    for row in rows {
        let k = key(&row.target);
        match out.iter_mut().find(|(at, ..)| *at == k) {
            Some((_, same, notes)) => {
                same.times += row.times;
                notes.extend(row.note);
            }
            None => {
                let notes = row.note.clone().into_iter().collect();
                out.push((k, row, notes));
            }
        }
    }
    out.into_iter()
        .map(|(_, mut row, notes)| {
            if notes.len() > 1 {
                let paths: Vec<&str> = notes.iter().map(String::as_str).collect();
                row.note = Some(aside::join_paths(&paths));
            }
            row
        })
        .collect()
}

/// The graph's rows: each target and the field the link goes through. An
/// incoming link opens its source at that field.
fn disc_rows(links: &[disc::DiscLink], incoming: bool) -> Vec<LinkRow> {
    links
        .iter()
        .map(|l| LinkRow {
            glyph: theme::type_glyph::tag(super::library::group_code(&l.group)),
            name: crate::app::tag_tree::leaf(&l.name).to_owned(),
            note: Some(l.field.clone()),
            tip: format!("{} · {} · through {}", l.name, l.group, l.field),
            target: LinkTarget::Disc {
                map: l.map.clone(),
                tag: l.tag,
                field: if incoming { l.focus.clone() } else { None },
            },
            times: 1,
        })
        .collect()
}

/// The one Links section: what the tag uses and what uses it, each row
/// naming the field it is linked through, then what holds it, its
/// placements and the maps it is in. Chips narrow to one kind; a long
/// kind shows `rows` rows until **Show all**. A click previews the target
/// in a tab, a double-click keeps the tab, a Cmd/Ctrl-click or a middle
/// click opens it in a tab beside.
fn links(ui: &Ui, app: &mut App, st: &mut TagsUi, address: &Address, tag: TagId, rows: usize, actions: &mut Vec<Action>) {
    theme::section(ui, "Links");
    if st.links_for.as_ref() != Some(address) {
        st.links_for = Some(address.clone());
        st.links_only = None;
        st.links_open.clear();
    }
    if st.links.as_ref().is_none_or(|(at, column)| at != address || column.is_none()) {
        st.links = Some((address.clone(), crate::api::bench::links_up_to(app, address, 200)));
    }
    let index: Vec<Value> = st
        .links
        .as_ref()
        .and_then(|(_, data)| data.as_ref())
        .and_then(|data| data["groups"].as_array())
        .cloned()
        .unwrap_or_default();
    let doc = app.shown_tags();
    let mut waiting = None;
    let (uses, used_by) = match st.browser.links(app, tag) {
        disc::DiscLinks::Ready { uses, used_by, incomplete } => {
            if incomplete {
                waiting = Some("The reference scan of this scenario is incomplete.".to_owned());
            }
            ((uses.len(), disc_rows(uses, false)), (used_by.len(), disc_rows(used_by, true)))
        }
        other => {
            waiting = match other {
                disc::DiscLinks::Scanning(done, total) => Some(format!("Reading fields · {done} of {total} maps")),
                disc::DiscLinks::Failed(why) => Some(format!("The fields of the links could not be read: {why}")),
                _ => None,
            };
            (index_rows(&index, &["uses"], doc), index_rows(&index, &["used by"], doc))
        }
    };
    let kinds = [
        ("uses", "Uses", uses),
        ("used-by", "Used by", used_by),
        ("holds", "Holds", index_rows(&index, &["holds"], doc)),
        ("held-by", "Held by", index_rows(&index, &["held by"], doc)),
        ("placed", "Placements", index_rows(&index, &["placed as"], doc)),
        ("maps", "In maps", index_rows(&index, &["in maps"], doc)),
    ];
    let groups: Vec<LinkGroup> = kinds
        .into_iter()
        .filter(|(_, _, (count, rows))| *count > 0 || !rows.is_empty())
        .map(|(id, label, (count, rows))| {
            let rows = by_destination(merge_same(rows));
            let listed = rows.iter().map(|r| r.times).sum::<usize>();
            LinkGroup { id, label, count: count.max(listed), rows }
        })
        .collect();
    if groups.is_empty() {
        let none = if st.links.as_ref().is_some_and(|(_, d)| d.is_some()) {
            "Nothing links to or from this tag."
        } else {
            "Links are listed when the tag index is ready."
        };
        ui.text_disabled(none);
        if let Some(line) = waiting {
            ui.text_disabled(line);
        }
        return;
    }
    // The chips: All links, then each kind with its count, wrapped to the
    // width. In maps names the relationship and keeps the Maps menu distinct.
    const GAP: f32 = 4.0;
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut click = None;
    if super::controls::filter_chip(ui, None, "All links", "tag-links-all", st.links_only.is_none()) {
        click = Some(None);
    }
    for g in &groups {
        let text = format!("{} {}", g.label, g.count);
        let w = theme::caption_width(ui, &text) + 2.0 * theme::BADGE_PAD;
        if ui.item_rect_max()[0] + GAP + w <= right {
            ui.same_line_with_spacing(0.0, GAP);
        }
        if super::controls::filter_chip(ui, None, &text, &format!("tag-links-{}", g.id), st.links_only == Some(g.id)) {
            click = Some(Some(g.id));
        }
    }
    if let Some(only) = click {
        st.links_only = if only == st.links_only { None } else { only };
    }
    if let Some(line) = &waiting {
        ui.text_disabled(line);
    }
    let mut open = None;
    for g in groups.iter().filter(|g| st.links_only.is_none_or(|id| id == g.id)) {
        // The chip above carries the total: the caption names the kind.
        theme::list_caption(ui, g.label);
        let all = st.links_only.is_some() || st.links_open.contains(g.id);
        let shown = if all { g.rows.len() } else { g.rows.len().min(rows) };
        for (i, row) in g.rows[..shown].iter().enumerate() {
            let row_id = format!("{}-{i}", g.id);
            let _id = ui.push_id(row_id.as_str());
            let label = link_label(row);
            let tree = theme::TreeRow {
                depth: 0,
                open: None,
                selected: false,
                icon: Some(row.glyph),
                label: &label,
                note: row.note.as_deref(),
                trailing: None,
            };
            if theme::tree_row(ui, &format!("##tag-link-{}-{i}", g.id), tree) {
                let io = ui.io();
                let beside = io.key_ctrl() || io.key_super();
                let keep = ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left);
                open = Some((i, g.id, beside, keep));
            }
            if ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Middle) {
                open = Some((i, g.id, true, false));
            }
            if let LinkTarget::Node(Address::Tag { key, .. }) = &row.target {
                preview::offer(ui, key, &row.tip);
            } else if g.id == "maps" {
                ui.set_item_tooltip(format!("{} · Click opens this scenario with the tag selected", row.tip));
            } else {
                ui.set_item_tooltip(format!("{} · Click previews, double-click keeps, Cmd or middle-click opens a tab", row.tip));
            }
        }
        if g.rows.len() > shown
            && super::controls::ghost(ui, &format!("Show all {}", g.rows.len()), &format!("tag-links-more-{}", g.id))
        {
            st.links_open.insert(g.id);
        }
        let listed = g.rows.iter().map(|r| r.times).sum::<usize>();
        if all && g.count > listed {
            ui.text_disabled(format!("{} more not listed", g.count - listed));
        }
    }
    let Some((i, group, beside, keep)) = open else { return };
    let Some(row) = groups.iter().find(|g| g.id == group).and_then(|g| g.rows.get(i)) else { return };
    open_link(app, address, &row.target, beside, keep, actions);
}

/// A Links row's label: the name, with how many links it stands for.
/// `theme::tree_row` keeps it whole: the field beside it
/// (`attachments[1].type`) shows where it fits after the whole name, and
/// the row's tooltip says both where it does not.
fn link_label(row: &LinkRow) -> String {
    if row.times > 1 { format!("{} \u{d7}{}", row.name, row.times) } else { row.name.clone() }
}

/// Open a Links row: in a tab beside the front one, a kept tab, or the
/// preview tab. An **In maps** row of a tag opens that map's home with the
/// tag (`from`) in its editor; a scenario's opens the map.
fn open_link(app: &mut App, from: &Address, target: &LinkTarget, beside: bool, keep: bool, actions: &mut Vec<Action>) {
    if let (LinkTarget::Node(Address::Map(map)), Address::Tag { key, .. }) = (target, from)
        && key.group.0 != *b"scnr"
    {
        app.leave_home();
        app.frame.tab_open = if keep { TabOpen::Keep } else { TabOpen::Preview };
        actions.push(Action::OpenAsset { asset: from.to_string(), map: Some(map.clone()) });
        return;
    }
    // The open map's own tag, when the row is one.
    let here = match target {
        LinkTarget::Disc { map, tag, .. } if app.browsing().is_none() && app.loaded_map().is_some_and(|m| m.eq_ignore_ascii_case(map)) => {
            Some(TagId(*tag))
        }
        LinkTarget::Node(Address::Tag { key, .. }) if app.browsing().is_none() => {
            tag_api::find_tag(&app.tags, &::workspace::edits::key_text(key))
        }
        _ => None,
    };
    if beside && let Some(id) = here {
        app.open_tag_beside(id);
        return;
    }
    if let Some(id) = here.filter(|_| keep) {
        app.pin_doc(crate::app::Doc::Tag(id));
    }
    app.frame.tab_open = if keep { TabOpen::Keep } else { TabOpen::Preview };
    match target {
        LinkTarget::Disc { map, tag, field } => actions.push(Action::Disc(DiscAction::Open {
            map: map.clone(),
            tag: TagId(*tag),
            field: field.clone(),
        })),
        LinkTarget::Node(Address::Map(map)) => actions.push(Action::SelectMap(map.clone())),
        // A reference or a used-by row goes through the one resolver of
        // deep links (`App::go`), as every other link does.
        LinkTarget::Node(target @ Address::Tag { .. }) => actions.push(Action::Go(Dest::Hop {
            address: target.clone(),
            lens: super::library::editor_lens(target).to_owned(),
        })),
        LinkTarget::Node(target) => actions.push(Action::Go(Dest::Hop { address: target.clone(), lens: "primary".into() })),
    }
}

fn tag_fields(
    ui: &Ui,
    fonts: &Fonts,
    app: &mut App,
    st: &mut TagsUi,
    dialogs: bool,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    in_head: bool,
    actions: &mut Vec<Action>,
) {
    let doc = app.shown_tags();
    let Some(id) = doc.selected else { return };
    let Some(t) = doc.tag(id) else { return };
    if let Access::None(_) = &t.access {
        if let Some(m) = &t.elsewhere
            && crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Show it in {m}", icon::EYE))
        {
            let target = app.disc_index.borrow_mut().index(app).data_home(app, m, t);
            match target {
                Ok(tag) => actions.push(Action::Disc(DiscAction::Open { map: m.clone(), tag, field: None })),
                Err(why) => app.error(why),
            }
        }
        return;
    }
    st.panel.follow(app);
    let doc = app.shown_tags();
    let Some(t) = doc.tag(id) else { return };
    if coverage(doc, id).is_none() {
        // No layout: a structure BSP keeps its own dump; any other tag says
        // so once and offers Bytes, which shows it raw.
        if t.bsp.is_some() {
            if let Some(bytes) = doc.read_source(id, t.address, t.size) {
                theme::panel_body(ui, "##bsp-bytes", || bsp_hex(ui, fonts, bytes));
            }
        } else if super::controls::view_state(
            ui,
            super::controls::ViewState::NoSource,
            NO_LAYOUT.0,
            NO_LAYOUT.1,
            Some(("Open Bytes", "tag-open-bytes")),
        ) && let Some(c) = app.frame.chain.cursor
            && let Some(link) = app.frame.chain.links.get_mut(c)
        {
            link.lens = "bytes".into();
        }
        return;
    }
    if let Some(p) = &st.panel.problem
        && states::error_action(
            ui,
            &crate::app::panel_state::Failure::new("The edit was not made", p),
            "OK",
        )
    {
        st.panel.problem = None;
    }
    // A group with tag views picks one on the page's tabs (its kind tab);
    // a sheet with no tag head draws its own tab bar: Tag data, then its views.
    let shown = fields::rich::tab(t.group, &st.panel.settings.tab);
    if !in_head && let Some(chosen) = fields::rich::tab_bar(ui, t.group, shown) {
        let mut settings = st.panel.settings.clone();
        settings.tab = chosen.to_owned();
        st.panel.set_settings(settings);
    }
    if let Some(view) = fields::rich::tag_view(t.group, shown) {
        if view.id == fields::model_view::ID {
            fields::model_view::draw(ui, app, id, gpu, pictures, &mut st.model);
            st.panel.store(app);
            return;
        }
        // The Clouds tab draws with the app mutable: it edits the tag.
        if view.id == super::clouds_editor::TAB {
            super::clouds_editor::tab(ui, app, id, &mut st.clouds, gpu);
            st.panel.store(app);
            return;
        }
        let mut cx = fields::rich::ViewCx {
            gpu,
            pictures,
            panel: &mut st.panel,
            shader: &mut st.shader,
            fx: &mut st.fx,
        };
        (view.draw)(ui, app, id, &mut cx, actions);
        st.panel.store(app);
        return;
    }
    let scene = if app.browsing().is_none() {
        app.session.scenario()
    } else {
        None
    };
    let issues = if app.browsing().is_some() {
        IssueIndex::empty()
    } else {
        inspector::issues(app)
    };
    let mut resolution = None;
    // A field the navigation names (nav.go, tag.view) is focused once;
    // an element it names (Open alone) is the whole panel.
    let (want, element) = match app.browsing() {
        None => {
            let location = app.nav_location();
            let here = location.tag().filter(|&tag| tag == id);
            (here.zip(location.path), location.element.filter(|_| here.is_some()))
        }
        Some(map) => (
            app.disc.browse_field.as_ref().filter(|(m, t, _)| m.eq_ignore_ascii_case(map) && *t == id)
                .map(|(_, tag, path)| (*tag, path.clone())),
            None,
        ),
    };
    let steps = element
        .as_deref()
        .and_then(|e| tag_api::element_steps(doc, id, e).ok())
        .unwrap_or_default();
    if !steps.is_empty() {
        crumbs(ui, doc, id, &steps, actions);
    }
    let path: Vec<(u32, u32)> = steps.iter().map(|s| (s.field.offset, s.index)).collect();
    st.panel.open_alone = app.browsing().is_none();
    st.panel.dialogs = dialogs;
    let focus = want.as_ref().map(|(tag, path)| (
        app.shown_map_name().or_else(|| app.session.map_name()).unwrap_or_default().to_owned(),
        *tag, path.clone(),
    ));
    if st.focus != focus {
        st.panel.clear_field_focus();
        if let Some((tag, path)) = &want
            && let Ok(field) = tag_api::field_focus(doc, *tag, path)
        {
            st.panel.focus_field(*tag, field);
        }
        st.focus = focus;
    }
    // The one search is the toolbar's, above the path bar (`toolbar`).
    st.drawn.first_row = Some(ui.cursor_screen_pos()[1]);
    // Nothing is pinned over the rows: the header scrolls with them, in
    // the window (docs/apps/studio/tag-editing.md, "Panels on short windows").
    // The field search's results stand beside them (`search`).
    fields::panel_with_marks(
        ui,
        doc,
        id,
        &path,
        &mut st.panel,
        actions,
        fields::PanelRoot::Tags(scene),
        &mut inspector::tag_field_marks(ui, issues, &mut resolution),
    );
    if let Some(action) = resolution {
        app.pairing.requests.push(Request::Apply(action));
    }
    st.panel.store(app);
}

/// The Find well's width on the toolbar.
const FIND_W: f32 = 280.0;

/// Band C of a tag's Tag data (docs/apps/studio/design-standards.md, "The
/// tag document grid"; tag-editing.md, "The tag sheet"), from the edge:
/// **Find a field** (280, its clear inside it; Cmd+F), a divider, the
/// **Changed** chip with the unsaved count and the **Unnamed** chip, a
/// divider, **Compare** (Off, Saved, Disc: `fields::Compare`), and at the
/// right **Open every list** and **Fold every list** where the tag has
/// lists. No hint text. The filters are the tab's; **Unnamed** is the
/// user's, saved with the layout. Where they do not all fit, **Unnamed**
/// and the lists' open and fold go into `⋯` at the right. Compare
/// keeps its own line where needed.
pub(in crate::ui) fn toolbar(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, width: f32) -> f32 {
    let mut settings = st.panel.settings.clone();
    let lists = st.panel.expandable(id);
    let [x0, y0] = ui.cursor_screen_pos();
    let h = theme::control_h();
    let find = super::interact::find_asked(super::interact::Panel::TagData);
    let hint = format!("Find a field  {}", keys::keys("find"));
    let room = width - grid::EDGE;
    let editable = app.shown_tags().tag(id).is_some_and(|t| t.access == Access::Edit) && app.browsing().is_none();
    let unsaved = if editable { changes::unsaved(app, &mut st.changes, id) } else { 0 };
    let changed = match unsaved {
        n if n > 0 && n != super::controls::UNCOUNTED => format!("Changed {n}"),
        _ => "Changed".to_owned(),
    };
    let labels: Vec<&str> = fields::Compare::ALL.iter().map(|c| c.label()).collect();
    let owned: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
    let divider_w = 2.0 * grid::GAP + 1.0;
    let changed_w = super::controls::filter_chip_width(ui, None, &changed);
    let compare_w = ui.calc_text_size("Compare:")[0] + 3.0 * grid::GAP + super::controls::segmented_width(ui, &owned);
    let rest_w = grid::GAP
        + super::controls::filter_chip_width(ui, None, "Unnamed")
        + divider_w
        + compare_w
        + if lists { grid::GAP + 2.0 * h + theme::TIGHT } else { 0.0 };
    let folded = FIND_W.min(room * 0.5) + divider_w + changed_w + rest_w > room;
    let available = room - divider_w - changed_w - 2.0 * grid::GAP - h;
    let wrap = folded && available < 140.0 + compare_w;
    let find_w = if folded {
        FIND_W.min(available - if wrap { 0.0 } else { compare_w }).max(72.0)
    } else {
        FIND_W.min((room * 0.5).max(160.0))
    };
    crate::theme::search_focus(ui, "##field-search", &hint, &mut settings.search, find_w, find);
    let divider = |ui: &Ui| {
        ui.same_line_with_spacing(0.0, grid::GAP);
        let [x, y] = ui.cursor_screen_pos();
        theme::paint().add_line([x, y + 4.0], [x, y + h - 4.0], theme::LINE).build();
        ui.dummy([1.0, h]);
        ui.same_line_with_spacing(0.0, grid::GAP);
    };
    divider(ui);
    if super::controls::filter_chip(ui, None, &changed, "filter-changed", settings.changed) {
        settings.changed = !settings.changed;
    }
    ui.set_item_tooltip("Only the fields that differ from the saved tag, lists included");
    let mut expand = None;
    if folded {
        let right = x0 + width - grid::EDGE;
        ui.set_cursor_screen_pos([right - h, y0]);
        let menu = "##tag-toolbar-menu";
        if theme::inset_dots(ui, "##tag-toolbar-more", "Field and list visibility", h) {
            super::controls::open_popup_below(ui, menu);
        }
        if let Some(_popup) = super::controls::begin_popup_below(ui, menu) {
            if theme::menu_item(ui, "Show unnamed fields", None, settings.unnamed, None) {
                settings.unnamed = !settings.unnamed;
            }
            if theme::menu_item(ui, "Show changed fields only", None, settings.changed, None) {
                settings.changed = !settings.changed;
            }
            if lists {
                ui.separator();
                if theme::menu_item(ui, "Open every list", None, false, None) {
                    expand = Some(fields::form::Expand::All);
                }
                if theme::menu_item(ui, "Fold every list", None, false, None) {
                    expand = Some(fields::form::Expand::None);
                }
            }
        }
        ui.set_cursor_screen_pos(if wrap { [x0, y0 + grid::TOOLBAR_H] } else { [right - h - grid::GAP - compare_w, y0] });
    } else {
        ui.same_line_with_spacing(0.0, grid::GAP);
        if super::controls::filter_chip(ui, None, "Unnamed", "filter-unnamed", settings.unnamed) {
            settings.unnamed = !settings.unnamed;
        }
        ui.set_item_tooltip("Show unnamed fields and padding");
        divider(ui);
    }
    let on = fields::Compare::ALL.iter().position(|c| *c == settings.compare).unwrap_or(0);
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + grid::GAP, y]);
    ui.align_text_to_frame_padding();
    ui.text_disabled("Compare:");
    ui.same_line_with_spacing(0.0, grid::GAP);
    if let Some(i) = super::controls::segmented(ui, &labels, "tag-compare", on) {
        settings.compare = fields::Compare::ALL[i];
    }
    theme::paint().add_rect([x + 0.5, y + 0.5], [x + compare_w - 0.5, y + h - 0.5], theme::LINE).rounding(theme::control_r(0.0)).build();
    // At the right edge: the lists' open and fold.
    if lists && !folded {
        let right = x0 + width - grid::EDGE;
        ui.set_cursor_screen_pos([right - 2.0 * h - theme::TIGHT, y0]);
        if theme::chevron_button(ui, "tag-expand-all", "Open every list", theme::Chevron::Down) {
            expand = Some(fields::form::Expand::All);
        }
        ui.same_line_with_spacing(0.0, theme::TIGHT);
        if theme::chevron_button(ui, "tag-collapse-all", "Fold every list", theme::Chevron::Up) {
            expand = Some(fields::form::Expand::None);
        }
    }
    if let Some(what) = expand {
        st.panel.apply_expand(id, &mut settings, what);
    }
    st.panel.set_settings(settings);
    if wrap { grid::TOOLBAR_H } else { 0.0 }
}

fn resource_list(ui: &Ui, doc: &TagDoc, id: TagId) {
    match tag_api::resources(doc, id) {
        Ok(res) => {
            let data = res["data"].as_array();
            let raw = res["raw"].as_array();
            if data.is_none_or(|a| a.is_empty()) && raw.is_none_or(|a| a.is_empty()) {
                ui.text_disabled("No resource descriptors found in this tag's layout.");
            }
            for d in data.into_iter().flatten().take(32) {
                ui.text_wrapped(format!("Data: {} · {} bytes", d["path"].as_str().unwrap_or(""), d["size"]));
            }
            for r in raw.into_iter().flatten().take(32) {
                let size = r["size"].as_u64().map_or_else(|| "size not in the tag".to_owned(), |n| format!("{n} bytes"));
                ui.text_wrapped(format!("Raw: {} · {} +{:#x} · {size}", r["path"].as_str().unwrap_or(""), r["file"].as_str().unwrap_or(""), r["offset"].as_u64().unwrap_or_default()));
            }
            if res["truncated"] == true || data.is_some_and(|a| a.len() > 32) || raw.is_some_and(|a| a.len() > 32) {
                ui.text_disabled("More resources are not listed here.");
            }
        }
        Err(why) => ui.text_disabled(format!("Resources unavailable: {why}")),
    }

}

/// The breadcrumbs over an element shown alone: the tag, then each list
/// step; a click returns there.
fn crumbs(
    ui: &Ui,
    doc: &TagDoc,
    id: TagId,
    steps: &[tag_api::ElementStep],
    actions: &mut Vec<Action>,
) {
    let all = fields::row::breadcrumbs(doc, id, steps);
    let last = all.len() - 1;
    if let Some(t) = doc.tag(id) {
        theme::type_glyph::lead(ui, theme::type_glyph::tag(t.group));
    }
    for (k, (text, element)) in all.into_iter().enumerate() {
        if k > 0 {
            crate::ui::controls::crumb_separator(ui);
        }
        if k == last {
            ui.text(text);
        } else if crate::ui::controls::ghost(ui, &text, &format!("crumb{k}")) {
            actions.push(Action::Navigate(NavAction::Go {
                tag: id,
                path: None,
                element,
            }));
        }
    }
}

struct TagHeader<'a> {
    name: String,
    kind: String,
    path: Option<&'a str>,
    unsaved: Option<String>,
    browsed: Option<String>,
    bsp: Option<String>,
    shared: Option<String>,
    link: Option<fields::Link>,
    access: &'a Access,
}

impl<'a> TagHeader<'a> {
    fn new(app: &App, tag: &'a TagEntry) -> Self {
        let doc = app.shown_tags();
        Self {
            name: tag_api::display_name(doc, tag.id),
            kind: fields::row::kind_words(doc, tag.group),
            path: tag_api::path_leaf(&tag.name).map(|_| tag.name.as_str()),
            unsaved: fields::row::unsaved_words(fields::row::unsaved(doc, tag.id)),
            browsed: app.browsing().map(str::to_owned),
            bsp: tag_tree::bsp_label(tag),
            shared: app.tag_shared_note(tag.id),
            link: (app.browsing().is_none() && tag.access == Access::Edit)
                .then(|| fields::Link::of(app)),
            access: &tag.access,
        }
    }

    /// Keep the established `tag.view` facts and order independent of the layout.
    fn probe_lines(&self) -> Vec<String> {
        let path = self.path.unwrap_or(&self.name);
        let mut lines = vec![
            format!("{}  {}", self.kind, self.name),
            self.unsaved
                .as_ref()
                .map_or_else(|| path.to_owned(), |edits| format!("{path} · {edits}")),
        ];
        if let Some(map) = &self.browsed {
            lines.push(format!("in {map}, browsed"));
        }
        lines.extend(self.bsp.iter().chain(&self.shared).cloned());
        if let Some(link) = self.link {
            lines.extend(link_lines(link).iter().map(|line| (*line).to_owned()));
        }
        match self.access {
            Access::Edit => {}
            Access::Read(why) => lines.push(format!("Read-only: {why}.")),
            Access::None(why) => lines.push(format!("{why}.")),
        }
        lines
    }
}

/// How a change reaches the game, by the game link: saved with the map,
/// waiting in Pending, or sent as it is made (with what an unmarked field
/// means).
pub(crate) fn link_lines(link: fields::Link) -> &'static [&'static str] {
    match link {
        fields::Link::Off => &["Changes are saved with the map."],
        fields::Link::Viewing => {
            &["Game connected, viewing. Changes wait in Patches until you turn Edit on."]
        }
        fields::Link::Editing => &[
            "Game connected. Changes are sent as you make them.",
            "Fields with no mark are sent at once; when the game reads them is not known. \
             Reload the map to be sure.",
        ],
    }
}

/// The layout's coverage, in the tooltip of the head menu's facts line: how many
/// of its fields have names. None without a layout.
pub(crate) fn coverage(doc: &TagDoc, id: TagId) -> Option<String> {
    let layout = doc.layout(id)?;
    let c = layout.coverage();
    Some(format!(
        "layout {}: {} named fields, {} by offset",
        layout.name, c.named_fields, c.unnamed_fields
    ))
}

/// The header's facts for `tag.view`.
pub(crate) fn header(app: &App, id: TagId) -> Vec<String> {
    let doc = app.shown_tags();
    let Some(t) = doc.tag(id) else {
        return Vec::new();
    };
    TagHeader::new(app, t).probe_lines()
}

fn import_button(ui: &Ui, target: Option<TagId>, dialogs: bool, actions: &mut Vec<Action>) {
    let label = match target {
        Some(_) => format!("{} Import over this tag...##tag-import", icon::FOLDER_OPEN),
        None => format!("{} Import tags...##tag-import", icon::FOLDER_OPEN),
    };
    if crate::theme::ButtonKind::Secondary.draw(ui, label)
        && let Some(path) = import_dialog(dialogs)
    {
        actions.push(Action::TagImport {
            path,
            options: ImportOptions {
                target,
                skip_missing: false,
            },
        });
    }
    ui.set_item_tooltip(match target {
        Some(_) => "Replace this tag from a bundle",
        None => "Replace matching tags from a bundle",
    });
}

pub(crate) fn export_dialog(dialogs: bool, t: &TagEntry) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Export a tag")
        .add_filter("Tag bundle", &[tag_bundle::EXTENSION])
        .set_file_name(tag_bundle::default_file_name(&group_text(t.group), &t.name))
        .save_file()
}

pub(crate) fn import_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Import a tag bundle")
        .add_filter("Tag bundle", &[tag_bundle::EXTENSION])
        .pick_file()
}

/// The selected tag's data and raw resources, a bitmap's preview, and a
/// sound's permutations.
fn data(
    ui: &Ui,
    app: &App,
    id: TagId,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    actions: &mut Vec<Action>,
) {
    let doc = app.shown_tags();
    let Some(t) = doc.tag(id) else { return };
    let Ok(res) = tag_api::resources(doc, id) else {
        return;
    };
    let data = res["data"].as_array().cloned().unwrap_or_default();
    let raw = res["raw"].as_array().cloned().unwrap_or_default();
    let is_bitmap = &t.group.0 == b"bitm";
    if data.is_empty() && raw.is_empty() && !is_bitmap {
        return;
    }
    if !theme::fold(ui, format!("{} Data and resources##tag-data", icon::LAYERS), true) {
        return;
    }
    if is_bitmap {
        match app.tag_picture(id) {
            Some(Ok(pic)) => {
                if let Some(tex) = pictures.picture(gpu, &format!("tag-{:x}", id.0), pic) {
                    let w = ui.content_region_avail()[0].max(64.0);
                    let scale = (w / pic.width.max(1) as f32).min(1.0);
                    super::controls::media_image(ui, tex, [pic.width as f32 * scale, pic.height as f32 * scale]);
                }
                ui.text_disabled(format!("image 0: {} x {}", pic.width, pic.height));
            }
            Some(Err(e)) => ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT)),
            None => {
                if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Preview##tag-preview", icon::EYE)) {
                    actions.push(Action::TagPreview(id));
                }
            }
        }
    }
    for d in data.iter().take(RESOURCES_SHOWN) {
        ui.text_disabled(format!(
            "data  {}  {} bytes",
            d["path"].as_str().unwrap_or_default(),
            d["size"]
        ));
    }
    for r in raw.iter().take(RESOURCES_SHOWN) {
        let size = match r["size"].as_u64() {
            Some(n) => format!("{n} bytes"),
            None => "size not in the tag".to_owned(),
        };
        ui.text_disabled(format!(
            "raw  {}  {} +{:#x}  {size}",
            r["path"].as_str().unwrap_or_default(),
            r["file"].as_str().unwrap_or_default(),
            r["offset"].as_u64().unwrap_or_default(),
        ));
    }
    if data.len() > RESOURCES_SHOWN || raw.len() > RESOURCES_SHOWN || res["truncated"] == true {
        ui.text_disabled("More are not listed here");
    }
    ui.separator();
}

/// The Bytes lens (docs/apps/studio/bytes-lens.md): the field tree, the
/// hex grid and the inspector (`super::bytes_view`), sharing the selected
/// row with Tag data; below the inspector the row's details and the tag's
/// data and resources, each a folding header.
pub fn hex(
    ui: &Ui,
    app: &App,
    st: &mut TagsUi,
    fonts: &Fonts,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    actions: &mut Vec<Action>,
) {
    let doc = app.shown_tags();
    let Some(id) = doc.selected else {
        states::stale_line(ui, "Select a tag to see its bytes");
        return;
    };
    if let Some(t) = doc.tag(id)
        && t.bsp.is_some()
        && doc.layout(id).is_none()
        && let Some(bytes) = doc.read_source(id, t.address, t.size)
    {
        bsp_hex(ui, fonts, bytes);
        return;
    }
    st.bytes.sync(doc, id, &mut st.panel);
    let panel = &st.panel;
    super::bytes_view::draw(ui, app, &mut st.bytes, id, fonts, actions, |actions| {
        if let Some(r) = panel.selected_row(doc, id) {
            field_details(ui, doc, id, &r, fonts, actions);
        }
        data(ui, app, id, gpu, pictures, actions);
    });
}

/// Field details: the label, description, type and unit, the file's
/// value with **Reset to file value** when it differs, when a change takes
/// effect and why it is read-only; then, folded, the developer facts.
fn field_details(
    ui: &Ui,
    doc: &TagDoc,
    id: TagId,
    r: &fields::Row,
    fonts: &Fonts,
    actions: &mut Vec<Action>,
) {
    if !theme::fold(ui, "Field details##tag-field", true) {
        return;
    }
    let f = r.field;
    let width = f.kind.width();
    let bold = ui.push_font(fonts.bold);
    ui.text(&r.label);
    bold.pop();
    if let Some(text) = f.doc.as_deref().filter(|s| !s.is_empty()) {
        ui.text_wrapped(text);
    }
    ui.text_disabled(match r.unit {
        Some(unit) => format!("{}, in {unit}", r.type_words),
        None => r.type_words.to_owned(),
    });
    if r.edited
        && let Some(file) = file_value(doc, id, r)
    {
        ui.text(format!("In the file: {file}"));
        if r.read_only.is_none() {
            ui.same_line();
            if crate::ui::controls::ghost(ui, "Reset to file value", "reset")
                && let Ok(Some(write)) = tag_api::reset(doc, id, &r.path)
            {
                actions.push(Action::Tag(write));
                actions.push(Action::Tag(TagAction::Seal));
            }
        }
    }
    // A new element has no file value to go back to.
    if r.edited
        && let Err(why) = doc.element_origin(id, r.address - r.field.offset)
    {
        ui.text_disabled(why);
    }
    ui.text_wrapped(format!("{} {}", r.effect.sentence(), r.why));
    if let Some(why) = r.read_only {
        ui.text_colored(theme::WARN, why);
    }
    let Some(_dev) = crate::theme::tree_node(ui, "tag-field-dev", "Developer details", dear_imgui_rs::TreeNodeFlags::empty())
    else {
        return;
    };
    ui.text_disabled(format!("Field path: {}", r.path));
    ui.text_disabled(format!(
        "Offset +{:#x}, {width} bytes, {}",
        f.offset,
        f.kind.label()
    ));
    ui.text_disabled(format!("Address {:#010x}", r.address));
    if let Some(b) = doc.read(id, r.address, width.min(64)) {
        ui.text_disabled(format!("Bytes {}", fields::hex(&b)));
    }
    if !f.meaning.is_empty() {
        ui.text_wrapped(format!("Evidence: {}", f.meaning));
    }
}

/// A changed field's value in the loaded file, as tag.read writes it.
fn file_value(doc: &TagDoc, id: TagId, r: &fields::Row) -> Option<String> {
    let f = r.field;
    if matches!(f.kind, tags::registry::Kind::Block(_) | tags::registry::Kind::Data) {
        return None;
    }
    // Its own element's, wherever list edits moved it
    // (`TagDoc::element_origin`).
    let at = r.address - f.offset;
    let file = doc.read_origin(id, at, f.offset, f.kind.width()).ok().flatten()?;
    if let Some((name, _)) = crate::app::disc_values::reference_display(doc, &f.kind, file) {
        return Some(name);
    }
    Some(match tag_api::value_of(doc, id, at, f, file) {
        serde_json::Value::String(text) => text,
        other => other.to_string(),
    })
}

fn bsp_hex(ui: &Ui, fonts: &Fonts, bytes: &[u8]) {
    let _mono = ui.push_font(fonts.code);
    clipped_rows(ui, bytes.len().div_ceil(16), |i| {
        let at = i * 16;
        let row = &bytes[at..(at + 16).min(bytes.len())];
        ui.text(format!("{at:08x}  {}", fields::hex(row)));
    });
}

#[cfg(test)]
mod related_tests {
    use super::related_path;

    #[test]
    fn a_tag_is_related_by_its_leaf_its_extensions_and_its_folder() {
        let scenery = "objects\\multi\\flag_base\\flag_base";
        // The model, the bitmaps and the shader of the same object.
        assert!(related_path(scenery, "objects\\multi\\flag_base\\flag_base"));
        assert!(related_path(scenery, "objects\\multi\\flag_base\\bitmaps\\flag_base_bump"));
        assert!(related_path(scenery, "shaders\\multi\\FLAG_BASE"));
        assert!(related_path(scenery, "objects\\multi\\flag_base\\flag_stand"));
        // Another object, and a name that only starts the same.
        assert!(!related_path(scenery, "objects\\multi\\ball\\ball"));
        assert!(!related_path(scenery, "objects\\multi\\flag_baseline\\x"));
        // A tag at the root has no folder to share.
        assert!(!related_path("flag", "other"));
        assert!(related_path("flag", "flag_illum"));
    }
}
