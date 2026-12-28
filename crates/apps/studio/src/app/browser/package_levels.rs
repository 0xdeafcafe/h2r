//! A package built on the levels of the open disc, in the browser
//! (docs/apps/studio-web/web-editor.md, "A package built"): the native
//! `package.build`, which the page runs a level at a time in a worker of its
//! own (`h2_web::package_build`). The levels stay with the page, which gives
//! the visitor each as a download.

use content::package::Maps;
use serde_json::{Value, json};
use timeline::host_clock::Instant;
use ::workspace::changes_map;
use ::workspace::one_level::LevelRow;

use super::App;
use super::environment::level_docs;
use super::package_doc::{self, Refusal};
use crate::web::kept;
use crate::web::start::Ask;

/// Why nothing is built with no disc open.
pub(crate) const NO_DISC: &str = "Open your Halo 2 disc first: a package is built on its levels";

/// Why a level is not built with its sky.
pub(crate) const NO_SKY: &str = "The level has no sky or clouds of its own to put in it";

/// A package that is being built.
pub(crate) struct Running {
    pub id: String,
    /// The one level it is built on, else every one it changes.
    pub map: Option<String>,
    /// What the package is as the build has it ([`App::package_state`]).
    state: String,
    /// What the packages were then (`package_set::Cache::rev`).
    rev: u64,
    doing: String,
    at: (usize, usize),
    started: Instant,
    /// The disc it is built on (`Start::discs`).
    disc: u32,
}

impl Running {
    /// The level it is at, in words.
    pub fn step(&self) -> String {
        match self.at {
            (_, 0) => self.doing.clone(),
            (done, of) => format!("{}, {} of {of}", self.doing, done + 1),
        }
    }

    /// How much of it is done.
    pub fn part(&self) -> Option<f32> {
        (self.at.1 > 0).then(|| self.at.0 as f32 / self.at.1 as f32)
    }
}

/// A level of the last build.
#[derive(Clone, Debug)]
pub(crate) struct Level {
    pub row: LevelRow,
    /// The kinds of the package's items for this level that the game reads
    /// out of the package, so that the level's file lacks them.
    pub beside: Vec<String>,
}

impl Level {
    /// Whether the page has it to give out.
    pub fn is_built(&self) -> bool {
        self.row.problems.is_empty()
    }
}

/// What the last build made.
pub(crate) struct Built {
    pub id: String,
    /// What the package was then.
    pub state: String,
    /// What the packages were then (`package_set::Cache::rev`).
    rev: u64,
    pub levels: Vec<Level>,
}

impl Built {
    /// The level `map`, if it is built.
    pub fn level(&self, map: &str) -> Option<&Level> {
        self.levels.iter().find(|l| l.is_built() && l.row.map.eq_ignore_ascii_case(map))
    }

    /// What there is to say of it, `name` being the package's.
    fn said(&self, name: &str) -> String {
        let bad: Vec<&Level> = self.levels.iter().filter(|l| !l.is_built()).collect();
        let levels = |n: usize| if n == 1 { "1 level".to_owned() } else { format!("{n} levels") };
        match (self.levels.len(), bad.as_slice()) {
            (0, _) => format!("{name} changes no level of this disc."),
            (n, []) => format!("Built {name} on {}. Sharing has each to download.", levels(n)),
            (n, [one, ..]) => {
                let why = one.row.problems.first().map_or("", String::as_str);
                format!("{} of {} did not build. {}: {why}", bad.len(), levels(n), one.row.map)
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct PackageLevels {
    pub running: Option<Running>,
    pub built: Option<Built>,
    /// How the last build ended, unless it was stopped.
    pub went: Option<bool>,
    /// What the open package is now ([`App::package_state`]), by its id and its
    /// revision: every file of it is read to know.
    now: Option<(String, u64, Option<String>)>,
    /// The disc they are of (`Start::discs`).
    disc: u32,
}

impl App {
    /// Why no package is built now, if none is.
    pub(crate) fn package_build_off(&self) -> Option<&'static str> {
        if self.package_levels.running.is_some() {
            return Some("A package is being built");
        }
        self.start.disc.is_none().then_some(NO_DISC)
    }

    /// What package `id` is now, down to each of its files.
    pub(crate) fn package_state(&self, id: &str) -> Option<String> {
        package_doc::loaded_local(&self.data_root(), id).ok().map(|(loaded, _)| loaded.package.id.to_string())
    }

    /// [`Self::package_state`] of the open package, read again when it changed.
    pub(crate) fn package_state_now(&mut self, id: &str) -> Option<String> {
        let revision = self.package_document.revision;
        if let Some((of, at, now)) = &self.package_levels.now && of == id && *at == revision {
            return now.clone();
        }
        let now = self.package_state(id);
        self.package_levels.now = Some((id.to_owned(), revision, now.clone()));
        now
    }

    /// Has the page build package `id` as it is saved: on `map`, a level of
    /// the disc, or on every one it changes.
    pub(crate) fn build_package(&mut self, id: &str, map: Option<&str>) -> Result<Value, Refusal> {
        if let Some(why) = self.package_build_off() {
            return Err(Refusal::Refused(why.to_owned()));
        }
        level_docs::flush(self);
        if map.is_none() {
            let name = self.package_name(id);
            self.past_before(&format!("{name} as it was built"));
        }
        let data = self.data_root();
        let folders = package_doc::build_folders(&data, id)?;
        let mut files = Vec::new();
        for folder in &folders {
            kept::walk(folder, &mut files).map_err(|e| Refusal::Failed(format!("{}: {e}", folder.display())))?;
        }
        let maps: Vec<String> = map.map(|m| format!("{}.map", m.to_lowercase())).into_iter().collect();
        let bumps = self.bump_table().map_or_else(Vec::new, |t| t.to_vec());
        let ask = json!({ "id": id, "packages": folders, "maps": maps, "bumps": bumps });
        self.start.ask(Ask::Pack { ask: ask.to_string(), files });
        (self.package_levels.built, self.package_levels.went) = (None, None);
        self.package_levels.running = Some(Running {
            id: id.to_owned(),
            map: map.map(str::to_owned),
            state: self.package_state(id).unwrap_or_default(),
            rev: self.package_sets.rev(),
            doing: "Opening the disc".into(),
            at: (0, 0),
            started: Instant::now(),
            disc: self.start.discs,
        });
        Ok(json!({ "id": id, "building": true }))
    }

    /// Ends the build that runs. The levels before it are gone too.
    pub(crate) fn stop_package_build(&mut self) {
        if let Some(r) = self.package_levels.running.take() {
            self.start.ask(Ask::StopPack);
            self.package_said(&r.id, format!("Stopped building {}.", self.package_name(&r.id)));
        }
    }

    /// The level the build is at.
    pub(crate) fn package_building(&mut self, doing: String, done: usize, of: usize) {
        if let Some(r) = &mut self.package_levels.running {
            (r.doing, r.at) = (doing, (done, of));
        }
    }

    /// The levels that were built, or why there are none.
    pub(crate) fn package_built(&mut self, got: Result<Vec<LevelRow>, String>) {
        let Some(r) = self.package_levels.running.take() else { return };
        let name = self.package_name(&r.id);
        let rows = match got {
            Ok(rows) => rows,
            Err(why) => {
                self.package_levels.went = Some(false);
                return self.error(format!("{name} was not built: {why}"));
            }
        };
        for row in &rows {
            self.log_only(format!("{} {}", package_doc::method::PACKAGE_BUILD, json!(row)));
        }
        let built = Built { levels: rows.into_iter().map(|row| self.level_of(&r.id, row)).collect(), id: r.id, state: r.state, rev: r.rev };
        let mut said = built.said(&name);
        if built.levels.iter().any(Level::is_built) {
            said += &format!(" It took {:.0} s.", r.started.elapsed().as_secs_f32());
        }
        self.package_said(&built.id, said);
        self.package_levels.went = Some(built.levels.iter().all(Level::is_built));
        self.package_levels.built = Some(built);
    }

    /// `row` with what the game reads beside the level.
    fn level_of(&self, id: &str, row: LevelRow) -> Level {
        let mut beside = Vec::new();
        if let Ok((loaded, _)) = package_doc::loaded_local(&self.data_root(), id) {
            for item in loaded.package.manifest.items.iter().filter(|i| !changes_map(i)) {
                let here = matches!(&item.maps, Maps::Names(names) if names.iter().any(|n| n.eq_ignore_ascii_case(&row.map)));
                if let Some(kind) = json!(item.kind).as_str().filter(|_| here).map(str::to_owned)
                    && !beside.contains(&kind)
                {
                    beside.push(kind);
                }
            }
        }
        Level { row, beside }
    }

    /// Says what was done to package `id`, on its page too.
    fn package_said(&mut self, id: &str, words: String) {
        if self.package_document.id() == Some(id) {
            self.package_document.receipt = Some(words.clone());
        }
        self.info(words);
    }

    /// Gives the visitor the level `map` of the last build.
    pub(crate) fn download_level(&mut self, map: &str) {
        if let Some(why) = self.package_levels.built.as_ref()
            .and_then(|built| built.levels.iter().find(|level| level.row.map.eq_ignore_ascii_case(map)))
            .and_then(|level| level.row.problems.first())
        {
            self.error(why.clone());
            return;
        }
        self.start.ask(Ask::PackedLevel(map.to_owned()));
    }

    /// Builds the open level of the disc with the sky and the clouds it has of
    /// its own, by the package they are in.
    pub(crate) fn build_level_sky(&mut self) -> Result<(), Refusal> {
        let home = level_docs::sky_home(self).map(|(package, map)| (package.to_owned(), map.to_owned()));
        let (package, map) = home.ok_or_else(|| Refusal::Refused(NO_SKY.to_owned()))?;
        self.build_package(&package, Some(&map)).map(drop)
    }

    /// Whether the open level has a sky or clouds of its own that a build of a
    /// package puts in it.
    pub(crate) fn level_sky_builds(&self) -> bool {
        level_docs::sky_home(self).is_some()
    }

    /// The open level as it is built with the sky and the clouds it has now.
    pub(crate) fn level_with_sky(&self) -> Option<&str> {
        let (package, map) = level_docs::sky_home(self)?;
        let built = self.package_levels.built.as_ref()?;
        let now = built.id == package && built.rev == self.package_sets.rev() && !level_docs::waits(self);
        built.level(map).filter(|_| now).map(|l| l.row.map.as_str())
    }

    /// Once a frame: the levels of a disc that was closed are gone with it.
    pub(crate) fn poll_package_build(&mut self) {
        if self.package_levels.disc != self.start.discs {
            self.package_levels.disc = self.start.discs;
            self.package_levels.built = None;
        }
        if let Some(r) = self.package_levels.running.take_if(|r| r.disc != self.start.discs) {
            self.package_levels.went = Some(false);
            self.error(format!("{} was not built: another disc was opened", self.package_name(&r.id)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(map: &str, problems: &[&str]) -> Level {
        let row = LevelRow { map: map.into(), touched: true, problems: problems.iter().map(|p| (*p).to_owned()).collect(), ..LevelRow::default() };
        Level { row, beside: Vec::new() }
    }

    #[test]
    fn a_build_says_how_many_levels_it_made_and_what_did_not_build() {
        let said = |levels| Built { id: "mine".into(), state: String::new(), rev: 0, levels }.said("Mine");
        assert_eq!(said(vec![]), "Mine changes no level of this disc.");
        assert_eq!(said(vec![level("lockout", &[])]), "Built Mine on 1 level. Sharing has each to download.");
        assert_eq!(said(vec![level("lockout", &[]), level("warlock", &["no"])]), "1 of 2 levels did not build. warlock: no");
    }
}
