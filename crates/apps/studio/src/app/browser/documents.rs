//! The open map's tags in the browser, under the names the native build's
//! `App` gives them. One map is open and its edits go into the copy the page
//! downloads: there is no browsed map and no game, and a tag's edits go into
//! no package, so each of those answers that there is none.

use std::sync::Arc;

use map::{Map, TagId};

use super::App;
use super::environment::level_docs;
use super::patch_store::package_label;
use crate::app::frame::LibraryScope;
use crate::app::graph::Index;
use crate::app::level_values::{FieldValues, Reach, Stamp};
use crate::app::tag_changes::{Record, SaveReceipt, State};
use crate::app::tag_doc::TagDoc;
use crate::app::tag_run::TagsOf;
use crate::app::tag_shared::SharedAsk;
use crate::app::edit_lines;
use crate::app::working_package::Picker;
use crate::web::start::Ask;

/// How many tags the picker offers as opened of late.
const RECENT: usize = 12;

/// A picture the visitor is asked for: what it is for, and the file they
/// picked.
#[derive(Default)]
pub struct Pictures {
    asked: Option<String>,
    came: Option<(String, Vec<u8>)>,
}

/// What the last edits left to say.
#[derive(Default)]
pub struct Edits {
    /// The question a refused write into shared data asks the tab.
    pub(in crate::app) shared_ask: Option<SharedAsk>,
    /// Why the last edit to a tag was refused.
    pub(in crate::app) refused: Option<(TagId, String)>,
    /// The package picker, while it is open.
    pub picker: Option<Picker>,
}

impl Edits {
    pub fn open_picker(&mut self) {
        Picker::open(&mut self.picker);
    }
}

/// Said of every value a level could have of its own.
const NO_PACKAGES: &str = "Not in the browser: a value for one level alone is kept in a package, and a tag's edits here go into the copy of the map";

impl App {
    /// Read the tags of `map`, in place of the open one's, which stay when
    /// these cannot be read.
    pub(crate) fn load_tags<R: std::io::Read + std::io::Seek>(&mut self, name: &str, map: &mut Map<R>) -> Result<(), String> {
        let mut tags = TagDoc::new(tags::registry::Registry::builtin());
        tags.load(map).map_err(|e| e.to_string())?;
        self.close_map();
        if let Some(read) = tags.into_read() {
            self.tags.adopt(read);
        }
        self.map = Some(name.to_owned());
        self.tags_saved = None;
        Ok(())
    }

    /// Show the level `session` has open beside the tags already read, with
    /// what was edited of them.
    pub(crate) fn open_level(&mut self, session: scenario_edit::Session) {
        // The new session has none of the documents laid over it, even when
        // it is the same level again.
        level_docs::read_again(self);
        self.flocks_let_go();
        self.session = session;
        self.level = super::next_level();
        self.set_highlighted_uses(Vec::new());
        self.lighting_tool = Default::default();
        self.path_tool = Default::default();
        self.forget_geometry();
        self.encounters = Default::default();
        self.forget_creatures();
        self.events = Default::default();
        self.building_left();
        self.sync_tags();
        self.push_tag_patches();
        self.hold_level();
    }

    /// Close the level. The tags stay open, with their edits.
    pub(crate) fn close_level(&mut self) {
        self.put_tool_away();
        level_docs::read_again(self);
        self.flocks_let_go();
        self.session = scenario_edit::Session::new();
        self.level = super::next_level();
        self.set_highlighted_uses(Vec::new());
        self.lighting_tool = Default::default();
        self.path_tool = Default::default();
        self.forget_geometry();
        self.encounters = Default::default();
        self.forget_creatures();
        self.events = Default::default();
        self.sync_tags();
        self.drop_level();
    }

    /// Select, in place of a tool that works on the level that goes. What it
    /// had under way is kept first.
    fn put_tool_away(&mut self) {
        if let Err(why) = self.take_world_tool(super::world_tool::WorldTool::Select) {
            self.error(why);
        }
        self.desk_mut().terrain_forget();
    }

    /// What a copy of the open level named `name` writes, its tags' edits
    /// among them (`App::save_as`'s part of it).
    pub(crate) fn level_copy(&mut self, name: &str) -> Result<scenario_edit::SaveJob, String> {
        // The patched copy holds the placed pieces as part of the level.
        self.settle_pieces()?;
        self.push_tag_patches();
        if self.keeps_flocks() {
            let package = package_label(&self.patch_package(None)).to_owned();
            self.info(format!("The flocks are no part of a patched copy: this browser keeps them, in {package}"));
        }
        if let Some(package) = level_docs::kept_in(self) {
            let words = format!("The level's own sky, water and fog are no part of a patched copy: this browser keeps them, in {}", package_label(package));
            self.info(words);
        }
        self.session.file_save(name).map_err(|e| e.to_string())
    }

    /// Close the map: its tags, its level and their tabs.
    pub(crate) fn close_map(&mut self) {
        self.put_tool_away();
        level_docs::read_again(self);
        self.flocks_let_go();
        self.tags.close();
        self.session = scenario_edit::Session::new();
        self.level = super::next_level();
        self.map = None;
        self.tags_saved = None;
        self.set_highlighted_uses(Vec::new());
        self.lighting_tool = Default::default();
        self.path_tool = Default::default();
        self.forget_geometry();
        self.encounters = Default::default();
        self.forget_creatures();
        self.events = Default::default();
        self.recent.clear();
        self.edits = Edits::default();
        self.nav = Default::default();
        self.doc_trail = Default::default();
        self.tag_views = Default::default();
        self.tag_run = None;
        self.disc_waits = Default::default();
        self.audition.close_map();
        self.mixes.wait_for_none();
        self.model_view = Default::default();
        self.close_tabs();
    }

    /// Placements and tags number their steps together (`app::map_undo`).
    /// The tags are read when the map is opened, not here.
    pub fn sync_tags(&mut self) {
        // What a longer list needs is written with the level.
        self.tags.allow_growth = self.session.is_open() && self.session.allow_growth();
        self.session.share_steps(self.tags.step_clock());
    }

    pub fn shown_tags(&self) -> &TagDoc {
        &self.tags
    }

    pub fn shown_tags_mut(&mut self) -> &mut TagDoc {
        &mut self.tags
    }

    /// The Library lists the open map's tags, or those changed.
    pub fn library_scope(&self) -> LibraryScope {
        match self.frame.library.scope {
            LibraryScope::Changed => LibraryScope::Changed,
            _ => LibraryScope::Scenario,
        }
    }

    pub fn set_library_scope(&mut self, scope: LibraryScope) {
        self.frame.library.scope = scope;
    }

    /// No second map is browsed beside the open one.
    pub fn browsing(&self) -> Option<&str> {
        None
    }

    pub fn shown_map_name(&self) -> Option<&str> {
        self.map.as_deref()
    }

    /// The map whose level is open.
    pub fn loaded_map(&self) -> Option<&str> {
        self.map.as_deref()
    }

    pub(crate) fn shown_of(&self) -> TagsOf {
        TagsOf::Open
    }

    pub(crate) fn tags_of(&self, _of: TagsOf) -> &TagDoc {
        &self.tags
    }

    pub(crate) fn tags_of_mut(&mut self, _of: TagsOf) -> &mut TagDoc {
        &mut self.tags
    }

    pub(crate) fn map_of(&self, _of: TagsOf) -> Option<String> {
        self.map.clone()
    }

    /// What to call map `name`: the page reads no level cards.
    pub(crate) fn name_of_map(&self, name: &str) -> String {
        name.to_owned()
    }

    /// The tags opened of late, the latest first. The browser keeps no
    /// favourites.
    pub(crate) fn saved_tags(&self, recent: bool) -> Vec<TagId> {
        if recent { self.recent.clone() } else { Vec::new() }
    }

    pub(in crate::app) fn remember_tag(&mut self, id: TagId, _browsed: bool) {
        self.recent.retain(|&t| t != id);
        self.recent.insert(0, id);
        self.recent.truncate(RECENT);
    }

    /// The Index of what every map holds is built from the extracted tag
    /// library, which the page has none of.
    pub fn index_now(&self) -> Option<Arc<Index>> {
        None
    }

    pub fn sharing_text(&self, _key: &tags::repo::TagKey, _map: Option<&str>) -> Option<String> {
        None
    }

    /// Where the World's tools keep their documents
    /// (docs/apps/studio-web/web-editor.md, "What is kept").
    pub(crate) fn data_root(&self) -> std::path::PathBuf {
        crate::web::files::DATA.into()
    }

    /// No map made here is open: they are built where the whole disc is read.
    pub fn opened_package(&self) -> Option<&str> {
        None
    }

    /// An edit of the level goes in the patched copy, with the tags'.
    pub fn level_goes_to_package(&self) -> bool {
        false
    }

    /// Takes back the tag steps past `mark` (an undo-length mark), for an
    /// edit that was refused after it changed something.
    pub(crate) fn roll_back_tags(&mut self, mark: usize) {
        if self.tags.undo_len() > mark {
            self.tags.rollback(mark);
            self.push_tag_patches();
        }
    }

    /// Shows the picker for a picture. What is picked is for `id`.
    pub(crate) fn ask_picture(&mut self, id: &str) {
        self.pictures = Pictures { asked: Some(id.to_owned()), came: None };
        self.start.ask(Ask::Picture);
    }

    pub(crate) fn picture_came(&mut self, name: String, bytes: Vec<u8>) {
        if self.pictures.asked.is_none() {
            self.error(format!("{name}: nothing here takes this file"));
            return;
        }
        self.pictures.came = Some((name, bytes));
    }

    /// Whether a picture was picked for `id` that nothing took yet.
    pub(crate) fn picture_is_here(&self, id: &str) -> bool {
        self.pictures.asked.as_deref() == Some(id) && self.pictures.came.is_some()
    }

    /// The picture that was picked for `id`, once: its file's name and bytes.
    pub(crate) fn take_picture(&mut self, id: &str) -> Option<(String, Vec<u8>)> {
        if self.pictures.asked.as_deref() != Some(id) {
            return None;
        }
        self.pictures.came.take()
    }

    /// Writes the level's time of day once nothing is `held`: the browser has
    /// no Save for it. A sky of the level's own is kept with its light.
    pub(crate) fn keep_time_of_day(&mut self, held: bool) {
        let env = &self.pairing.environment;
        if held || !env.dirty() || self.level_sky().is_some() || self.unkept.as_ref() == Some(&env.draft) {
            return;
        }
        let draft = env.draft.clone();
        if let Err(why) = crate::app::environment::save(self) {
            self.unkept = Some(draft);
            self.error(format!("The time of day is not kept: {why}"));
        }
    }

    /// The files of the last visit are back: the time of day is read again,
    /// unless it was changed since.
    pub(crate) fn time_of_day_came_back(&mut self) {
        let env = &mut self.pairing.environment;
        if !env.dirty() {
            env.map = None;
        }
    }

    pub(crate) fn put_refusal(&self, _tag: TagId) -> Option<&'static str> {
        Some("Not in the browser: a tag's edits go into the copy of the map, not into a package. File > Save patched copy keeps every change")
    }

    pub(crate) fn put_in_package(&mut self, _tag: TagId) {}

    pub(crate) fn reach_in_force(&self, _of: TagsOf, _tag: &str) -> Reach {
        Reach::Everywhere
    }

    pub(crate) fn set_reach(&mut self, _reach: Reach) -> Result<(), String> {
        Err(NO_PACKAGES.to_owned())
    }

    // ---- the changes of the tags -------------------------------------------

    /// What the open map's edits changed of tag `only`, or of every tag:
    /// each field's value on the disc and in the draft. All are unsaved
    /// until the page downloads the patched copy.
    pub fn tag_records(&mut self, only: Option<TagId>, _saved: bool) -> Vec<Record> {
        let lines = match only {
            Some(id) => edit_lines::of_one(&self.tags, id),
            None => edit_lines::of_doc(&self.tags),
        };
        lines.items.into_iter().map(|item| self.record(item)).collect()
    }

    fn record(&self, item: edit_lines::Item) -> Record {
        Record {
            owners: self.tags.owners(item.addr.tag, item.addr.at, item.addr.len).tags,
            addr: item.addr,
            disc: item.disc,
            saved: item.saved,
            draft: item.draft,
            // The download holds every changed byte, whether a line says it
            // or not.
            state: State::Unsaved,
            package: None,
            patch: None,
            reach: None,
        }
    }

    /// No package takes a save here.
    pub fn save_receipt(&self) -> Option<&SaveReceipt> {
        None
    }

    pub(crate) fn level_stamp(&self) -> Stamp {
        Stamp::of_map(self.map.clone(), self.level)
    }

    pub(crate) fn level_values(&mut self, _only: Option<TagId>) -> Result<Vec<FieldValues>, String> {
        Ok(Vec::new())
    }

    pub(crate) fn level_clear(&mut self, _tag: TagId, _path: &str) -> Result<FieldValues, String> {
        Err(NO_PACKAGES.to_owned())
    }

    pub(crate) fn level_move(&mut self, _tag: TagId, _path: &str, _to: Reach) -> Result<FieldValues, String> {
        Err(NO_PACKAGES.to_owned())
    }

    /// Said when Undo or Redo has no step to take.
    pub(in crate::app) fn edit_nothing(&mut self, undo: bool) {
        self.info(if undo { "nothing to undo" } else { "nothing to redo" });
    }
}
