//! File > New scenario (docs/apps/studio/editor.md, "New maps"): a starter map built
//! by `starter_map` from its template over the open Halo 2 source's tags,
//! off the UI thread, and written as a derived package in the data
//! directory. The window's dialog and `map.new` start the same build;
//! when it is done the Maps list refreshes and the new map opens.
use std::path::Path;
use std::sync::mpsc;
use std::time::Instant;

use starter_map::build::SHARED;
use starter_map::placed::Placements;
use starter_map::{Kind, Request, Template};

use super::{Action, App};

/// What a finished build wrote: `starter_map::write`'s answer.
pub type Written = starter_map::Written;

/// Reads a map of the open source by its file stem.
type Disc = dyn Fn(&str) -> Result<Vec<u8>, String>;

/// A new map building on its own thread.
pub struct Running {
    pub title: String,
    pub kind: Kind,
    pub started: Instant,
    /// Start the GPU bake of the structure when the build is done (the
    /// window's import, `App::bake_when_built`).
    pub bake: bool,
    /// It builds these structures into the map.
    pub(super) structures: Option<Stands>,
    rx: mpsc::Receiver<Result<Written, String>>,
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
        match Template::builtin() {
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

    /// Start building a new map called `title`. `replace` overwrites a
    /// package of the same name; without it one is refused.
    pub fn start_new_map(&mut self, title: &str, kind: Kind, replace: bool) -> Result<(), String> {
        let template = Template::builtin().map_err(|e| e.to_string())?;
        self.start_new_map_with(title, kind, replace, template)
    }

    /// [`Self::start_new_map`] from `template`: `map.new {template}`, and
    /// `blockout.build`, which builds a package's own `blockout.yaml`.
    pub fn start_new_map_with(
        &mut self,
        title: &str,
        kind: Kind,
        replace: bool,
        template: Template,
    ) -> Result<(), String> {
        self.start_new_map_mesh(title, kind, replace, template, None, false)
    }

    /// [`Self::start_new_map_with`] over an imported mesh as the level's
    /// structure (`structure.import`), or none. `again` builds a package's own
    /// map again, with the structures of the pack that stand in it.
    pub fn start_new_map_mesh(
        &mut self,
        title: &str,
        kind: Kind,
        replace: bool,
        template: Template,
        mesh: Option<starter_map::Mesh>,
        again: bool,
    ) -> Result<(), String> {
        if self.new_map.is_some() {
            return Err("a new map is already building".into());
        }
        let mut req = Request::new(title, kind).map_err(|e| e.to_string())?;
        if let Some(why) = self.new_map_refusal_for(&template, kind) {
            self.new_map_error = Some(why.clone());
            return Err(why);
        }
        let source = self.source.as_ref().expect("new_map_refusal checks the source");
        req.shared = Some(source.path().to_path_buf());
        // Where each map the build may read is: the base, and the shared
        // caches the source has (a base that leans on a missing one stops
        // the build naming it).
        let names = source.map_names();
        let base = template.common(kind).base;
        let mut locations = Vec::new();
        for stem in std::iter::once(base).chain(SHARED.iter().map(|(s, _)| *s)) {
            if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(stem)) {
                let at = source.location(n).map_err(|e| format!("{n}: {e:#}"))?;
                locations.push((stem.to_owned(), at));
            }
        }
        let data = self.data_root();
        // A map that is built again is built under the sky its package has,
        // as it is now.
        super::environment::level_docs::flush(self);
        let sources = content::store::maps_dir(&data).join(&req.name).join("sources").join(&req.name);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let disc = |stem: &str| -> Result<Vec<u8>, String> {
                let (_, (path, region)) = locations
                    .iter()
                    .find(|(s, _)| s == stem)
                    .ok_or_else(|| format!("the open source has no {stem}"))?;
                scenario_edit::MapSource::region(path.clone(), *region)
                    .read_base()
                    .map_err(|e| format!("reading {stem}: {e}"))
            };
            let r = starter_map::sky::from_package(&sources, template.eye(kind))
                .and_then(|worn| starter_map::build_with(&template.with_sky(worn), &req, &disc, mesh.as_ref()))
                .and_then(|built| {
                    if again {
                        starter_map::write_again(&built, &data, &disc)
                    } else {
                        starter_map::write(&built, &data, replace)
                    }
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(r);
        });
        self.new_map_error = None;
        self.info(format!("building the new {} map {title}...", kind.name()));
        self.new_map = Some(Running {
            title: title.trim().to_owned(),
            kind,
            started: Instant::now(),
            bake: false,
            structures: None,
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
        self.start_map_work(name, kind, format!("standing structures in {name}..."), move |data, name, disc| {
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

    /// Start `work` on package `name` on its own thread, saying `doing`. It
    /// is given the data directory, the name and a reader of the open
    /// source's shared caches.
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
        let source = self.source.as_ref().ok_or_else(|| {
            "Open your Halo 2 disc first: a rebuilt map reads the shared caches from it.".to_owned()
        })?;
        let names = source.map_names();
        let mut locations = Vec::new();
        for stem in SHARED.iter().map(|(s, _)| *s) {
            if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(stem)) {
                let at = source.location(n).map_err(|e| format!("{n}: {e:#}"))?;
                locations.push((stem.to_owned(), at));
            }
        }
        let data = self.data_root();
        super::environment::level_docs::flush(self);
        let package = name.to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let disc = move |stem: &str| -> Result<Vec<u8>, String> {
                let (_, (path, region)) = locations
                    .iter()
                    .find(|(s, _)| s == stem)
                    .ok_or_else(|| format!("the open source has no {stem}"))?;
                scenario_edit::MapSource::region(path.clone(), *region)
                    .read_base()
                    .map_err(|e| format!("reading {stem}: {e}"))
            };
            let r = work(&data, &package, &disc).map_err(|e| e.to_string());
            let _ = tx.send(r);
            wake();
        });
        self.new_map_error = None;
        self.info(doing);
        self.new_map = Some(Running {
            title: name.to_owned(),
            kind,
            started: Instant::now(),
            bake: false,
            structures: None,
            rx,
        });
        Ok(())
    }

    /// A reader of the maps of the open source, by file stem: `base` and the
    /// shared caches it leans on (what [`starter_map::open`] takes). Err
    /// when no source is open or it lacks `base`.
    pub fn base_disc(
        &self,
        base: &str,
    ) -> Result<Box<dyn Fn(&str) -> Result<Vec<u8>, String> + Send>, String> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| format!("Open your Halo 2 disc first: the gauges are read from {base}."))?;
        let names = source.map_names();
        let mut locations = Vec::new();
        for stem in std::iter::once(base).chain(SHARED.iter().map(|(s, _)| *s)) {
            if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(stem)) {
                let at = source.location(n).map_err(|e| format!("{n}: {e:#}"))?;
                locations.push((stem.to_owned(), at));
            }
        }
        if !locations.iter().any(|(s, _)| s == base) {
            return Err(format!("The open source has no {base}."));
        }
        Ok(Box::new(move |stem: &str| {
            let (_, (path, region)) = locations
                .iter()
                .find(|(s, _)| s == stem)
                .ok_or_else(|| format!("the open source has no {stem}"))?;
            scenario_edit::MapSource::region(path.clone(), *region)
                .read_base()
                .map_err(|e| format!("reading {stem}: {e}"))
        }))
    }

    /// Pick up a finished new map (each frame).
    pub fn poll_new_map(&mut self) {
        if let Err(why) = self.poll_rocks() {
            self.error(why);
        }
        let mut writes = false;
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
        if let Some(r) = self.new_map.as_ref() {
            let result = r
                .rx
                .recv()
                .unwrap_or_else(|_| Err("the new map's build stopped".into()));
            self.finish_new_map(result);
        }
    }

    /// A map built from the New map dialog opens in block-out with the Plan
    /// tool on, so the sketch tools are in front, and the status line gives
    /// the next step. A map with no block-out sketch opens as built.
    pub(crate) fn land_new_map(&mut self, name: &str) {
        if self.blockout_set_mode(true, None).is_ok() {
            self.plan_tool(Some(plan_gen::Section::Regions));
            self.info(format!("{name} is built: draw its plan with the Plan tool, then build the block-out"));
        } else {
            self.info(format!("{name} is built: press Play (F5) to try it"));
        }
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
                let key = w
                    .dir
                    .file_name()
                    .map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or_else(|| w.name.clone());
                // One that was left since stays closed.
                let opens = r.structures.as_ref().is_none_or(|s| self.structures_built(&key, &s.placed, secs) || !s.open);
                if opens {
                    self.dispatch(Action::OpenPackageEntry(key));
                }
                if std::mem::take(&mut self.dialogs.land) {
                    self.land_new_map(&w.name);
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
