//! What the Tag screen (`ui::screens::tag`) draws with: a tag's form rows
//! ([`form`]), its facts, its bytes ([`hex`]) and the editors of the kinds
//! that have no screen yet ([`kind_view`]). Actions go through the same
//! navigation and editing commands as the scene inspector.
use std::{collections::HashMap, path::PathBuf};

use dear_imgui_rs::{ListClipper, Ui};
use editor_core::tag_bundle;
use map::{FourCC, TagId};
use serde_json::Value;
use tags::repo::TagKey;

use crate::app::tag_doc::{Access, TagDoc, TagEntry};
use crate::app::frame::Scope;
use crate::app::graph::Address;
use crate::app::tag_tree;
use crate::app::disc::DiscAction;
use crate::app::{Action, App, NavAction, TagAction, tag_api};
use crate::fields::{self, PanelState};
use crate::play::issues::IssueIndex;
use crate::play::pair::Request;
use super::inspector;
use crate::ui::states;
use crate::theme::{self, Fonts, icon};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form as kit_form;
use crate::ui::kit::row::Row;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

#[path = "disc.rs"]
pub(in crate::ui) mod disc;
#[path = "tag_preview.rs"]
pub(crate) mod preview;
pub(crate) mod changes;
pub(crate) mod class;
pub(crate) mod grid;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod outline;
pub(in crate::ui) mod receipt;

/// Resources the bytes list at most.
const RESOURCES_SHOWN: usize = 200;

/// The tool's UI-only state.
#[derive(Default)]
pub struct TagsUi {
    pub(in crate::ui) browser: disc::Browser,
    pub panel: PanelState,
    pub(super) data_active: bool,
    pub(in crate::ui) jump: super::screens::tag::jump::Jump,
    /// The list a step of the bar's path opened.
    pub(in crate::ui) beside: super::screens::tag::path::Beside,
    reference_sound: preview::Sound,
    /// The navigation's field last focused in the panel.
    focus: Option<(String, TagId, String)>,
    /// The header facts from the last frame (`tag.view`'s `header`).
    pub header: Vec<String>,
    /// Export the tags the selected one references too.
    pub export_dependencies: bool,
    /// Export raw resources (pixels, geometry) as blobs.
    pub export_resources: bool,
    /// The effects family's views' state (rich-editors.md, "Effects,
    /// particles, decals and sky").
    pub fx: fields::fx::FxUi,
    /// The picture a model's Preview pane shows (`fields::model_view`).
    pub model: fields::model_view::ModelUi,
    /// The Clouds editor's state: the `clds` tab's and its window's
    /// (`super::clouds_editor`).
    pub clouds: super::clouds_editor::CloudsEditorUi,
    /// The Bytes lens's state (`super::bytes_view`).
    pub bytes: super::bytes_view::BytesView,
    pub(in crate::ui) visual: preview::Visual,
    pub(in crate::ui) sound: preview::Sound,
    scopes: HashMap<(TagKey, String), Scope>,
    /// Where the last frame drew the page's parts.
    pub drawn: SheetDrawn,
    /// Frames left to put a view brought back to the front at its
    /// scroll ([`TagsUi::show_view`]).
    restore: u8,
    /// The Changes accounts read this frame (`changes::records`).
    pub(in crate::ui) changes: changes::Cache,
    /// What the Changes pane lists.
    pub(in crate::ui) changes_view: super::screens::tag::changes::View,
    /// What the search of the form found (`screens::tag::find`).
    pub(in crate::ui) found: super::screens::tag::find::Found,
    /// The bands over the form: the receipt closed, the shared answer
    /// asked (`receipt`).
    pub(in crate::ui) bands: receipt::Bands,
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

/// Frames a view brought back to the front sets its panes' scroll for:
/// a pane's scroll is clamped to the last frame's content, which was the
/// other tab's.
const RESTORE_FRAMES: u8 = 3;

impl TagsUi {
    /// The tag `t` is in front of a page: its view comes back with it, the
    /// scope it was given before, and its facts for `tag.view`.
    pub(in crate::ui) fn begin(&mut self, app: &mut App, t: &TagEntry) {
        let mut heading = TagHeader::new(app, t);
        let editable = app.browsing().is_none() && t.access == Access::Edit;
        if editable {
            // The count is the Changes account's.
            let changed = changes::unsaved(app, &mut self.changes, t.id);
            heading.unsaved = fields::row::unsaved_words(Some(changed));
        }
        self.header = heading.probe_lines();
        let key = TagKey::new(t.group, &t.name);
        self.show_view(app, &Address::tag(&key).to_string());
        if editable {
            self.keep_scope(app, &key);
        }
    }

    /// Whether this frame puts the view's panes at the scroll they were
    /// left at. Asked once a frame.
    pub(in crate::ui) fn restoring(&mut self) -> bool {
        let restore = self.restore > 0;
        self.restore = self.restore.saturating_sub(1);
        restore
    }

    /// Play the sound a field was asked to.
    pub(in crate::ui) fn play_reference(&mut self, app: &mut App) {
        if let Some(target) = self.panel.play_reference.take() {
            let looping = app.shown_tags().tag(target).is_some_and(|t| &t.group.0 == b"lsnd");
            self.reference_sound.load(app, target, looping);
            self.reference_sound.toggle(app);
        }
    }

    /// The selected field's address, for `tag.view` and the other panels.
    pub(in crate::ui) fn selected(&self, app: &App) -> Option<crate::app::field_addr::FieldAddr> {
        let s = self.panel.selected.as_ref()?;
        Some(crate::app::field_addr::FieldAddr {
            tag: s.tag,
            path: crate::app::field_addr::FieldPath::new(s.path.clone()),
            region: crate::app::byte_map::region_of(app.shown_tags(), s.tag),
            at: s.address,
            len: s.layout.fields.iter().find(|g| s.at + g.offset == s.address).map_or(0, |g| g.kind.width()),
        })
    }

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

/// Open the tag `id` of the document shown.
pub(in crate::ui) fn go_to_tag(app: &App, id: TagId, actions: &mut Vec<Action>) {
    actions.push(match app.browsing() {
        Some(map) => Action::Disc(DiscAction::Open { map: map.to_owned(), tag: id, field: None }),
        None => Action::Navigate(NavAction::Go { tag: id, path: None, element: None }),
    });
}

/// Why this tag cannot be edited here, whole on a line over the page. A
/// browsed map's tags are edited as the open map's are.
pub(in crate::ui) fn access_band(ui: &Ui, app: &mut App, t: &TagEntry) {
    if let Access::Read(why) = &t.access {
        feedback::message(ui, Level::Info, &format!("Read only here: {why}"), ui.content_region_avail()[0]);
        if *why == crate::app::tag_doc::TOO_SHORT {
            related_editable(ui, app, t);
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
    feedback::message(ui, Level::Info, "These tags beside it can be edited:", ui.content_region_avail()[0]);
    let mut open = None;
    for (i, (address, label)) in related.iter().enumerate() {
        if Row::new(&format!("tag-related-{i}"), label).list().does("Opens it").show(ui).clicked {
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

/// Show the tag's kind editor, or nothing: the frame it picks the form the
/// page moves there (`screens::tag::views`).
pub(in crate::ui) fn kind_view(ui: &Ui, app: &mut App, st: &mut TagsUi, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let Some(id) = doc.selected else { return };
    let Some(t) = doc.tag(id) else { return };
    let group = t.group;
    if matches!(t.access, Access::None(_)) || coverage(doc, id).is_none() {
        return;
    }
    st.panel.follow(app);
    let shown = fields::rich::tab(group, &st.panel.settings.tab);
    let Some(view) = fields::rich::tag_view(group, shown) else { return };
    if view.id == super::clouds_editor::TAB {
        // The Clouds tab draws with the app mutable: it edits the tag.
        super::clouds_editor::tab(ui, app, id, &mut st.clouds, gpu);
    } else {
        let mut cx = fields::rich::ViewCx {
            gpu,
            pictures,
            panel: &mut st.panel,
            fx: &mut st.fx,
        };
        (view.draw)(ui, app, id, &mut cx, actions);
    }
    st.panel.store(app);
}

/// The fields of tag `id`, or of the one element the navigation opened
/// alone, in the window being drawn, which scrolls them.
pub(in crate::ui) fn form(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, dialogs: bool, actions: &mut Vec<Action>) {
    st.panel.follow(app);
    let doc = app.shown_tags();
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
    st.drawn.first_row = Some(ui.cursor_screen_pos()[1]);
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

/// The way back from an element shown alone: the tag, then each list it is
/// under. A press returns there.
fn crumbs(ui: &Ui, doc: &TagDoc, id: TagId, steps: &[tag_api::ElementStep], actions: &mut Vec<Action>) {
    let mut all = fields::row::breadcrumbs(doc, id, steps);
    let words: Vec<(&str, [f32; 4])> = all.iter().map(|(words, _)| (words.as_str(), theme::TEXT)).collect();
    let hit = kit_form::crumb_row(ui, "tag-element-path", &words, None, ui.content_region_avail()[0]);
    if let Some(hit) = hit
        && hit.step + 1 < all.len()
    {
        let (_, element) = all.swap_remove(hit.step);
        actions.push(Action::Navigate(NavAction::Go { tag: id, path: None, element }));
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

/// The words of the bar's crumbs for the row at `path` of `tag`.
#[cfg(test)]
pub(crate) fn path_bar_trail(doc: &TagDoc, tag: TagId, path: &str, selected: bool) -> Vec<String> {
    super::screens::tag::path::trail(doc, tag, path, selected).into_iter().map(|c| c.text).collect()
}

/// The header's facts for `tag.view`.
pub(crate) fn header(app: &App, id: TagId) -> Vec<String> {
    let doc = app.shown_tags();
    let Some(t) = doc.tag(id) else {
        return Vec::new();
    };
    TagHeader::new(app, t).probe_lines()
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
