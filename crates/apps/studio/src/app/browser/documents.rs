//! The open map's tags in the browser, under the names the native build's
//! `App` gives them. One map is open: there is no browsed map and no game, so
//! each of those answers that there is none. What the edits of a tag are, and
//! the package they go into, is `app/edit_target.rs`, in both builds.

use std::sync::Arc;

use map::{Map, TagId};

use super::App;
use super::environment::level_docs;
use super::forge_page::LEAVE_FIRST;
use super::game_setup::Saved;
use crate::app::frame::LibraryScope;
use crate::app::graph::Index;
use crate::app::edit_target::{DraftNotes, EditState};
use crate::app::tag_doc::TagDoc;
use crate::app::tag_run::TagsOf;
use crate::web::shell::Unsaved;
use crate::web::start::Ask;

/// How many tags the picker offers as opened of late.
const RECENT: usize = 12;

/// A picture the visitor is asked for: what it is for, and the file they
/// picked.
#[derive(Default)]
pub struct Pictures {
    asked: Option<String>,
    came: Option<(String, Vec<u8>)>,
    pub(crate) control: Option<crate::control_input::Destination>,
}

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
        // What was said of another map's edits is not said of this one's.
        self.tags.for_rev = Some(super::next_level());
        self.map = Some(name.to_owned());
        self.map_class = Some(::workspace::scope_of(map.header().cache_type));
        self.lay_saved();
        Ok(())
    }

    /// Save what is edited of the open map into the package saves go to: its
    /// tags, pictures and clips, and what is placed on its level, changed of the
    /// meshes, made of its cinematics and set up for Firefight and Siege once
    /// that is open.
    pub(crate) fn save_open_map(&mut self) -> Result<(), String> {
        if !self.session.is_open() {
            return self.save_map_tags();
        }
        if self.forge_mode_on() {
            return Err(LEAVE_FIRST.to_owned());
        }
        self.settle_pieces()?;
        let setups = self.modes_unsaved();
        // With a setup alone there is nothing else to save, or to say so of.
        if setups.is_empty() || self.map_edited() || self.tags_unsaved() || self.cinematics_edited() || self.level_changed() || self.events_unsaved() {
            let id = self.save_package(None)?;
            self.save_to_edit_target(&id);
        }
        for mode in setups {
            if let Err(why) = self.save_setup(Saved::of(mode)) {
                self.error(why);
            }
        }
        Ok(())
    }

    /// Lay what the packages give the open map under its edits. A list may
    /// grow for it: the level, which says whether one may, is read later.
    fn lay_saved(&mut self) {
        let grows = std::mem::replace(&mut self.tags.allow_growth, true);
        self.apply_saved_baseline();
        self.tags.allow_growth = grows;
    }

    /// The packages of the last visit came after the map that is open: what
    /// they give it is laid under it, unless there is an edit already.
    pub(crate) fn lay_what_came(&mut self) {
        if self.tags.is_open() && !self.tags_changed() {
            self.lay_saved();
        }
        if self.session.is_open() && self.level_file == Default::default() && !self.session.is_level_dirty() && !self.forge_mode_on() {
            self.path_tool = Default::default();
            self.open_saved_level();
        }
    }

    /// Whether the open level is another than the disc's, saved or not.
    pub(crate) fn level_changed(&self) -> bool {
        self.session.scenario().is_some_and(|s| !s.placed_changes().is_empty() || *s.geometry_changes() != Default::default())
    }

    /// Nothing of the level before is picked. What is in the hand stays.
    fn forget_creatures(&mut self) {
        let on = self.creatures.on;
        self.creatures = Default::default();
        self.creatures.on = on;
    }

    /// Whether a tag, a bitmap's pixels, a clip or a line's mouth has edits
    /// that no package has. A mesh's are the level's ([`App::map_edited`]).
    pub(crate) fn tags_unsaved(&self) -> bool {
        self.tags.has_edits() || self.pictures_edited() || !self.clips_unsaved().is_empty() || self.lines_unsaved(None)
    }

    /// Whether a line of sound `id`, or of any with none, has a mouth or words
    /// that no package has.
    pub(super) fn lines_unsaved(&self, id: Option<map::TagId>) -> bool {
        self.mouths_unsaved(id) || self.lips_unsaved(id)
    }

    /// What the open map has that is saved nowhere, by kind.
    pub(crate) fn unsaved(&self) -> Unsaved {
        Unsaved {
            placed: self.placed_edited(),
            made: self.tags.copies().iter().any(|(_, c)| !c.filed),
            shapes: self.meshes_unsaved(),
            clips: !self.clips_unsaved().is_empty(),
            mouths: self.lines_unsaved(None),
            cinematics: self.cinematics_unsaved(),
            setup: !self.modes_unsaved().is_empty(),
            tags: self.tags.has_edits() || self.pictures_edited(),
        }
    }

    /// Whether a cinematic of the level has edits that no package has, or a
    /// shot of the level's own that did not compile into it.
    pub(crate) fn cinematics_unsaved(&self) -> bool {
        self.cinematics_edited() || !self.cinematic_drafts().is_empty()
    }

    /// Whether Save has a cinematic to put in the package.
    pub(crate) fn cinematics_edited(&self) -> bool {
        !self.cinematic_authored_unsaved().is_empty()
    }

    /// The level goes, or another one is open. The package's cinematics stay
    /// as they are edited when it is the same map read again.
    fn forget_cinematics(&mut self) {
        self.cinematic_hush();
        self.piece_models = Default::default();
        let was = std::mem::take(&mut self.cinematics);
        let same = self.session.is_open() && self.loaded_map().is_some() && was.authored.map.as_deref() == self.loaded_map();
        if same {
            self.cinematics.want = was.selected;
            self.cinematics.authored = was.authored;
            self.cinematics.authored.rev = Some(self.session.world_rev());
        }
    }

    /// The packages of the last visit are in: their cinematics are read,
    /// unless one is changed already.
    pub(crate) fn cinematics_came(&mut self) {
        if !self.cinematics_edited() {
            self.cinematics.authored.map = None;
            self.cinematics.for_rev = None;
        }
    }

    /// Whether the tags differ from the disc's, saved or not.
    pub(crate) fn tags_changed(&self) -> bool {
        let tags = &self.tags;
        tags.has_edits()
            || !tags.patches().is_empty()
            || !tags.bsp_patches().is_empty()
            || !tags.grown().is_empty()
            || !tags.grown_trees().is_empty()
            || !tags.copies().is_empty()
            || self.pictures_changed()
    }

    /// Save what is changed of the tags, the clips and the lines and what is
    /// painted into the package saves go to.
    pub(crate) fn save_map_tags(&mut self) -> Result<(), String> {
        if !self.tags_unsaved() {
            self.info("No tag, clip or line is changed");
            return Ok(());
        }
        let package = self.save_package(None)?;
        let mut left = Vec::new();
        if self.pictures_edited() {
            left.extend(self.keep_pictures(&package));
        }
        left.extend(self.save_clips(&package));
        let (kept, not) = self.save_lines();
        kept.into_iter().for_each(|line| self.info(format!("saved {line}")));
        left.extend(not);
        if self.tags.has_edits() {
            let receipt = self.save_tags(TagsOf::Open, &package, None, None)?;
            let line = receipt.line_to(&self.package_name(&package));
            if receipt.clean() { self.info(line) } else { left.push(line) }
        }
        if left.is_empty() { Ok(()) } else { Err(left.join(". ")) }
    }

    /// Save the mouths and the words of the lines into the package saves go
    /// to: what was saved, and what was not, with why.
    pub(super) fn save_lines(&mut self) -> (Vec<String>, Vec<String>) {
        let (mut kept, mut left) = (Vec::new(), Vec::new());
        match self.mouths_keep() {
            Ok((0, _)) => {}
            Ok((n, _)) => kept.push(format!("the mouth of {}", super::frame::plural(n, "line", "lines"))),
            Err(why) => left.push(format!("not every line's mouth was saved: {why}")),
        }
        match self.lips_keep() {
            Ok(0) => {}
            Ok(n) => kept.push(format!("the words of {}", super::frame::plural(n, "line", "lines"))),
            Err(why) => left.push(format!("the words of the lines were not saved: {why}")),
        }
        (kept, left)
    }

    /// Save the cinematics that are changed into the package saves go to.
    /// What was kept of them, and what was not, with why.
    pub(super) fn save_cinematics(&mut self) -> (Vec<String>, Vec<String>) {
        let (mut kept, mut left) = (Vec::new(), Vec::new());
        for (name, title) in self.cinematic_authored_unsaved() {
            match self.cinematic_save(Some(&name)) {
                Ok(_) => kept.push(format!("the cinematic {title}")),
                Err(why) => left.push(format!("the cinematic {title} was not saved: {}", why.message())),
            }
        }
        (kept, left)
    }

    /// Show the level `session` has open beside the tags already read, with
    /// what was edited of them.
    pub(crate) fn open_level(&mut self, session: scenario_edit::Session) {
        self.rocks_left();
        // The new session has none of the documents laid over it, even when
        // it is the same level again.
        level_docs::read_again(self);
        self.session = session;
        self.level = super::next_level();
        self.set_highlighted_uses(Vec::new());
        self.lighting_tool = Default::default();
        self.path_tool = Default::default();
        self.forget_geometry();
        self.encounters = Default::default();
        self.forget_creatures();
        self.events = Default::default();
        self.scripts.forget_level();
        self.forget_cinematics();
        self.forget_setup();
        let map = self.session.map_name().map(str::to_owned);
        self.building_left(map.as_deref());
        self.sync_tags();
        self.push_tag_patches();
        self.open_saved_level();
        self.hold_level();
    }

    /// Close the level. The tags stay open, with their edits.
    pub(crate) fn close_level(&mut self) {
        self.rocks_left();
        self.forget_brought();
        self.colours_closed();
        self.map_picture = Default::default();
        self.put_tool_away();
        level_docs::read_again(self);
        self.session = scenario_edit::Session::new();
        self.level = super::next_level();
        self.set_highlighted_uses(Vec::new());
        self.lighting_tool = Default::default();
        self.path_tool = Default::default();
        self.forget_geometry();
        self.encounters = Default::default();
        self.forget_creatures();
        self.events = Default::default();
        self.level_file = Default::default();
        self.scripts.forget_level();
        self.forget_cinematics();
        self.forget_setup();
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
        if self.forge_mode_on() {
            return Err(LEAVE_FIRST.to_owned());
        }
        // The patched copy holds the placed pieces as part of the level.
        self.settle_pieces()?;
        self.push_tag_patches();
        let brought: Vec<&str> = self.brought_used().into_iter().map(|c| super::tag_tree::leaf(&c.key.path)).collect();
        if !brought.is_empty() {
            return Err(format!(
                "the level places {} of other maps, and a copy written here can't hold what it does not have. Save, then build the level's package under Sharing: that has them",
                brought.join(", ")
            ));
        }
        if self.session.creatures_doc().is_ok_and(|doc| doc.is_some()) {
            self.info("The flocks are no part of a patched copy: Save keeps them in the package saves go to");
        }
        if self.session.scenario().is_some_and(|s| !s.flag_labels().is_empty()) {
            self.info("A patched copy keeps the flags marked for the AI and not what they mark: Save keeps that in the package saves go to");
        }
        if self.mouths_beside() {
            self.info("A patched copy keeps the mouths its sounds came with: Save keeps the ones you drew in the package saves go to");
        }
        if self.session.plants_doc().is_ok_and(|doc| doc.is_some()) {
            self.info("The plants you laid are no part of a patched copy: Save keeps them with the level, and building that puts them in");
        }
        if let Some(package) = level_docs::kept_in(self) {
            let home = self.package_name(package);
            self.info(format!("The level's own sky, clouds, water and fog are no part of a patched copy: this browser keeps them, in {home}"));
        }
        self.session.file_save(name).map_err(|e| e.to_string())
    }

    /// Close the map: its tags, its level and their tabs.
    pub(crate) fn close_map(&mut self) {
        self.rocks_left();
        self.forget_brought();
        self.colours_closed();
        self.map_picture = Default::default();
        self.put_tool_away();
        level_docs::read_again(self);
        self.tags.close();
        self.session = scenario_edit::Session::new();
        self.level = super::next_level();
        self.map = None;
        self.map_class = None;
        self.level_file = Default::default();
        self.set_highlighted_uses(Vec::new());
        self.lighting_tool = Default::default();
        self.path_tool = Default::default();
        self.forget_geometry();
        self.encounters = Default::default();
        self.forget_creatures();
        self.events = Default::default();
        self.scripts.forget_level();
        self.forget_cinematics();
        self.forget_setup();
        self.recent.clear();
        // Edits that were not saved stay in the map's draft, which is
        // offered when it opens again.
        self.edits = EditState::default();
        self.edits_to_target();
        self.nav = Default::default();
        self.doc_trail = Default::default();
        self.tag_views = Default::default();
        self.tag_run = None;
        self.disc_waits = Default::default();
        self.audition.close_map();
        self.lips = Default::default();
        self.sound_for = None;
        self.mixes.wait_for_none();
        let backdrop = self.model_view.backdrop;
        self.model_view = Default::default();
        self.model_view.backdrop = backdrop;
        self.preview_level = Default::default();
        self.anim = Default::default();
        self.pose.close_map();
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

    /// The Library lists the open map's tags, those changed or every map's.
    /// The browser keeps no favourites.
    pub fn library_scope(&self) -> LibraryScope {
        match self.frame.library.scope {
            LibraryScope::Favourites => LibraryScope::Scenario,
            scope => scope,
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

    pub(super) fn resolve_of(&self, _of: TagsOf) -> TagsOf {
        TagsOf::Open
    }

    pub(super) fn notes_of(&mut self, _of: TagsOf) -> &mut DraftNotes {
        &mut self.edits.open
    }

    pub(super) fn notes_ref(&self, _of: TagsOf) -> &DraftNotes {
        &self.edits.open
    }

    /// The class of `map`, when it is the open one: the page reads no other.
    pub(super) fn map_class(&self, map: &str) -> Option<content::package::MapScope> {
        self.map_class.filter(|_| self.map.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(map)))
    }

    /// Download the copy that holds what no package can.
    pub fn ask_export(&mut self) {
        self.start.ask(Ask::Copy);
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

    /// What every map of the disc holds, once all of them are read.
    pub fn index_now(&self) -> Option<Arc<Index>> {
        self.every_map.index()
    }

    pub fn index(&mut self) -> Result<Arc<Index>, &'static str> {
        self.index_now().ok_or("The tags of every level are not read yet: All levels in the Library reads them")
    }

    /// Where the World's tools keep their documents
    /// (docs/apps/studio-web/web-editor.md, "What is kept").
    pub(crate) fn data_root(&self) -> std::path::PathBuf {
        crate::web::files::DATA.into()
    }

    /// Where the disc's own tags would be: a page writes none out, so
    /// nothing is there.
    pub(crate) fn tags_root(&self) -> std::path::PathBuf {
        self.data_root().join("tags")
    }

    /// The package of the map that is open, when it was made here
    /// ([`super::made_maps`]).
    pub fn opened_package(&self) -> Option<&str> {
        self.start.made.as_deref()
    }

    /// Whether what is made here can be kept beside the level: always, in
    /// the package saves go to or in the map's own.
    pub(crate) fn kept_in_package(&self) -> bool {
        self.level_goes_to_package()
    }

    /// Shows the picker for a picture. What is picked is for `id`.
    pub(crate) fn ask_picture(&mut self, id: &str) {
        self.pictures = Pictures { asked: Some(id.to_owned()), ..Pictures::default() };
        self.start.ask(Ask::Picture);
    }

    pub(crate) fn picture_came(&mut self, name: String, bytes: Vec<u8>) {
        if self.pictures.asked.is_none() {
            self.error(format!("{name}: nothing here takes this file"));
            return;
        }
        self.pictures.came = Some((name, bytes));
    }

    /// A drop uses the same byte and format checks as the browser picker.
    pub(crate) fn drop_package_cover(&mut self, id: &str, name: &str, bytes: &[u8]) {
        self.pictures = Pictures {
            asked: Some(super::packages::picture_for(id)),
            came: Some((name.to_owned(), bytes.to_vec())),
            control: None,
        };
        self.package_command(super::package_doc::method::PACKAGE_PICTURE, serde_json::json!({"id": id, "picked": true}));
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

    /// Said when Undo or Redo has no step to take.
    pub(in crate::app) fn edit_nothing(&mut self, undo: bool) {
        self.info(if undo { "nothing to undo" } else { "nothing to redo" });
    }
}
