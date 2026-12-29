//! `web/editor.rs` where the browser build's `app` and `ui` are not
//! compiled: the native build has its own by those names, and a test of
//! the web build alone has neither. The map is read and kept, and no frame
//! draws it.

use std::marker::PhantomData;
use std::path::Path;

use dear_imgui_rs::Ui;
use h2_web::doc::WebDoc;
use h2_web::scenario::{self, Session};
use map::FourCC;
use scenario_edit::{SaveJob, Saved};

use ::workspace::one_level::LevelRow;
use ::workspace::xbox::Check;

use super::files::Files;
use super::made::Built;
use super::restart::Workspace;
use super::shell::{Cut, Structures, Tone, Unsaved};
use super::start::{Lay, Start};

/// The GPU, which nothing here uses.
pub struct Gpu<'a>(PhantomData<&'a ()>);

/// The open map, and what was said.
#[derive(Default)]
pub struct Editor {
    start: Start,
    tags: Option<WebDoc>,
    level: Option<Session>,
    level_front: bool,
    saving: Option<SaveJob>,
    /// The geometry that was saved, by its map's file name.
    geometry: std::collections::BTreeMap<String, Lay>,
    pub said: Vec<(Tone, String)>,
    /// The archives of packages that came, by their files' names.
    pub packages: Vec<String>,
}

impl Editor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&self) -> &Start {
        &self.start
    }

    pub fn start_mut(&mut self) -> &mut Start {
        &mut self.start
    }

    pub fn front(&mut self, _front: bool) {}

    pub fn tell(&mut self, _reach: &mut crate::app::notices::Reach) -> crate::app::notices::Back {
        crate::app::notices::Back::default()
    }

    pub fn say(&mut self, tone: Tone, text: &str) {
        self.said.push((tone, text.to_owned()));
    }

    pub fn open_tags(&mut self, files: &Files, path: &Path, _background: bool) -> Result<bool, String> {
        let tags = scenario::load_tags(files.fs(), path, tags::registry::Registry::builtin())?;
        let level = tags.tags().iter().any(|t| t.group == FourCC(*b"scnr"));
        self.close();
        self.tags = Some(tags);
        Ok(level)
    }

    pub fn tags(&self) -> usize {
        self.tags.as_ref().map_or(0, |t| t.tags().len())
    }

    pub fn open_level(&mut self, mut session: Session, mut details: Box<scenario_edit::session::ReadDetails>, background: bool) {
        // This document-only harness has no draw loop.
        while details.stage().is_some() {
            if let Some(part) = details.step(&|| false) {
                session.install_detail(session.world_rev(), part);
            }
        }
        self.level = Some(session);
        self.level_front = !background;
    }

    pub fn workspace(&self) -> Workspace { Workspace::default() }

    pub fn prepare_workspace(&mut self, _workspace: &Workspace) {}

    pub fn restore_workspace(&mut self, workspace: &Workspace, focus: bool) {
        self.level_front |= focus && workspace.front == "world" && self.level.is_some();
    }

    pub fn cancel_restore_focus(&mut self) {}

    pub fn restart_needs_save(&self) -> bool { false }

    pub fn close_level(&mut self) {
        self.level = None;
        self.level_front = false;
        self.saving = None;
    }

    pub fn close(&mut self) {
        self.close_level();
        self.tags = None;
    }

    pub fn scenario(&self) -> Option<&Session> {
        self.level.as_ref()
    }

    pub fn level_edited(&self) -> bool {
        self.level.as_ref().is_some_and(Session::is_dirty)
    }

    pub fn unsaved(&self) -> Unsaved {
        Unsaved { placed: self.level_edited(), ..Unsaved::default() }
    }

    pub fn tags_edited(&self) -> bool {
        false
    }

    pub fn can_save(&self) -> bool {
        false
    }

    pub fn save_map(&mut self) {}

    pub fn save(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(level) = self.level.as_mut().filter(|l| l.is_dirty()) else {
            return Ok(None);
        };
        let job = level.file_save(name).map_err(|e| e.to_string())?;
        let changes = job.carried().map_err(|e| e.to_string())?;
        self.saving = Some(job);
        Ok(Some(changes))
    }

    pub fn saved(&mut self, bytes: u64) {
        if let (Some(job), Some(level)) = (self.saving.take(), self.level.as_mut()) {
            level.landed(&job, &Saved::File(bytes));
        }
    }

    pub fn files_came_back(&mut self) {}

    pub fn files_changed(&mut self) {}

    pub fn package_came(&mut self, name: &str, _bytes: &[u8]) {
        self.packages.push(name.to_owned());
    }

    pub fn show_changes(&mut self) {
        self.level_front = false;
    }

    pub fn geometry_patched(&mut self, file: &str, got: Result<(String, Vec<u8>), String>) {
        if let Ok((sha256, patch)) = got {
            self.geometry.insert(file.to_owned(), Lay { sha256, patch });
        }
    }

    pub fn map_summed(&mut self, _file: &str, _got: Result<String, String>) {}

    pub fn saved_geometry(&mut self, file: &str) -> Option<Lay> {
        self.geometry.get(file).cloned()
    }

    pub fn building_heard(&mut self, level: &str, doing: &str, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{level}: {doing}, {done} of {of}")));
    }

    pub fn building_cut(&mut self, level: &str, got: Result<Cut, String>) {
        self.said.push(match got {
            Ok(cut) => (Tone::Info, format!("{level}: {} bytes", cut.bytes.len())),
            Err(why) => (Tone::Bad, format!("{level}: {why}")),
        });
    }

    pub fn structures_cutting(&mut self, level: &str, doing: String, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{level}: {doing}, {done} of {of}")));
    }

    pub fn structures_cut(&mut self, level: &str, got: Result<Structures, String>) {
        self.said.push(match got {
            Ok(cut) => (Tone::Info, format!("{level}: {} files", cut.files.len())),
            Err(why) => (Tone::Bad, format!("{level}: {why}")),
        });
    }

    pub fn values_reading(&mut self, map: String, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{map}: {done} of {of}")));
    }

    pub fn values_found(&mut self, found: &str) {
        self.said.push((Tone::Info, format!("values of {} bytes", found.len())));
    }

    pub fn values_done(&mut self, why: Option<String>) {
        self.said.push(why.map_or_else(|| (Tone::Info, "values done".to_owned()), |why| (Tone::Bad, why)));
    }

    pub fn palettes_reading(&mut self, map: String, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{map}: {done} of {of}")));
    }

    pub fn palettes_came(&mut self, got: Result<(Vec<u8>, Vec<String>), String>, _unkept: Option<String>) {
        self.said.push(match got {
            Ok((catalogue, _)) => (Tone::Info, format!("palettes of {} bytes", catalogue.len())),
            Err(why) => (Tone::Bad, why),
        });
    }

    pub fn disc_picture_came(&mut self, id: String, got: Result<tag_pictures::Picture, String>) {
        self.said.push(match got {
            Ok(picture) => (Tone::Info, format!("{id}: {} by {}", picture.width, picture.height)),
            Err(why) => (Tone::Bad, format!("{id}: {why}")),
        });
    }

    pub fn structure_export_off(&self) -> Option<&'static str> {
        None
    }

    pub fn structure_export(&mut self, file: &str) -> (Option<Lay>, bool) {
        (self.saved_geometry(file), true)
    }

    pub fn open_dialog(&mut self) {}
    pub fn new_map(&mut self) {}

    pub fn new_map_from_mesh_off(&self) -> Option<&'static str> {
        None
    }

    pub fn new_map_from_mesh(&mut self, _name: String, _bytes: Vec<u8>) {}

    pub fn map_building(&mut self, doing: String, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{doing}, {done} of {of}")));
    }

    pub fn map_built(&mut self, got: Result<Built, String>) {
        match got {
            Ok(built) => self.start.ask(super::start::Ask::Map(super::made::path_of(&built.name))),
            Err(why) => self.said.push((Tone::Bad, why)),
        }
    }

    pub fn package_building(&mut self, doing: String, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{doing}, {done} of {of}")));
    }

    pub fn package_built(&mut self, got: Result<Vec<LevelRow>, String>) {
        self.said.push(match got {
            Ok(rows) => (Tone::Info, format!("{} levels built", rows.len())),
            Err(why) => (Tone::Bad, why),
        });
    }

    pub fn offer_level_copy(&mut self) -> bool {
        false
    }

    pub fn xbox_off(&self) -> Option<&'static str> {
        Some("Open a level first")
    }

    pub fn export_xbox(&mut self) {}

    pub fn xbox_making(&mut self, doing: String, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{doing}, {done} of {of}")));
    }

    pub fn xbox_made(&mut self, got: Result<(Check, bool), String>) {
        self.said.push(match got {
            Ok((check, of_disc)) => (Tone::Info, format!("{} rows, of the disc: {of_disc}", check.rows.len())),
            Err(why) => (Tone::Bad, why),
        });
    }

    pub fn map_listing(&mut self, file: &str, done: usize, of: usize) {
        self.said.push((Tone::Info, format!("{file}: {done} of {of}")));
    }

    pub fn map_listed(&mut self, file: &str, got: Result<Vec<u8>, String>) {
        self.said.push(match got {
            Ok(list) => (Tone::Info, format!("{file}: a list of {} bytes", list.len())),
            Err(why) => (Tone::Bad, format!("{file}: {why}")),
        });
    }

    pub fn maps_listed(&mut self, missing: usize, of: usize, failed: Vec<String>, _unkept: Option<String>) {
        self.said.push((Tone::Info, format!("{missing} of {of} are to be read, and {} failed", failed.len())));
    }

    pub fn material_in_front(&self) -> bool {
        false
    }

    pub fn new_material(&mut self) {}

    pub fn open_material(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn picture_came(&mut self, _name: String, _bytes: Vec<u8>) {}

    pub fn picture_dropped(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn takes_picture(_name: &str) -> bool {
        false
    }

    pub fn picture_in_front(&self) -> bool {
        false
    }

    pub fn save_picture(&mut self) -> bool {
        false
    }

    pub fn save_waits(&mut self) -> bool {
        false
    }

    pub fn save_material(&mut self) -> bool {
        false
    }

    pub fn script_in_front(&self) -> bool {
        false
    }

    pub fn show_script(&mut self) {}

    pub fn show_skybox(&mut self) {}

    pub fn blocking_out(&self) -> bool {
        false
    }

    pub fn switch_blockout(&mut self) {}

    pub fn bring_back_off(&self) -> Option<&'static str> {
        Some("Open the map that took its place first")
    }

    pub fn bring_back(&mut self) {}

    pub fn forging(&self) -> bool {
        false
    }

    pub fn forge_off(&self) -> Option<&'static str> {
        Some("Open the level first")
    }

    pub fn forge_file_came(&mut self, _path: &str) {}

    pub fn switch_forge(&mut self) {}

    pub fn open_script(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn takes_text(_name: &str) -> bool {
        false
    }

    pub fn text_came(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn takes_variant(_name: &str) -> bool {
        false
    }

    pub fn variant_came(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn show_scripts(&mut self) {}

    pub fn show_cinematics(&mut self) {}

    pub fn show_screens(&mut self) {}

    pub fn show_hud(&mut self) {}

    pub fn show_skulls(&mut self) {}

    pub fn show_campaigns(&mut self) {}

    pub fn show_game_types(&mut self) {}

    pub fn show_controls(&mut self) {}

    pub fn controls_in_front(&self) -> bool {
        false
    }

    pub fn controls_dirty(&self) -> bool {
        false
    }

    pub fn save_controls(&mut self) -> bool {
        false
    }

    pub fn discard_controls(&mut self) {}

    pub fn new_film(&mut self) {}

    pub fn film_in_front(&self) -> bool {
        false
    }

    pub fn film_save_off(&self) -> Option<&'static str> {
        None
    }

    pub fn save_film(&mut self) -> bool {
        false
    }

    pub fn film_heard(&mut self, _what: super::start::FilmHeard) {}

    pub fn live_heard(&mut self, _what: super::start::LiveHeard) {}

    pub fn live_account(&mut self) {}

    pub fn new_mocap(&mut self) {}

    pub fn mocap_in_front(&self) -> bool {
        false
    }

    pub fn mocap_save_off(&self) -> Option<&'static str> {
        None
    }

    pub fn save_mocap(&mut self) -> bool {
        false
    }

    pub fn show_playlists(&mut self) {}

    pub fn forge_in_front(&self) -> bool {
        false
    }

    pub fn save_forge(&mut self) -> bool {
        false
    }

    pub fn playlists_in_front(&self) -> bool {
        false
    }

    pub fn save_playlists(&mut self) -> bool {
        false
    }

    pub fn takes_playlists(_name: &str) -> bool {
        false
    }

    pub fn playlists_came(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn new_camera_track(&mut self) {}

    pub fn show_pose(&mut self) {}

    pub fn pose_in_front(&self) -> bool {
        false
    }

    pub fn save_pose(&mut self) -> bool {
        false
    }

    pub fn takes_match(&self, _name: &str) -> bool {
        false
    }

    pub fn match_came(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn has_colour_tag(&self) -> bool {
        false
    }

    pub fn change_colours(&mut self, _level: bool) {}

    pub fn show_strings(&mut self) {}

    pub fn strings_in_front(&self) -> bool {
        false
    }

    pub fn strings_can_save(&self) -> bool {
        false
    }

    pub fn save_strings(&mut self) -> bool {
        false
    }

    pub fn show_fonts(&mut self) {}

    pub fn font_in_front(&self) -> bool {
        false
    }

    pub fn save_font(&mut self) -> bool {
        false
    }

    pub fn takes_font(_name: &str, _bytes: &[u8]) -> bool {
        false
    }

    pub fn font_came(&mut self, _name: &str, _bytes: Vec<u8>) {}

    pub fn setup_in_front(&self) -> Option<&'static str> {
        None
    }

    pub fn save_setup(&mut self) -> bool {
        false
    }

    pub fn screens_off(&self) -> Option<&'static str> {
        None
    }

    pub fn screen_in_front(&self) -> bool {
        false
    }

    pub fn save_screen(&mut self) -> bool {
        false
    }

    pub fn takes_camera(&self, _name: &str) -> bool {
        false
    }

    pub fn camera_came(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn save_script(&mut self) -> bool {
        false
    }

    pub fn sound_in_front(&self) -> bool {
        false
    }

    pub fn pick_sound(&mut self) {}

    pub fn sound_came(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn sound_dropped(&mut self, _name: &str, _bytes: &[u8]) {}

    pub fn mesh_came(&mut self, _name: &str, _bytes: &[u8], _asked: bool) {}

    pub fn download_sound(&mut self) {}

    pub fn save_sound(&mut self) -> bool {
        false
    }

    pub fn can_undo(&self) -> bool {
        self.level.as_ref().is_some_and(Session::can_undo)
    }

    pub fn can_redo(&self) -> bool {
        self.level.as_ref().is_some_and(Session::can_redo)
    }

    pub fn undo(&mut self) {
        if let Some(level) = &mut self.level {
            level.undo();
        }
    }

    pub fn redo(&mut self) {
        if let Some(level) = &mut self.level {
            level.redo();
        }
    }

    pub fn show_level(&mut self) {
        self.level_front = self.level.is_some();
    }

    pub fn wait_for_level(&mut self) {}

    pub fn level_unread(&mut self) {}

    /// The name of the level in `file`: no list is read here.
    pub fn name_of(&self, file: &str) -> String {
        file.to_owned()
    }

    pub fn show_home(&mut self) {
        self.level_front = false;
    }

    pub fn show_settings(&mut self) {
        self.level_front = false;
    }

    pub fn show_guide(&mut self) {}

    pub fn show_keys(&mut self) {
        self.level_front = false;
    }

    pub fn show_missing(&mut self) {}

    pub fn level_in_front(&self) -> bool {
        self.level_front
    }

    pub fn frame(&mut self, _ui: &Ui, _gpu: &mut Gpu<'_>, _pos: [f32; 2], _size: [f32; 2]) {}

    pub fn window_menu(&mut self, _ui: &Ui) {}
}
