//! The Tags tool's field and resource windows: the Bench's tag sheet (its
//! path row, edit line, Links and the form) and its Bytes lens. Actions go through the same navigation and
//! editing commands as the scene inspector.
use std::{collections::{HashMap, HashSet}, path::PathBuf};

use dear_imgui_rs::{ListClipper, Ui};
use editor_core::tag_bundle;
use map::{FourCC, TagId};
use serde_json::Value;
use tags::repo::TagKey;

use crate::app::tag_bundle::{ExportOptions, ImportOptions};
use crate::app::tag_doc::{Access, TagDoc, TagEntry};
use crate::app::frame::{Link, Scope, TabOpen};
use crate::app::graph::Address;
use crate::app::tag_tree;
use crate::app::disc::DiscAction;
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
pub(super) mod preview;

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
    opening_for_edit: Option<EditScope>,
    /// The folded lists' facts for the tag in front (`more`).
    more: Option<MoreFacts>,
}

struct EditScope {
    key: TagKey,
    package: String,
    map: String,
    scope: Scope,
}

impl TagsUi {
    /// The user has chosen where this tag's edits go on the open map (a
    /// level scope, or every map), not just been handed the default.
    pub(super) fn scope_chosen(&self, key: &TagKey, package: &str, map: Option<&str>) -> bool {
        self.scopes.get(&(key.clone(), package.to_owned())).is_some_and(|scope| {
            matches!(scope, Scope::Everywhere) || matches!(scope, Scope::Level(m) if map == Some(m.as_str()))
        })
    }

    /// The scope chip's click: the link in front takes `scope`, and the
    /// tag keeps it for the package while the map is open.
    fn set_scope(&mut self, app: &mut App, key: &TagKey, scope: Scope) {
        let address = Address::tag(key);
        if let Some(link) = app.frame.chain.cursor.and_then(|i| app.frame.chain.links.get_mut(i))
            && link.address == address
        {
            link.scope = scope.clone();
        }
        self.scopes.insert((key.clone(), app.patch_package(None)), scope);
    }

    /// A scope chosen for this tag before (the chip, **Edit in a map**)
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

    /// An edit from a read-only browse opens a writable source through
    /// the normal document flow. Install its explicit scope once it opens.
    pub(super) fn follow_edit_scope(&mut self, app: &mut App) {
        let Some(edit) = self.opening_for_edit.take() else { return };
        let text = ::workspace::edits::key_text(&edit.key);
        if app.pending().is_some_and(|action| {
            matches!(action, Action::OpenFields { asset, .. } if asset == &format!("tag:{text}"))
        }) {
            self.opening_for_edit = Some(edit);
            return;
        }
        let ready = app.loaded_map() == Some(edit.map.as_str())
            && app.browsing().is_none()
            && tag_api::find_tag(app.shown_tags(), &text).is_some_and(|id| {
                app.shown_tags().selected == Some(id)
                    && app.shown_tags().tag(id).is_some_and(|t| t.access == Access::Edit)
            });
        if ready {
            self.confirm_scope(app, edit);
        }
    }

    fn confirm_scope(&mut self, app: &mut App, edit: EditScope) {
        let address = Address::tag(&edit.key);
        app.frame.chain.open(Link {
            address,
            lens: "fields".into(),
            selection: None,
            scope: edit.scope.clone(),
        });
        self.scopes.insert((edit.key, edit.package), edit.scope);
    }
}

/// The sheet's first row (docs/apps/studio/tag-editing.md, "The tag
/// sheet"): where edits to the tag go, in words, and the scope chip that
/// switches it. **Editing inside <map>** is the open map alone; **Editing
/// in n maps** is every map that uses the tag. A map browsed without
/// being open reads **Viewing in <map>** with **Edit in a map** beside it.
/// A tag this map may not write says nothing here: the status line under
/// it has **Read only** and the reason.
fn edit_line(ui: &Ui, app: &mut App, st: &mut TagsUi, key: &TagKey, access: &Access, actions: &mut Vec<Action>) {
    if let Some(map) = app.browsing().map(str::to_owned) {
        ui.align_text_to_frame_padding();
        ui.text_disabled(format!("Viewing in {map}"));
        edit_elsewhere(ui, app, st, key, true, actions);
        return;
    }
    if *access != Access::Edit {
        return;
    }
    let address = Address::tag(key);
    let Some(scope) = app.frame.chain.current().filter(|l| l.address == address).map(|l| l.scope.clone()) else {
        return;
    };
    let text = match &scope {
        Scope::Level(m) => format!("Editing inside {m}"),
        Scope::Everywhere => match app.index().ok().and_then(|ix| ix.reach(&address)).map(|m| m.len()) {
            Some(1) => "Editing in 1 map".to_owned(),
            Some(n) => format!("Editing in {n} maps"),
            None => "Editing in every map that uses it".to_owned(),
        },
    };
    ui.align_text_to_frame_padding();
    ui.text(&text);
    ui.same_line();
    scope_chip(ui, app, st, key, scope);
}

/// The edit scope chip of [`edit_line`]: **This map** or **All maps**,
/// what it means in its tooltip, and a click switches it; then **This map
/// only** or **Only in <map>** for a tag one map alone holds.
fn scope_chip(ui: &Ui, app: &mut App, st: &mut TagsUi, key: &TagKey, scope: Scope) {
    let address = Address::tag(key);
    let package = app.patch_package(None);
    let here = app.loaded_map().map(str::to_owned);
    let maps = match app.index().ok().and_then(|ix| ix.reach(&address)).map(|m| m.len()) {
        Some(1) => "1 map".to_owned(),
        Some(n) => format!("{n} maps"),
        None => "the maps".to_owned(),
    };
    let (glyph, next, tip) = match (&scope, &here) {
        (Scope::Level(m), _) => (
            icon::MAP,
            Some(Scope::Everywhere),
            format!(
                "This map: edits to this tag apply to {m} only. They are kept in {package} as a patch for {m}.\n\
                 Click to apply them to every map that uses the tag ({maps})."
            ),
        ),
        (Scope::Everywhere, Some(m)) => (
            icon::LAYERS,
            Some(Scope::Level(m.clone())),
            format!(
                "All maps: edits to this tag apply to every map that uses it ({maps}). They are kept in {package}.\n\
                 Click to apply them to {m} only."
            ),
        ),
        (Scope::Everywhere, None) => (
            icon::LAYERS,
            None,
            format!("All maps: edits to this tag apply to every map that uses it ({maps}). They are kept in {package}."),
        ),
    };
    let on = matches!(scope, Scope::Everywhere);
    let clicked = super::controls::filter_chip(ui, Some((glyph, theme::DIM)), scope.label(), "tag-scope", on);
    ui.set_item_tooltip(&tip);
    if clicked && let Some(next) = next {
        st.set_scope(app, key, next);
    }
    // A tag one map alone holds says so: an edit reaches that map only,
    // whatever the scope.
    if let Some(text) = app.sharing_text(key, here.as_deref()).filter(|t| !t.starts_with("shared")) {
        let label = if text == "This map only" { text } else { format!("Only in {}", &text["only in ".len()..]) };
        ui.same_line_with_spacing(0.0, 4.0);
        // The head's two asks stand at the right: the mark shows while it clears them.
        if ui.content_region_avail()[0] < theme::caption_width(ui, &label) + 2.0 * theme::BADGE_PAD + 180.0 {
            ui.new_line();
            return;
        }
        theme::badge(ui, theme::DIM, &label);
        ui.set_item_tooltip("No other map holds this tag: editing it changes this map alone. Bringing it into another map copies it there.");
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
/// stands beside the form instead of over it.
const WIDE: f32 = 760.0;
/// The aside's width on a wide sheet before it is dragged: its least and most.
const ASIDE: (f32, f32) = (240.0, 340.0);
/// A dragged aside's floor, and the form's beside it.
const ASIDE_MIN: f32 = 200.0;
const FORM_MIN: f32 = 380.0;
/// The grip between the form and the aside.
const GRIP: f32 = 8.0;

/// The form and the aside side by side with a grip between them. Each
/// takes the whole height left in the panel and scrolls on its own (one
/// point short of it, so the panel itself never scrolls): `body` draws
/// pane 0, `left` wide, then pane 1 in the rest. The aside's width while
/// the grip is dragged.
fn form_and_aside(ui: &Ui, left: f32, mut body: impl FnMut(usize)) -> Option<f32> {
    let height = (ui.content_region_avail()[1] - 1.0).max(ui.text_line_height_with_spacing() * 8.0);
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    ui.child_window("##tag-form").size([left, height]).build(ui, || body(0));
    ui.same_line_with_spacing(0.0, 0.0);
    ui.invisible_button("##tag-aside-grip", [GRIP, height]);
    let active = ui.is_item_active();
    let hot = active || ui.is_item_hovered();
    if hot {
        ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
    }
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    let x = ((min[0] + max[0]) * 0.5).round();
    theme::splitter_line(&ui.get_window_draw_list(), [x, min[1]], [x, max[1]], hot, active);
    let dragged = (active && ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left))
        .then(|| right - ui.io().mouse_pos()[0] - GRIP * 0.5);
    ui.same_line_with_spacing(0.0, 0.0);
    ui.child_window("##tag-aside").size([0.0, height]).build(ui, || body(1));
    dragged
}

/// The selected tag's sheet (docs/apps/studio/tag-editing.md, "The tag
/// sheet"). The Bench head names the tag with its type chip; the sheet
/// goes on with the path row (the path cut in the middle, Copy, the size,
/// the group's own editor and **Tag**), the edit line (where edits go and
/// the scope chip), a status line only when the tag is not plainly
/// editable, then the form, editable at once. A
/// wide sheet puts the preview, Links and the history beside the form; a
/// narrow one stacks the preview and Links above it and the history under
/// it. Export, import and favourites are on the **Tag** menu. A group with
/// a tag view shows its tab too (`fields::rich`), drawn with the GPU for
/// its pictures.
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
    let doc = app.shown_tags();
    let Some(id) = doc.selected else {
        states::panel(ui, app, Panel::Inspector);
        if app.browsing().is_none() && doc.is_open() {
            import_button(ui, None, dialogs, actions);
        }
        return;
    };
    let Some(t) = doc.tag(id).cloned() else { return };
    let heading = TagHeader::new(app, &t);
    st.header = heading.probe_lines();
    let key = TagKey::new(t.group, &t.name);
    let address = Address::tag(&key);
    if t.access == Access::Edit && app.browsing().is_none() {
        st.keep_scope(app, &key);
    }
    path_row(ui, app, st, &t, &heading, &address, dialogs, actions);
    edit_line(ui, app, st, &key, &t.access, actions);
    heading.draw_status(ui);
    if t.access != Access::Edit && app.browsing().is_none() {
        edit_elsewhere(ui, app, st, &key, false, actions);
    }
    let width = ui.content_region_avail()[0];
    let sound = matches!(&t.group.0, b"snd!" | b"lsnd");
    if width >= WIDE && app.frame.widths.links_hidden {
        // The aside is folded away: the form has the sheet.
        let x = ui.cursor_pos()[0] + width - theme::control_h();
        ui.set_cursor_pos([x, ui.cursor_pos()[1]]);
        if theme::chevron_button(ui, "tag-aside-show", "Show the preview and Links", theme::Chevron::Left) {
            app.frame.widths.links_hidden = false;
        }
        tag_fields(ui, fonts, app, st, dialogs, gpu, pictures, actions);
    } else if width >= WIDE {
        // The aside keeps the width it was dragged to (`Frame::widths`).
        let most = (width - FORM_MIN - GRIP).max(ASIDE_MIN);
        let aside_w = app.frame.widths.links.unwrap_or((width * 0.26).clamp(ASIDE.0, ASIDE.1)).clamp(ASIDE_MIN, most);
        let mut fold = false;
        let dragged = form_and_aside(ui, width - aside_w - GRIP, |pane| {
            if pane == 0 {
                tag_fields(ui, fonts, app, st, dialogs, gpu, pictures, actions);
                return;
            }
            let edge = ui.content_region_avail()[0];
            ui.set_cursor_pos([ui.cursor_pos()[0] + edge - theme::control_h(), ui.cursor_pos()[1]]);
            if theme::chevron_button(ui, "tag-aside-hide", "Fold the preview and Links away", theme::Chevron::Right) {
                fold = true;
            }
            let well = preview::Visual::well_height(edge);
            st.visual.draw_in_well(ui, app, &key, gpu, pictures, "tag-form", well);
            if sound {
                st.sound.draw(ui, app, id, t.group.0 == *b"lsnd");
            }
            links(ui, app, st, &address, t.id, LINK_ROWS.0, actions);
            more(ui, app, st, &t, actions);
        });
        if let Some(w) = dragged {
            app.frame.widths.links = Some(w.clamp(ASIDE_MIN, most));
        }
        if fold {
            app.frame.widths.links_hidden = true;
        }
    } else {
        let well = preview::Visual::well_height(ui.content_region_avail()[0]);
        st.visual.draw_in_well(ui, app, &key, gpu, pictures, "tag-form", well);
        if sound {
            st.sound.draw(ui, app, id, t.group.0 == *b"lsnd");
        }
        links(ui, app, st, &address, t.id, LINK_ROWS.1, actions);
        theme::section_gap(ui);
        tag_fields(ui, fonts, app, st, dialogs, gpu, pictures, actions);
        ui.spacing();
        more(ui, app, st, &t, actions);
    }
}

/// The sheet's first row: the path cut in the middle (the whole path its
/// tooltip) with Copy, then the size, the unsaved count and the BSP; at
/// the right the group's own editor and **Tag**.
#[allow(clippy::too_many_arguments)]
fn path_row(
    ui: &Ui,
    app: &mut App,
    st: &mut TagsUi,
    t: &TagEntry,
    heading: &TagHeader<'_>,
    address: &Address,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    let path = heading.path.unwrap_or(&t.name).to_owned();
    let mut facts = vec![crate::app::map_tags::size_text(t.size)];
    facts.extend(heading.unsaved.iter().chain(&heading.bsp).cloned());
    let facts = facts.join(" \u{b7} ");
    let spacing = ui.clone_style().item_spacing()[0];
    let reserve = actions_width(ui, app, t);
    let copy_w = theme::control_h();
    let facts_w = ui.calc_text_size(&facts)[0];
    let room = (ui.content_region_avail()[0] - reserve - copy_w - facts_w - 3.0 * spacing).max(60.0);
    ui.align_text_to_frame_padding();
    let shown = theme::fit_middle(ui, &path, room);
    super::controls::readout(ui, &shown, Some(theme::DIM));
    ui.set_item_tooltip(&path);
    ui.same_line();
    if theme::icon_button(ui, icon::COPY, "tag-path-copy", "Copy the path", false) {
        super::interact::set_system_text(ui, &path);
    }
    ui.same_line();
    ui.align_text_to_frame_padding();
    ui.text_disabled(&facts);
    // The developer facts: the datum, the address and the layout's coverage.
    let mut dev = format!("Datum {:#010x}, at {:#010x}, {} bytes", t.id.0, t.address, t.size);
    if let Some(line) = coverage(app.shown_tags(), t.id) {
        dev = format!("{dev} \u{b7} {line}");
    }
    ui.set_item_tooltip(dev);
    let editor = app.browsing().is_none();
    tag_actions(ui, app, st, t, address, editor, dialogs, actions);
}

/// What the sheet's folded lists hold for the tag in front, read once a
/// tag and package set.
struct MoreFacts {
    key: (TagId, Option<String>, usize),
    history: Vec<crate::app::mods::ChangedBy>,
    resources: bool,
}

/// Under the form or the aside: History and Resources, lists that fold. A
/// list with nothing in it is not drawn; the datum and the address are in
/// the size's tooltip on the path row.
fn more(ui: &Ui, app: &mut App, st: &mut TagsUi, t: &TagEntry, actions: &mut Vec<Action>) {
    let set = app.package_set();
    let map = app.shown_map_name().or_else(|| app.session.map_name()).map(str::to_owned);
    let key = (t.id, map.clone(), std::sync::Arc::as_ptr(&set) as usize);
    if st.more.as_ref().is_none_or(|m| m.key != key) {
        let history = if t.name.starts_with('#') {
            Vec::new()
        } else {
            crate::app::mods::changed_by(&set, &TagKey::new(t.group, t.name.clone()), map.as_deref(), None)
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
        let edit_map = if app.browsing().is_none() { app.session.map_name() } else { None };
        inspector::changed_by_rows(ui, &t.name, t.group, &facts.history, edit_map, actions);
        if crate::ui::controls::ghost(ui, "Open project history", "open-project-history") {
            actions.push(Action::HistoryWindow(true));
        }
    }
    if facts.resources
        && let Some(_resources) = crate::theme::tree_node(ui, "tag-resources", "Resources", dear_imgui_rs::TreeNodeFlags::empty())
    {
        resource_list(ui, app.shown_tags(), t.id);
    }
}

/// The right end of the path row: the group's own editor, then **Tag**
/// (favourite, export with its options, import over this tag).
#[allow(clippy::too_many_arguments)]
fn tag_actions(
    ui: &Ui,
    app: &mut App,
    st: &mut TagsUi,
    t: &TagEntry,
    address: &Address,
    editor: bool,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    let style = ui.clone_style();
    let more = "Tag";
    let width = actions_width(ui, app, t);
    let label = dedicated_label(t.group).filter(|_| !editor_in_front(app));
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let last = ui.item_rect_max()[0];
    if last + style.item_spacing()[0] + width <= right {
        ui.same_line_with_pos(ui.content_region_avail()[0] + ui.cursor_pos()[0] - width + style.item_spacing()[0]);
    }
    if let Some(label) = label {
        dedicated_editor(ui, app, address, label, editor, actions);
        ui.same_line();
    }
    let Some(_menu) = super::controls::menu(ui, more, "tag-more", "Favourite, export and import") else {
        return;
    };
    let pinned = app.tag_is_favourite(t.id);
    if ui.selectable_config(if pinned { "Remove favourite" } else { "Add favourite" }).build() {
        actions.push(Action::Disc(DiscAction::Favourite { tag: t.id, on: !pinned }));
    }
    if app.shown_tags().layout(t.id).is_some() {
        ui.separator();
        if ui.selectable_config(format!("{} Export...##tag-export", icon::SAVE)).build()
            && let Some(out) = export_dialog(dialogs, t)
        {
            actions.push(Action::TagExport {
                tags: vec![t.id],
                out: Some(out),
                options: ExportOptions {
                    dependencies: st.export_dependencies,
                    resources: st.export_resources,
                },
            });
        }
        crate::theme::checkbox(ui, "With referenced tags##tag-export-deps", &mut st.export_dependencies);
        crate::theme::checkbox(ui, "With resource bytes##tag-export-raw", &mut st.export_resources);
    }
    if app.browsing().is_none() && t.access == Access::Edit {
        ui.separator();
        import_button(ui, Some(t.id), dialogs, actions);
    }
}

/// The width of the path row's right end: the group's editor and **Tag**.
fn actions_width(ui: &Ui, app: &App, t: &TagEntry) -> f32 {
    let style = ui.clone_style();
    let (pad, gap) = (2.0 * style.frame_padding()[0], style.item_spacing()[0]);
    let mut width = super::controls::menu_width(ui, "Tag");
    if let Some(label) = dedicated_label(t.group).filter(|_| !editor_in_front(app)) {
        width += ui.calc_text_size(label)[0] + pad + gap;
    }
    width
}

/// The bench's primary lens is the group's own editor: its button is not
/// drawn on that bench.
fn editor_in_front(app: &App) -> bool {
    app.frame.chain.current().is_some_and(|l| l.lens == "primary")
}

fn dedicated_label(group: FourCC) -> Option<&'static str> {
    Some(match &group.0 {
        b"scnr" => "Open scenario",
        b"snd!" => "Open Sound editor",
        b"bitm" => "Open Bitmap editor",
        b"jmad" => "Open Animation editor",
        b"nhdt" => "Open HUD editor",
        b"wgit" => "Open Screen editor",
        _ => return None,
    })
}

fn dedicated_editor(
    ui: &Ui,
    app: &mut App,
    address: &Address,
    label: &str,
    enabled: bool,
    actions: &mut Vec<Action>,
) {
    let _off = ui.begin_disabled_with_cond(!enabled);
    if !ui.button(label) {
        return;
    }
    if matches!(address, Address::Tag { key, .. } if key.group.0 == *b"scnr")
        && let Some(map) = app.browsing()
    {
        actions.push(Action::SelectMap(map.into()));
    } else if let Some(link) = app.frame.chain.cursor.and_then(|i| app.frame.chain.links.get_mut(i))
        && link.address == *address
    {
        link.lens = "primary".into();
    }
}

/// **Edit in a map**, for a tag this sheet may not write (a browsed map on
/// the edit line, `inline`; a read-only copy under the status line): the
/// maps that hold it, and every map at once. A pick opens that map with
/// the tag's tab in front, its scope set (`TagsUi::follow_edit_scope`).
fn edit_elsewhere(ui: &Ui, app: &mut App, st: &mut TagsUi, key: &TagKey, inline: bool, actions: &mut Vec<Action>) {
    if key.group.0 == *b"scnr" {
        return;
    }
    let address = Address::tag(key);
    let mut maps = app.index().ok().and_then(|ix| ix.reach(&address)).unwrap_or_default();
    let total = maps.len();
    maps.retain(|name| !crate::app::tag_browse::opens_as_tags(name));
    let Some(home) = maps.first().cloned() else { return };
    if inline {
        ui.same_line();
    }
    let Some(_menu) = super::controls::menu(ui, "Edit in a map", "tag-edit-in", "Open a map that holds this tag, to edit it there") else {
        return;
    };
    let mut choice = None;
    if total > 1 && ui.selectable_config(format!("Edit in all {total} maps that use this tag")).build() {
        choice = Some((home.clone(), Scope::Everywhere));
    }
    for map in maps {
        if ui.selectable_config(format!("Edit only in {map}")).build() {
            choice = Some((map.clone(), Scope::Level(map)));
        }
    }
    if let Some((map, scope)) = choice {
        let package = app.patch_package(None);
        st.opening_for_edit = Some(EditScope { key: key.clone(), package, map: map.clone(), scope });
        actions.push(Action::OpenFields {
            asset: address.to_string(),
            map: Some(map),
        });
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
            });
        }
    }
    (count, rows)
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
                waiting = Some("The reference scan of this map is incomplete.".to_owned());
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
        ("maps", "Maps", index_rows(&index, &["in maps"], doc)),
    ];
    let groups: Vec<LinkGroup> = kinds
        .into_iter()
        .filter(|(_, _, (count, rows))| *count > 0 || !rows.is_empty())
        .map(|(id, label, (count, rows))| LinkGroup { id, label, count: count.max(rows.len()), rows })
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
    // width ("All" is the level sidebar's type chip; names are distinct).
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
        theme::list_caption(ui, &format!("{} {}", g.label, g.count));
        let all = st.links_only.is_some() || st.links_open.contains(g.id);
        let shown = if all { g.rows.len() } else { g.rows.len().min(rows) };
        for (i, row) in g.rows[..shown].iter().enumerate() {
            let row_id = format!("{}-{i}", g.id);
            let _id = ui.push_id(row_id.as_str());
            let tree = theme::TreeRow {
                depth: 0,
                open: None,
                selected: false,
                icon: Some(row.glyph),
                label: &row.name,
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
            if g.id == "maps" {
                ui.set_item_tooltip(format!("{} · Click opens this map with the tag selected", row.tip));
            } else {
                ui.set_item_tooltip(format!("{} · Click previews, double-click keeps, Cmd or middle-click opens a tab", row.tip));
            }
        }
        if g.rows.len() > shown
            && super::controls::ghost(ui, &format!("Show all {}", g.rows.len()), &format!("tag-links-more-{}", g.id))
        {
            st.links_open.insert(g.id);
        }
        if all && g.count > g.rows.len() {
            ui.text_disabled(format!("{} more not listed", g.count - g.rows.len()));
        }
    }
    let Some((i, group, beside, keep)) = open else { return };
    let Some(row) = groups.iter().find(|g| g.id == group).and_then(|g| g.rows.get(i)) else { return };
    open_link(app, address, &row.target, beside, keep, actions);
}

/// Open a Links row: in a tab beside the front one, a kept tab, or the
/// preview tab. A **Maps** row of a tag opens that map's home with the
/// tag (`from`) in its editor; a scenario's opens the map.
fn open_link(app: &mut App, from: &Address, target: &LinkTarget, beside: bool, keep: bool, actions: &mut Vec<Action>) {
    if let (LinkTarget::Node(Address::Map(map)), Address::Tag { key, .. }) = (target, from)
        && key.group.0 != *b"scnr"
    {
        app.frame.home = false;
        app.frame.repository = false;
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
        LinkTarget::Node(target @ Address::Tag { .. }) => super::frame::hop_lens(app, target.clone(), "fields"),
        LinkTarget::Node(target) => super::frame::hop(app, target.clone()),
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
    actions: &mut Vec<Action>,
) {
    let doc = app.shown_tags();
    let Some(id) = doc.selected else { return };
    let Some(t) = doc.tag(id) else { return };
    if let Access::None(_) = &t.access {
        if let Some(m) = &t.elsewhere
            && ui.button(format!("{} Show it in {m}", icon::EYE))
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
    if coverage(doc, id).is_none() {
        // No layout: the bytes only.
        if t.bsp.is_some() {
            if let Some(bytes) = doc.read_source(id, t.address, t.size) {
                theme::panel_body(ui, "##bsp-bytes", || bsp_hex(ui, fonts, bytes));
            }
        } else if let Some(b) = doc.read(id, t.address, t.size.min(4096)) {
            ui.text(fields::hex_lines(&b));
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
    // A group with tag views has a tab bar: Fields, then its views.
    let shown = fields::rich::tab(t.group, &st.panel.settings.tab);
    if let Some(chosen) = fields::rich::tab_bar(ui, t.group, shown) {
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
    // The filter row sits above the rows: Search fields, Changed only and
    // Show unnamed fields together.
    let mut settings = st.panel.settings.clone();
    // The search takes the row; the two filters follow it on the same row
    // when they fit, else on the next. The expand and collapse buttons
    // end the search row.
    const TOGGLE_GAP: f32 = 16.0;
    let spacing = ui.clone_style().item_spacing()[0];
    let box_width = |label: &str| ui.calc_text_size(label)[0] + 24.0;
    let filters = box_width("Changed only") + box_width("Show unnamed fields") + 2.0 * TOGGLE_GAP;
    let avail = ui.content_region_avail()[0];
    let lists = st.panel.expandable(id);
    let buttons = if lists { 2.0 * crate::theme::control_h() + spacing } else { 0.0 };
    // The filters share the search's row only when the search keeps 320
    // points; else they take a row of their own under it.
    let beside = avail - filters - buttons >= 320.0;
    // The buttons first, at the right end of the row; the search then
    // starts the row where it began.
    let start = ui.cursor_screen_pos();
    let mut expand = None;
    if lists {
        ui.set_cursor_screen_pos([start[0] + avail - buttons + spacing, start[1]]);
        if crate::theme::chevrons_button(ui, "form-expand", "Open every list of this element", true) {
            expand = Some(fields::form::Expand::All);
        }
        ui.same_line();
        if crate::theme::chevrons_button(ui, "form-collapse", "Fold every list of this element, and the lists inside them", false) {
            expand = Some(fields::form::Expand::None);
        }
        ui.set_cursor_screen_pos(start);
    }
    super::interact::find_here(ui, super::interact::Panel::Fields);
    crate::theme::search(
        ui,
        "##field-search",
        "Search fields",
        &mut settings.search,
        if beside { avail - filters - buttons } else { avail - buttons },
    );
    if beside {
        ui.same_line_with_spacing(0.0, TOGGLE_GAP);
    }
    crate::theme::checkbox(ui, "Changed only", &mut settings.changed);
    if ui.is_item_hovered() {
        ui.set_item_tooltip("The fields that differ from the loaded file, lists included");
    }
    if ui.item_rect_max()[0] + TOGGLE_GAP + box_width("Show unnamed fields")
        <= ui.cursor_screen_pos()[0] + ui.content_region_avail()[0]
    {
        ui.same_line_with_spacing(0.0, TOGGLE_GAP);
    }
    crate::theme::checkbox(ui, "Show unnamed fields", &mut settings.unnamed);
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Open every element's Unnamed fields group");
    }
    if let Some(what) = expand {
        st.panel.apply_expand(id, &mut settings, what);
    }
    st.panel.set_settings(settings);
    if !st.panel.settings.search.is_empty() || st.panel.settings.changed {
        // Hits replace the rows: a flat list of breadcrumb and value.
        let found = fields::find::find_from(
            doc,
            id,
            &mut steps.clone(),
            st.panel.link,
            issues,
            &st.panel.settings.search,
            st.panel.settings.changed,
            st.panel.settings.unnamed,
        );
        if let Some(why) = found.why {
            ui.text_colored(theme::WARN, why);
        }
        clipped_rows(ui, found.hits.len(), |i| {
            let hit = &found.hits[i];
            let _id = ui.push_id(hit.row["path"].as_str().unwrap_or_default());
            // The element's crumbs name where the field is; the header
            // already names the tag, so its crumb is left out.
            let trail = hit.breadcrumbs.iter().skip(1).cloned().collect::<Vec<_>>().join(" > ");
            let label = if trail.is_empty() {
                hit.row["label"].as_str().unwrap_or_default().to_owned()
            } else {
                format!("{trail} > {}", hit.row["label"].as_str().unwrap_or_default())
            };
            let value = &hit.value;
            if ui.selectable_config(format!("{label}##hit")).build() {
                let path = hit.row["path"].as_str().unwrap_or_default().to_owned();
                if let Some(map) = app.browsing() {
                    actions.push(Action::Disc(DiscAction::Open { map: map.to_owned(), tag: id, field: Some(path) }));
                } else {
                    actions.push(Action::Navigate(NavAction::Go { tag: id, path: Some(path), element: None }));
                }
                // Going there shows the field's rows, not the hit list.
                let mut settings = st.panel.settings.clone();
                settings.search.clear();
                settings.changed = false;
                st.panel.set_settings(settings);
            }
            ui.same_line_with_pos(fields::LABEL);
            ui.text_disabled(&value);
        });
    } else {
        // Nothing is pinned over the rows: the header scrolls with them, in
        // the window (docs/apps/studio/tag-editing.md, "Panels on short windows").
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
    }
    if let Some(action) = resolution {
        app.pairing.requests.push(Request::Apply(action));
    }
    st.panel.store(app);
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

    /// One short line when the tag is not plainly editable here: why it
    /// is read-only (the first clause; the whole reason is its tooltip), or
    /// where a change goes while a game is linked; then the shared-cache
    /// note when there is one.
    fn draw_status(&self, ui: &Ui) {
        match self.access {
            Access::Read(why) => {
                ui.text_disabled(format!("Read only \u{b7} {}", short_reason(why)));
                if short_reason(why).len() < why.len() {
                    ui.set_item_tooltip(*why);
                }
            }
            Access::None(why) => {
                ui.text_colored(theme::WARN, short_reason(why));
                if short_reason(why).len() < why.len() {
                    ui.set_item_tooltip(*why);
                }
            }
            Access::Edit => match self.link {
                Some(fields::Link::Viewing) => ui.text_disabled("Changes queued in Patches"),
                Some(fields::Link::Editing) => ui.text_disabled("Changes sent to the game"),
                _ => {}
            },
        }
        if let Some(shared) = &self.shared {
            ui.text_disabled(shared);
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
            lines.push(format!("in {map}, browsed read-only"));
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

/// A reason's first clause, for the one-line status: up to its first
/// colon or opening bracket.
fn short_reason(why: &str) -> &str {
    why.split([':', '(']).next().unwrap_or(why).trim_end()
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

/// The layout's coverage, in the size's tooltip on the path row: how many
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
    if ui.button(label)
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

fn export_dialog(dialogs: bool, t: &TagEntry) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Export a tag")
        .add_filter("Tag bundle", &[tag_bundle::EXTENSION])
        .set_file_name(tag_bundle::default_file_name(&group_text(t.group), &t.name))
        .save_file()
}

pub(crate) fn import_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    rfd::FileDialog::new()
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
                    ui.image(tex, [pic.width as f32 * scale, pic.height as f32 * scale]);
                }
                ui.text_disabled(format!("image 0: {} x {}", pic.width, pic.height));
            }
            Some(Err(e)) => ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT)),
            None => {
                if ui.button(format!("{} Preview##tag-preview", icon::EYE)) {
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

/// The Bytes lens: the selected row's details, then the bytes
/// of its element (or of one **Show bytes** named) with the field lit,
/// then the tag's data and resources, each a folding header. It follows
/// the selected row; the mouse moving changes nothing here.
pub fn hex(
    ui: &Ui,
    app: &App,
    st: &TagsUi,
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
    let p = &st.panel;
    let picked = p.selected_row(doc, id);
    if let Some(r) = &picked {
        field_details(ui, doc, id, r, fonts, actions);
    }
    let lit = picked
        .as_ref()
        .map(|r| (r.address, r.address + r.field.kind.width()));
    element_bytes(ui, fonts, doc, id, p, lit);
    data(ui, app, id, gpu, pictures, actions);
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
    let file = doc.read_source(id, r.address, f.kind.width())?;
    if let Some((name, _)) = crate::app::disc_values::reference_display(doc, &f.kind, file) {
        return Some(name);
    }
    let at = r.address - f.offset;
    Some(match tag_api::value_of(doc, id, at, f, file) {
        serde_json::Value::String(text) => text,
        other => other.to_string(),
    })
}

/// Bytes, open: the element's bytes, the
/// selected field's lit, changed bytes marked.
fn element_bytes(ui: &Ui, fonts: &Fonts, doc: &TagDoc, id: TagId, p: &PanelState, lit: Option<(u32, u32)>) {
    let (at, size, name) = match &p.bytes {
        Some(e) if e.tag == id => (e.at, e.layout.size, e.layout.name.clone()),
        _ => match (doc.tag(id), doc.layout(id)) {
            (Some(t), Some(l)) => (t.address, l.size, l.name.clone()),
            _ => return,
        },
    };
    if lit.is_none() {
        ui.text_colored(theme::FAINT, "Pick a field in Fields to light its bytes.");
    }
    if p.open_bytes.take() {
        ui.set_next_item_open(true);
    }
    if !theme::fold(ui, "Bytes##tag-bytes", true) {
        return;
    }
    ui.text_disabled(format!("{name}: {size} bytes"));
    let shown = size.min(4096);
    let Some(bytes) = doc.read(id, at, shown) else {
        return;
    };
    let source = doc.read_source(id, at, shown);
    let lit = lit.filter(|(lo, hi)| *lo >= at && *hi <= at + shown);
    let _mono = ui.push_font(fonts.code);
    for (line, chunk) in bytes.chunks(16).enumerate() {
        let base = line as u32 * 16;
        ui.text_disabled(format!("{base:04x}"));
        for (k, b) in chunk.iter().enumerate() {
            let a = at + base + k as u32;
            ui.same_line();
            let edited = source.is_some_and(|s| s[(base as usize) + k] != *b);
            let text = format!("{b:02x}");
            if lit.is_some_and(|(lo, hi)| a >= lo && a < hi) {
                ui.text_colored(theme::ACCENT, text);
            } else if edited {
                ui.text_colored(theme::WARN, text);
            } else {
                ui.text(text);
            }
        }
    }
    if size > shown {
        ui.text_disabled(format!("first {shown} of {size} bytes"));
    }
}

fn bsp_hex(ui: &Ui, fonts: &Fonts, bytes: &[u8]) {
    let _mono = ui.push_font(fonts.code);
    clipped_rows(ui, bytes.len().div_ceil(16), |i| {
        let at = i * 16;
        let row = &bytes[at..(at + 16).min(bytes.len())];
        ui.text(format!("{at:08x}  {}", fields::hex(row)));
    });
}
