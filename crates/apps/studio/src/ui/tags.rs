//! What the Tag screen (`ui::screens::tag`) draws with: a tag's form rows
//! ([`form`]), its facts and the editors of the kinds that have no screen yet
//! Actions go through the same navigation and editing
//! commands as the scene inspector.
use std::collections::HashMap;
#[cfg(feature = "native")]
use std::path::PathBuf;

use dear_imgui_rs::Ui;
#[cfg(feature = "native")]
use editor_core::tag_bundle;
use map::TagId;
#[cfg(feature = "native")]
use map::FourCC;
use tags::repo::TagKey;

use crate::app::tag_doc::{Access, TagDoc, TagEntry};
use crate::app::tag_view::TagView;
use crate::app::frame::Scope;
use crate::app::graph::Address;
use crate::app::tag_tree;
use crate::app::disc::DiscAction;
use crate::app::{Action, App, NavAction, tag_api};
use crate::fields::{self, PanelState};
#[cfg(feature = "native")]
use crate::play::issues::IssueIndex;
#[cfg(feature = "native")]
use crate::play::pair::Request;
#[cfg(feature = "native")]
use super::issue_marks;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form as kit_form;
use crate::ui::kit::layout::column_wide;
use crate::ui::kit::tokens::LINK;
use crate::ui::kit::row::Row;

#[path = "disc.rs"]
pub(in crate::ui) mod disc;
mod peek;
pub(crate) const PREVIEW_WIDTH: f32 = peek::CARD_W;
#[path = "tag_preview.rs"]
pub(crate) mod preview;
pub(crate) mod changes;
pub(crate) mod class;
pub(crate) mod grid;
pub(in crate::ui) mod keep;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod outline;
pub(in crate::ui) mod receipt;
mod shared_band;
pub(super) mod restart;

/// The tool's UI-only state.
#[derive(Default)]
pub struct TagsUi {
    restart: restart::Restart,
    pub(in crate::ui) browser: disc::Browser,
    pub panel: PanelState,
    pub(super) data_active: bool,
    /// The view to return to after following a Live link.
    pub(in crate::ui) before_live: Option<(Address, String)>,
    pub(in crate::ui) jump: super::screens::tag::jump::Jump,
    /// The list a step of the bar's path opened.
    pub(in crate::ui) beside: super::screens::tag::path::Beside,
    /// **Edits apply to**, while its list is open.
    pub(in crate::ui) reach: super::screens::tag::reach::Uses,
    reference_sound: preview::Sound,
    /// The navigation's field last focused in the panel.
    focus: Option<(String, TagId, String)>,
    /// The header facts from the last frame (`tag.view`'s `header`).
    pub header: Vec<String>,
    /// Export the tags the selected one references too.
    #[cfg(feature = "native")]
    pub export_dependencies: bool,
    /// Export raw resources (pixels, geometry) as blobs.
    #[cfg(feature = "native")]
    pub export_resources: bool,
    /// The effects family's views' state (rich-editors.md, "Effects,
    /// particles, decals and sky").
    #[cfg(feature = "native")]
    pub fx: fields::fx::FxUi,
    /// The picture a model's Preview pane shows (`fields::model_view`).
    pub model: fields::model_view::ModelUi,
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
    /// **Steer in 3D**, while its dialog is open.
    pub(in crate::ui) steer: super::screens::tag::steer::Steering,
    /// The model under the picture a row of numbers has open.
    pub(in crate::ui) ground: fields::model_view::Shots,
    /// What the search of the form found (`screens::tag::find`).
    pub(in crate::ui) found: super::screens::tag::find::Found,
    /// Recovery, the last save and its open questions.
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
    /// The top of the form's first row, or of the first hit of a search.
    pub first_row: Option<f32>,
}

impl TagsUi {
    /// A field was picked in the command pane: the form goes to it, though
    /// it was the last one asked for. From the keyboard its row has the
    /// outline, so Return edits it and Space turns a flag.
    pub(in crate::ui) fn arrive(&mut self, by_keys: bool) {
        self.focus = None;
        if by_keys {
            self.panel.cursor_from_keys();
        }
    }

    /// A scope picked in the document bar. The link in front takes `scope`, and the
    /// tag keeps it for the package while the map is open.
    pub(in crate::ui) fn set_scope(&mut self, app: &mut App, key: &TagKey, scope: Scope) {
        let address = Address::tag(key);
        if let Some(link) = app.drawn_link_mut()
            && link.address == address
        {
            link.scope = scope.clone();
        }
        self.scopes.insert((key.clone(), app.patch_package(None)), scope);
    }

    /// A scope chosen for this tag before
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
        if let Some(link) = app.drawn_link_mut()
            && link.address == address
            && link.scope != *scope
        {
            link.scope = scope.clone();
        }
    }
}

#[cfg(feature = "native")]
fn group_text(g: FourCC) -> String {
    tags::defs::fourcc_text(g)
}

/// Frames a view brought back to the front sets its panes' scroll for:
/// a pane's scroll is clamped to the last frame's content, which was the
/// other tab's.
const RESTORE_FRAMES: u8 = 3;

/// The form of the tag that rests beside the page in front (`app::split`):
/// what it was left at, and what it draws with. It trades places with the
/// window's own while that half draws, and for good when it comes to the
/// front. What the panes, the exports and the scopes keep is the window's.
#[derive(Default)]
pub(in crate::ui) struct Resting {
    form: TagsUi,
    live: TagView,
    settings: fields::ViewSettings,
}

impl Resting {
    pub(in crate::ui) fn trade(&mut self, st: &mut TagsUi, app: &mut App) {
        use std::mem::swap;
        let of = &mut self.form;
        swap(&mut of.panel, &mut st.panel);
        swap(&mut of.data_active, &mut st.data_active);
        swap(&mut of.before_live, &mut st.before_live);
        swap(&mut of.jump, &mut st.jump);
        swap(&mut of.beside, &mut st.beside);
        swap(&mut of.focus, &mut st.focus);
        swap(&mut of.header, &mut st.header);
        swap(&mut of.drawn, &mut st.drawn);
        swap(&mut of.restore, &mut st.restore);
        swap(&mut of.changes, &mut st.changes);
        swap(&mut of.found, &mut st.found);
        swap(&mut of.bands, &mut st.bands);
        swap(&mut self.live, &mut app.tag_views.live);
        let mine = app.tag_fields.take_view();
        app.tag_fields.put_view(std::mem::replace(&mut self.settings, mine));
    }

    /// Park its view with the tabs', for when the tag comes to the front.
    pub(in crate::ui) fn park(&mut self, st: &mut TagsUi, app: &mut App) {
        self.trade(st, app);
        st.show_view(app, "");
        self.trade(st, app);
        *self = Self::default();
        // The form in front may go back to a window of another name.
        st.restore = RESTORE_FRAMES;
    }
}

impl TagsUi {
    /// The tag `t` is in front of a page: its view comes back with it, the
    /// scope it was given before, and its facts for `tag.view`.
    pub(in crate::ui) fn begin(&mut self, app: &mut App, t: &TagEntry) {
        let mut heading = TagHeader::new(app, t);
        if let Some(link) = app.drawn_link().filter(|l| !matches!(l.lens.as_str(), "live" | "changes"))
            && self.before_live.as_ref().is_none_or(|(address, lens)| *address != link.address || *lens != link.lens)
        {
            self.before_live = Some((link.address.clone(), link.lens.clone()));
        }
        let editable = app.browsing().is_none() && t.access == Access::Edit;
        if editable {
            // The count is the Changes account's.
            let changed = changes::unsaved(app, &mut self.changes, t.id);
            heading.unsaved = fields::row::unsaved_words(Some(changed));
        }
        self.header = heading.probe_lines();
        let key = TagKey::new(t.group, &t.name);
        let address = Address::tag(&key).to_string();
        if app.tag_views.live.address != address {
            self.remember_restart(app);
        }
        self.show_view(app, &address);
        self.restore_tag(app, t, &address);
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

    /// The address of the field the navigation names (`nav.go`, `tag.view`),
    /// once, for a view that is not the form. The form goes there itself.
    pub(in crate::ui) fn navigated(&mut self, app: &App, id: TagId) -> Option<u32> {
        if app.browsing().is_some() || app.rests() {
            return None;
        }
        let location = app.nav_location();
        let path = location.path.clone().filter(|_| location.tag() == Some(id))?;
        let asked = (app.shown_map_name().or_else(|| app.session.map_name()).unwrap_or_default().to_owned(), id, path);
        if self.focus.as_ref() == Some(&asked) {
            return None;
        }
        let at = tag_api::field_focus(app.shown_tags(), id, &asked.2).ok()?.address;
        self.focus = Some(asked);
        Some(at)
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

/// Open the tag `id` of the document shown, in a tab when it is the open
/// map's. ([`NavAction::Go`] alone moves within the tag in front.)
pub(in crate::ui) fn go_to_tag(app: &App, id: TagId, actions: &mut Vec<Action>) {
    actions.push(app.brings(id));
}

/// The main history menu uses the view to distinguish visits to the same tag.
pub(in crate::ui) fn history_view(link: &crate::app::frame::Link) -> &'static str {
    use crate::app::frame;
    let Address::Tag { key, .. } = &link.address else { return "" };
    match frame::tab_of(&link.address, &link.lens) {
        "data" => "Form",
        "bytes" => "Bytes",
        "changes" => "Changes",
        "live" => "Running game",
        "scenario" if key.group.0 == *b"sbsp" => "Structure",
        _ => frame::kind_tab(key.group).map_or("", |k| {
            k.views.iter().find(|(lens, _)| *lens == link.lens).map_or(k.label, |(_, label)| *label)
        }),
    }
}

const RELATED: &str = "##tag-related";

/// One read-only row. The popup lives with the other document notices.
pub(in crate::ui) fn access_band(ui: &Ui, _app: &mut App, t: &TagEntry) {
    use crate::ui::kit::{menu, tips};
    use crate::ui::kit::icon::Icon;
    let Access::Read(why) = &t.access else { return };
    if *why != crate::app::tag_doc::TOO_SHORT {
        feedback::message(ui, Level::Info, &format!("Read only here. {why}"), ui.content_region_avail()[0]);
        tips::says(ui, why);
        return;
    }
    let hit = Row::new("tag-read-only", "Read only here. The data is shorter than its layout.").list().icon(Icon::Info)
        .note("Related tags…").does("See which related tags can be edited").show(ui);
    if hit.clicked || hit.opened {
        menu::open_below(ui, RELATED, false);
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

/// The editable tags beside this one by path. The row opens the same
/// document as the Library and offers its picture on hover.
fn related_editable(ui: &Ui, app: &mut App, t: &TagEntry, find: &mut String) {
    use crate::ui::kit::{field, menu, tips::Tip, tokens::{size, space}};
    use dear_imgui_rs::ListClipper;
    const ROWS: usize = 6;
    let Some(_popup) = menu::popup(ui, RELATED) else { return };
    let mut list: Vec<_> = app.shown_tags().tags().iter()
        .filter(|o| o.id != t.id && o.access == Access::Edit && !o.name.starts_with('#') && related_path(&t.name, &o.name))
        .collect();
    if ui.is_window_appearing() {
        find.clear();
    }
    let open = column_wide(ui, PREVIEW_WIDTH, |column| {
        column.gap(space::GROUP);
        if list.len() > ROWS {
            column.put(|width| {
                if ui.is_window_appearing() {
                    ui.set_keyboard_focus_here();
                }
                field::search(ui, "tag-related-find", Tip::new("Find a tag", "Searches related names and types"), "Find a tag", find, width);
            });
            let query = find.trim().to_lowercase();
            list.retain(|o| o.name.to_lowercase().contains(&query) || o.group_label().to_lowercase().contains(&query));
        }
        if list.is_empty() {
            column.put(|_| menu::group(ui, if find.is_empty() { "No related tag can be edited here" } else { "No matching tags" }));
            return None;
        }
        let mut open = None;
        let height = list.len().min(ROWS) as f32 * size::dialog_row();
        column.band(height, |area| area.scroll(ui, "##tag-related-rows", |rows| {
            rows.put(|_| {
                for n in ListClipper::new(list.len()).items_height(size::dialog_row()).begin(ui).iter() {
                    let o = list[n];
                    let key = TagKey::new(o.group, &o.name);
                    let label = tag_api::display_name(app.shown_tags(), o.id);
                    if menu::MenuRow::new(&format!("tag-related-{}", o.id.0), &label).icon(class::icon(o.group))
                        .note(&o.group_label()).does("Opens this tag").show(ui)
                    {
                        open = Some(Address::tag(&key).to_string());
                    }
                    peek::offer(ui, &key, "Opens this tag");
                }
            });
        }));
        open
    });
    if let Some(address) = open {
        #[cfg(feature = "native")]
        let map = crate::app::places::here_map(app);
        #[cfg(not(feature = "native"))]
        let map = app.loaded_map().map(str::to_owned);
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

/// The fields of tag `id`, or of the one element the navigation opened
/// alone, in the window being drawn, which scrolls them.
pub(in crate::ui) fn form(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, dialogs: bool, actions: &mut Vec<Action>) {
    st.panel.follow(app);
    // The tab keeps which picture is open: an agent opens one there too.
    if let Some((_, path)) = app.tag_views.picture.take_if(|(tag, _)| *tag == id) {
        app.tag_views.live.picture = path;
    }
    st.panel.pictures.open = app.tag_views.live.picture.clone().map(|path| (id, path));
    let doc = app.shown_tags();
    let scene = if app.browsing().is_none() {
        app.session.scenario()
    } else {
        None
    };
    #[cfg(feature = "native")]
    let issues = if app.browsing().is_some() {
        IssueIndex::empty()
    } else {
        issue_marks::issues(app)
    };
    #[cfg(feature = "native")]
    let mut resolution = None;
    // A field the navigation names (nav.go, tag.view) is focused once;
    // an element it names (Open alone) is the whole panel.
    let (want, element) = match app.browsing() {
        #[cfg(not(feature = "native"))]
        Some(_) => (None, None),
        None => {
            let location = app.nav_location();
            let here = location.tag().filter(|&tag| tag == id);
            (here.zip(location.path), location.element.filter(|_| here.is_some()))
        }
        #[cfg(feature = "native")]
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
        column_wide(ui, ui.content_region_avail()[0], |column| {
            column.band(crate::ui::kit::tokens::size::BUTTON, |area| crumbs(ui, doc, id, &steps, actions, area.width()));
        });
    }
    let path: Vec<(u32, u32)> = steps.iter().map(|s| (s.field.offset, s.index)).collect();
    st.panel.open_alone = app.browsing().is_none();
    st.panel.dialogs = dialogs;
    let focus = want.as_ref().map(|(tag, path)| (
        app.shown_map_name().or_else(|| app.session.map_name()).unwrap_or_default().to_owned(),
        *tag, path.clone(),
    ));
    // The form that rests goes nowhere: what is asked for is the front's.
    if st.focus != focus && !app.rests() {
        st.panel.clear_field_focus();
        if let Some((tag, path)) = &want
            && let Ok(field) = tag_api::field_focus(doc, *tag, path)
        {
            st.panel.focus_field(*tag, field);
        }
        st.focus = focus;
    }
    fields::panel_with_marks(
        ui,
        doc,
        id,
        &path,
        &mut st.panel,
        actions,
        scene,
        #[cfg(feature = "native")]
        &mut issue_marks::of_tag_fields(ui, issues, &mut resolution),
        #[cfg(not(feature = "native"))]
        &mut |_, _| {},
    );
    st.drawn.first_row = st.panel.drawn_y.first().copied();
    #[cfg(feature = "native")]
    if let Some(action) = resolution {
        app.pairing.requests.push(Request::Apply(action));
    }
    app.tag_views.live.picture = st.panel.pictures.open.as_ref().map(|(_, path)| path.clone());
    st.panel.store(app);
}

/// The way back from an element shown alone: the tag, then each list it is
/// under. A press returns there.
fn crumbs(ui: &Ui, doc: &TagDoc, id: TagId, steps: &[tag_api::ElementStep], actions: &mut Vec<Action>, width: f32) {
    let mut all = fields::row::breadcrumbs(doc, id, steps);
    let words: Vec<_> = all.iter().map(|(words, _)| (words.as_str(), LINK)).collect();
    let hit = kit_form::crumb_row(ui, "tag-element-path", &words, None, width);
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

#[cfg(feature = "native")]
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

#[cfg(feature = "native")]
pub(crate) fn import_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Import a tag bundle")
        .add_filter("Tag bundle", &[tag_bundle::EXTENSION])
        .pick_file()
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
