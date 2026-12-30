//! The maps a visitor builds in the browser (docs/apps/studio-web/web-editor.md,
//! "A map made here"): File > New, and a map built again on its
//! ground as it is now. The page builds one in a worker of its own out of the
//! open disc (`h2_web::made_maps`), and this side has the files of its package
//! (`crate::web::made`). The native twin is `app/new_map.rs`, whose names these
//! are.

use std::collections::BTreeSet;

use scenario_edit::BlockKind;
use scenario_edit::geometry::Camera;
use starter_map::placed::Placements;
use starter_map::{Kind, Template, replaced};
use timeline::host_clock::Instant;

use super::App;
use super::environment::level_docs;
use super::level_tab::LevelTab;
use super::new_map::NewMapForm;
use super::past::MapChange;
use super::structure::StructureError::{self, Failed, NoDocument, Refused};
use super::world_tool::WorldTool;
use crate::web::made::{self, Built, Made};
use crate::web::start::Ask;

/// The dialogs the shell opens.
#[derive(Default)]
pub struct Dialogs {
    pub new_map: Option<NewMapForm>,
}

/// What a map is built again for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum For {
    Ground,
    Sky,
    Buildings,
    /// The ready-made structures, where they stand now ([`super::standing`]).
    Structures,
    /// The shapes of its block-out.
    Brushes,
    /// The rocks Paint laid.
    Rocks,
    /// The plants Paint laid.
    Plants,
}

impl For {
    /// What is done once it is, in words.
    fn done(self) -> &'static str {
        match self {
            For::Ground => "the ground is built",
            For::Sky => "the sky is built",
            For::Buildings => "its buildings stand",
            For::Structures => "its structures stand",
            For::Brushes => "the block-out is built",
            For::Rocks => "the rocks are built in",
            For::Plants => "the plants are built in",
        }
    }

    /// What it was built with.
    fn with(self) -> &'static str {
        match self {
            For::Ground => "with its ground as it is",
            For::Sky => "under its own sky",
            For::Buildings => "with its buildings where they stand",
            For::Structures => "with its structures where they stand",
            For::Brushes => "with its block-out as it is",
            For::Rocks => "with the rocks in its ground",
            For::Plants => "with its plants",
        }
    }
}

/// The ready-made structures a map is being built with.
pub(super) struct Stands {
    pub placed: Placements,
}

/// The levels that the pack's structures of `placed` are cut from: the page
/// gives the build what it has of each. A rock is in none of those lists, and
/// the build cuts it itself.
fn cut_from(placed: &Placements) -> Vec<String> {
    let listed = structure_pack::Recipes::built_in().map(|all| all.structures).unwrap_or_default();
    let stands = |key: &str| placed.placed.iter().any(|p| p.key == key) && listed.iter().any(|r| r.key == key);
    let levels: BTreeSet<&str> = placed.recipes.iter().filter(|r| stands(&r.key)).map(|r| r.level.as_str()).collect();
    levels.into_iter().map(str::to_owned).collect()
}

/// A map being built.
pub struct Running {
    pub title: String,
    saves_to: Option<String>,
    pub started: Instant,
    /// The step it is at, and how many are behind it of how many.
    doing: String,
    at: (usize, usize),
    /// The package that is built again, and what for; none for a new map.
    again: Option<(String, For)>,
    /// The disc it is built from (`Start::discs`).
    disc: u32,
    mesh: bool,
    /// The map made here that the new one takes the place of, once it is
    /// built: what it is called by.
    replaces: Option<String>,
    /// It builds these structures into the map.
    pub(super) structures: Option<Stands>,
}

impl Running {
    pub(crate) fn progress(&self) -> Option<f32> {
        let (done, total) = self.at;
        (total > 0).then(|| done as f32 / total as f32)
    }

    /// The step it is at, in words.
    pub fn step(&self) -> String {
        match self.at {
            (_, 0) => self.doing.clone(),
            (done, of) => format!("{}, step {} of {of}", self.doing, done + 1),
        }
    }
}

/// The map that is on its way, and what comes to the front with it: a tool of
/// the World, or the Skybox.
struct Lands {
    name: String,
    tool: WorldTool,
    skybox: bool,
    says: String,
}

/// A map that is built again, looked at as before.
struct Seen {
    package: String,
    camera: Camera,
    selected: Vec<(BlockKind, usize)>,
}

#[derive(Default)]
pub(crate) struct MadeMaps {
    running: Option<Running>,
    seen: Option<Seen>,
    error: Option<String>,
    /// How the last build ended, unless it was stopped.
    went: Option<bool>,
    lands: Option<Lands>,
    list: Vec<Made>,
}

impl MadeMaps {
    /// How far the build that runs is: the steps behind it, of how many.
    pub(super) fn at(&self) -> Option<(usize, usize)> {
        self.running.as_ref().map(|r| r.at)
    }

    /// Whether the last build made its map. None when it was stopped.
    pub(super) fn went(&self) -> Option<bool> {
        self.went
    }

    /// Every map made here.
    pub(crate) fn list(&self) -> &[Made] {
        &self.list
    }

    /// Read them again: Studio's files changed.
    pub(crate) fn look(&mut self) {
        self.list = made::list();
    }
}

impl App {
    /// The map being built, if any.
    pub fn new_map_running(&self) -> Option<&Running> {
        self.made_maps.running.as_ref()
    }

    /// Why the last one was not built, if it was not.
    pub fn new_map_error(&self) -> Option<&str> {
        self.made_maps.error.as_deref()
    }

    /// Why a new map can't start, if it can't: it takes its tags from the open
    /// disc, which must hold the template's base map.
    pub fn new_map_refusal_for(&self, template: &Template, kind: Kind) -> Option<String> {
        let base = template.common(kind).base;
        if self.start.disc.is_none() {
            return Some(format!("Open your Halo 2 disc first: a {} map takes its tags from {base}.", kind.name()));
        }
        (!self.disc_has(base)).then(|| format!("The open disc has no {base}, which a {} map is built over.", kind.name()))
    }

    /// Whether the open disc has a map of this file stem.
    pub(super) fn disc_has(&self, stem: &str) -> bool {
        let mut maps = self.start.disc.iter().flat_map(|disc| &disc.maps);
        maps.any(|m| m.file().rsplit_once('.').map_or(m.file(), |(stem, _)| stem).eq_ignore_ascii_case(stem))
    }

    /// File > New: build a map called `title` from the starter
    /// `template`. With `replace` it takes the place of a map of that name.
    pub(crate) fn start_new_map(&mut self, title: &str, kind: Kind, template: &str, modes: Option<Vec<starter_map::Mode>>, replace: bool) -> Result<(), String> {
        let starter = Template::named(template).map_err(|e| e.to_string())?;
        if let Some(why) = self.new_map_refusal_for(&starter, kind) {
            return Err(why);
        }
        let name = starter_map::template::map_name(title).map_err(|e| e.to_string())?;
        let there = made::is_there(&name);
        if there && !replace {
            return Err(format!("You have a map called {name} already: give this one another name, or replace that one"));
        }
        if let Some(why) = self.replace_refusal(&name).filter(|_| there) {
            return Err(why);
        }
        if self.disc_has(&name) {
            return Err(format!("Your disc has a map called {name}: give yours another name"));
        }
        let title = title.trim();
        // The build is not given the map that is there, so it replaces none.
        let space = super::slug::new_space(title)?;
        let ask = serde_json::json!({ "new": { "title": title, "space": space, "kind": kind.name(), "template": template, "modes": modes, "replace": false } });
        self.start_build(title, None, &ask, None, Vec::new())?;
        if let Some(r) = &mut self.made_maps.running {
            r.replaces = there.then_some(name);
        }
        Ok(())
    }

    /// File > New level from mesh, with the same defaults as the desktop.
    pub(crate) fn start_mesh_map(&mut self, file: String, bytes: Vec<u8>) -> Result<(), String> {
        let title = std::path::Path::new(&file).file_stem().and_then(|s| s.to_str()).ok_or("Give the mesh a file name")?.to_owned();
        let name = starter_map::template::map_name(&title).map_err(|why| why.to_string())?;
        if made::is_there(&name) || self.disc_has(&name) {
            return Err(format!("There is a map called {name} already. Rename the mesh and pick it again"));
        }
        let template = Template::named("empty").map_err(|why| why.to_string())?;
        if let Some(why) = self.new_map_refusal_for(&template, Kind::Multiplayer) {
            return Err(why);
        }
        let space = super::slug::new_space(&title)?;
        let ask = serde_json::json!({ "mesh": { "title": title, "space": space, "file": file } });
        self.start_build(&title, None, &ask, Some((file, bytes)), Vec::new())
    }

    /// Build the package `name` again out of what it keeps now, with the map as
    /// it was saved.
    pub(super) fn start_build_again(&mut self, name: &str, what: For) -> Result<(), StructureError> {
        let levels = cut_from(&self.structures_placed(name)?);
        self.start_build_of(name, what, &serde_json::json!({ "again": { "name": name } }), levels)
    }

    /// Have `ask` done to the package `name`, with what stands in it already.
    pub(super) fn start_build_asked(&mut self, name: &str, what: For, ask: &serde_json::Value) -> Result<(), StructureError> {
        let levels = cut_from(&self.structures_placed(name)?);
        self.start_build_of(name, what, ask, levels)
    }

    /// Build the package `name` again with exactly the structures of `to`
    /// standing in it. `building` is one that has no pictures yet: what it is
    /// kept under, and the levels its pictures are in.
    pub(in crate::app) fn start_build_with(&mut self, name: &str, to: &Placements, building: Option<(String, Vec<String>)>) -> Result<(), StructureError> {
        let building = building.map(|(key, levels)| serde_json::json!({ "key": key, "levels": levels }));
        self.start_stand(name, For::Buildings, to, building)
    }

    /// Build the open package `name` again with the structures of `placed`
    /// where they were put by hand ([`super::standing`]). What was changed
    /// meanwhile makes the build useless ([`App::structures_wanted`]).
    pub(super) fn start_place_structures(&mut self, name: &str, _kind: Kind, placed: Placements) -> Result<(), String> {
        self.start_stand(name, For::Structures, &placed, None).map_err(|e| e.to_string())?;
        // Where it is seen from is kept with the structures.
        self.drop_view();
        if let Some(r) = &mut self.made_maps.running {
            r.structures = Some(Stands { placed });
        }
        Ok(())
    }

    fn start_stand(&mut self, name: &str, what: For, to: &Placements, building: Option<serde_json::Value>) -> Result<(), StructureError> {
        let ask = serde_json::json!({ "stand": { "name": name, "placed": to.to_toml(), "building": building } });
        self.start_build_of(name, what, &ask, cut_from(to))
    }

    /// Has the page do `ask` to the package `name`. The structures that it
    /// stands are cut from `levels`.
    fn start_build_of(&mut self, name: &str, what: For, ask: &serde_json::Value, levels: Vec<String>) -> Result<(), StructureError> {
        if self.opened_package() == Some(name) && self.structures_unsaved() {
            return Err(Refused(format!("{name} has edits that are not saved. Save it first: it opens again once {}", what.done())));
        }
        let rocks = self.place_tools.rocks.waiting();
        if self.opened_package() == Some(name) && rocks > 0 && what != For::Rocks {
            return Err(Refused("rocks wait to be built in, and this would lose them: build them in under Paint, or take them back, first".into()));
        }
        level_docs::flush(self);
        self.start_build(name, Some(what), ask, None, levels).map_err(Refused)?;
        // Whatever it is built for, its brushes go in with the rest.
        let doc = self.blockout.doc().filter(|_| self.blockout.map() == Some(name)).cloned();
        self.blockout.live.send(doc);
        self.keep_view(name);
        Ok(())
    }

    /// Whether the open map has edits that building it again would lose.
    pub(crate) fn structures_unsaved(&self) -> bool {
        self.map_edited() || self.tags_unsaved()
    }

    /// Why nothing can be stood in the open map, if nothing can.
    pub(crate) fn replace_structure_off(&self) -> Option<&'static str> {
        if self.new_map_running().is_some() {
            return Some("A map is being built");
        }
        if self.start.disc.is_none() {
            return Some("Open your Halo 2 disc first");
        }
        if self.opened_package().is_none() {
            return Some("Only a map you made takes a building: File > New makes one");
        }
        self.structures_unsaved().then_some("Save the map first")
    }

    /// `package` opens again after a build, looked at as now.
    pub(super) fn keep_view(&mut self, package: &str) {
        let seen = Seen { package: package.to_owned(), camera: *self.session.camera(), selected: self.session.selection() };
        self.made_maps.seen = Some(seen);
    }

    /// The build came to nothing: the level is still open.
    pub(super) fn drop_view(&mut self) {
        self.made_maps.seen = None;
    }

    /// `package` is open: look at it as before the build.
    fn see_again(&mut self, package: &str) {
        let Some(seen) = self.made_maps.seen.take().filter(|s| s.package == package) else { return };
        *self.session.camera_mut() = seen.camera;
        let there = |(block, index): &(BlockKind, usize)| self.session.scenario().is_some_and(|s| *index < s.block(*block).len());
        let selected: Vec<_> = seen.selected.into_iter().filter(there).collect();
        self.session.select_many(selected);
    }

    /// The build of `r` is over, with a map or without.
    fn build_over(&mut self, r: &Running, done: bool) {
        self.blockout.live.land(done);
        if !done {
            self.drop_view();
        }
        if matches!(r.again, Some((_, For::Buildings))) {
            self.building_built(done);
        }
        if matches!(r.again, Some((_, For::Rocks))) {
            self.rocks_built(done);
        }
    }

    /// The build of `r` came to nothing.
    fn build_failed(&mut self, r: &Running, why: String) {
        self.made_maps.went = Some(false);
        self.build_over(r, false);
        match &r.structures {
            Some(_) => self.structures_failed(&r.title, why.clone()),
            None => self.error(format!("{} was not built: {why}", r.title)),
        }
        self.made_maps.error = Some(why);
    }

    /// Has the page do `ask`: for a new map called `title`, or for the package
    /// of that name `again`. The page gives the build the structures it cut
    /// out of `levels`.
    fn start_build(&mut self, title: &str, again: Option<For>, ask: &serde_json::Value, mesh: Option<(String, Vec<u8>)>, levels: Vec<String>) -> Result<(), String> {
        if let Some(r) = &self.made_maps.running {
            return Err(format!("{} is being built: it comes first", r.title));
        }
        if self.start.disc.is_none() {
            return Err("Open your Halo 2 disc first: a map is built out of it".into());
        }
        let own = again.map(|_| made::own(title, true)).transpose()?;
        let from_mesh = mesh.is_some();
        self.start.ask(Ask::Build { ask: ask.to_string(), own, mesh, structures: levels });
        (self.made_maps.error, self.made_maps.went) = (None, None);
        self.made_maps.running = Some(Running {
            title: title.to_owned(),
            saves_to: None,
            started: Instant::now(),
            doing: "Opening the disc".into(),
            at: (0, 0),
            again: again.map(|what| (title.to_owned(), what)),
            disc: self.start.discs,
            mesh: from_mesh,
            replaces: None,
            structures: None,
        });
        self.info(format!("building {title} out of your disc..."));
        Ok(())
    }

    /// [`Self::start_new_map`], as the dialog asks for it.
    pub(super) fn run_new_map(&mut self, title: &str, kind: Kind, template: &str, modes: Option<Vec<starter_map::Mode>>, replace: bool, saves_to: Option<String>) {
        if let Err(why) = self.start_new_map(title, kind, template, modes, replace) {
            self.error(format!("New level: {why}"));
            self.made_maps.error = Some(why);
        } else if let Some(build) = &mut self.made_maps.running {
            build.saves_to = saves_to;
        }
    }

    /// End the build that runs: nothing of it is kept.
    pub(crate) fn stop_new_map(&mut self) {
        if let Some(r) = self.made_maps.running.take() {
            self.start.ask(Ask::StopBuild);
            self.build_over(&r, false);
            if r.structures.is_some() {
                // It would start by itself again: the pane has it to build.
                return self.structures_failed(&r.title, "you stopped it".into());
            }
            self.info(format!("Stopped building {}. Nothing of it is kept", r.title));
        }
    }

    /// The step the build is at.
    pub(crate) fn map_building(&mut self, doing: String, done: usize, of: usize) {
        if let Some(r) = &mut self.made_maps.running {
            (r.doing, r.at) = (doing, (done, of));
        }
    }

    /// The map that was built, or why there is none.
    pub(crate) fn map_built(&mut self, got: Result<Built, String>) {
        let Some(r) = self.made_maps.running.take() else { return };
        // The map was changed meanwhile: it is built once more with that, or
        // once its edits are saved.
        if let (Ok(_), Some(stands)) = (&got, &r.structures)
            && !self.structures_wanted(&r.title, &stands.placed)
        {
            self.made_maps.went = None;
            return self.build_over(&r, false);
        }
        let kept = got.and_then(|built| {
            // It may have been opened since the build began.
            if let Some(why) = r.replaces.as_ref().and_then(|name| self.replace_refusal(name)) {
                return Err(why);
            }
            let gone = r.replaces.as_ref().map(|name| self.make_way(name)).transpose()?.flatten();
            if let Err(e) = made::put(&built) {
                let why = format!("its files were not kept: {e}");
                let back = gone.map(|id| replaced::undo(&self.data_root(), &built.name, id));
                return Err(match back {
                    Some(Err(e)) => format!("{why}. And {e}"),
                    _ => why,
                });
            }
            Ok((built, gone))
        });
        let (built, gone) = match kept {
            Ok(kept) => kept,
            Err(why) => return self.build_failed(&r, why),
        };
        if let Some(id) = gone {
            self.went_aside(&built.name, id);
        }
        if let Some(name) = &r.replaces {
            self.forget_map(name);
        }
        // Every build takes the plants in, and a new map has none.
        if let Err(why) = self.plants_wait.set(&built.name, false) {
            self.error(format!("which maps have plants to build in was not written: {why}"));
        }
        self.made_maps.went = Some(true);
        self.build_over(&r, true);
        if let Some(stands) = &r.structures {
            self.structures_built(&built.name, &stands.placed, r.started.elapsed().as_secs_f32());
        }
        self.made_maps.look();
        level_docs::read_again(self);
        if let Some(id) = r.saves_to {
            self.choose_edit_target(super::working_package::EditChoice::Existing(id));
        }
        for note in &built.notes {
            self.info(format!("{}: {note}", built.name));
        }
        self.info(format!("Built {} out of your disc in {:.0} s. This browser keeps it", r.title, r.started.elapsed().as_secs_f32()));
        if let Some(why) = &built.unkept {
            self.notice(format!("{} is here until you close the page: this browser did not keep it ({why}). File > Save patched copy downloads it", r.title));
        }
        // One that was left since stays closed.
        if r.again.is_some() && self.opened_package() != Some(&built.name) {
            return;
        }
        let (tool, says) = match r.again {
            None if r.mesh => (WorldTool::Select, format!("{} is built from the mesh", r.title)),
            None => (WorldTool::Ground, format!("{} is built: shape its ground with the Ground tool, then build it in", r.title)),
            Some((_, what)) => (self.world_tool(), format!("{} is built {}", built.name, what.with())),
        };
        let skybox = self.level_tab() == Some(LevelTab::Sky);
        self.start.ask(Ask::Map(made::path_of(&built.name)));
        self.made_maps.lands = Some(Lands { name: built.name, tool, skybox, says });
    }

    /// Once a frame: a map that was built and is open is given its tool, and a
    /// build whose disc was closed is over.
    pub(crate) fn poll_new_map(&mut self) {
        if let Some(r) = self.made_maps.running.take_if(|r| r.disc != self.start.discs) {
            self.build_failed(&r, "another disc was opened".to_owned());
        }
        let opened = self.start.made.as_deref().filter(|_| self.session.is_open());
        if let Some(lands) = self.made_maps.lands.take_if(|lands| Some(lands.name.as_str()) == opened) {
            self.land_new_map(&lands);
        }
    }

    /// The tool stays in hand, or a new map's first step has it.
    fn land_new_map(&mut self, lands: &Lands) {
        self.see_again(&lands.name);
        if lands.skybox {
            return match self.open_skybox(None) {
                Ok(()) => self.info(lands.says.clone()),
                Err(why) => self.error(why),
            };
        }
        self.desk_mut().terrain_tick();
        let has_ground = self.terrain.sheet().is_some() || self.terrain.opening().is_some();
        let grounded = matches!(lands.tool, WorldTool::Ground | WorldTool::Paint);
        let taken = (has_ground || !grounded) && self.take_world_tool(lands.tool).is_ok();
        self.info(if taken { lands.says.clone() } else { format!("{} is built", lands.name) });
    }

    /// Build the open map again with its ground as it is now, and its scenario
    /// as saved (the native build's, `app/structure.rs`).
    pub fn terrain_build(&mut self) -> Result<(), StructureError> {
        let name = self.opened_package().map(str::to_owned);
        let name = name.ok_or_else(|| NoDocument("only a map you made can have its ground built in".into()))?;
        self.desk_mut().terrain_ready().map_err(Refused)?;
        self.start_build_again(&name, For::Ground)
    }

    /// Build the open map again under the sky it has now, with that sky's
    /// clouds with depth.
    pub fn level_sky_build(&mut self) -> Result<(), StructureError> {
        let name = self.opened_package().map(str::to_owned);
        let name = name.ok_or_else(|| NoDocument("only a map you made is built under its own sky".into()))?;
        self.start_build_again(&name, For::Sky)
    }

    /// The structures of the open map the game cannot walk: none, as only an
    /// older build of a map has them.
    pub fn deep_level(&self) -> [&'static str; 0] {
        []
    }

    /// Deletes a map made here. What packages change of it stays in them.
    pub(crate) fn delete_made_map(&mut self, name: &str) -> Result<(), StructureError> {
        if self.opened_package() == Some(name) {
            return Err(Refused(format!("{name} is open: close it first")));
        }
        if self.made_maps.running.as_ref().is_some_and(|r| r.again.as_ref().is_some_and(|(of, _)| of == name)) {
            return Err(Refused(format!("{name} is being built: stop that first")));
        }
        made::delete(name).map_err(|e| Failed(format!("{name} was not deleted: {e}")))?;
        self.forget_map(name);
        self.start.ask(Ask::ForgetMade(name.to_owned(), made::kept_layers(name)));
        self.made_maps.look();
        self.info(format!("Deleted {name}"));
        Ok(())
    }

    /// Moves the map `name` out of the way of one that was built, and answers
    /// its number among those that are kept.
    fn make_way(&mut self, name: &str) -> Result<Option<u32>, String> {
        self.clear_name(name)?;
        replaced::put_aside(&self.data_root(), name).map_err(|e| e.to_string())
    }

    /// What goes with the map that was moved, once another is in its place.
    fn went_aside(&mut self, name: &str, id: u32) {
        let data = self.data_root();
        self.rest_aside(name, id);
        replaced::trim(&data, name);
        let title = replaced::title(&replaced::folder(&data, name, id), name);
        self.info(format!("The {title} that was there is kept: Undo it in History, or File > Bring back the replaced map, puts it back"));
        self.past_map_changed(MapChange {
            map: name.to_owned(),
            title,
            gone: Some(id),
            back: None,
            structure: false,
            by: super::package_journal::by(),
        });
    }
}

impl Running {
    pub(crate) fn stop_action(&self) -> Option<fn(&mut App)> { Some(App::stop_new_map) }
}

impl App {
    pub(crate) const TAG_FORM: bool = false;
    pub(crate) const REPLACE_LEVEL: bool = true;
    /// What becomes of the level that is replaced.
    pub(crate) const REPLACE_TIP: &str = "Keeps the old level aside. File > Bring back the replaced map swaps the two.";

    /// The browser has no pack of structures to bring the bases from.
    pub(crate) fn bases_refusal(&mut self, _: &starter_map::Template, _: starter_map::Kind) -> Option<String> {
        Some("Only ick on a computer can bring them".into())
    }

    pub(crate) fn starter_picture(&self, base: &str) -> Option<std::sync::Arc<super::map_pack::Picture>> {
        self.campaign_level_picture("halo2", base)
    }

    pub(crate) fn new_voices(&self) -> Vec<(String,String)> { Vec::new() }

    pub(crate) fn new_voice_edit(&mut self, _voice:&str) {
        self.error("Voice recording needs the desktop editor".to_owned());
    }

    pub(crate) fn new_shots(&mut self) {
        self.dispatch(crate::app::Action::Go(crate::app::shell::Dest::Key("cinematics".into())));
    }

    pub(crate) fn new_tag_from_form(&mut self, _form:NewMapForm) {
        self.ask_camera_track();
    }

    pub(crate) fn forget_new_drafts(&mut self) {}
}
