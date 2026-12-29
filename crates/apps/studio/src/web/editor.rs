//! The editor in the browser's window: the browser build's own `app` and
//! `ui`, which are the native build's files
//! (docs/apps/studio-web/viewport-desk.md, "The shell"), over the maps the
//! page hands in. `web/no_editor.rs` is the same names without them, for
//! the host tests of the page's logic.

use std::path::Path;

use dear_imgui_rs::Ui;
use h2_web::scenario::Session;
use map::FourCC;
use scenario_edit::{SaveJob, Saved};

use ::workspace::one_level::LevelRow;
use ::workspace::xbox::Check;

use super::files::Files;
use super::made::Built;
use super::restart::Workspace;
use super::shell::{Cut, Structures, Tone, Unsaved};
use super::start::{FilmHeard, Lay, LiveHeard, Start};
use crate::app::environment::level_docs;
use crate::app::game_setup::{Saved as Setup, SetupAction};
use crate::app::material::MaterialAction;
use crate::app::mixes::MixAction;
use crate::app::shell::{Doc, LinkPage, Page};
use crate::app::sky_list::SkyAction;
use crate::app::{Action, App};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::Studio;
use crate::ui::kit::layout::Area;

pub use crate::viewport::Gpu;

/// The window's screens and the map they show. One is made with the page.
pub struct Editor {
    app: App,
    // Each session starts with the same world revision. Use the page's
    // unique level number so even reopening the same file cancels the job.
    details: Option<(u64, Box<scenario_edit::session::ReadDetails>)>,
    first_frame: bool,
    studio: Studio,
    /// The copy of the level that the disc worker is writing, its tags'
    /// edits in it.
    saving: Option<SaveJob>,
    /// Files of the last visit came back since the last frame.
    came_back: bool,
    /// The page that was in front when the level began to be read: the level
    /// takes its place, unless the visitor has gone to another.
    waits: Option<Page>,
}

impl Editor {
    pub fn new() -> Self {
        Self { app: App::new(), details: None, first_frame: false, studio: Studio::new(), saving: None, came_back: false, waits: None }
    }

    /// The page has the visitor's keys, or something else does.
    pub fn front(&mut self, front: bool) {
        self.app.notices.front(front);
    }

    pub(crate) fn backdrop(&self) -> crate::app::pose_background::Backdrop {
        self.app.model_view.backdrop
    }

    pub(crate) fn preview_light(&mut self) -> &mut crate::app::object_light::PreviewLight {
        &mut self.app.preview_light
    }

    pub(crate) fn set_backdrop(&mut self, backdrop: crate::app::pose_background::Backdrop) {
        self.app.model_view.backdrop = backdrop;
        self.app.pose.background = backdrop.background();
    }

    /// Tells the visitor what there is to tell of the long jobs.
    pub fn tell(&mut self, reach: &mut crate::app::notices::Reach) -> crate::app::notices::Back {
        reach.turn(&mut self.app)
    }

    /// What there is to open, which Home shows.
    pub fn start(&self) -> &Start {
        &self.app.start
    }

    pub fn start_mut(&mut self) -> &mut Start {
        &mut self.app.start
    }

    pub fn say(&mut self, tone: Tone, text: &str) {
        match tone {
            Tone::Info => self.app.info(text),
            Tone::Bad => self.app.error(text),
        }
    }

    /// Open the tags of the map at `path` of `files`, in place of the map
    /// that is open, which stays when they cannot be read. Whether the map has
    /// a level to read: the page in front stays there until it is. A map
    /// without one, a shared one, shows its first tag.
    pub fn open_tags(&mut self, files: &Files, path: &Path, background: bool) -> Result<bool, String> {
        let app = &mut self.app;
        let previous = app.front_page();
        let link = background.then(|| app.frame.chain.current().cloned()).flatten();
        files.scoped(|| {
            let file = hostfs::portable::File::open(path).map_err(|e| e.to_string())?;
            let mut map = map::Map::from_reader(file).map_err(|e| e.to_string())?;
            let name = map.header().name.clone();
            app.load_tags(&name, &mut map)
        })?;
        self.saving = None;
        self.details = None;
        let tags = app.tags.tags();
        let scenario = tags.iter().find(|t| t.group == FourCC(*b"scnr")).map(|t| t.id);
        let first = tags.first().map(|t| Doc::Tag(t.id));
        self.waits = None;
        if background {
            if let Some(link) = link {
                app.frame.chain.open(link);
            } else if let Page::Doc(doc) = previous {
                app.dispatch(Action::FocusDoc(doc));
            }
        } else {
            if scenario.is_some() {
                self.waits = Some(app.front_page());
            } else if let Some(doc) = first {
                app.dispatch(Action::OpenDoc(doc));
            }
            app.show_awaited();
        }
        Ok(scenario.is_some())
    }

    /// How many tags are open.
    pub fn tags(&self) -> usize {
        self.app.tags.tags().len()
    }

    /// Show the level, read from the same map. It comes to the front unless
    /// another page was opened while it was read.
    pub fn open_level(&mut self, session: Session, mut details: Box<scenario_edit::session::ReadDetails>, background: bool) {
        let previous = self.app.front_page();
        let link = background.then(|| self.app.frame.chain.current().cloned()).flatten();
        let waiting = self.waits.take() == Some(previous) || match previous {
            Page::Doc(_) => false,
            Page::Link(page) => page == LinkPage::Home,
            _ => true,
        };
        self.app.open_level(session);
        details.restore_opening(&mut self.app.session);
        self.details = Some((self.app.level, details));
        self.first_frame = true;
        if background {
            if let Some(link) = link {
                self.app.frame.chain.open(link);
            } else if previous == Page::Link(LinkPage::Home) {
                self.show_home();
            }
        } else if waiting {
            self.show_level();
        }
    }

    pub fn workspace(&self) -> Workspace {
        let camera = self.studio.world_camera_for_restart(&self.app);
        let mut state = self.app.workspace(&camera);
        state.ui = self.studio.restart_view(&self.app);
        state
    }

    pub fn prepare_workspace(&mut self, workspace: &Workspace) {
        self.app.prepare_workspace(workspace);
        self.studio.restore_restart_view(&mut self.app, &workspace.ui);
    }

    pub fn restore_workspace(&mut self, workspace: &Workspace, focus: bool) {
        self.app.restore_workspace(workspace, focus);
    }

    pub fn cancel_restore_focus(&mut self) {
        self.studio.cancel_restore_focus();
    }

    pub fn restart_needs_save(&self) -> bool {
        !self.app.pending_edits(crate::app::pending_edits::Scope::Exit).is_empty()
    }

    /// Close the level alone, for its memory: the tags stay, edits and all.
    pub fn close_level(&mut self) {
        self.details = None;
        self.saving = None;
        self.app.close_level();
    }

    /// Close the map.
    pub fn close(&mut self) {
        self.details = None;
        self.saving = None;
        self.waits = None;
        self.app.close_map();
    }

    /// The level, while one is open.
    pub fn scenario(&self) -> Option<&Session> {
        self.app.session.is_open().then_some(&self.app.session)
    }

    /// Whether what is placed on the map, or a mesh of it, has edits that are
    /// not saved.
    pub fn level_edited(&self) -> bool {
        self.app.map_edited()
    }

    /// What the open map has that is saved nowhere.
    pub fn unsaved(&self) -> Unsaved {
        self.app.unsaved()
    }

    /// Whether a tag, a picture or a clip has edits no package has.
    pub fn tags_edited(&self) -> bool {
        self.app.tags_unsaved()
    }

    /// Whether the open map has something a package may lack: an edit since
    /// the last save, or a change that only a patched copy has.
    pub fn can_save(&self) -> bool {
        self.level_edited() || self.tags_edited() || self.app.cinematics_edited() || !self.app.modes_unsaved().is_empty() || self.app.level_changed()
    }

    /// Save what is edited of the open map into the package saves go to.
    pub fn save_map(&mut self) {
        self.app.dispatch(Action::Save);
    }

    /// Whether a copy waits for bytes of the disc that go into it: ask again
    /// a frame later.
    pub fn save_waits(&mut self) -> bool {
        self.app.pictures_wait()
    }

    /// What a copy named `name` changes: the level's edits, and what the
    /// tags have that the disc's have not, saved in a package or not. Nothing
    /// where the map is the disc's (docs/apps/studio-web/web-editor.md,
    /// "Saving"). [`Self::saved`] once it is written.
    pub fn save(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let (changes, job) = self.copy(name)?;
        self.saving = job.or(self.saving.take());
        Ok(changes)
    }

    /// What the game in the page plays of the open map: its changes, as a copy
    /// has them, and nothing where it is the disc's. Nothing counts as saved.
    pub fn play_copy(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.copy(name).map(|(changes, _)| changes)
    }

    pub fn game(&mut self) -> &mut crate::play::game::Game {
        &mut self.app.pairing.game
    }

    /// What the shell asks and shows the game by, which is all in the app.
    pub fn app(&mut self) -> &mut App {
        &mut self.app
    }

    /// A copy, and the level's part of it, which is saved once it is written.
    fn copy(&mut self, name: &str) -> Result<(Option<Vec<u8>>, Option<SaveJob>), String> {
        if !self.app.level_changed() && !self.app.tags_changed() {
            // One made here is nowhere else.
            let made = self.app.opened_package().map(|_| h2_web::ranges::encode_patches(&[]));
            return Ok((made, None));
        }
        let tags = &self.app.tags;
        if !tags.copies().is_empty() {
            return Err("the map has a tag of a package's own open, and a copy written here can't hold one. Turn the package off, or build it with h2studio".to_owned());
        }
        if !self.app.session.is_open() && self.app.pictures_changed() {
            return Err("a picture is painted, and that is written with the level: File > Open the level first".to_owned());
        }
        if self.app.session.is_open() {
            let job = self.app.level_copy(name)?;
            let changes = job.carried().map_err(|e| e.to_string())?;
            return Ok((Some(changes), Some(job)));
        }
        if !(tags.grown().is_empty() && tags.grown_trees().is_empty() && tags.new_strings().is_empty()) {
            return Err("a list is longer or a name is new, and those are written with the level: File > Open the level first".to_owned());
        }
        Ok((Some(h2_web::ranges::encode_patches(&tags.patches())), None))
    }

    /// The copy was written, `bytes` long.
    pub fn saved(&mut self, bytes: u64) {
        if let Some(job) = self.saving.take() {
            self.app.session.landed(&job, &Saved::File(bytes));
        }
    }

    /// The patch of the level's geometry for the map `file`, or why there
    /// is none.
    pub fn geometry_patched(&mut self, file: &str, got: Result<(String, Vec<u8>), String>) {
        self.app.geometry_patched(file, got);
    }

    /// The worker's answer to `Ask::Sum` for the map `file`.
    pub fn map_summed(&mut self, file: &str, got: Result<String, String>) {
        self.app.map_summed(file, got);
    }

    /// The geometry that was saved of the map `file`. One that does not read
    /// is said, and the map opens without it.
    pub fn saved_geometry(&mut self, file: &str) -> Option<Lay> {
        self.app.saved_geometry(file)
    }

    /// How far the cut of a level's buildings is.
    pub fn building_heard(&mut self, level: &str, doing: &str, done: usize, of: usize) {
        self.app.building_heard(level, doing, done, of);
    }

    /// The buildings of a level that were asked for, or why there are none.
    pub fn building_cut(&mut self, level: &str, got: Result<Cut, String>) {
        let got = got.as_ref().map(|cut| (&cut.bytes[..], cut.kept, cut.unkept.clone()));
        self.app.building_cut(level, got.map_err(Clone::clone));
    }

    /// How far the cut of a level's ready-made structures is.
    pub fn structures_cutting(&mut self, level: &str, doing: String, done: usize, of: usize) {
        self.app.structures_cutting(level, doing, done, of);
    }

    /// The ready-made structures of a level, or why there are none.
    pub fn structures_cut(&mut self, level: &str, got: Result<Structures, String>) {
        self.app.structures_cut(level, got);
    }

    /// The map `file` is next of those whose tags are listed.
    pub fn map_listing(&mut self, file: &str, done: usize, of: usize) {
        self.app.map_listing(file, done, of);
    }

    /// The list of the tags of the map `file`, or why there is none.
    pub fn map_listed(&mut self, file: &str, got: Result<Vec<u8>, String>) {
        self.app.map_listed(file, got.as_deref().map_err(Clone::clone));
    }

    /// No more lists come (`Incoming::Lists`).
    pub fn maps_listed(&mut self, missing: usize, of: usize, failed: Vec<String>, unkept: Option<String>) {
        self.app.maps_listed(missing, of, failed, unkept);
    }

    /// The level `map` is next of those looked through for a value.
    pub fn values_reading(&mut self, map: String, done: usize, of: usize) {
        self.app.values_reading(map, done, of);
    }

    /// What was found in one.
    pub fn values_found(&mut self, found: &str) {
        self.app.values_found(found);
    }

    /// There are no more levels to look through, or why not.
    pub fn values_done(&mut self, why: Option<String>) {
        self.app.values_done(why);
    }

    /// The map `map` is next of those read for the palettes.
    pub fn palettes_reading(&mut self, map: String, done: usize, of: usize) {
        self.app.palettes_reading(map, done, of);
    }

    /// The palettes of the disc, or why there are none.
    pub fn palettes_came(&mut self, got: Result<(Vec<u8>, Vec<String>), String>, unkept: Option<String>) {
        self.app.palettes_came(got, unkept);
    }

    /// The picture `id` of the disc, or why there is none.
    pub fn disc_picture_came(&mut self, id: String, got: Result<tag_pictures::Picture, String>) {
        self.app.disc_picture_came(id, got);
    }

    pub fn structure_export_off(&self) -> Option<&'static str> {
        if self.app.start.reading.is_some() {
            return Some("Wait until the open level is ready");
        }
        if self.app.session.scenario().is_some_and(|s| s.geometry_changes().from_disc) {
            return Some("This geometry is built from your disc");
        }
        (!self.app.session.is_open()).then_some("Open a level first")
    }

    pub fn structure_export(&mut self, file: &str) -> (Option<Lay>, bool) {
        (self.app.geometry_for_export(file), self.app.opened_package().is_none())
    }

    /// Open the searchable list before choosing a file.
    pub fn open_dialog(&mut self) {
        self.studio.open_picker.open = true;
    }

    pub fn new_map(&mut self) {
        self.app.dialogs.new_map.get_or_insert_default();
    }

    pub fn new_map_from_mesh_off(&self) -> Option<&'static str> {
        if self.app.new_map_running().is_some() {
            return Some("A map is being built");
        }
        self.app.start.disc.is_none().then_some("Open your Halo 2 disc first")
    }

    pub fn new_map_from_mesh(&mut self, name: String, bytes: Vec<u8>) {
        if let Err(why) = self.app.start_mesh_map(name, bytes) {
            self.app.error(why);
        }
    }

    /// The step the build of a map is at.
    pub fn map_building(&mut self, doing: String, done: usize, of: usize) {
        self.app.map_building(doing, done, of);
    }

    /// The map that was built, or why there is none.
    pub fn map_built(&mut self, got: Result<Built, String>) {
        self.app.map_built(got);
    }

    /// The level the build of a package is at.
    pub fn package_building(&mut self, doing: String, done: usize, of: usize) {
        self.app.package_building(doing, done, of);
    }

    /// The levels a package was built on, or why there are none.
    pub fn package_built(&mut self, got: Result<Vec<LevelRow>, String>) {
        self.app.package_built(got);
    }

    /// Tag-only copies need no level target.
    pub fn offer_level_copy(&mut self) -> bool {
        if !self.app.session.is_open() {
            return false;
        }
        self.app.ask_game_export();
        true
    }

    /// Why the open level can't go to the original Xbox, if it can't.
    pub fn xbox_off(&self) -> Option<&'static str> {
        self.app.xbox_export_off()
    }

    /// The window of the export for the original Xbox.
    pub fn export_xbox(&mut self) {
        self.app.ask_xbox_export();
    }

    /// The step the file for the original Xbox is at.
    pub fn xbox_making(&mut self, doing: String, done: usize, of: usize) {
        self.app.xbox_making(doing, done, of);
    }

    /// What came of that file, or why there is none.
    pub fn xbox_made(&mut self, got: Result<(Check, bool), String>) {
        self.app.xbox_made(got);
    }

    /// Files of the last visit came back: the ground, the water and the sky
    /// are read again, unless there is one already.
    pub fn files_came_back(&mut self) {
        self.app.water_read_again();
        level_docs::read_again(&mut self.app);
        self.app.time_of_day_came_back();
        self.app.package_files_changed();
        self.app.cinematics_came();
        self.app.screens_came();
        self.app.notices_came_back();
        self.came_back = true;
        if self.app.terrain.sheet().is_none() {
            self.app.desk_mut().terrain_forget();
        }
    }

    /// The page's files changed: what is shown of the packages is read again.
    pub fn files_changed(&mut self) {
        self.app.package_files_changed();
    }

    /// The archive of a package was picked or dropped.
    pub fn package_came(&mut self, name: &str, bytes: &[u8]) {
        self.app.package_came(name, bytes);
    }

    /// Bring what the visitor's packages change to the front.
    pub fn show_changes(&mut self) {
        self.app.open_working_package();
    }

    /// Whether a material of the visitor's own is in front.
    pub fn material_in_front(&self) -> bool {
        self.app.front_material().is_some()
    }

    /// A new material, in front.
    pub fn new_material(&mut self) {
        self.app.dispatch(Action::Material(MaterialAction::New(None)));
    }

    /// Open the material whose file is `name` and holds `bytes`.
    pub fn open_material(&mut self, name: &str, bytes: &[u8]) {
        self.app.open_material(name, bytes);
    }

    /// Whether the game type script is in front.
    pub fn script_in_front(&self) -> bool {
        self.app.script_in_front()
    }

    /// The game type script, in front: a blank one when none is open.
    pub fn show_script(&mut self) {
        self.app.dispatch(Action::OpenDoc(Doc::Rules));
    }

    /// The Skybox of the open level.
    pub fn show_skybox(&mut self) {
        self.app.dispatch(Action::Sky(SkyAction::Open));
    }

    /// Whether the open level is worked on as a block-out.
    pub fn blocking_out(&self) -> bool {
        self.app.blockout.on
    }

    pub fn bring_back_off(&self) -> Option<&'static str> {
        self.app.bring_back_off()
    }

    /// The open map and the one it took the place of swap.
    pub fn bring_back(&mut self) {
        self.app.run_bring_back();
    }

    pub fn forging(&self) -> bool {
        self.app.forge_mode_on()
    }

    pub fn forge_off(&self) -> Option<&'static str> {
        self.app.forge_off()
    }

    /// The game or another tab saved a Forge map or a prefab, or took it away.
    pub fn forge_file_came(&mut self, path: &str) {
        self.app.forge_file_came(path);
    }

    /// Turn Forge mode on for the open level, or off. The variant stays open.
    pub fn switch_forge(&mut self) {
        let turn = if self.app.forge_mode_on() { Action::LeaveForge } else { Action::OpenForge };
        self.app.dispatch(turn);
    }

    /// Block out the open level, or stop.
    pub fn switch_blockout(&mut self) {
        self.app.blockout_toggle(!self.app.blockout.on);
    }

    /// Open the script whose file is `name` and holds `bytes`.
    pub fn open_script(&mut self, name: &str, bytes: &[u8]) {
        self.app.open_script(name, bytes);
    }

    /// Save the script in front. Whether it is.
    pub fn save_script(&mut self) -> bool {
        let front = self.script_in_front();
        if front {
            self.app.dispatch(Action::SaveRules);
        }
        front
    }

    /// Whether the file `name` is a level's scripts, or a script listing.
    pub fn takes_text(name: &str) -> bool {
        crate::app::script_files::takes_text(name)
    }

    /// Such a file was picked or dropped.
    pub fn text_came(&mut self, name: &str, bytes: &[u8]) {
        self.app.text_came(name, bytes);
    }

    /// Whether the file `name` is a game variant.
    pub fn takes_variant(name: &str) -> bool {
        crate::app::App::takes_variant(name)
    }

    /// Such a file was picked or dropped.
    pub fn variant_came(&mut self, name: &str, bytes: &[u8]) {
        self.app.variant_came(name, bytes);
    }

    /// The level's scripts, in front.
    pub fn show_scripts(&mut self) {
        if let Err(why) = self.app.open_page("scripts") {
            self.app.error(why);
        }
    }

    pub fn show_cinematics(&mut self) {
        if let Err(why) = self.app.open_page("cinematics") {
            self.app.error(why);
        }
    }

    /// The game's menus and ours, in front.
    pub fn show_screens(&mut self) {
        if let Err(why) = self.app.open_page("ui") {
            self.app.error(why);
        }
    }

    /// The HUDs, in front: the open map's own, or the packages'.
    pub fn show_hud(&mut self) {
        if let Err(why) = self.app.open_page("hud") {
            self.app.error(why);
        }
    }

    /// The skull set that is open, in front.
    pub fn show_skulls(&mut self) {
        self.app.dispatch(Action::OpenDoc(Doc::Skulls));
    }

    /// The campaign that is open, in front.
    pub fn show_campaigns(&mut self) {
        self.app.dispatch(Action::OpenDoc(Doc::Campaigns));
    }

    /// Every game type there is, in front.
    pub fn show_game_types(&mut self) {
        self.app.dispatch(Action::OpenDoc(Doc::GameContent));
    }

    /// New short film, in front. A film that is not saved stays.
    pub fn new_film(&mut self) {
        self.app.film_new();
    }

    /// Whether a short film is in front.
    pub fn film_in_front(&self) -> bool {
        self.app.film_in_front()
    }

    /// Why Save has nothing to do for it.
    pub fn film_save_off(&self) -> Option<&'static str> {
        self.app.film_save_off()
    }

    /// Keep the film in front in this browser. Whether there is one.
    pub fn save_film(&mut self) -> bool {
        let front = self.film_in_front();
        if front && self.film_save_off().is_none() {
            self.app.film_save_pressed();
        }
        front
    }

    /// What the page's encoder says of a film's video.
    pub fn film_heard(&mut self, what: FilmHeard) {
        self.app.film_video_heard(what);
    }

    pub fn live_heard(&mut self, what: LiveHeard) {
        self.app.live_heard(what);
    }

    /// Where the site signs in to Live and out of it.
    pub fn live_account(&mut self) {
        self.app.dispatch(Action::Live(crate::app::live_account::LiveAction::Menu));
    }

    /// New motion capture, in front. A recording that runs goes on.
    pub fn new_mocap(&mut self) {
        self.app.mocap_new();
    }

    pub fn mocap_in_front(&self) -> bool {
        self.app.mocap_in_front()
    }

    /// Why there is no clip to put in the game.
    pub fn mocap_save_off(&self) -> Option<&'static str> {
        self.app.mocap_put_off()
    }

    /// Put the clip of motion capture in the package. Whether it is in front.
    pub fn save_mocap(&mut self) -> bool {
        let front = self.mocap_in_front();
        if front && self.mocap_save_off().is_none() {
            self.app.mocap_save();
        }
        front
    }

    /// The playlists, in front.
    pub fn show_playlists(&mut self) {
        self.app.dispatch(Action::OpenDoc(Doc::Playlists));
    }

    /// Whether Save, Undo and Redo are a Forge variant's.
    pub fn forge_in_front(&self) -> bool {
        self.app.forge_takes_keys()
    }

    /// Save it into the package saves go to. Whether it is.
    pub fn save_forge(&mut self) -> bool {
        let front = self.forge_in_front();
        if front {
            self.app.dispatch(Action::Save);
        }
        front
    }

    /// Whether the playlists that are open are in front.
    pub fn playlists_in_front(&self) -> bool {
        self.app.playlists_in_front()
    }

    /// Save them into the package saves go to. Whether they are.
    pub fn save_playlists(&mut self) -> bool {
        let front = self.playlists_in_front();
        if front {
            self.app.dispatch(Action::SaveHopper);
        }
        front
    }

    /// Whether the file `name` is of playlists.
    pub fn takes_playlists(name: &str) -> bool {
        App::takes_playlists(name)
    }

    /// Such a file was picked or dropped.
    pub fn playlists_came(&mut self, name: &str, bytes: &[u8]) {
        self.app.playlists_came(name, bytes);
    }

    /// Asks where a new camera track goes, which its page then opens.
    pub fn new_camera_track(&mut self) {
        crate::ui::bring::camera_track(&mut self.app);
    }

    /// A character's bones, in front.
    pub fn show_pose(&mut self) {
        self.app.open_tool_page(LinkPage::Pose);
    }

    /// Whether a character is posed in front.
    pub fn pose_in_front(&self) -> bool {
        self.app.pose_in_front()
    }

    /// Keep his pose, which asks for its name. Whether there is one.
    pub fn save_pose(&mut self) -> bool {
        self.app.save_pose()
    }

    /// Whether the file `name` holds clips to match to the character in
    /// front.
    pub fn takes_match(&self, name: &str) -> bool {
        self.app.takes_match(name)
    }

    /// Such a file was picked or dropped.
    pub fn match_came(&mut self, name: &str, bytes: &[u8]) {
        self.app.match_came(name, bytes);
    }

    pub fn has_colour_tag(&self) -> bool {
        self.app.front_tag_doc().is_some()
    }

    pub fn change_colours(&mut self, level: bool) {
        if let Err(why) = self.app.change_colours(level) {
            self.app.info(why);
        }
    }

    /// The Strings page, in front.
    pub fn show_strings(&mut self) {
        self.app.open_tool_page(LinkPage::Strings);
    }

    pub fn strings_in_front(&self) -> bool {
        self.app.strings_in_front()
    }

    pub fn strings_can_save(&self) -> bool {
        self.app.strings_save_filter().is_some()
    }

    /// Spend the shortcut on the visible Strings page, as on the desktop.
    pub fn save_strings(&mut self) -> bool {
        if !self.strings_in_front() {
            return false;
        }
        if let Some(filter) = self.app.strings_save_filter() {
            for why in self.app.save_string_drafts(&filter) {
                self.app.error(why);
            }
        }
        true
    }

    pub fn show_controls(&mut self) {
        self.app.open_tool_page(LinkPage::Controls);
    }

    pub fn controls_in_front(&self) -> bool {
        self.app.front_page() == Page::Link(LinkPage::Controls)
    }

    pub fn controls_dirty(&self) -> bool {
        self.app.controls.dirty()
    }

    pub fn save_controls(&mut self) -> bool {
        let front = self.controls_in_front();
        if front && self.controls_dirty() {
            self.app.dispatch(Action::SaveControls);
        }
        front
    }

    pub fn discard_controls(&mut self) {
        self.app.controls_discard();
    }

    /// The Fonts page, in front.
    pub fn show_fonts(&mut self) {
        self.app.open_tool_page(LinkPage::Fonts);
    }

    /// Whether a font is open and in front.
    pub fn font_in_front(&self) -> bool {
        self.app.fonts_in_front() && self.app.font_edit.open.is_some()
    }

    /// Download the font in front. Whether there is one.
    pub fn save_font(&mut self) -> bool {
        let front = self.font_in_front();
        if front {
            self.app.dispatch(Action::SaveFont);
        }
        front
    }

    /// Whether the file `name` that holds `bytes` is a font.
    pub fn takes_font(name: &str, bytes: &[u8]) -> bool {
        App::takes_font(name, bytes)
    }

    /// Such a file was picked or dropped.
    pub fn font_came(&mut self, name: &str, bytes: Vec<u8>) {
        self.app.font_came(name, bytes);
    }

    /// What saving the skull set or the campaign in front is called, while
    /// one is.
    pub fn setup_in_front(&self) -> Option<&'static str> {
        self.app.setup_in_front().map(|what| if what == Setup::Skulls { "Save the skull set" } else { "Save the campaign" })
    }

    /// Save it into the package saves go to. Whether there is one.
    pub fn save_setup(&mut self) -> bool {
        let front = self.app.setup_in_front();
        if let Some(what) = front {
            self.app.dispatch(Action::GameSetup(SetupAction::Save(what)));
        }
        front.is_some()
    }

    /// Why the UI screens and the HUDs cannot be shown, if they cannot.
    pub fn screens_off(&self) -> Option<&'static str> {
        self.app.screens_off()
    }

    /// Whether Ctrl+S is for a changed screen of ours.
    pub fn screen_in_front(&self) -> bool {
        self.app.screens_save()
    }

    /// Keep the changed screens. Whether one is in front.
    pub fn save_screen(&mut self) -> bool {
        let front = self.screen_in_front();
        #[cfg(feature = "web-screens")]
        if front {
            self.app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::Save));
        }
        front
    }

    /// Whether the file `name` is a camera for the cinematic in front.
    pub fn takes_camera(&self, name: &str) -> bool {
        self.app.takes_camera(name)
    }

    pub fn camera_came(&mut self, name: &str, bytes: &[u8]) {
        self.app.camera_came(name, bytes);
    }

    /// A picture was picked, for what asked for one.
    pub fn picture_came(&mut self, name: String, bytes: Vec<u8>) {
        self.app.picture_came(name, bytes);
    }

    /// A picture was dropped on the page.
    pub fn picture_dropped(&mut self, name: &str, bytes: &[u8]) {
        self.app.picture_dropped(name, bytes);
    }

    /// Whether the file `name` is a picture's.
    pub fn takes_picture(name: &str) -> bool {
        crate::app::App::takes_picture(name)
    }

    /// Whether a picture that a package adds is in front.
    pub fn picture_in_front(&self) -> bool {
        self.app.own_picture_in_front().is_some()
    }

    /// Save the picture in front into its package. Whether there is one.
    pub fn save_picture(&mut self) -> bool {
        let front = self.app.own_picture_in_front();
        if let Some(doc) = front {
            self.app.dispatch(Action::SavePicture(doc));
        }
        front.is_some()
    }

    /// Save the material in front. Whether there is one.
    pub fn save_material(&mut self) -> bool {
        let front = self.app.front_material();
        if let Some(id) = front {
            self.app.dispatch(Action::Material(MaterialAction::Save(id)));
        }
        front.is_some()
    }

    /// Whether a sound is in front.
    pub fn sound_in_front(&self) -> bool {
        self.app.front_sound().is_some()
    }

    /// Ask the page for a sound's file, to open as one of its own.
    pub fn pick_sound(&mut self) {
        self.app.pick_sound(None);
    }

    /// The file of a sound that was asked for.
    pub fn sound_came(&mut self, name: &str, bytes: &[u8]) {
        self.app.sound_came(name, bytes);
    }

    /// A sound's file that was dropped on the window: into the sound in
    /// front, or opened.
    pub fn sound_dropped(&mut self, name: &str, bytes: &[u8]) {
        self.app.sound_dropped(name, bytes);
    }

    /// A mesh file, `asked` for or dropped: a model for the thing in front
    /// that has none, or a new clip of the graph in front.
    pub fn mesh_came(&mut self, name: &str, bytes: &[u8], asked: bool) {
        self.app.mesh_came(name, bytes, asked);
    }

    /// Give the visitor the sound in front as a finished file.
    pub fn download_sound(&mut self) {
        if let Some(id) = self.app.front_sound() {
            self.app.dispatch(Action::Mix(MixAction::Download(id)));
        }
    }

    /// Save the sound in front into its package. Whether there is one.
    pub fn save_sound(&mut self) -> bool {
        let front = self.app.front_sound();
        if let Some(id) = front {
            self.app.dispatch(Action::Mix(MixAction::Save(id)));
        }
        front.is_some()
    }

    pub(super) fn edit_clipboard(&mut self, ui: &Ui, command: crate::app::shortcuts::Command) {
        self.studio.edit_clipboard(ui, &mut self.app, command);
    }

    pub fn can_undo(&self) -> bool {
        self.app.can_step().0
    }

    pub fn can_redo(&self) -> bool {
        self.app.can_step().1
    }

    pub fn undo(&mut self) {
        self.app.dispatch(Action::Undo);
    }

    pub fn redo(&mut self) {
        self.app.dispatch(Action::Redo);
    }

    /// The level is to come to the front once it is read, unless the visitor
    /// goes to another page before that.
    pub fn wait_for_level(&mut self) {
        self.waits = Some(self.app.front_page());
    }

    /// The level that was waited for could not be read, or its reading was
    /// stopped. The map's tags are open, so its scenario's stands in for it.
    pub fn level_unread(&mut self) {
        if self.waits.take() != Some(self.app.front_page()) {
            return;
        }
        let scenario = self.app.tags.tags().iter().find(|t| t.group == FourCC(*b"scnr")).map(|t| t.id);
        if let Some(id) = scenario {
            self.app.dispatch(Action::OpenDoc(Doc::Tag(id)));
        }
    }

    /// What the level in the map file `file` is called.
    pub fn name_of(&self, file: &str) -> String {
        self.app.name_of_map(file.strip_suffix(".map").unwrap_or(file))
    }

    /// Bring the level's own page to the front.
    pub fn show_level(&mut self) {
        if let Err(why) = self.app.open_world() {
            self.app.error(why);
        }
    }

    pub fn show_home(&mut self) {
        self.app.open_tool_page(LinkPage::Home);
    }

    /// Bring the settings to the front.
    pub fn show_settings(&mut self) {
        self.app.open_tool_page(LinkPage::Settings);
    }

    /// Open the shared Guide.
    pub fn show_guide(&mut self) {
        self.app.open_tool_page(LinkPage::Guide);
    }

    /// Bring the list of keys to the front.
    pub fn show_keys(&mut self) {
        self.app.open_tool_page(LinkPage::Shortcuts);
    }

    /// Bring the list of what the browser leaves out to the foot of the page.
    pub fn show_missing(&mut self) {
        self.studio.show_missing(&mut self.app);
    }

    pub fn level_in_front(&self) -> bool {
        self.app.front_page() == Page::World
    }

    /// One frame over the window from `pos`, `size` big.
    pub fn frame(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, pos: [f32; 2], size: [f32; 2]) {
        // Once for all of them: a package is several files.
        if std::mem::take(&mut self.came_back) {
            self.app.made_maps.look();
            self.app.lay_what_came();
        }
        if let Some((level, mut details)) = self.details.take()
            && level == self.app.level && self.app.session.is_open()
        {
            if !std::mem::take(&mut self.first_frame)
                && let Some(part) = details.step(&|| false)
            {
                let session = &mut self.app.session;
                session.install_detail(session.world_rev(), part);
            }
            if details.stage().is_some() {
                self.details = Some((level, details));
                crate::perf::keep_drawing("the level's collision");
            }
        }
        self.app.read_tables();
        self.app.read_level_names();
        self.app.poll_mixes();
        self.app.brush_along();
        self.app.poll_reads();
        self.app.poll_building();
        self.app.poll_every_map();
        self.app.poll_disc_values();
        self.app.poll_new_map();
        self.app.poll_structure_cuts();
        self.app.poll_structures();
        self.app.poll_blockout();
        self.app.poll_package_build();
        self.app.poll_xbox();
        self.app.keep_screens();
        if !self.app.session.is_open() {
            // What the picture of a level held goes with it.
            self.studio.picture.close(gpu);
        }
        self.studio.frame(ui, &mut self.app, gpu, Area::new(pos, size));
        // Actions run at the end of Studio::frame. Publish their text in
        // this frame, while the browser still accepts the copy or cut.
        if let Some(text) = self.app.take_clipboard_text() {
            crate::ui::interact::set_system_text(ui, &text);
        }
        self.app.feed_sound();
    }

    /// The rows of the Window menu: the panes round the page in front,
    /// ticked while they show, and all of them back where they start.
    pub fn window_menu(&mut self, ui: &Ui) {
        for (id, words, shown) in self.studio.panes(&self.app) {
            if MenuRow::new(words, words).mark(shown).show(ui) {
                self.studio.pick_pane(id);
            }
        }
        menu::rule(ui);
        if MenuRow::new("Reset the panes", "Reset the panes").show(ui) {
            self.app.frame.panes.reset();
        }
    }
}
