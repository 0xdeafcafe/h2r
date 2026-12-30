//! File > New (docs/apps/studio/editor.md, "New maps"): a starter map built
//! by `starter_map` from its template over the open Halo 2 source's tags,
//! off the UI thread, and written as a derived package in the data
//! directory. The window's dialog and `map.new` start the same build;
//! when it is done the Maps list refreshes and the new map opens.
use std::path::Path;
use std::sync::mpsc;
use std::time::Instant;

use editor_core::MapSource;
use starter_map::bring::bring;
use starter_map::placed::Placements;
use starter_map::{Kind, Request, Template};

use super::package_journal::{self, as_by};
use super::past::MapChange;
use super::ready_work::Kind as ReadyKind;
use super::world_tool::WorldTool;
use super::{Action, App};

mod form;

pub use form::NewMapForm;
pub(crate) use form::starter_facts;

/// What a finished build wrote: `starter_map::write`'s answer.
pub type Written = starter_map::Written;

/// Reads a map of the open source by its file stem.
type Disc = dyn Fn(&str) -> Result<Vec<u8>, String>;

/// Reads any map of `source` by its file stem, on whatever thread it is
/// called: the base a map is built over, the shared caches that leans on, and
/// the levels a ground's materials are from.
pub(super) fn reader(source: &MapSource) -> Box<dyn Fn(&str) -> Result<Vec<u8>, String> + Send> {
    let places: Vec<_> = source
        .map_names()
        .into_iter()
        .map(|n| {
            let at = source.location(&n).map_err(|e| format!("{n}: {e:#}"));
            (n, at)
        })
        .collect();
    Box::new(move |stem: &str| {
        crate::perf::reads_files("a whole level");
        let (_, at) = places
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(stem))
            .ok_or_else(|| format!("the open source has no {stem}"))?;
        let (path, region) = at.clone()?;
        scenario_edit::MapSource::region(path, region)
            .read_base()
            .map_err(|e| format!("reading {stem}: {e}"))
    })
}

/// A new map building on its own thread.
pub struct Running {
    pub title: String,
    pub(super) saves_to: Option<String>,
    pub kind: Kind,
    pub started: Instant,
    /// Start the GPU bake of the structure when the build is done (the
    /// window's import, `App::bake_when_built`).
    pub bake: bool,
    /// It has nothing of a map that had its name.
    anew: bool,
    /// Who asked for it, as a package's journal has them.
    by: String,
    /// The name of the map it takes the place of, and the build that asks,
    /// once it is done, whether that may be moved out of the way.
    replaces: Option<(String, mpsc::Receiver<Answer>)>,
    /// It builds these structures into the map.
    pub(super) structures: Option<Stands>,
    /// What a build that brings the source's bases says of them, once done.
    said: Option<mpsc::Receiver<Vec<String>>>,
    rx: mpsc::Receiver<Result<Written, String>>,
}

/// What a new map is built from besides its starter.
pub enum StartFrom {
    Starter,
    /// The bases, weapons, vehicles, starts and goals of the level the
    /// starter takes its tags from (`starter_map::bring`).
    Source,
    /// A mesh as the level's structure (`structure.import`).
    Mesh(starter_map::Mesh),
    /// The package's own map again, with its mesh and the structures of the
    /// pack that stand in it.
    Again(Option<starter_map::Mesh>),
}

impl StartFrom {
    fn brings(&self) -> bool {
        matches!(self, StartFrom::Source)
    }
}

/// Stands `structures` in the map just `written`, before anyone opens it.
fn stand(written: Written, data: &Path, structures: &Placements, disc: &Disc) -> Result<Written, String> {
    let stood = starter_map::place_structures(data, &written.name, structures, disc)
        .map_err(|e| format!("{} is made, with the starts, goals and weapons but without the bases: {e}", written.name))?;
    Ok(Written { replaced: written.replaced, before: None, ..stood })
}

/// Where a build waits for whether it may write its map, or why it may not.
type Answer = mpsc::Sender<Result<(), String>>;

/// Asks from the build's thread whether it may write its map.
fn may_write(ask: &mpsc::Sender<Answer>) -> Result<(), String> {
    let stopped = || "the new map's build stopped".to_owned();
    let (answer, answered) = mpsc::channel();
    ask.send(answer).map_err(|_| stopped())?;
    wake();
    answered.recv().map_err(|_| stopped())?
}

/// The structures a map is being built with.
pub(super) struct Stands {
    pub placed: Placements,
    /// The map was open when the build started.
    open: bool,
    /// The build is done and asks whether to write it.
    asks: mpsc::Receiver<mpsc::Sender<bool>>,
    asked: Option<mpsc::Sender<bool>>,
}

/// Turns the window's loop, which may be idle, once a thread is done.
pub(super) fn wake() {
    #[cfg(any(unix, windows))]
    crate::api::server::wake();
}

impl Running {
    /// What it does, in words.
    pub fn step(&self) -> String {
        "Building the map".into()
    }
}

impl App {
    /// The new map in progress, if any.
    pub fn new_map_running(&self) -> Option<&Running> {
        self.new_map.as_ref()
    }
    /// Why the last new map was not written, if it was not.
    pub fn new_map_error(&self) -> Option<&str> {
        self.new_map_error.as_deref()
    }
    /// The last new map written.
    pub fn new_map_written(&self) -> Option<&Written> {
        self.new_map_written.as_ref()
    }

    /// Why a new map can't start, if it can't: it takes its tags from the
    /// open Halo 2 source, which must hold the template's base map.
    pub fn new_map_refusal(&self, kind: Kind) -> Option<String> {
        match Template::named(starter_map::FIRST) {
            Ok(t) => self.new_map_refusal_for(&t, kind),
            Err(e) => Some(e.to_string()),
        }
    }

    /// [`Self::new_map_refusal`] for a given template.
    pub fn new_map_refusal_for(&self, template: &Template, kind: Kind) -> Option<String> {
        let base = template.common(kind).base;
        let Some(source) = self.source.as_ref() else {
            return Some(format!(
                "Open your Halo 2 disc first: a {} map takes its tags from {base}.",
                kind.name()
            ));
        };
        let has = source.map_names().iter().any(|n| n.eq_ignore_ascii_case(base));
        (!has).then(|| format!("The open source has no {base}, which a {} map is built over.", kind.name()))
    }

    /// Start building a new map called `title` from `template`
    /// (`map.new {template}`, the dialog's starters). With `replace` it takes
    /// the place of a map of the same name, which is kept aside
    /// (`app::replaced_map`); without it that is refused.
    pub fn start_new_map_with(
        &mut self,
        title: &str,
        kind: Kind,
        replace: bool,
        template: Template,
    ) -> Result<(), String> {
        self.start_new_map_from(title, kind, replace, template, StartFrom::Starter)
    }

    /// Start building a map called `title` from `template` and what `from`
    /// says besides.
    pub fn start_new_map_from(
        &mut self,
        title: &str,
        kind: Kind,
        replace: bool,
        template: Template,
        from: StartFrom,
    ) -> Result<(), String> {
        if self.new_map.is_some() {
            return Err("a new map is already building".into());
        }
        self.held_by_sharing()?;
        let mut req = Request::new(title, kind).map_err(|e| e.to_string())?;
        // Said before the build, which may take half a minute.
        let data = self.data_root();
        if !replace
            && !matches!(from, StartFrom::Again(_))
            && hostfs::exists(content::store::maps_dir(&data).join(&req.name)).unwrap_or(false)
        {
            let has = starter_map::replaced::title(&data, &req.name);
            return Err(format!("a level called {has} already exists: give this one another name, or replace that one"));
        }
        if let Some(why) = self.new_map_refusal_for(&template, kind) {
            self.new_map_error = Some(why.clone());
            return Err(why);
        }
        if from.brings()
            && let Some(why) = self.bases_refusal(&template, kind)
        {
            return Err(why);
        }
        let source = self.source.as_ref().expect("new_map_refusal checks the source");
        req.shared = Some(source.path().to_path_buf());
        req.space = match from {
            StartFrom::Again(_) => starter_map::build::own_space(&data, &req.name),
            _ => Some(super::slug::new_space(title)?),
        };
        let disc = reader(source);
        let again = matches!(from, StartFrom::Again(_));
        let replaces = replace && !again;
        if replaces && let Some(why) = self.replace_refusal(&req.name) {
            return Err(why);
        }
        let name = req.name.clone();
        // A map that is built again is built on the ground and under the sky
        // its package has, as they are now.
        super::environment::level_docs::flush_for_build(self)?;
        let sources = content::store::maps_dir(&data).join(&req.name).join("sources").join(&req.name);
        let (tx, rx) = mpsc::channel();
        let (ask, asks) = mpsc::channel();
        let (says, said) = mpsc::channel();
        std::thread::spawn(move || {
            let brings = from.brings();
            let (dressed, mesh) = match from {
                StartFrom::Starter | StartFrom::Source => (Ok(template), None),
                StartFrom::Mesh(mesh) => (Ok(template), Some(mesh)),
                StartFrom::Again(mesh) => (template.of_package(&sources, kind), mesh),
            };
            let mut brought = None;
            let dressed = dressed.map_err(|e| e.to_string()).and_then(|template| {
                if !brings {
                    return Ok(template);
                }
                let level = disc(template.common(kind).base)?;
                let b = bring(&template, kind, &data, &level).map_err(|e| e.to_string())?;
                brought = Some((b.structures, b.notes));
                Ok(b.template)
            });
            let r = dressed
                .and_then(|template| starter_map::build_with(&template, &req, &*disc, mesh.as_ref()).map_err(|e| e.to_string()))
                .and_then(|mut built| {
                    if let Some((_, notes)) = &brought {
                        built.report.notes.extend(notes.iter().cloned());
                    }
                    if replaces {
                        may_write(&ask)?;
                    }
                    let written = match again {
                        true => starter_map::write_again(&built, &data, &*disc),
                        false => starter_map::write(&built, &data, replace),
                    };
                    written.map_err(|e| e.to_string())
                })
                .and_then(|written| match brought {
                    Some((structures, notes)) => stand(written, &data, &structures, &*disc).map(|w| (w, notes)),
                    None => Ok((written, Vec::new())),
                });
            let r = r.map(|(written, notes)| {
                let _ = says.send(notes);
                written
            });
            let _ = tx.send(r);
            wake();
        });
        self.new_map_error = None;
        self.info(format!("building the new {} map {title}...", kind.name()));
        self.new_map = Some(Running {
            title: title.trim().to_owned(),
            saves_to: None,
            kind,
            started: Instant::now(),
            bake: false,
            by: package_journal::by(),
            anew: !again,
            replaces: replaces.then_some((name, asks)),
            structures: None,
            said: Some(said),
            rx,
        });
        Ok(())
    }

    /// Start replacing the structure of package `name`, a map made by New
    /// map, with `mesh`; its scenario stays as saved
    /// (`structure.import {map}`, `starter_map::restructure`). The map is
    /// the package's own; the open source gives the shared caches. The
    /// package opens again when the build is done, as a new map does.
    pub fn start_restructure(
        &mut self,
        name: &str,
        kind: Kind,
        mesh: starter_map::Mesh,
    ) -> Result<(), String> {
        self.start_map_work(name, kind, format!("replacing the structure of {name}..."), move |data, name, disc| {
            starter_map::restructure(data, name, &mesh, disc)
        })
    }

    /// Start building package `name`, a map made by New map, with exactly the
    /// structures of `placed` standing in it (`structure.place`,
    /// `app::standing`). It asks before it writes
    /// ([`App::structures_wanted`]): the map may have changed meanwhile.
    pub(crate) fn start_place_structures(
        &mut self,
        name: &str,
        kind: Kind,
        placed: Placements,
    ) -> Result<(), String> {
        let (ask, asks) = mpsc::channel();
        let own = placed.clone();
        let levels = self.levels_here();
        self.start_map_work(name, kind, format!("standing structures in {name}..."), move |data, name, disc| {
            let wholes = starter_map::placed::uncut(data, &own);
            if !wholes.is_empty() {
                levels.cut(&wholes).map_err(starter_map::Error::Structure)?;
            }
            let go = || {
                let (yes, answer) = mpsc::channel();
                let asked = ask.send(yes).is_ok();
                wake();
                asked && answer.recv().unwrap_or(false)
            };
            starter_map::place_structures_if(data, name, &own, disc, &go)
        })?;
        let open = self.opened_package() == Some(name);
        if let Some(r) = self.new_map.as_mut() {
            r.structures = Some(Stands { placed, open, asks, asked: None });
        }
        Ok(())
    }

    /// Answers the build that asks whether to write its map. None while that
    /// cannot be said.
    fn answer_structures(&mut self, waits: bool) -> Option<bool> {
        let r = self.new_map.as_ref()?;
        let yes = self.structures_wanted(&r.title, &r.structures.as_ref()?.placed, waits)?;
        let asked = self.new_map.as_mut()?.structures.as_mut()?.asked.take()?;
        let _ = asked.send(yes);
        if !yes {
            // The next build has what changed.
            self.new_map = None;
        }
        Some(yes)
    }

    /// Start building package `name`, a map made by New map, again from what
    /// it keeps now: its ground, its brushes or its mesh, and its sky, the
    /// scenario as saved (`terrain.build`, `starter_map::build_again`).
    pub(super) fn start_build_again(&mut self, name: &str, kind: Kind) -> Result<(), String> {
        self.start_map_work(name, kind, format!("building the ground of {name} into its map..."), |data, name, disc| {
            starter_map::build_again(data, name, disc)
        })
    }

    /// Start `work` on package `name` on its own thread, saying `doing`. It
    /// is given the data directory, the name and a reader of the open
    /// source's maps.
    pub(super) fn start_map_work(
        &mut self,
        name: &str,
        kind: Kind,
        doing: String,
        work: impl FnOnce(&Path, &str, &Disc) -> starter_map::Result<Written> + Send + 'static,
    ) -> Result<(), String> {
        if self.new_map.is_some() {
            return Err("a new map is already building".into());
        }
        self.held_by_sharing()?;
        let source = self.source.as_ref().ok_or_else(|| {
            "Open your Halo 2 disc first: a rebuilt map reads the shared caches from it.".to_owned()
        })?;
        let disc = reader(source);
        let data = self.data_root();
        super::environment::level_docs::flush_for_build(self)?;
        let package = name.to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = work(&data, &package, &*disc).map_err(|e| e.to_string());
            let _ = tx.send(r);
            wake();
        });
        self.new_map_error = None;
        self.info(doing);
        self.new_map = Some(Running {
            title: name.to_owned(),
            saves_to: None,
            kind,
            started: Instant::now(),
            bake: false,
            by: package_journal::by(),
            anew: false,
            replaces: None,
            structures: None,
            said: None,
            rx,
        });
        Ok(())
    }

    /// A [`reader`] of the open source (what [`starter_map::open`] takes).
    /// Err when no source is open or it lacks `base`.
    pub fn base_disc(
        &self,
        base: &str,
    ) -> Result<Box<dyn Fn(&str) -> Result<Vec<u8>, String> + Send>, String> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| format!("Open your Halo 2 disc first: the gauges are read from {base}."))?;
        if !source.map_names().iter().any(|n| n.eq_ignore_ascii_case(base)) {
            return Err(format!("The open source has no {base}."));
        }
        Ok(reader(source))
    }

    /// Answers the build that asks to take the place of a map, `waits` for it
    /// to ask. Whether it was answered: it ends soon after, whatever the
    /// answer was, and no edit may come between.
    fn answer_replacing(&mut self, waits: bool) -> bool {
        let Some((name, asks)) = self.new_map.as_ref().and_then(|r| r.replaces.as_ref()) else {
            return false;
        };
        // One that fails ends without asking.
        let asked = if waits { asks.recv().ok() } else { asks.try_recv().ok() };
        let Some(answer) = asked else { return false };
        let name = name.clone();
        let _ = answer.send(self.clear_name(&name));
        true
    }

    /// Pick up a finished new map (each frame).
    pub fn poll_new_map(&mut self) {
        if let Err(why) = self.poll_rocks() {
            self.error(why);
        }
        let mut writes = self.answer_replacing(false);
        if let Some(s) = self.new_map.as_mut().and_then(|r| r.structures.as_mut()) {
            if s.asked.is_none() {
                s.asked = s.asks.try_recv().ok();
            }
            if s.asked.is_some() {
                match self.answer_structures(false) {
                    Some(true) => writes = true,
                    Some(false) | None => return,
                }
            }
        }
        let Some(r) = self.new_map.as_ref() else {
            return;
        };
        let stopped = || Err("the new map's build stopped".into());
        // It writes now, which is soon done, and no edit may come between.
        let result = if writes {
            r.rx.recv().unwrap_or_else(|_| stopped())
        } else {
            match r.rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => stopped(),
            }
        };
        self.finish_new_map(result);
    }

    /// Wait for the new map building (`map.new`, tests).
    pub fn wait_new_map(&mut self) {
        if let Some(s) = self.new_map.as_mut().and_then(|r| r.structures.as_mut()) {
            // One that fails ends without asking.
            if s.asked.is_none() {
                s.asked = s.asks.recv().ok();
            }
            if s.asked.is_some() && self.answer_structures(true) != Some(true) {
                self.new_map_error = Some("the map changed while it was being built".into());
                return;
            }
        }
        self.answer_replacing(true);
        if let Some(r) = self.new_map.as_ref() {
            let result = r
                .rx
                .recv()
                .unwrap_or_else(|_| Err("the new map's build stopped".into()));
            self.finish_new_map(result);
        }
    }

    /// A map built from the New map dialog opens with the tool its first step
    /// takes in hand, and the status line gives that step: Ground on a map
    /// with ground of its own, else block-out with the Plan tool. A map with
    /// neither opens as built.
    pub(crate) fn land_new_map(&mut self, name: &str) {
        self.desk_mut().terrain_tick();
        let has_ground = self.terrain.sheet().is_some() || self.terrain.opening().is_some();
        if has_ground && self.take_world_tool(WorldTool::Ground).is_ok() {
            self.info(format!("{name} is built: shape its ground with the Ground tool, or press Play (F5) to walk on it"));
        } else if self.blockout_set_mode(true, None).is_ok() {
            self.plan_tool(Some(plan_gen::Section::Regions));
            self.info(format!("{name} is built: draw its plan with the Plan tool, then build the block-out"));
        } else {
            self.info(format!("{name} is built: press Play (F5) to try it"));
        }
    }

    /// Has History know that the map `name` that was there is kept as `id`.
    fn map_went(&mut self, name: &str, id: u32, structure: bool, by: String) {
        let title = starter_map::replaced::title(&starter_map::replaced::folder(&self.data_root(), name, id), name);
        self.past_map_changed(MapChange { map: name.to_owned(), title, gone: Some(id), back: None, structure, by });
    }

    fn finish_new_map(&mut self, result: Result<Written, String>) {
        let Some(r) = self.new_map.take() else {
            return;
        };
        let secs = r.started.elapsed().as_secs_f32();
        self.rocks_built(result.is_ok());
        self.building_built(result.is_ok());
        match result {
            Ok(w) => {
                self.info(format!(
                    "built the {} map {} in {secs:.1} s: {}",
                    w.kind.name(),
                    w.name,
                    w.dir.display()
                ));
                self.refresh_packages();
                super::environment::level_docs::read_again(self);
                if let Some(id) = w.replaced {
                    as_by(&r.by, || self.rest_aside(&w.name, id));
                    self.map_went(&w.name, id, false, r.by.clone());
                    self.info(format!("the {} that was there is kept: Undo it in History, or File > Bring back the replaced map, puts it back", w.name));
                }
                if let Some(id) = w.before {
                    let title = starter_map::replaced::title(&self.data_root(), &w.name);
                    self.past_before(&format!("Before {title} had a new structure"));
                    self.map_went(&w.name, id, true, r.by.clone());
                    self.info(format!("{title} as it was is kept: Undo it in History puts its old structure back"));
                }
                if r.anew {
                    self.forget_map(&w.name);
                }
                for note in r.said.iter().filter_map(|said| said.try_recv().ok()).flatten() {
                    self.info(format!("{}: {note}", w.name));
                }
                let key = w
                    .dir
                    .file_name()
                    .map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or_else(|| w.name.clone());
                // One that was left since stays closed.
                let opens = r.structures.as_ref().is_none_or(|s| self.structures_built(&key, &s.placed, secs) || !s.open);
                if opens {
                    self.dispatch(Action::OpenPackageEntry(key));
                    self.desk_mut().terrain_see_built();
                    self.terrain.builds += 1;
                }
                if std::mem::take(&mut self.dialogs.land) {
                    if let Some(id) = r.saves_to {
                        self.choose_edit_target(super::working_package::EditChoice::Existing(id));
                    }
                    if !self.loads.lands_new_map(&w.name) {
                        self.land_new_map(&w.name);
                    }
                }
                // The window's import: the level is lit flat until the GPU
                // bake lights it (docs/apps/studio/structure-import.md, "Lighting").
                if r.bake {
                    let line = self.bake_imported(&w).line(&w.name);
                    self.info(line);
                }
                self.new_map_written = Some(w);
                self.game_maps_stale = true;
            }
            Err(msg) => {
                self.dialogs.land = false;
                match &r.structures {
                    Some(s) if s.open => self.structures_failed(&r.title, msg.clone()),
                    _ => self.error(format!("{}: {msg}", r.title)),
                }
                self.new_map_error = Some(msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::string_drafts::DraftKey;

    /// The window reads the built map on a worker with the last level closed,
    /// and only an open level has a tool.
    #[test]
    fn a_new_map_has_its_first_tool_once_it_is_read() {
        let t = tempfile::tempdir().unwrap();
        let dir = content::store::maps_dir(t.path()).join("yard");
        let sources = dir.join("sources").join("yard");
        std::fs::create_dir_all(&sources).unwrap();
        let brushes = Template::named("courtyard").unwrap().structure.unwrap();
        std::fs::write(sources.join(starter_map::BLOCKOUT_FILE), brushes.to_yaml().unwrap()).unwrap();
        let map = scenario_edit::fixture::fixture();
        let manifest = format!(
            "[package]\nformat = 1\nname = \"Yard\"\ntool = \"studio\"\n\n[base]\nmap = \"yard\"\nderived = true\n\n[[patch]]\nfile = \"yard.map\"\nsha256 = \"{}\"\n",
            content_hash::Sha256::of(&map)
        );
        std::fs::write(dir.join("yard.map"), map).unwrap();
        std::fs::write(dir.join("manifest.toml"), manifest).unwrap();

        let mut app = App::new();
        app.set_data_root(t.path().to_owned());
        app.loads.background = true;
        app.dialogs.land = true;
        let (tx, rx) = mpsc::channel();
        app.new_map = Some(Running {
            title: "Yard".into(),
            saves_to: None,
            kind: Kind::Multiplayer,
            started: Instant::now(),
            bake: false,
            by: "owner".into(),
            anew: false,
            replaces: None,
            structures: None,
            said: None,
            rx,
        });
        let written = Written {
            name: "yard".into(),
            kind: Kind::Multiplayer,
            dir,
            map_id: String::new(),
            scenario: String::new(),
            replaced: None,
            before: None,
            timings: Vec::new(),
        };
        tx.send(Ok(written)).unwrap();
        app.poll_new_map();
        assert!(app.loads.busy() && !app.session.is_open(), "{:?}", app.status());
        assert!(!app.blockout.on);

        app.wait_loads();
        assert_eq!(app.opened_package(), Some("yard"), "{:?}", app.status());
        assert!(app.blockout.on);
        assert_eq!(app.plan.tool.kind, Some(plan_gen::Section::Regions));
        assert!(app.log().iter().any(|l| l.status.text().contains("draw its plan with the Plan tool")));
    }

    /// A build of the map `yard` that is done and asks to take the place of
    /// the one that is there, and what it was told.
    fn asking(app: &mut App) -> std::thread::JoinHandle<Result<(), String>> {
        let ((tx, rx), (ask, asks)) = (mpsc::channel(), mpsc::channel());
        app.new_map = Some(Running {
            title: "Yard".into(),
            saves_to: None,
            kind: Kind::Multiplayer,
            started: Instant::now(),
            bake: false,
            by: "owner".into(),
            anew: true,
            replaces: Some(("yard".into(), asks)),
            structures: None,
            said: None,
            rx,
        });
        std::thread::spawn(move || {
            let told = may_write(&ask);
            let _ = tx.send(Err(told.clone().err().unwrap_or_else(|| "written".into())));
            told
        })
    }

    #[test]
    fn a_build_asks_before_it_takes_the_place_of_a_map() {
        let t = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(t.path().to_owned());
        app.open_package_for_test("yard");
        app.set_loaded_map("yard");
        let build = asking(&mut app);
        app.wait_new_map();
        assert_eq!(build.join().unwrap(), Ok(()));
        assert_eq!(app.new_map_error(), Some("written"));

        // An edit made while it was built.
        let key = DraftKey { map: "yard".into(), language: "English".into(), id: "x".into(), package: String::new() };
        app.string_drafts.set(key, "words".into());
        let build = asking(&mut app);
        app.wait_new_map();
        assert!(build.join().unwrap().unwrap_err().starts_with("yard has unsaved edits"));
        assert!(app.new_map_error().unwrap().starts_with("yard has unsaved edits"));
        assert!(app.new_map_running().is_none());
    }
}

impl Running {
    pub(crate) fn progress(&self) -> Option<f32> { None }
    pub(crate) fn stop_action(&self) -> Option<fn(&mut App)> { None }
}

impl App {
    pub(crate) const TAG_FORM: bool = true;
    pub(crate) const REPLACE_LEVEL: bool = true;
    /// What becomes of the level that is replaced.
    pub(crate) const REPLACE_TIP: &str = "Keeps the old level aside. File > Bring back the replaced map swaps the two.";

    /// Why a new level from `template` cannot have its source's bases and
    /// weapons, if it cannot.
    pub(crate) fn bases_refusal(&mut self, template: &Template, kind: Kind) -> Option<String> {
        let level = self.name_of_map(template.common(kind).base);
        let pack = match self.structure_shelf() {
            Ok(pack) => pack,
            Err(why) => return Some(why),
        };
        let index = pack.as_deref().map(|p| &p.index);
        let why = starter_map::bring::off(template, kind, &level, index)?;
        if !starter_map::bring::lacks_pack(template, kind, index) {
            return Some(why);
        }
        // They may be on their way, a level at a time.
        self.ready_work.wants(ReadyKind::Structures);
        self.ready_work.structures_to_come().or(Some(why))
    }

    pub(crate) fn starter_picture(&self, base: &str) -> Option<std::sync::Arc<super::map_pack::Picture>> {
        self.halo2_card(base)?.picture.clone()
    }

    pub(crate) fn new_voices(&self) -> Vec<(String,String)> {
        self.voice_statuses().into_iter().map(|v| (v.id,v.name)).collect()
    }

    pub(crate) fn new_voice_edit(&mut self, voice:&str) {
        self.open_voice(voice);
    }

    pub(crate) fn new_shots(&mut self) {
        self.dispatch(Action::OpenCinematicDrafts { create:true });
    }

    pub(crate) fn new_tag_from_form(&mut self, form:NewMapForm) {
        self.dialogs.level_draft = Some(form);
        if let Some(tag) = self.dialogs.tag_draft.take() {
            self.edits.new_tag = Some(tag);
        } else {
            self.open_new_tag(super::assets::NewTagScope::Repository,self.new_tag_context());
        }
    }

    pub(crate) fn forget_new_drafts(&mut self) {
        self.dialogs.tag_draft = None;
        self.dialogs.level_draft = None;
    }
}
