//! The document tabs (docs/apps/studio/studio-redesign.md, "The shell"): every
//! open document as a tab, the one in front, and each document's own undo
//! stack. A tab's editor is picked from what it holds: a tag's from its
//! group ([`kinds::kind`]), a map, a variant, a playlist file, a screen or
//! a HUD from the tool that holds it, the game type script from the script
//! editor.
//!
//! The tools' documents (the map, the variant, the playlists, the screen,
//! the HUD) are opened by their own commands; [`App::sync_tabs`] gives each
//! open one a tab and drops the tab of a closed one. A tag tab is opened by
//! [`Action::OpenDoc`]; it belongs to the map it was opened on and closes
//! with it. Its undo stack is its tag's steps of the map's tag document
//! ([`super::TagDoc::undo_tag`]) and the steps of the editors that work on
//! the tag outside its bytes ([`Stack`]), taken in the order they were
//! made. Closing a tag tab keeps its edits: they are the map's, saved or
//! dropped with it.
//!
//! The window's commands and `shell.*` both run [`Action::OpenDoc`],
//! [`Action::FocusDoc`], [`Action::CloseDoc`], [`Action::UndoDoc`] and
//! [`Action::RedoDoc`], so they leave the same state. The editors' own
//! Undo and Redo buttons, and the Cmd+Z of the window, run the same two
//! (docs/apps/studio/studio-flow.md, "Shared patterns").
//!
//! One strip holds every open document. **Go → Home** shows Home
//! while keeping them open ([`App::home_front`], [`App::show_home`],
//! `shell.front`). The tab in front picks the window's layout through
//! [`Scope`], a private mapping from the front tab to a dock layout:
//! `sync_scope` sets it after every command, and each layout keeps the
//! document it had in front ([`ScopeState`]). Nothing in the UI or the
//! agent API sets it.
//!
//! [`Action::OpenDoc`]: super::Action::OpenDoc
//! [`Action::FocusDoc`]: super::Action::FocusDoc
//! [`Action::CloseDoc`]: super::Action::CloseDoc
//! [`Action::UndoDoc`]: super::Action::UndoDoc
//! [`Action::RedoDoc`]: super::Action::RedoDoc

use map::TagId;
use serde_json::{Value, json};

use super::game_setup::Saved;
use super::kinds::{self, Editor};
use super::textures::BitmapAction;
use super::{Action, App, Pick, TagAction, ToolKind};

pub(crate) mod page;
mod restore;
mod tool_pages;
mod view;
pub use page::{CloseBatch, Doc, told_apart};
pub use tool_pages::TOOL_PAGES;
pub use view::{Body, Dest, LinkPage, Mismatch, Page, item_key, level_page};
#[cfg(test)]
pub(crate) use view::{LEVEL_PAGES, SHELL_PAGE_KEYS};

/// The stacks a tag document's steps are kept in: the map's tag document
/// (writes of the tag's bytes), and the editor of the tag's kind whose
/// edits are not writes of them, if its kind has one. Every stack numbers
/// its steps on the tag document's counter ([`super::TagDoc::next_step`]),
/// so a document takes them newest first wherever they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stack {
    /// The tag's own fields: [`super::TagDoc`].
    Tags,
    /// A sound's mouth curves ([`super::sound_mouth`]).
    Mouth,
    /// A bitmap's pixels and shape ([`super::textures`]).
    Textures,
    /// An animation graph's documents ([`super::anim`]).
    Anim,
}

impl Stack {
    /// What a step of this stack changed, for the log.
    fn what(self) -> &'static str {
        match self {
            Stack::Tags => "the tag",
            Stack::Mouth => "the mouth curve",
            Stack::Textures => "the bitmap",
            Stack::Anim => "the animation",
        }
    }

    /// Take its step of tag `id`'s document in `app`: the newest not undone
    /// (`undo`), or the oldest undone that is newer than `floor`. Whether
    /// one moved. The tag document's steps are taken by `App::doc_step`,
    /// which names the field the step wrote.
    fn take_in(self, app: &mut App, id: TagId, undo: bool, floor: u64) -> bool {
        match self {
            Stack::Mouth => app.sound_mouth_step_in(id, undo),
            Stack::Textures => app.textures_undo_in(id, undo),
            Stack::Anim if undo => app.anim_undo_in(id),
            Stack::Anim => app.anim_redo_in(id, floor),
            Stack::Tags => unreachable!("the tag document's steps are taken by App::doc_step"),
        }
    }
}

/// What the window draws under the bar: the editor of the front document.
/// The window has no tool tabs; this is read from the front tab and the
/// panels it brings ([`App::surface`]), and the command pane's editor
/// commands ask for one ([`Action::Show`]).
///
/// [`Action::Show`]: super::Action::Show
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// The map's scene: the browser, the outliner, the viewport.
    Scene,
    /// The tag field panel and the editors of the tag kinds.
    Tags,
    /// The map's scripts, read only.
    Scripts,
    Playlists,
    UiScreens,
    Hud,
    Package,
}

impl Surface {
    /// The surfaces the View menu lists for opening an editor. The UI
    /// screens and the HUD are benches ([`Surface::UiScreens`] and
    /// [`Surface::Hud`] stay the surfaces their documents show on, but
    /// are opened from a link: `screen:` and `hud:` addresses, `wgit`,
    /// `nhdt`; docs/apps/studio/benches.md).
    pub const EDITORS: [(Surface, &'static str); 2] = [
        (Surface::Scene, "Level"),
        (Surface::Playlists, "Playlists"),
    ];

    /// The surface shares the map's panels (browser, scene, tags,
    /// scripts, viewport and inspector).
    pub fn is_map(self) -> bool {
        matches!(self, Surface::Scene | Surface::Tags | Surface::Scripts)
    }

    /// The holder of the document this surface shows.
    pub fn tool(self) -> ToolKind {
        match self {
            Surface::Scene => ToolKind::Scenario,
            Surface::Tags => ToolKind::Tags,
            Surface::Scripts => ToolKind::Scripts,
            Surface::Playlists => ToolKind::Playlists,
            Surface::UiScreens => ToolKind::UiScreens,
            Surface::Hud => ToolKind::Hud,
            Surface::Package => ToolKind::Package,
        }
    }
}

impl From<ToolKind> for Surface {
    fn from(tool: ToolKind) -> Self {
        match tool {
            ToolKind::Scenario => Surface::Scene,
            // A picture is a tag with a page of its own.
            ToolKind::Tags | ToolKind::Textures => Surface::Tags,
            ToolKind::Scripts => Surface::Scripts,
            ToolKind::Playlists => Surface::Playlists,
            ToolKind::UiScreens => Surface::UiScreens,
            ToolKind::Hud => Surface::Hud,
            ToolKind::Package => Surface::Package,
        }
    }
}

/// The layout the tab in front picks (docs/apps/studio/studio-redesign.md, "The
/// shell"). Each has its own dock layout and keeps the document it had in
/// front and the tool that showed it while another is shown
/// ([`ScopeState`]). Project is the layout of the Home tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Home: the levels and the packages. No document of its own; it is
    /// where the window starts.
    Project,
    /// One level: its placements, its scripts, its bitmaps and its Forge
    /// variants.
    Level,
    /// What every game uses: game types, playlists, menus, HUDs, voices.
    Engine,
    /// What the disc shipped: every tag, field by field.
    Disc,
    /// What ships: the package and its items.
    Package,
}

impl Scope {
    /// Every layout, Home's first.
    pub const ALL: [Scope; 5] = [
        Scope::Project,
        Scope::Level,
        Scope::Engine,
        Scope::Disc,
        Scope::Package,
    ];

    /// The layout's name, as `shell.tabs` answers it.
    pub fn id(self) -> &'static str {
        match self {
            Scope::Project => "project",
            Scope::Level => "level",
            Scope::Engine => "engine",
            Scope::Disc => "disc",
            Scope::Package => "package",
        }
    }

    /// The layout's title.
    pub fn title(self) -> &'static str {
        match self {
            Scope::Project => "Project",
            Scope::Level => "Level",
            Scope::Engine => "Engine",
            Scope::Disc => "Disc",
            Scope::Package => "Package",
        }
    }

    /// Its place in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The scope a tool's panels are docked in.
    pub fn of_tool(tool: ToolKind) -> Scope {
        match tool {
            ToolKind::Scenario | ToolKind::Scripts | ToolKind::Textures => Scope::Level,
            ToolKind::Playlists | ToolKind::UiScreens | ToolKind::Hud => {
                Scope::Engine
            }
            ToolKind::Tags => Scope::Disc,
            ToolKind::Package => Scope::Package,
        }
    }

    /// The tool a scope shows before it has had a document in front.
    /// Project has none: it draws its own home.
    pub fn home_tool(self) -> Option<ToolKind> {
        match self {
            Scope::Project => None,
            Scope::Level => Some(ToolKind::Scenario),
            Scope::Engine => Some(ToolKind::Playlists),
            Scope::Disc => Some(ToolKind::Tags),
            Scope::Package => Some(ToolKind::Package),
        }
    }
}

/// What a scope keeps while another is shown: the document it had in
/// front and the tool that showed it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScopeState {
    pub front: Option<Doc>,
    pub tool: Option<ToolKind>,
}

/// The scope shown and what each one keeps.
#[derive(Clone, Debug)]
struct Scopes {
    shown: Scope,
    kept: [ScopeState; 5],
    /// The tool and the front document when the scope was last settled.
    /// A change of either since then was made by a command, and the scope
    /// follows it ([`App::sync_scope`]).
    seen: (ToolKind, Option<Doc>),
}

impl Default for Scopes {
    fn default() -> Self {
        Self {
            shown: Scope::Project,
            kept: Default::default(),
            // The tool a new `App` starts on, with nothing open.
            seen: (ToolKind::Scenario, None),
        }
    }
}

/// Why the Playlists page's Save (File > Save, File > Save playlist file)
/// is off with no playlist file open.
pub const NO_PLAYLIST_FILE: &str = "Open a playlist file first";

/// The tools' documents, in the order their tabs are first given.
pub const TOOL_DOCS: [Doc; 11] = [
    Doc::Map,
    Doc::Playlists,
    Doc::Ui,
    Doc::Hud,
    Doc::Rules,
    Doc::Voice,
    Doc::Skulls,
    Doc::Campaigns,
    Doc::GameContent,
    Doc::Forge,
    Doc::Package,
];

impl Doc {
    /// The tool that holds a tool's document (`None` for a tag).
    pub fn holder(self) -> Option<ToolKind> {
        Some(match self {
            Doc::Map => ToolKind::Scenario,
            Doc::Playlists => ToolKind::Playlists,
            Doc::Ui => ToolKind::UiScreens,
            Doc::Hud => ToolKind::Hud,
            // The script editor draws over the Engine scope's surface.
            Doc::Rules => ToolKind::Playlists,
            Doc::SourceAsset(_) | Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_) => ToolKind::Tags,
            // The Voice screen (`ui::screens::voice`) stands on the field
            // panel's surface.
            Doc::Voice => ToolKind::Tags,
            // Game setup's tabs draw over the Engine bench, as the script does.
            Doc::Skulls | Doc::Campaigns | Doc::GameContent => ToolKind::Playlists,
            // The variant's window draws over the same surface.
            Doc::Forge => ToolKind::Tags,
            Doc::Package => ToolKind::Package,
            Doc::Tag(_) => return None,
        })
    }

    /// A tool document's id, the name `doc.*` takes for it.
    pub fn tool_id(self) -> Option<&'static str> {
        Some(match self {
            Doc::Map => "map",
            Doc::Playlists => "playlists",
            Doc::Ui => "ui",
            Doc::Hud => "hud",
            Doc::Rules => "rules",
            Doc::Voice => "voice",
            Doc::Skulls => "skulls",
            Doc::Campaigns => "campaigns",
            Doc::GameContent => super::game_setup::game_content::KIND,
            Doc::Forge => "forge",
            Doc::SourceAsset(_) => "item",
            Doc::Material(_) => "material",
            Doc::Sound(_) => "mix",
            Doc::Asset(_) => "asset",
            Doc::Package => "package",
            Doc::Tag(_) => return None,
        })
    }
}

impl App {
    /// The surface the front page brings forward.
    pub fn surface(&self) -> Surface {
        Surface::from(self.tool)
    }

    /// The surface the guard's pending action asks about.
    pub fn pending_surface(&self) -> Option<Surface> {
        self.pending_tool().map(Surface::from)
    }

    /// [`Tabs::set_item`]: the package item a tool document's tab was
    /// opened from. No tab, nothing kept.
    pub(super) fn set_tab_item(&mut self, doc: Doc, item: Option<String>, path: Option<String>) {
        self.tabs.set_item(doc, item, path);
    }

    /// The item whose id a tab answers: the tab holding `doc` was opened
    /// from a package item (`app::assets::open_item`).
    pub fn document_item(&self, doc: Doc) -> Option<&str> {
        self.tabs.item(doc)
    }
}

/// The tool an editor of the kind registry draws in. The field panel, the
/// Modeling section, audition, the animation window, the HUD and screen
/// editors and the scripts view of a tag all show in the Tags tool until
/// their own documents dock (the slices of docs/apps/studio/studio-redesign.md).
pub fn tool_for(editor: Editor) -> ToolKind {
    match editor {
        Editor::Scenario => ToolKind::Scenario,
        Editor::Textures => ToolKind::Textures,
        Editor::TagDataPanel
        | Editor::Modeling
        | Editor::Audition
        | Editor::Hud
        | Editor::UiScreens
        | Editor::Scripts
        | Editor::Animation => ToolKind::Tags,
    }
}

/// One tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub doc: Doc,
    /// For a tag: the map it was opened on.
    pub map: Option<String>,
    /// For a tool document opened from a package item (`item:<package>:<n>`):
    /// the item's asset id, which the tab's id answers, and the file it was
    /// opened from, kept so `sync_tabs` can see the editor still holds it.
    /// A script's path must match; a variant's is not checked (the
    /// variant's origin says nothing about a file).
    pub item: Option<String>,
    pub item_path: Option<String>,
    /// The tag bench as it was left, including its scope, lens and selection.
    pub(super) bench: Option<super::frame::Link>,
    /// A tag's preview tab: the next tag previewed takes its place. An
    /// edit, a double-click or a keeping open makes it a kept tab.
    pub preview: bool,
}

/// The open tabs, in order, the one in front, and the order they were
/// last in front (docs/apps/studio/frame.md, "Pages and focus").
#[derive(Clone, Debug, Default)]
pub struct Tabs {
    open: Vec<Tab>,
    front: Option<Doc>,
    /// Every open tab that has been in front, least recently first. A tab
    /// is in it once; closing it takes it out.
    history: Vec<Doc>,
    scopes: Scopes,
    /// The body each frame should draw against the one it drew
    /// ([`App::check_body`]).
    check: view::BodyCheck,
    /// The link pages open in the strip, in the order they opened, each
    /// with the link it was last on ([`App::sync_pages`]).
    links: Vec<(LinkPage, super::frame::Link)>,
    /// The levels' Scripts and Cinematics open in the strip, each with its
    /// level's key ([`App::sync_pages`]).
    level: Vec<(String, Page)>,
    /// Each tool page's switch and tab as last synced
    /// ([`App::sync_tool_pages`]).
    tools: tool_pages::Seen,
    /// The level open in flight (its load generation) and the page in
    /// front once it started: landing, the map's tab comes to the front
    /// only while that page still is ([`App::sync_tool_tabs`]).
    opening: Option<(u64, Page)>,
    /// The tool documents whose tab stays open with nothing in it: UI and
    /// HUD opened from the View menu with no screen or HUD picked
    /// ([`Self::hold`]). Closing the tab lets go.
    held: Vec<Doc>,
    /// The strip as the player set it out ([`App::move_tab`]); empty until
    /// a tab is moved.
    order: Vec<Page>,
    /// The tag tabs closed, the latest last: **Reopen closed tab** takes
    /// the latest that is still a tag of the map.
    closed: Vec<map::TagId>,
}

impl Tabs {
    /// The strip at the start: Home is open, behind whatever opens
    /// after it.
    pub(crate) fn starting() -> Tabs {
        let home = super::frame::Link {
            address: LinkPage::Home.address(),
            lens: "primary".into(),
            selection: None,
            scope: super::frame::Scope::Everywhere,
        };
        Tabs { links: vec![(LinkPage::Home, home)], ..Tabs::default() }
    }
    pub fn list(&self) -> &[Tab] {
        &self.open
    }
    pub fn front(&self) -> Option<Doc> {
        self.front
    }
    pub fn has(&self, doc: Doc) -> bool {
        self.open.iter().any(|t| t.doc == doc)
    }
    /// The open tabs that have been in front, least recently first.
    pub fn history(&self) -> &[Doc] {
        &self.history
    }
    /// Bring `doc` to the front (none: no tab in front). The tab becomes
    /// the most recently used.
    fn set_front(&mut self, doc: Option<Doc>) {
        self.front = doc;
        if let Some(doc) = doc {
            self.history.retain(|&d| d != doc);
            self.history.push(doc);
        }
    }
    /// Where the front goes when its tab closes: the most recently used
    /// tab still open, then World (the map's tab). None with neither.
    fn recent(&self) -> Option<Doc> {
        self.history
            .iter()
            .rev()
            .copied()
            .find(|&d| self.has(d))
            .or_else(|| self.has(Doc::Map).then_some(Doc::Map))
    }
    /// Keep `doc`'s tab open with nothing in it, until it is closed.
    pub(crate) fn hold(&mut self, doc: Doc) {
        if !self.held.contains(&doc) {
            self.held.push(doc);
        }
    }
    fn held(&self, doc: Doc) -> bool {
        self.held.contains(&doc)
    }
    fn add(&mut self, tab: Tab) {
        if !self.has(tab.doc) {
            self.open.push(tab);
        }
    }
    /// Add a tag's tab. A preview takes the place of the preview tab
    /// already open, as VS Code's does; a tag already open stays where it
    /// is, kept when this open keeps it.
    fn open_tag(&mut self, tab: Tab) {
        if let Some(open) = self.open.iter_mut().find(|t| t.doc == tab.doc) {
            open.preview &= tab.preview;
            return;
        }
        match self.open.iter().position(|t| t.preview).filter(|_| tab.preview) {
            Some(i) => {
                let replaced = self.open[i].doc;
                self.history.retain(|&d| d != replaced);
                for page in self.order.iter_mut().filter(|p| **p == Page::Doc(replaced)) {
                    *page = Page::Doc(tab.doc);
                }
                self.open[i] = tab;
            }
            None => self.open.push(tab),
        }
    }
    /// `to` has the tab of `from` from here on, where that is. One that is
    /// open already keeps its own.
    fn turn(&mut self, from: Doc, to: Doc) {
        if self.has(to) {
            return;
        }
        let Some(tab) = self.open.iter_mut().find(|t| t.doc == from) else { return };
        (tab.doc, tab.bench) = (to, None);
        for d in self.history.iter_mut().filter(|d| **d == from) {
            *d = to;
        }
        if self.front == Some(from) {
            self.front = Some(to);
        }
    }
    /// Set or clear the package item a tool document's tab was opened
    /// from, with the file it came from.
    fn set_item(&mut self, doc: Doc, item: Option<String>, path: Option<String>) {
        if let Some(t) = self.open.iter_mut().find(|t| t.doc == doc) {
            t.item = item;
            t.item_path = path;
        }
    }
    /// The item whose id the tab answers, if it was opened from one.
    fn item(&self, doc: Doc) -> Option<&str> {
        self.open
            .iter()
            .find(|t| t.doc == doc)
            .and_then(|t| t.item.as_deref())
    }
    /// Drop `doc`'s tab. The front moves to the most recently used tab
    /// left, then World ([`Self::recent`]); returns the new front when it
    /// moved.
    fn remove(&mut self, doc: Doc) -> Option<Doc> {
        let i = self.open.iter().position(|t| t.doc == doc)?;
        self.open.remove(i);
        self.held.retain(|&d| d != doc);
        self.history.retain(|&d| d != doc);
        if self.front != Some(doc) {
            return None;
        }
        self.front = self.recent();
        self.front
    }
}

impl App {
    /// The open tabs, in order.
    pub fn tabs(&self) -> &[Tab] {
        self.tabs.list()
    }
    /// The last bench this tab showed before another tab was focused.
    pub(super) fn tab_bench(&self, doc: Doc) -> Option<&super::frame::Link> {
        self.tabs.list().iter().find(|t| t.doc == doc)?.bench.as_ref()
    }

    /// The tab in front.
    pub fn front_doc(&self) -> Option<Doc> {
        self.tabs.front()
    }

    /// Every tab's name as the document strip shows it, in its order: the
    /// title (a HUD's after `HUD ·`), told apart from a twin by its key
    /// ([`told_apart`]), with `* ` while it has unsaved edits
    /// (docs/apps/studio/studio-redesign.md, "The document strip").
    pub fn tab_names(&self) -> Vec<(Doc, String)> {
        let docs = self.tabs.list();
        let titles: Vec<_> = docs
            .iter()
            .map(|tab| {
                let title = self.doc_title(tab.doc);
                if tab.doc == Doc::Hud && title != "HUD" { format!("HUD · {title}") } else { title }
            })
            .collect();
        let keys: Vec<_> = docs.iter().map(|tab| self.doc_key(tab.doc)).collect();
        told_apart(&titles, &keys)
            .into_iter()
            .zip(docs)
            .map(|(title, tab)| (tab.doc, if self.doc_dirty(tab.doc) { format!("* {title}") } else { title }))
            .collect()
    }

    /// The name of the tab in front ([`App::front_page`]), as the strip
    /// shows it: the window title's (`brand::title`). None with nothing open.
    pub fn front_tab_name(&self) -> Option<String> {
        if self.strip_pages().iter().all(|page| *page == Page::Link(LinkPage::Home)) {
            return None;
        }
        let doc = match self.front_page() {
            Page::World => Doc::Map,
            Page::Doc(doc) => doc,
            page => return Some(self.page_title(page)),
        };
        if self.of_menus(Page::Doc(doc)) && let Some(title) = self.design_title() {
            return Some(if self.doc_dirty(doc) { format!("* {title}") } else { title });
        }
        self.tab_names().into_iter().find(|(d, _)| *d == doc).map(|(_, name)| name)
    }

    /// The editor a tab's document opens in: a tool's for a tool document,
    /// the kind registry's for a tag.
    pub fn doc_tool(&self, doc: Doc) -> ToolKind {
        match doc {
            Doc::Tag(id) => tool_for(self.tag_editor(id)),
            other => other.holder().expect("a tool document"),
        }
    }

    fn tag_editor(&self, id: TagId) -> Editor {
        if self.fields_only.contains(&id) {
            return Editor::TagDataPanel;
        }
        self.tags
            .tag(id)
            .map_or(Editor::TagDataPanel, |t| kinds::kind(t.group).editor)
    }

    /// The tag's tab is open as Tag data ([`super::Action::OpenFields`]): the
    /// field panel shows it, and its group's own editor (the sound editor,
    /// the animation window, a picture) stays away.
    pub fn as_fields(&self, id: TagId) -> bool {
        self.fields_only.contains(&id)
    }

    /// A tab's id: a tool document's name (`map`, `variant`, `playlists`,
    /// `ui`, `hud`), a package item's `item:<package>:<n>`, a voice's
    /// `voice:<id>`, or a tag's `group:path` as `tag.*` takes it.
    pub fn doc_id(&self, doc: Doc) -> String {
        match doc {
            Doc::Tag(id) => match self.tags.tag(id) {
                Some(t) => format!("{}:{}", tags::defs::fourcc_text(t.group), t.name),
                None => format!("{:#010x}", id.0),
            },
            Doc::SourceAsset(_) => self.source_asset(doc).map(|s| s.id.clone()).unwrap_or_default(),
            Doc::Material(id) => format!("material:{id}"),
            Doc::Sound(id) => format!("mix:{id}"),
            Doc::Asset(id) => self.asset_docs.get(id).map(|a| a.key()).unwrap_or_default(),
            Doc::Voice => format!("voice:{}", self.voices.doc.as_deref().unwrap_or_default()),
            Doc::Forge => self
                .forge_variants
                .open
                .as_ref()
                .map_or_else(|| "forge".to_owned(), |open| open.asset()),
            other => match self.document_item(other) {
                Some(item) => item.to_owned(),
                None => other.tool_id().expect("a tool document").to_owned(),
            },
        }
    }

    /// The open tab `id` names: [`Self::doc_id`], the tool document's own
    /// name when its tab was opened from an item, or a tag's `0x...` id.
    pub fn find_doc(&self, id: &str) -> Option<Doc> {
        self.tabs.list().iter().map(|t| t.doc).find(|&d| {
            self.doc_id(d) == id
                || matches!(d, Doc::Tag(t) if format!("{:#010x}", t.0).eq_ignore_ascii_case(id))
                || d.tool_id().is_some_and(|t| t == id)
        })
    }

    /// What a tab shows as its name.
    pub fn doc_title(&self, doc: Doc) -> String {
        match doc {
            Doc::SourceAsset(_) => self.source_asset(doc).map(|s| s.title().to_owned()).unwrap_or_default(),
            Doc::Material(id) => self.shader_graphs.get(id).map(|g| g.title()).unwrap_or_default(),
            Doc::Sound(id) => self.mixes.get(id).map(|m| m.title()).unwrap_or_default(),
            Doc::Asset(id) => self.asset_docs.get(id).map(|a| a.title()).unwrap_or_default(),
            Doc::Map => self.loaded_map().or_else(|| self.loaded_halo1()).map_or_else(|| "map".to_owned(), |map| self.name_of_map(map)),
            // The page's name until a file is open: no document yet.
            Doc::Playlists if !self.hoppers.is_open() => "Playlists".to_owned(),
            Doc::Playlists => self.hoppers.path().and_then(|p| p.file_name()).map_or_else(
                || "untitled playlists".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            ),
            // The screen open in it, else the page of all of them. The
            // tab's mark is every screen's edits: the title names the
            // edited screens other than the one shown.
            Doc::Ui => {
                let open = self.front_doc() == Some(doc) && self.frame.chain.current().is_some_and(|link| super::frame::brought_by(link, doc));
                let (shown, screen) = match self.ui_screens.pick.as_ref().filter(|_| open) {
                    Some(Pick::Native { screen, state }) => (format!("{screen} / {state}"), Some(screen.as_str())),
                    Some(Pick::Retail { tag, .. }) => (tag.clone(), None),
                    None => ("Menus and HUD".to_owned(), None),
                };
                let others: Vec<String> = self
                    .ui_screens
                    .edit
                    .dirty_screens()
                    .into_iter()
                    .filter(|s| Some(s.as_str()) != screen)
                    .collect();
                match others.as_slice() {
                    [] => shown,
                    [one] => format!("{shown} · {one} changed"),
                    more => format!("{shown} · {} screens changed", more.len()),
                }
            }
            Doc::Hud if crate::ui::sandbox::mix_title(self).is_some() => crate::ui::sandbox::mix_title(self).unwrap_or_default().to_owned(),
            Doc::Hud => self.hud.own().map_or_else(|| "HUD".to_owned(), |s| s.name.clone()),
            Doc::Rules => self.rules.display_name(),
            Doc::Skulls => "Skulls".to_owned(),
            Doc::Campaigns => "Campaigns".to_owned(),
            Doc::GameContent => "Game content".to_owned(),
            Doc::Package => self.package_document.name().unwrap_or("Package").to_owned(),
            Doc::Voice => self
                .voices
                .doc
                .as_deref()
                .and_then(|id| self.voice_status(id))
                .map_or_else(|| "voice".to_owned(), |v| v.name),
            Doc::Forge => self
                .forge_variants
                .open
                .as_ref()
                .map_or_else(|| "Forge variant".to_owned(), |open| open.doc.title.clone()),
            Doc::Tag(id) => match self.tags.tag(id) {
                Some(t) => kinds::file_name(&super::tag_api::display_name(&self.tags, id), t.group),
                None => "Missing tag".to_owned(),
            },
        }
    }

    /// The open level has edits it was not saved with.
    pub fn level_unsaved(&self) -> bool {
        self.tool_dirty(ToolKind::Scenario)
    }

    /// The tab's document has unsaved edits. A tag's are the map's: a tag
    /// is dirty while it has changed bytes in an unsaved map, or the shape it
    /// draws or a line's mouth was edited there, and a graph while a clip of it is not saved.
    pub fn doc_dirty(&self, doc: Doc) -> bool {
        match doc {
            Doc::Tag(id) => {
                (self.tool_dirty(ToolKind::Scenario) && (self.tags.is_changed(id) || self.shape_edited(id) || self.mouth_drawn_over(id)))
                    || self.unsaved_animation_docs().iter().any(|(doc, ..)| self.anim_doc_tag(*doc).is_ok_and(|graph| graph == id))
                    || self.picture_dirty(id)
                    || self.mouths_unsaved(Some(id))
            }
            // The game type page: its script, its variant and its map setup.
            Doc::Rules => super::game_setup::game_type::Lens::ALL.iter().any(|&lens| self.game_type_dirty(lens)),
            Doc::SourceAsset(_) => match self.own_picture(doc) {
                Some(own) => self.pixels.is_edited(&own.tag),
                None => self.vr_grip(doc).is_some_and(|grip| grip.dirty()),
            },
            Doc::Material(id) => self.shader_graphs.get(id).is_ok_and(|g| g.is_changed()),
            Doc::Sound(id) => self.mixes.get(id).is_ok_and(|m| m.is_changed()),
            Doc::Asset(id) => self.asset_docs.get(id).is_ok_and(|a| a.history.dirty()),
            // Lines that are said and not kept are the batch's, not a
            // document's edits: nothing to ask about on close.
            Doc::Voice => false,
            // Each tab's mark is its own: the sets, the campaign, the
            // variant, whichever tab is in front.
            Doc::Skulls => self.game_setup.skulls.dirty(),
            Doc::Campaigns => self.game_setup.campaign.dirty(),
            // Game content edits nothing of its own: its rows open their editors.
            Doc::GameContent => false,
            Doc::Forge => self.forge_variants.open.as_ref().is_some_and(|open| open.dirty()),
            // Events changed on the level are the script's, and its Save
            // writes them.
            Doc::Map => self.tool_dirty(ToolKind::Scenario) || self.tool_dirty(ToolKind::Textures) || self.events_unsaved(),
            Doc::Hud => self.tool_dirty(ToolKind::Hud) || !self.sandbox_design.unsaved().is_empty(),
            other => self.tool_dirty(other.holder().expect("a tool document")),
        }
    }

    /// What closing `doc`'s tab asks about first (Save, Discard or Cancel,
    /// `app::pending_edits`, [`super::pending_edits::Scope::Doc`]): only
    /// the drafts the close leaves with no editor. A skull set's or a
    /// campaign's unsaved edits; on the game type page its file's (the
    /// rules and the presets, one file, asked about as its Rules). A map
    /// setup's are the open map's, asked about with it. Other tabs close as
    /// they always do.
    pub fn doc_edits(&self, doc: Doc) -> Vec<super::game_setup::game_type::Lens> {
        use super::game_setup::game_type::Lens;
        let own = match doc {
            Doc::Skulls | Doc::Campaigns | Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_) => self.doc_dirty(doc),
            Doc::Rules => self.game_type_dirty(Lens::Presets),
            _ => return Vec::new(),
        };
        if own { vec![Lens::Rules] } else { Vec::new() }
    }

    /// Save the edits closing `doc` asks about ([`Self::doc_edits`]), each
    /// to its own place. A save that fails keeps the tab and says why.
    pub(super) fn save_doc_edits(&mut self, doc: Doc) -> Result<(), String> {
        if doc == Doc::Rules {
            for lens in self.doc_edits(doc) {
                self.game_type_save(lens)?;
            }
            return Ok(());
        }
        let action = self.doc_save_action(doc).ok_or_else(|| format!("{} has nothing to save", self.doc_title(doc)))?;
        // The save's own reason, as every caller says it (Close page,
        // Quit, the package page's unsaved list), never a pointer to the log.
        let lines = self.run_logged(action);
        if self.doc_dirty(doc) { Err(super::pending_edits::save_failure(&lines)) } else { Ok(()) }
    }

    /// Drop the edits closing `doc` asks about: the set, campaign or
    /// variant goes back to what was last opened or saved; on the game
    /// type page, the script's text and the variant.
    pub(super) fn discard_doc_edits(&mut self, doc: Doc) {
        match doc {
            Doc::Skulls => self.open_one_discard(Saved::Skulls),
            Doc::Campaigns => self.open_one_discard(Saved::Campaign),
            Doc::Rules => {
                if self.rules.dirty() {
                    self.rules.revert();
                }
            }
            Doc::Material(id) => {
                let _ = self.shader_graphs.discard(id);
            }
            Doc::Sound(id) => {
                if let Ok(mix) = self.mixes.get_mut(id) {
                    mix.discard();
                }
            }
            Doc::Asset(id) => self.asset_discard(id),
            Doc::SourceAsset(_) => {
                if let Some(own) = self.own_picture(doc) {
                    self.pixels.forget(&own.tag);
                }
            }
            _ => {}
        }
    }

    /// The tab's own undo stack can undo, and redo. A tag's is every step
    /// of its document (`Stack`): it can undo while one is not undone,
    /// and redo while an undone step is newer than every step that is (a
    /// step made after an undo leaves the undone ones wrong). The map's
    /// scripts are the map document's while the Scripts surface shows them,
    /// and a target in edit mode or the whole BSP takes the map's undo
    /// (docs/tools/mesh-edit/modeling.md).
    pub fn doc_can(&self, doc: Doc) -> (bool, bool) {
        match doc {
            // The steps of a smaller copy are its own (`super::picture_copies`).
            Doc::Tag(id) if self.copy_of_bitmap(id) => {
                let steps = self.pixels.doc.as_ref();
                steps.map_or((false, false), |d| (d.undo_len() > 0, d.redo_len() > 0))
            }
            Doc::Tag(id) => {
                let top = self.doc_top(id);
                let floor = top.map_or(0, |(_, serial)| serial);
                (top.is_some(), self.doc_redo(id, floor).is_some())
            }
            Doc::Map if self.scripts_in_front() => {
                self.scripts.edit.as_ref().map_or((false, false), |d| {
                    let (undo, redo) = d.depth();
                    (undo > 0, redo > 0)
                })
            }
            Doc::Map => {
                let (shape, map) = (self.geometry_can(), self.map_can());
                (shape.0 || map.0, shape.1 || map.1)
            }
            // The Presets lens has its own history (one step a form change),
            // and so have the script's options; the text widget keeps what
            // is typed.
            Doc::Rules if self.game_setup.game_type.lens == super::game_setup::game_type::Lens::Presets => {
                self.game_setup.presets.can(&self.rules.text)
            }
            Doc::Rules => self.rules.form.can(&self.rules.text),
            // A camera track's is its editor's (`app::assets::camera_track`).
            Doc::SourceAsset(_) if self.own_picture(doc).is_some() => self.own_picture_can(doc),
            Doc::SourceAsset(_) => match self.camera_track_tab(doc) {
                Some(asset) => self.camera_track_can(&asset),
                None => self.vr_grip(doc).map_or((false, false), |grip| grip.can()),
            },
            Doc::Material(id) => self
                .shader_graphs
                .get(id)
                .map_or((false, false), |g| (g.doc.can_undo(), g.doc.can_redo())),
            Doc::Sound(id) => self.mixes.get(id).map_or((false, false), |m| m.can()),
            Doc::Asset(id) => self.asset_docs.get(id).map_or((false, false), |a| {
                let (undo, redo) = a.history.can();
                (undo.is_some(), redo.is_some())
            }),
            // The skull set's and the campaign's own histories.
            Doc::Skulls => self.open_one_can(Saved::Skulls),
            Doc::Campaigns => self.open_one_can(Saved::Campaign),
            // What a voice is taught with. Its lines are rows: Remove takes one away.
            Doc::Voice if self.voices.pane == super::voices::Pane::Teach => self.teach_can(),
            Doc::Voice | Doc::Package | Doc::GameContent => (false, false),
            // Each field edit is a step of the variant's own stack.
            Doc::Forge => self
                .forge_variants
                .open
                .as_ref()
                .map_or((false, false), |open| open.can()),
            Doc::Playlists => (self.hoppers.can_undo(), self.hoppers.can_redo()),
            Doc::Ui => (self.ui_can_undo_redo(false), self.ui_can_undo_redo(true)),
            Doc::Hud => self.hud_can(),
        }
    }

    /// A tool's document is open.
    fn tool_doc_open(&self, doc: Doc) -> bool {
        match doc {
            Doc::Map => self.session.is_open() || self.loaded_halo1().is_some(),
            Doc::Playlists => self.hoppers.is_open() || self.tabs.held(doc),
            Doc::Ui => self.ui_screens.pick.is_some() || self.tabs.held(doc),
            // A HUD of the level or of a map looked in is its tag's tab.
            Doc::Hud => self.hud.own().is_some() || self.tabs.held(doc),
            Doc::Rules => self.rules.opened,
            Doc::Voice => self.voices.doc.is_some(),
            // Open from their page key until closed; what they edit stays
            // in `game_setup` either way.
            Doc::Skulls | Doc::Campaigns => self.tabs.held(doc),
            Doc::GameContent => self.game_setup.hub,
            Doc::Forge => self.forge_variants.open.is_some(),
            Doc::Package => self.package_document.id().is_some(),
            Doc::Tag(_) => false,
            Doc::SourceAsset(_) | Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_) => false,
        }
    }

    /// Give every open tool document a tab (a new one comes to the front)
    /// and drop the tabs of closed ones, and of tags whose map is no
    /// longer the one open. A tab opened from a package item keeps its
    /// item id only while the editor still holds that item's file (a
    /// script); the others are cleared when the document is replaced.
    pub fn sync_tabs(&mut self) {
        self.sync_tool_tabs(true);
    }

    pub(crate) fn sync_tool_tabs(&mut self, focus_new: bool) {
        // A level that lands late does not take the front: the map's new
        // tab comes forward only while the page in front is the one in
        // front when its open started (docs/apps/studio/frame.md, "Pages
        // and focus").
        let late = self.tabs.opening.is_some_and(|(_, page)| page != self.front_page());
        for doc in TOOL_DOCS {
            let open = self.tool_doc_open(doc);
            if open && !self.tabs.has(doc) {
                self.tabs.add(Tab {
                    doc,
                    map: None,
                    item: None,
                    item_path: None,
                    bench: None,
                    preview: false,
                });
                // A map opened to show one of its tags (Open in a map, the
                // edit line's map pick) leaves that tag's tab in front.
                let for_tag = doc == Doc::Map && matches!(self.tabs.front, Some(Doc::Tag(_)));
                // Picking the screen beside the Strings table opens its
                // preview while the Strings page keeps focus.
                let for_strings = doc == Doc::Ui && self.front_page() == Page::Link(LinkPage::Strings);
                if focus_new && !for_tag && !for_strings && !(doc == Doc::Map && late) {
                    self.tabs.set_front(Some(doc));
                    if doc == Doc::Rules {
                        self.set_tool(ToolKind::Playlists);
                    }
                }
            } else if !open && self.tabs.has(doc) {
                self.tabs.remove(doc);
            }
        }
        // Each open material, sound and new asset has its tab, wherever it was opened from.
        let materials = self.shader_graphs.all().iter().map(|g| Doc::Material(g.id));
        let assets = self.asset_docs.all().iter().map(|a| Doc::Asset(a.id));
        let own: Vec<Doc> = materials.chain(self.mixes.all().iter().map(|m| Doc::Sound(m.id))).chain(assets).collect();
        for &doc in &own {
            self.tabs.add(Tab { doc, map: None, item: None, item_path: None, bench: None, preview: false });
        }
        // A script tab's item id answers only its own file.
        if self.tabs.item(Doc::Rules).is_some() {
            let path = self
                .tabs
                .list()
                .iter()
                .find(|t| t.doc == Doc::Rules)
                .and_then(|t| t.item_path.clone());
            let held = path
                .as_deref()
                .zip(self.rules.path.as_deref())
                .is_some_and(|(kept, open)| std::path::Path::new(kept) == open);
            if !held {
                self.tabs.set_item(Doc::Rules, None, None);
            }
        }
        let loaded = self
            .session
            .is_open()
            .then(|| self.loaded.clone())
            .flatten();
        let stale: Vec<Doc> = self
            .tabs
            .list()
            .iter()
            .filter(|t| match t.doc {
                Doc::Tag(_) => t.map != loaded,
                Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_) => !own.contains(&t.doc),
                _ => false,
            })
            .map(|t| t.doc)
            .collect();
        for doc in stale {
            self.tabs.remove(doc);
        }
        if self.tabs.front.is_some_and(|f| !self.tabs.has(f)) {
            self.tabs.front = self.tabs.recent();
        }
        // A tag id means another tag on another map: the mark goes with
        // its tab.
        let tabs = &self.tabs;
        self.fields_only.retain(|id| tabs.has(Doc::Tag(*id)));
        // An edit keeps a preview tab open.
        let tags = &self.tags;
        for tab in &mut self.tabs.open {
            if tab.preview && matches!(tab.doc, Doc::Tag(id) if tags.is_changed(id)) {
                tab.preview = false;
            }
        }
        self.sync_scope();
        // The page in front once a level's open is under way (Home and the
        // Tags home have given way to it by then); forgotten when it ends.
        if self.loads.busy() {
            let generation = self.loads.generation();
            if self.tabs.opening.is_none_or(|(started, _)| started != generation) {
                self.tabs.opening = Some((generation, self.front_page()));
            }
        } else {
            self.tabs.opening = None;
        }
    }

    /// Keep a preview tab open: the next preview no longer replaces it
    /// (a double-click on the tab or its row, **Keep open**).
    pub fn pin_doc(&mut self, doc: Doc) {
        if let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == doc) {
            tab.preview = false;
        }
    }

    /// Make a kept tab a preview tab again: the next preview replaces it
    /// (the tab menu's **Unpin**).
    pub fn unpin_doc(&mut self, doc: Doc) {
        if let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == doc && t.doc != Doc::Map) {
            tab.preview = true;
        }
    }

    /// The documents a tab menu's batch close takes (docs/apps/studio/frame.md,
    /// "Pages and focus"): only saved ones, never the map's tab, so no
    /// close asks about edits. `Others` are every other tab's, `Right` the
    /// tabs' after `doc`, `Saved` every tab's, `doc` included.
    pub fn batch_close(&self, doc: Doc, batch: CloseBatch) -> Vec<Doc> {
        let open = self.tabs.list();
        let strip = self.strip_pages();
        let place = |doc| strip.iter().position(|p| *p == if doc == Doc::Map { Page::World } else { Page::Doc(doc) });
        let at = place(doc);
        open.iter()
            .map(|t| t.doc)
            .filter(|&d| match batch {
                CloseBatch::Others => d != doc,
                CloseBatch::Right => at.is_some() && place(d) > at,
                CloseBatch::Saved => true,
            })
            .filter(|&d| d != Doc::Map && !self.doc_dirty(d))
            .collect()
    }

    /// Why a tab menu's batch close has nothing to close, if it has not.
    pub fn batch_close_off(&self, doc: Doc, batch: CloseBatch) -> Option<&'static str> {
        if !self.batch_close(doc, batch).is_empty() {
            return None;
        }
        Some(match batch {
            CloseBatch::Others => "No other saved document is open",
            CloseBatch::Right => "No saved document to the right",
            CloseBatch::Saved => "No saved document is open: save first",
        })
    }

    /// The tag tab **Reopen closed tab** brings back: the latest closed
    /// that is a tag of the open map and not open again.
    pub fn reopenable(&self) -> Option<TagId> {
        self.tabs
            .closed
            .iter()
            .rev()
            .copied()
            .find(|&id| self.tags.tag(id).is_some() && !self.tabs.has(Doc::Tag(id)))
    }

    /// Why **Reopen closed tab** cannot run now.
    pub fn reopen_off(&self) -> Option<&'static str> {
        self.reopenable().is_none().then_some("No closed tag tab to reopen")
    }

    /// **Reopen closed tab** (Shift+Cmd+T): the latest closed tag tab, in
    /// front.
    pub fn reopen_closed(&mut self) {
        let Some(id) = self.reopenable() else {
            return self.info("No closed tag tab to reopen");
        };
        self.tabs.closed.retain(|&c| c != id);
        if self.open_tag_beside(id) {
            self.focus_tab(Doc::Tag(id));
        }
    }

    /// Open a tag of the open map in a kept tab just after the tab in
    /// front, which stays in front (a Cmd/Ctrl-click in a tag list). The
    /// scenario tag is the map's own tab. Whether a tab is open for it.
    pub fn open_tag_beside(&mut self, id: TagId) -> bool {
        self.sync_tabs();
        if self.browsing().is_some() {
            return false;
        }
        self.sync_tags();
        let Some(t) = self.tags.tag(id) else { return false };
        if kinds::kind(t.group).editor == Editor::Scenario {
            return false;
        }
        let doc = Doc::Tag(id);
        if self.tabs.has(doc) {
            self.pin_doc(doc);
            return true;
        }
        let at = self
            .tabs
            .front
            .and_then(|f| self.tabs.open.iter().position(|t| t.doc == f))
            .map_or(self.tabs.open.len(), |i| i + 1);
        self.tabs.open.insert(at, Tab {
            doc,
            map: self.loaded.clone(),
            item: None,
            item_path: None,
            bench: None,
            preview: false,
        });
        true
    }

    /// Where the edits of a tag's tab go: its bench's scope while it is in
    /// front, else the scope it was left with, else the open level's. None
    /// for a tool's document and a tag this map may not write.
    pub fn tab_scope(&self, doc: Doc) -> Option<super::frame::Scope> {
        use super::frame::Scope;
        let Doc::Tag(id) = doc else { return None };
        let t = self.tags.tag(id).filter(|t| t.access == super::tag_doc::Access::Edit)?;
        let key = ::tags::repo::TagKey::new(t.group, &t.name);
        let holds = |l: &&super::frame::Link| {
            matches!(&l.address, super::graph::Address::Tag { key: held, .. } if *held == key)
        };
        if self.front_doc() == Some(doc)
            && let Some(link) = self.frame.chain.current().filter(holds)
        {
            return Some(link.scope.clone());
        }
        if let Some(link) = self.tab_bench(doc).filter(holds) {
            return Some(link.scope.clone());
        }
        Some(self.loaded_map().map_or(Scope::Everywhere, |m| Scope::Level(m.to_owned())))
    }

    /// Home is the front page (`frame.strip` of `shell.tabs` names it
    /// `home`): the chain is on its link, or nothing else is open.
    pub fn home_front(&self) -> bool {
        self.front_page() == Page::Link(LinkPage::Home)
    }

    /// [`super::Action::ShowHome`]: bring the Home tab forward. The
    /// documents stay open and keep what they had in front.
    pub(crate) fn show_home(&mut self) {
        self.open_link_page(LinkPage::Home);
        self.set_scope(Scope::Project);
    }

    /// Something else comes forward: Home, if it was in front on
    /// its link, gives way and the chain is back at Here. The tab stays in
    /// the strip behind the page that came.
    pub(crate) fn leave_home(&mut self) {
        if self.frame.chain.current().is_some_and(|l| LinkPage::of(&l.address) == Some(LinkPage::Home)) {
            self.frame.chain.restore(None);
        }
    }

    /// Another level is in: a link page its open was started from gives way
    /// to it, and one that came to the front since stays, as in
    /// [`Self::sync_tool_tabs`].
    pub(in crate::app) fn level_landed(&mut self) {
        let front = self.front_page();
        let late = self.tabs.opening.is_some_and(|(_, page)| page != front);
        if late || self.frame.chain.current().is_none_or(|l| LinkPage::of(&l.address).is_none()) {
            return;
        }
        self.frame.chain.restore(None);
        let front = self.front_page();
        if let Some((_, page)) = &mut self.tabs.opening {
            *page = front;
        }
    }

    /// The layout shown.
    pub fn scope(&self) -> Scope {
        self.tabs.scopes.shown
    }

    /// What a scope keeps: the shown one's is as of the last
    /// [`Self::sync_tabs`].
    pub fn scope_state(&self, scope: Scope) -> ScopeState {
        self.tabs.scopes.kept[scope.index()]
    }

    /// The scope a tab's document is in: its editor's tool's, but a voice
    /// is the engine's and a Forge variant its level's, whatever surface
    /// their windows draw over.
    pub fn doc_scope(&self, doc: Doc) -> Scope {
        match doc {
            Doc::Voice | Doc::Skulls | Doc::Campaigns | Doc::GameContent => Scope::Engine,
            Doc::Forge => Scope::Level,
            other => Scope::of_tool(self.doc_tool(other)),
        }
    }

    /// The open tabs of a scope, in order.
    pub fn scope_tabs(&self, scope: Scope) -> impl Iterator<Item = &Tab> {
        self.tabs
            .list()
            .iter()
            .filter(move |t| self.doc_scope(t.doc) == scope)
    }

    /// The scope the tool and the front document are in. Never Project,
    /// which has neither.
    fn scope_of_front(&self) -> Scope {
        match self.tabs.front {
            Some(doc) if self.doc_tool(doc) == self.tool => self.doc_scope(doc),
            _ => Scope::of_tool(self.tool),
        }
    }

    /// Settle the scope after the commands since the last call: when one
    /// of them changed the tool or the front document (a tab opened or
    /// focused, an editor asked for, a map picked), the scope shown is the
    /// one that tool and document are in. The shown scope's kept state is
    /// then what is in front. [`Self::sync_tabs`] ends with it.
    fn sync_scope(&mut self) {
        let now = (self.tool, self.tabs.front);
        if self.tabs.scopes.seen != now {
            self.tabs.scopes.shown = self.scope_of_front();
            self.tabs.scopes.seen = now;
        }
        let shown = self.tabs.scopes.shown;
        if shown != Scope::Project {
            let front = self.tabs.front.filter(|&d| self.doc_scope(d) == shown);
            self.tabs.scopes.kept[shown.index()] = ScopeState {
                front,
                tool: Some(self.tool),
            };
        }
    }

    /// Show a layout. The window follows the tab in front on its own
    /// ([`Self::sync_scope`]); this is for the commands that bring a panel
    /// of another layout forward (`app::commands::panels`) and for Home
    /// ([`Self::show_home`]). The scope left keeps its front document and tool;
    /// the one shown brings back its own: the document it had in front if
    /// its tab is still open, else its newest tab, else the tool it last
    /// showed (its home tool the first time). Project shows its home and
    /// leaves the documents as they are. No document closes.
    pub(crate) fn set_scope(&mut self, scope: Scope) {
        self.sync_tabs();
        if scope == self.scope() {
            return;
        }
        let kept = self.scope_state(scope);
        if let Some(home) = scope.home_tool() {
            let doc = kept
                .front
                .filter(|&d| self.tabs.has(d) && self.doc_scope(d) == scope)
                .or_else(|| self.scope_tabs(scope).last().map(|t| t.doc));
            let tool = kept.tool.filter(|&t| Scope::of_tool(t) == scope);
            match doc {
                Some(doc) => {
                    self.focus_doc(doc);
                    // The map's scripts are a view of the map's own tab.
                    if doc == Doc::Map && tool == Some(ToolKind::Scripts) {
                        self.set_tool(ToolKind::Scripts);
                    }
                }
                None => {
                    let tool = tool.unwrap_or(home);
                    self.set_tool(tool);
                    self.follow_tool(tool);
                }
            }
        }
        self.tabs.scopes.shown = scope;
        self.tabs.scopes.seen = (self.tool, self.tabs.front);
        self.sync_scope();
    }

    /// The tool shown changed through its old tab: bring forward the tab
    /// it shows, if any (the tab of the tag the Tags tool shows, the tool's
    /// own document, else the map's for a view of the map).
    pub(super) fn follow_tool(&mut self, tool: ToolKind) {
        if self.tabs.front.is_some_and(|f| self.shows(f, tool)) {
            return;
        }
        let own = match tool {
            ToolKind::Tags => self.tags.selected.map(Doc::Tag),
            _ => TOOL_DOCS.into_iter().find(|d| d.holder() == Some(tool)),
        };
        let own = own.filter(|&d| self.tabs.has(d) && self.shows(d, tool));
        let map_view = matches!(
            tool,
            ToolKind::Scenario | ToolKind::Tags | ToolKind::Scripts | ToolKind::Textures
        );
        let map = (map_view && self.tabs.has(Doc::Map)).then_some(Doc::Map);
        self.tabs.set_front(own.or(map));
    }

    /// The script editor draws over the Playlists tool's surface, so a
    /// script tab in front would answer a request for the playlists. Asking
    /// for the Playlists tool brings the playlist document forward (or none,
    /// when no playlist file is open) and leaves the script's tab open.
    pub(super) fn leave_script_for(&mut self, tool: ToolKind) {
        if tool == ToolKind::Playlists && self.tabs.front == Some(Doc::Rules) {
            self.tabs.set_front(self.tabs.has(Doc::Playlists).then_some(Doc::Playlists));
            self.tabs.scopes.seen = (self.tool, self.tabs.front);
        }
    }

    /// `tool` shows `doc`: its editor's tool, and for a tag in the Tags
    /// tool, the tag selected there.
    fn shows(&self, doc: Doc, tool: ToolKind) -> bool {
        self.doc_tool(doc) == tool
            && match doc {
                Doc::Tag(id) => tool != ToolKind::Tags || self.tags.selected == Some(id),
                _ => true,
            }
    }

    /// Inspect a search result in Disc. Only a tab for this very tag of the
    /// editable map can own the field panel's header and undo target.
    pub(super) fn show_disc_inspector(&mut self, editable: Option<TagId>) {
        self.set_tool(ToolKind::Tags);
        let front = editable.map(Doc::Tag).filter(|&doc| {
            self.tabs.has(doc) && self.shows(doc, ToolKind::Tags)
        });
        self.tabs.set_front(front);
        self.tabs.scopes.shown = Scope::Disc;
        self.tabs.scopes.seen = (self.tool, self.tabs.front);
        self.sync_scope();
    }

    /// [`super::Action::OpenDoc`]: a tool document that is open comes to
    /// the front; a tag of the open map gets a tab (the scenario tag is the
    /// map's own).
    pub(super) fn open_doc(&mut self, doc: Doc) {
        self.open_document(doc, false);
    }

    /// An explicit tab open must show its editor before the first frame.
    /// Internal navigation uses open_doc to preserve its existing link.
    pub(super) fn open_tab(&mut self, doc: Doc) {
        self.open_document(doc, true);
    }

    fn open_document(&mut self, doc: Doc, select_bench: bool) {
        // A tag list's single click asks for the preview tab, once.
        let preview = std::mem::take(&mut self.frame.tab_open) == super::frame::TabOpen::Preview;
        self.sync_tabs();
        self.keep_bench();
        let doc = match doc {
            Doc::Tag(id) => {
                if self.browsing().is_some() {
                    return self.error(
                        "a browsed map's tags open in place in the Tags tool, not as tabs (tabs are the open map's tags): open the map to open its tags in tabs",
                    );
                }
                self.sync_tags();
                let Some(t) = self.tags.tag(id) else {
                    return self.error(format!("no tag {:#010x} in the open scenario", id.0));
                };
                if kinds::kind(t.group).editor == Editor::Scenario {
                    self.remember_tag(id, false);
                    Doc::Map
                } else {
                    let map = self.loaded.clone();
                    self.tabs.open_tag(Tab {
                        doc,
                        map,
                        item: None,
                        item_path: None,
                        bench: None,
                        preview,
                    });
                    doc
                }
            }
            Doc::SourceAsset(_) => {
                self.tabs.add(Tab {
                    doc,
                    map: None,
                    item: None,
                    item_path: None,
                    bench: None,
                    preview: false,
                });
                doc
            }
            other => other,
        };
        if !self.tabs.has(doc) {
            return self.error(format!(
                "no {} is open: open one first (doc.open)",
                self.doc_id(doc)
            ));
        }
        self.focus_doc(doc);
        if select_bench && self.front_doc() == Some(doc) {
            self.focus_document_bench(doc);
        }
    }

    /// Has tag `to` in the place of the tag in front: its tab, the page it
    /// is looked at in and the way that was come by stay.
    pub(crate) fn turn_tag(&mut self, to: TagId) -> Result<(), String> {
        let address = self.tag_address(to).ok_or("no such tag")?;
        let Some(from @ Doc::Tag(_)) = self.front_doc() else { return Err("no tag is in front".to_owned()) };
        let chain = &mut self.frame.chain;
        let link = chain.cursor.and_then(|c| chain.links.get_mut(c)).ok_or("no tag is in front")?;
        (link.address, link.selection) = (address, None);
        self.tabs.turn(from, Doc::Tag(to));
        self.open_doc(Doc::Tag(to));
        self.frame.front_seen = self.front_doc();
        Ok(())
    }

    /// Keep how the tag in front is looked at with its tab, before another
    /// document comes in front.
    fn keep_bench(&mut self) {
        if let Some(front) = self.front_doc()
            && let Some(link) = self.frame.chain.current()
            && let super::graph::Address::Tag { key, .. } = &link.address
            && (match front {
                Doc::Tag(id) => self.tags.tag(id).is_some_and(|t| t.group == key.group && t.name == key.path),
                Doc::Map => key.group.0 == *b"scnr",
                _ => false,
            })
            && let Some(tab) = self.tabs.open.iter_mut().find(|t| t.doc == front)
        {
            tab.bench = Some(link.clone());
        }
    }

    /// A tab clicked in the strip or focused by shell.focus. Internal tag
    /// navigation already has a chain link and calls focus_doc directly.
    pub(super) fn focus_tab(&mut self, doc: Doc) {
        if self.tabs.has(doc) {
            self.keep_bench();
            self.leave_home();
            if matches!(doc, Doc::Tag(_) | Doc::Map) {
                self.set_browse(None);
            }
        }
        self.focus_doc(doc);
        if self.front_doc() == Some(doc) {
            self.focus_document_bench(doc);
        }
    }

    /// Show the tab's document in its editor.
    pub(super) fn focus_doc(&mut self, doc: Doc) {
        self.sync_tabs();
        if !self.tabs.has(doc) {
            return self.error(format!("no tab {} is open", self.doc_id(doc)));
        }
        let tool = self.doc_tool(doc);
        self.set_tool(tool);
        if doc == Doc::Rules {
            // Picks the script's tab among the variant's panels.
            self.rules.show = true;
        }
        if let Doc::Tag(id) = doc {
            if tool == ToolKind::Textures {
                self.remember_tag(id, false);
                self.run(Action::Bitmap(BitmapAction::Select { tag: id, image: 0 }));
            } else {
                self.run(Action::Tag(TagAction::Select(id)));
            }
        }
        self.tabs.set_front(Some(doc));
        self.doc_trail.visit(doc);
        // The window follows the document to its scope, also when it was
        // in front already (a focus from Project).
        self.tabs.scopes.shown = self.doc_scope(doc);
        self.tabs.scopes.seen = (self.tool, self.tabs.front);
    }

    /// [`super::Action::CloseDoc`]: close a tool's document (the guard has
    /// asked about its edits), or a tag's tab (its edits stay the map's).
    /// Closing the front tab shows the most recently used tab left open,
    /// then World (the map's tab); with neither, Project. Closing a tab
    /// behind the front one, or any tab while Home is in front, leaves the
    /// front alone. A tab already gone does nothing.
    pub(super) fn close_doc(&mut self, doc: Doc) {
        // Not synced first: the unsaved-changes guard may have closed the
        // tool's document already, and its tab still says where it was.
        if !self.tabs.has(doc) {
            return;
        }
        let home = self.home_front();
        if doc == Doc::Forge && self.doc_dirty(doc) {
            return self.error(
                "the map variant has unsaved edits: save it, or undo them, before closing",
            );
        }
        if doc == Doc::Forge && self.forge_mode_on() {
            if let Err(why) = self.forge_mode_set(false) {
                self.error(why);
            }
            return;
        }
        if self.vr_grip(doc).is_some_and(|grip| grip.dirty()) {
            return self.error("The VR pose has unsaved edits. Save it or undo the changes before closing.");
        }
        let previous_front = self.tabs.front();
        match doc {
            Doc::Tag(id) => {
                self.fields_only.remove(&id);
                self.tabs.closed.retain(|&c| c != id);
                self.tabs.closed.push(id);
            }
            Doc::SourceAsset(index) => self.source_assets[index] = None,
            // The guard has asked about its changes.
            Doc::Material(id) => {
                let _ = self.shader_graphs.close(id, true);
            }
            Doc::Sound(id) => {
                if self.mix_playing() == Some(id) {
                    self.mix_stop(false);
                }
                self.mixes.close(id);
            }
            Doc::Asset(id) => self.asset_close(id),
            Doc::Map => {
                self.close_tool(ToolKind::Scenario);
                self.close_tool(ToolKind::Textures);
            }
            Doc::Ui => {
                self.close_tool(ToolKind::UiScreens);
                self.ui_screens.pick = None;
                self.menus_closed();
            }
            // The tab goes; the text stays in the editor for the next open.
            Doc::Rules => self.rules.opened = false,
            // The batch keeps its rows for the next open.
            Doc::Voice => self.voices.doc = None,
            // The sets, the campaign and the variant stay for the next
            // open; the tab lets go of its hold below.
            Doc::Skulls | Doc::Campaigns => {}
            Doc::GameContent => {
                self.game_setup.hub = false;
                self.game_setup.hub_focus = None;
            }
            Doc::Forge => {
                self.forge_variants.open = None;
                self.forge_variants.picker = false;
            }
            Doc::Package => {
                self.package_document.read = None;
                self.package_document.result = None;
            }
            other => self.close_tool(other.holder().expect("a tool document")),
        }
        self.tabs.remove(doc);
        self.sync_tabs();
        // Home stays in front, whatever tab the strip now has in front.
        if home {
            self.tabs.scopes.shown = Scope::Project;
            self.tabs.scopes.seen = (self.tool, self.tabs.front);
            return;
        }
        // Closing a background map can also close the tag in front: the
        // front moves only when its own tab is gone.
        if previous_front.is_none_or(|front| self.tabs.has(front)) {
            return;
        }
        match self.tabs.recent() {
            Some(next) => self.focus_tab(next),
            None => {
                self.tabs.set_front(None);
                self.frame.chain.restore(None);
                if doc == Doc::Package {
                    self.set_tool(ToolKind::Scenario);
                }
                // No tab used before and no level open: Home, where
                // the next one is picked.
                self.tabs.scopes.shown = Scope::Project;
                self.tabs.scopes.seen = (self.tool, self.tabs.front);
            }
        }
    }

    /// The stacks that hold the steps of tag `id`'s document
    /// ([`Stack`]): the tag document's, then its kind's editor's.
    fn doc_stacks(&self, id: TagId) -> impl Iterator<Item = Stack> {
        let editor = match self.shown_tags().tag(id).map(|t| &t.group.0) {
            Some(b"snd!") => Some(Stack::Mouth),
            Some(b"bitm") => Some(Stack::Textures),
            Some(b"jmad") => Some(Stack::Anim),
            _ => None,
        };
        [Some(Stack::Tags), editor].into_iter().flatten()
    }

    /// The stack holding the newest step of tag `id`'s document that is not
    /// undone, with the step's number.
    fn doc_top(&self, id: TagId) -> Option<(Stack, u64)> {
        self.doc_stacks(id)
            .filter_map(|stack| self.stack_top(stack, id).map(|serial| (stack, serial)))
            .max_by_key(|(_, serial)| *serial)
    }

    /// The stack holding the step a redo of tag `id`'s document takes: the
    /// oldest undone one that is newer than `floor`, the newest step not
    /// undone. An undone step at or below it was made wrong by that step.
    fn doc_redo(&self, id: TagId, floor: u64) -> Option<Stack> {
        self.doc_stacks(id)
            .filter_map(|stack| {
                self.stack_redo(stack, id, floor)
                    .filter(|serial| *serial > floor)
                    .map(|serial| (serial, stack))
            })
            .min_by_key(|(serial, _)| *serial)
            .map(|(_, stack)| stack)
    }

    /// The number of the step Undo (`undo`) or Redo of tag `id`'s document
    /// takes next, whichever stack holds it.
    pub(super) fn doc_next_serial(&self, id: TagId, undo: bool) -> Option<u64> {
        let top = self.doc_top(id).map(|(_, serial)| serial);
        if undo {
            return top;
        }
        let floor = top.unwrap_or(0);
        self.doc_stacks(id).filter_map(|stack| self.stack_redo(stack, id, floor).filter(|s| *s > floor)).min()
    }

    /// The number of the newest step of tag `id` not undone in `stack`.
    fn stack_top(&self, stack: Stack, id: TagId) -> Option<u64> {
        match stack {
            Stack::Tags => self.tags.step_serial(id),
            Stack::Mouth => self.sound_mouth_step(id),
            Stack::Textures => self.textures.step_serial(id),
            Stack::Anim => self.anim_step_serial(id),
        }
    }

    /// The number of the step of tag `id` a redo of `stack` takes next.
    fn stack_redo(&self, stack: Stack, id: TagId, floor: u64) -> Option<u64> {
        match stack {
            Stack::Tags => self.tags.redo_serial(id),
            Stack::Mouth => self.sound_mouth_redo_step(id),
            Stack::Textures => self.textures.redo_serial(id),
            Stack::Anim => self.anim_redo_serial(id, floor),
        }
    }

    /// A step of tag `id`'s document: the newest not undone (`undo`), or
    /// the oldest undone that is still right. The stack it came from and
    /// what it changed; `Ok(None)` with no step to take, `Err` when the tag
    /// document refuses.
    pub(super) fn doc_step(&mut self, id: TagId, undo: bool) -> Result<Option<(Stack, String)>, String> {
        let top = self.doc_top(id);
        let floor = top.map_or(0, |(_, serial)| serial);
        if undo {
            self.doc_forget_undone(id, floor);
        }
        let stack = if undo {
            top.map(|(stack, _)| stack)
        } else {
            self.doc_redo(id, floor)
        };
        let from = match stack {
            // The tag document names the field its step wrote.
            Some(Stack::Tags) => {
                // The images that were added with it go along.
                let serial = if undo { self.tags.step_serial(id) } else { self.tags.redo_serial(id) }.unwrap_or(0);
                if let Some(why) = self.carried_refusal(serial, undo) {
                    return Err(why);
                }
                let step = if undo {
                    self.tags.undo_tag(id)
                } else {
                    self.tags.redo_tag(id)
                };
                self.push_tag_patches();
                let step = step?;
                if step.is_some() {
                    self.carried_follow(serial, undo);
                }
                return Ok(step.map(|label| (Stack::Tags, label)));
            }
            Some(from) if from.take_in(self, id, undo, floor) => from,
            // Chosen from its stack, the step was gone or could not be taken.
            _ => return Ok(None),
        };
        Ok(Some((from, from.what().to_owned())))
    }

    /// [`super::Action::UndoDoc`] and [`super::Action::RedoDoc`]: a step of
    /// the tab's own undo stack.
    pub(super) fn undo_redo_doc(&mut self, doc: Doc, undo: bool) {
        if doc == Doc::Rules {
            // The Presets lens's history: the same step as its Undo and Redo.
            if self.game_setup.game_type.lens == super::game_setup::game_type::Lens::Presets {
                if !self.presets_step(undo) {
                    self.edit_nothing(undo);
                }
                return;
            }
            if !self.rules.form_step(undo) {
                self.info(host_shell::words::fixed("What you typed is undone in the text: click in it and press Cmd+Z"));
            }
            return;
        }
        if doc == Doc::Voice {
            if self.voices.pane != super::voices::Pane::Teach || !self.teach_step(undo) {
                self.edit_nothing(undo);
            }
            return;
        }
        if let Some(asset) = self.camera_track_tab(doc) {
            // The same step as the editor's own Undo and Redo buttons.
            return match self.camera_track_opened() {
                Some(open) if open == asset => self.camera_track_step(undo),
                _ => self.edit_nothing(undo),
            };
        }
        if self.own_picture(doc).is_some() {
            let done = self.own_picture_show(doc).and_then(|()| self.pixels_undo(!undo));
            match done {
                Ok(true) => {}
                Ok(false) => self.edit_nothing(undo),
                Err(why) => self.error(why),
            }
            return;
        }
        if matches!(doc, Doc::SourceAsset(_)) {
            if let Some(grip) = self.vr_grip_mut(doc) {
                grip.undo_redo(undo);
            }
            return;
        }
        if let Doc::Material(id) = doc {
            match self.shader_graphs.step(id, !undo) {
                Ok(true) => {}
                Ok(false) => self.edit_nothing(undo),
                Err(why) => self.error(why),
            }
            return;
        }
        if let Doc::Sound(id) = doc {
            match self.mix_undo_redo(id, undo) {
                Ok(Some(_)) => {}
                Ok(None) => self.edit_nothing(undo),
                Err(why) => self.error(why),
            }
            return;
        }
        if let Doc::Asset(id) = doc {
            match self.asset_undo_redo(id, undo) {
                Ok(true) => {}
                Ok(false) => self.edit_nothing(undo),
                Err(why) => self.error(why),
            }
            return;
        }
        if matches!(doc, Doc::Skulls | Doc::Campaigns) {
            let what = if doc == Doc::Skulls { Saved::Skulls } else { Saved::Campaign };
            if !self.open_one_step(what, undo) {
                self.edit_nothing(undo);
            }
            return;
        }
        if doc == Doc::GameContent {
            return self.info("Game content edits nothing of its own: its rows open their editors");
        }
        if doc == Doc::Voice {
            return self.info("a voice's lines are rows: Remove takes one away");
        }
        if doc == Doc::Forge {
            return self.forge_undo_redo(undo);
        }
        let Doc::Tag(id) = doc else {
            // The map's scripts are the map document's while the Scripts
            // surface shows them: a compile is its step.
            let tool = if doc == Doc::Map && self.scripts_in_front() {
                ToolKind::Scripts
            } else {
                self.doc_tool(doc)
            };
            return self.undo_redo(tool, undo);
        };
        if self.copy_of_bitmap(id) {
            match self.pixels_undo(!undo) {
                Ok(true) => {}
                Ok(false) => self.edit_nothing(undo),
                Err(why) => self.error(why),
            }
            return;
        }
        self.sync_tags();
        let mut last = self.doc_next_serial(id, undo);
        let mut done = self.doc_step(id, undo);
        // The steps of this tag that were made together with it go along
        // (`app::together`).
        while matches!(done, Ok(Some(_)))
            && let (Some(was), Some(next)) = (last, self.doc_next_serial(id, undo))
            && next != was
            && self.together.join(was, next)
        {
            done = self.doc_step(id, undo);
            last = Some(next);
        }
        match done {
            Ok(Some((_, what))) => {
                let verb = if undo { "undid" } else { "redid" };
                self.info(format!("{verb} {what} in {}", self.doc_title(doc)));
            }
            Ok(None) => self.edit_nothing(undo),
            Err(why) => self.error(why),
        }
    }

    /// The document whose undo stack Undo and Redo take: the tab in front
    /// while the Tags tool shows it (a camera track's: its editor's), the
    /// bitmap that was last chosen (its tab or not), or a tab drawn over
    /// the Engine bench in front (Game variants: the open variant's; Skulls
    /// and Campaigns: their own histories); else none (the tool's own).
    pub(super) fn undo_target(&self) -> Option<Doc> {
        match self.tool {
            ToolKind::Tags => self.tabs.front().filter(|&d| self.shows(d, ToolKind::Tags)),
            // A document drawn over the Engine bench (Skulls, Campaigns,
            // Game variants, the game type page, Game content) is its own
            // stack, never the playlist's behind it.
            ToolKind::Playlists => self
                .tabs
                .front()
                .filter(|&d| d != Doc::Playlists && d.holder() == Some(ToolKind::Playlists)),
            ToolKind::Textures => self.textures.selected.map(Doc::Tag),
            _ => None,
        }
    }

    /// The map's scripts are what is shown: the Scripts page, or the
    /// Scripts tool, which is not taken by opening the page. The compiles
    /// are the map's steps then.
    pub(super) fn scripts_in_front(&self) -> bool {
        self.tool == ToolKind::Scripts || self.front_page() == Page::Scripts
    }

    /// The tag whose tab is in front while the Tags tool shows it: the
    /// document a tag-kind editor (the sound editor) draws.
    pub fn front_tag_doc(&self) -> Option<TagId> {
        match self.undo_target()? {
            Doc::Tag(id) if self.tool == ToolKind::Tags => Some(id),
            _ => None,
        }
    }

    /// One tab as `shell.tabs` lists it.
    pub fn tab_json(&self, tab: &Tab) -> Value {
        let doc = tab.doc;
        let (can_undo, can_redo) = self.doc_can(doc);
        let mut v = json!({
            "doc": self.doc_id(doc),
            "key": self.doc_key(doc),
            "kind": match doc {
                Doc::Tag(_) => "tag",
                other => other.tool_id().expect("a tool document"),
            },
            "title": self.doc_title(doc),
            "tool": crate::api::tool_name(self.doc_tool(doc)),
            "dirty": self.doc_dirty(doc),
            "can_undo": can_undo,
            "can_redo": can_redo,
            "front": self.tabs.front() == Some(doc) && !self.home_front(),
        });
        if let Some(source) = self.source_asset(doc) {
            v["badge"] = if source.key.is_some() {
                json!(format!("new in {}", source.package))
            } else {
                json!(source.package)
            };
            v["asset"] = json!(source.asset());
            v["editor"] = json!(match &source.view {
                super::assets::SourceView::Tag(_) => "tag_source",
                super::assets::SourceView::Model(_) => "modeling",
                super::assets::SourceView::Picture(_) => "picture",
                super::assets::SourceView::VrGrip(_) => "vr_grip",
                super::assets::SourceView::CampaignEvolved { .. } => "campaign_evolved_source",
            });
        }
        if let Some(item) = &tab.item {
            v["item"] = json!(item);
        }
        if let Doc::Tag(id) = doc {
            v["editor"] = json!(self.tag_editor(id).id());
            // The tab it opens on: Tag data when it was opened as Tag data,
            // else the one its kind opens on (`frame::default_tab`).
            let opens = self.tag_address(id).map_or("data", |a| super::frame::default_tab(&a));
            v["tab"] = json!(if self.as_fields(id) { "data" } else { opens });
            v["id"] = json!(format!("{:#010x}", id.0));
            v["map"] = json!(tab.map);
            v["preview"] = json!(tab.preview);
            v["scope"] = json!(self.tab_scope(doc).map(|s| s.id()));
            if let Some(t) = self.tags.tag(id) {
                v["group"] = json!(kinds::group_id(t.group));
            }
        }
        v
    }
}

#[cfg(test)]
mod front_tests {
    use super::*;
    use crate::app::shell_tests::{Temp, app, kit_id};

    /// A tag opened with its map (`Action::OpenFields`) opens that map for it:
    /// the map's tab, new on the strip, leaves the tag's tab in front and
    /// open as Tag data (the pick used to end on the scenario).
    #[test]
    fn a_map_opened_for_a_tag_leaves_the_tags_tab_in_front() {
        let t = Temp::new("edit-only-in-map");
        let mut app = app(&t.0);
        let asset = {
            let tag = app.tags.tag(kit_id()).unwrap();
            format!("tag:{}:{}", tags::defs::fourcc_text(tag.group), tag.name)
        };
        app.dispatch(Action::OpenFields { asset, map: None });
        assert_eq!(app.front_doc(), Some(Doc::Tag(kit_id())));
        // The map's tab arrives after the tag's, as when the pick opened the map.
        app.tabs.remove(Doc::Map);
        assert!(!app.tabs.has(Doc::Map));
        app.sync_tabs();
        assert!(app.tabs.has(Doc::Map));
        assert_eq!(app.front_doc(), Some(Doc::Tag(kit_id())));
        assert!(app.as_fields(kit_id()));
    }

    /// The tag that comes in another's place has its tab and the way that was
    /// come by; one with a tab of its own is shown in that.
    #[test]
    fn a_tag_comes_in_the_place_of_the_one_in_front() {
        let t = Temp::new("turn-tag");
        let mut app = app(&t.0);
        app.dispatch(Action::OpenDoc(Doc::Tag(kit_id())));
        app.sync_bench();
        let other = app.tags.tags().iter().find(|t| t.id != kit_id() && t.group.0 != *b"scnr").map(|t| t.id).unwrap();
        let strip = |app: &App| app.tabs().iter().map(|t| t.doc).collect::<Vec<_>>();
        let (was, links) = (strip(&app), app.frame.chain.links.len());
        app.turn_tag(other).unwrap();
        let now: Vec<Doc> = was.iter().map(|d| if *d == Doc::Tag(kit_id()) { Doc::Tag(other) } else { *d }).collect();
        assert_eq!((strip(&app), app.front_doc()), (now.clone(), Some(Doc::Tag(other))));
        assert_eq!(app.frame.chain.links.len(), links);
        app.sync_bench();
        assert_eq!((strip(&app), app.front_doc()), (now, Some(Doc::Tag(other))), "it stays there");
        app.dispatch(Action::OpenDoc(Doc::Tag(kit_id())));
        app.sync_bench();
        let both = strip(&app);
        app.turn_tag(other).unwrap();
        assert_eq!((strip(&app), app.front_doc()), (both, Some(Doc::Tag(other))));
    }
}
