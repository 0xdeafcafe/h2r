//! Mesh files in and out of a map's structure, as the window and the
//! `structure.*` methods run them (docs/apps/studio/structure-import.md): a
//! new map built over a mesh, a package's structure replaced, structures of
//! the player's pack stood in it, and a structure BSP written as a GLB. The
//! builds are `start_new_map_mesh`, `start_restructure` and
//! `start_place_structures` (app/new_map.rs); the caller waits for one
//! (`wait_new_map`, the API) or lets `poll_new_map` finish it (the window).
use std::fmt;
use std::path::{Path, PathBuf};

use content::disc_mark::Way;
use content_kit::stage::timing::{self, Timing};
use starter_map::placed::{Change, Pack, Placements};
use structure_import::Options;
use structure_import::level::ExportOptions;

use super::App;
use super::light_bake::{BakeAsk, Bsps, DEFAULT_TIER};
use super::problems::Problem;
use crate::api::checks::Severity;

/// The code of a Problems row an import leaves (`structure_problem_rows`).
pub const PROBLEM_CODE: &str = "structure.import";

/// Why a mesh import or export did not start or finish. The API maps each
/// to its error code; the window shows the text.
#[derive(Debug, Clone, PartialEq)]
pub enum StructureError {
    /// A parameter is wrong (`INVALID_PARAMS`).
    Invalid(String),
    /// The state of the editor or the package refuses it (`REFUSED`).
    Refused(String),
    /// No map is open (`NO_DOCUMENT`).
    NoDocument(String),
    /// The work failed (`FAILED`).
    Failed(String),
}

impl fmt::Display for StructureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Invalid(m) | Self::Refused(m) | Self::NoDocument(m) | Self::Failed(m)) = self;
        f.write_str(m)
    }
}

use StructureError::{Failed, Invalid, NoDocument, Refused};

pub(crate) fn mesh_template(name: &str) -> Result<starter_map::Template, StructureError> {
    starter_map::Template::named(name).map_err(|e| Invalid(format!("template: {e}")))
}

/// What a structure export wrote.
#[derive(Debug, Clone)]
pub struct ExportSummary {
    pub file: PathBuf,
    /// The structure's tag path.
    pub bsp: String,
    pub meshes: usize,
    /// The scene's triangles, drawn and collision together.
    pub triangles: usize,
    /// Triangles of the drawn geometry.
    pub drawn_triangles: usize,
    /// Triangles of the collision geometry.
    pub collision_triangles: usize,
    /// Portals the export carried.
    pub portals: usize,
    pub materials: usize,
    pub pictures: usize,
    pub bytes: usize,
    pub notes: Vec<String>,
    /// Wall time by stage: `read` (the map and its resources), `export`
    /// (the level as a scene), `write` (the GLB), then `total`.
    pub timings: Vec<Timing>,
}

/// What an import did about the level's lighting. The import lights the
/// level flat (`content_kit::stage::brushed::Lighting::Flat`); Studio's
/// GPU bake (`App::light_bake_start`) lights it after.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportBake {
    /// The bake's background job.
    Job(u64),
    /// Why no bake started; the import stands, lit flat.
    Skipped(String),
}

impl ImportBake {
    /// `{job}` or `{skipped}`, as `structure.import` answers it.
    pub fn json(&self) -> serde_json::Value {
        match self {
            ImportBake::Job(job) => serde_json::json!({"job": job}),
            ImportBake::Skipped(why) => serde_json::json!({"skipped": why}),
        }
    }

    /// The status line for the import of map `name`. A skip names the map
    /// that stays flat, and (when another map's bake holds the GPU) the
    /// map baking, as the reason does.
    pub fn line(&self, name: &str) -> String {
        match self {
            ImportBake::Job(job) => format!("baking the lighting of {name} on the GPU (job {job})"),
            ImportBake::Skipped(why) => format!("{name} is flat \u{b7} its lighting is not baked: {why}"),
        }
    }
}

/// The map a written package serves, as the bake names it: its manifest's
/// map, bare; the package's name when the manifest does not read.
fn written_map(w: &super::new_map::Written) -> String {
    std::fs::read_to_string(w.dir.join(content::manifest::MANIFEST_FILE))
        .ok()
        .and_then(|text| content::Manifest::from_toml(&text).ok())
        .map(|m| level_packs::lightmap_recipe::bare_map(&m.base.map))
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| w.name.clone())
}

/// The package's `report.json`, null when it has none.
pub fn read_report(dir: &Path) -> serde_json::Value {
    std::fs::read(dir.join("report.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// What a replace says before it runs: the structure and the level's edits
/// made in Studio are overwritten.
pub fn overwrite_warning(package: &str) -> String {
    format!(
        "Replacing the structure of {package} overwrites the level: every edit made to it in ick is lost."
    )
}

/// A mesh the window asks about before it runs: the file, and whether a new
/// map is a choice (a dropped mesh) or only Replace (File > Replace
/// structure from mesh).
#[derive(Debug, Clone, PartialEq)]
pub struct MeshAsk {
    pub file: PathBuf,
    pub new_map: bool,
}

impl App {
    /// The directory of package `name`; a name that is a path is refused.
    pub fn structure_package_dir(&self, name: &str) -> Result<PathBuf, StructureError> {
        if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
            return Err(Invalid(format!("map: {name:?} is not a package name")));
        }
        Ok(content::store::maps_dir(&self.data_root()).join(name))
    }

    /// The open package when New map made it (its directory has a
    /// `report.json`).
    pub fn structure_package(&self) -> Option<String> {
        let name = self.opened_package()?;
        let dir = self.structure_package_dir(name).ok()?;
        dir.join("report.json").is_file().then(|| name.to_owned())
    }

    /// The Problems rows of the open package's import: each line of its
    /// report's `imported.problems` (a material with no shader of its name
    /// and no picture, drawn with the dev ruler).
    pub fn structure_problem_rows(&self) -> Vec<Problem> {
        let Some(name) = self.structure_package() else {
            return Vec::new();
        };
        let Ok(dir) = self.structure_package_dir(&name) else {
            return Vec::new();
        };
        let report = read_report(&dir);
        let Some(lines) = report["imported"]["problems"].as_array() else {
            return Vec::new();
        };
        lines
            .iter()
            .filter_map(|l| l.as_str())
            .map(|line| Problem {
                source: "build",
                area: "structure".to_owned(),
                code: PROBLEM_CODE.to_owned(),
                severity: Severity::Warning,
                message: line.to_owned(),
                target: name.clone(),
                path: Some(dir.join("report.json").display().to_string()),
                asset: None,
                tool: None,
                field: None,
                at: None,
            })
            .collect()
    }

    /// Starts the GPU bake of the structure an import wrote: BSP 0 of the
    /// package's map at the Bake button's tier ([`DEFAULT_TIER`]), at the
    /// full share (not `background`). Skipped, with why, when the gate
    /// refuses the map, a bake is running, or the job's process does not
    /// start (no `h2` to run).
    pub fn bake_imported(&mut self, w: &super::new_map::Written) -> ImportBake {
        let ask = BakeAsk {
            map: written_map(w),
            bsps: Bsps::One(0),
            tier: DEFAULT_TIER.to_owned(),
            pages: Vec::new(),
            background: false,
            memory: None,
            resume: false,
        };
        let job = match self.light_bake_start(ask) {
            Ok(job) => job,
            Err(why) => return ImportBake::Skipped(why),
        };
        // A job whose process did not spawn has ended already.
        match self.light_bake_status(job) {
            Ok(s) if s.done && s.failed => {
                ImportBake::Skipped(s.error.unwrap_or_else(|| "the bake did not start".into()))
            }
            _ => ImportBake::Job(job),
        }
    }

    /// The window's import bakes when its build is done (`finish_new_map`).
    pub fn bake_when_built(&mut self) {
        if let Some(r) = self.new_map.as_mut() {
            r.bake = true;
        }
    }

    /// Why File > New map from mesh can't run, if it can't.
    pub fn import_mesh_off(&self) -> Option<&'static str> {
        if self.new_map_running().is_some() {
            return Some("A new map is building");
        }
        self.source().is_none().then_some("Open your Halo 2 disc first")
    }

    /// Why File > Replace structure from mesh can't run, if it can't.
    pub fn replace_structure_off(&self) -> Option<&'static str> {
        if self.new_map_running().is_some() {
            return Some("A new map is building");
        }
        if self.source().is_none() {
            return Some("Open your Halo 2 disc first");
        }
        if self.structure_package().is_none() {
            return Some("Open a map made by New map first");
        }
        self.session.is_dirty().then_some("Save the map first")
    }

    /// What dropping the mesh `file` on the window would do, or why it
    /// cannot: a new map, or, with a New map package open, a question
    /// ([`MeshAsk`]).
    pub fn mesh_drop_does(&self, file: &Path) -> Result<String, String> {
        if let Some(why) = self.import_mesh_off() {
            return Err(why.to_owned());
        }
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("the file");
        let Some(package) = self.structure_package() else {
            return Ok(format!("start a new map from {name}"));
        };
        Ok(match self.replace_structure_off() {
            None => format!(
                "ask: a new map from {name}, or replace the structure of {package}. {}",
                overwrite_warning(&package)
            ),
            Some(why) => format!(
                "ask: a new map from {name} (replacing the structure of {package} is off: {why})"
            ),
        })
    }

    /// Run a dropped mesh: a new map from it, or with a New map package
    /// open the question ([`MeshAsk`]).
    pub fn mesh_drop(&mut self, file: PathBuf) {
        if self.structure_package().is_some() {
            self.mesh_ask = Some(MeshAsk { file, new_map: true });
        } else {
            self.run_import_mesh(&file);
        }
    }

    /// Start a new map from the mesh `file`, titled from its stem, as File >
    /// New map from mesh does.
    pub fn run_import_mesh(&mut self, file: &Path) {
        let done = mesh_template("empty").and_then(|template| {
            self.import_mesh(file, None, starter_map::Kind::Multiplayer, template, Options::default(), false)
        });
        self.mesh_started(file, done);
    }

    /// Replace the structure of the open New map package with the mesh
    /// `file`, as File > Replace structure from mesh does.
    pub fn run_replace_structure(&mut self, file: &Path) {
        let Some(name) = self.structure_package() else {
            return;
        };
        let done = self.replace_structure(&name, file, Options::default());
        self.mesh_started(file, done);
    }

    fn mesh_started(&mut self, file: &Path, done: Result<(), StructureError>) {
        match done {
            Ok(()) => {
                self.bake_when_built();
                self.info(format!("building a map from {}", file.display()))
            }
            Err(why) => self.error(why.to_string()),
        }
    }

    /// Why File > Export structure as GLB can't run, if it can't.
    pub fn export_structure_off(&self) -> Option<&'static str> {
        self.session.source().is_none().then_some("Open a map first")
    }

    /// Start a new map called `title` (default the file's stem) of `kind`
    /// over `template`, whose structure is the mesh `file`
    /// (`structure.import {file}`). `replace` overwrites a package of that
    /// name. The build runs on its own thread.
    pub fn import_mesh(
        &mut self,
        file: &Path,
        title: Option<&str>,
        kind: starter_map::Kind,
        template: starter_map::Template,
        options: Options,
        replace: bool,
    ) -> Result<(), StructureError> {
        let title = match title {
            Some(t) => t.to_owned(),
            None => file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Invalid("title: give one, the file has no name to take it from".into()))?,
        };
        self.start_mesh_map(&title, kind, template, file, options, replace)
    }

    /// Replace the structure of package `name` with the mesh `file`, its
    /// scenario kept as saved (`structure.import {file, map}`). The package
    /// must be a map made by New map and, when open, have no unsaved edits.
    pub fn replace_structure(
        &mut self,
        name: &str,
        file: &Path,
        options: Options,
    ) -> Result<(), StructureError> {
        self.rebuild_structure(name, file, options, true, None)
    }

    /// [`Self::replace_structure`] when `keep`; otherwise the package is
    /// built again from its template (`template` or the one it was made
    /// from) over the mesh, as a new map.
    pub fn rebuild_structure(
        &mut self,
        name: &str,
        file: &Path,
        options: Options,
        keep: bool,
        template: Option<&str>,
    ) -> Result<(), StructureError> {
        let (report, kind) = self.made_by_new_map(name, "structure.import rebuilds")?;
        if keep {
            self.saved_before(name, "the structure is replaced")?;
            let mesh = self.read_mesh(file, options)?;
            return self.start_restructure(name, kind, mesh).map_err(Refused);
        }
        let title = report["title"].as_str().unwrap_or(name).to_owned();
        let template = template
            .or(report["template"].as_str())
            .unwrap_or("empty")
            .to_owned();
        self.start_mesh_map(&title, kind, mesh_template(&template)?, file, options, true)
    }

    /// Build the open map again with its ground as it is now, and its scenario
    /// as saved (`terrain.build`). The map must be one New map made, with no
    /// unsaved edits.
    pub fn terrain_build(&mut self) -> Result<(), StructureError> {
        let name = self.opened_package().map(str::to_owned);
        let name = name.ok_or_else(|| NoDocument("no map made by map.new is open: only such a map can have its ground built in".into()))?;
        let (_, kind) = self.made_by_new_map(&name, "terrain.build rebuilds")?;
        self.desk_mut().terrain_ready().map_err(Refused)?;
        self.saved_before(&name, "the ground is built")?;
        self.start_build_again(&name, kind).map_err(Refused)
    }

    /// The report and the kind of package `name`, which New map made.
    /// `does` is what can only be done to such a map.
    pub(super) fn made_by_new_map(
        &self,
        name: &str,
        does: &str,
    ) -> Result<(serde_json::Value, starter_map::Kind), StructureError> {
        let dir = self.structure_package_dir(name)?;
        let report = read_report(&dir);
        if report.is_null() {
            return Err(Refused(format!(
                "{}: no report.json; {does} a map made by map.new",
                dir.display()
            )));
        }
        let kind = starter_map::Kind::parse(report["kind"].as_str().unwrap_or("multiplayer"))
            .map_err(|e| Refused(e.to_string()))?;
        Ok((report, kind))
    }

    /// Refuses while package `name` is open with edits that are not saved:
    /// `what` happens to the saved one.
    pub(super) fn saved_before(&self, name: &str, what: &str) -> Result<(), StructureError> {
        if self.opened_package() == Some(name) && self.structures_unsaved() {
            return Err(Refused(format!(
                "{name} has unsaved edits; save it first: {what} in the saved package"
            )));
        }
        Ok(())
    }

    /// The player's pack of structures (docs/apps/studio/structure-pack.md).
    pub fn structures_pack(&self) -> Result<Pack, StructureError> {
        let data = self.data_root();
        let there = Pack::is_there(&data);
        Pack::open(&data).map_err(|e| match there {
            true => Failed(e.to_string()),
            false => NoDocument(e.to_string()),
        })
    }

    /// The structures of the pack that stand in package `name`.
    pub fn structures_placed(&self, name: &str) -> Result<Placements, StructureError> {
        let dir = self.structure_package_dir(name)?;
        starter_map::load_placed(&dir, name).map_err(|e| Failed(e.to_string()))
    }

    /// Start building package `name` with `change` made to the structures
    /// that stand in it (`structure.place`), and give the number of each one
    /// added. A structure is in a map only once this has built and saved it,
    /// marked as built from the player's disc: there is no moment when it
    /// stands in an unsaved, unmarked one.
    pub fn place_structures(
        &mut self,
        name: &str,
        change: &Change,
    ) -> Result<Vec<u32>, StructureError> {
        let (_, kind) = self.made_by_new_map(name, "structure.place builds")?;
        self.saved_before(name, "structures are placed")?;
        let open = self.open_structures(name);
        let shown = open.is_some();
        let mut placed = match open {
            Some(placed) => placed,
            None => self.structures_placed(name)?,
        };
        // The last one can be taken away with no pack there.
        let index = match self.structures_pack() {
            Ok(pack) => pack.index,
            Err(NoDocument(_)) if change.add.is_empty() && !change.renew => Default::default(),
            Err(why) => return Err(why),
        };
        let ids = placed.change(&index, change).map_err(Invalid)?;
        starter_map::placed::in_the_pack(&self.data_root(), &placed)
            .map_err(|e| Refused(e.to_string()))?;
        if shown {
            self.open_ground_for(&placed);
            self.build_standing(name, kind, placed.clone()).map_err(Refused)?;
            self.set_structures(placed).map_err(Failed)?;
        } else {
            self.start_place_structures(name, kind, placed).map_err(Refused)?;
        }
        Ok(ids)
    }

    fn start_mesh_map(
        &mut self,
        title: &str,
        kind: starter_map::Kind,
        template: starter_map::Template,
        file: &Path,
        options: Options,
        replace: bool,
    ) -> Result<(), StructureError> {
        let mesh = self.read_mesh(file, options)?;
        self.start_new_map_mesh(title, kind, replace, template, Some(mesh), false)
            .map_err(Refused)
    }

    /// Reads the mesh `file`, timing it as the import's `read`
    /// ([`Self::structure_read_seconds`]).
    fn read_mesh(&mut self, file: &Path, options: Options) -> Result<starter_map::Mesh, StructureError> {
        let started = std::time::Instant::now();
        let mesh = starter_map::Mesh::read(file, options).map_err(|e| Invalid(format!("file: {e}")))?;
        self.structure_read = started.elapsed().as_secs_f32();
        Ok(mesh)
    }

    /// Seconds the last import took to read its file.
    pub fn structure_read_seconds(&self) -> f32 {
        self.structure_read
    }

    /// Write structure BSP `bsp` of the open map to `file` as a GLB. The
    /// map is read from its file on disk, so unsaved edits are not in it.
    /// `opts` picks the collision geometry and the portals. The file of a
    /// structure that is the disc's has the mark ([`super::disc_mark`]).
    pub fn export_structure(
        &mut self,
        file: &Path,
        bsp: usize,
        opts: &ExportOptions,
    ) -> Result<ExportSummary, StructureError> {
        if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb")) {
            return Err(Invalid(format!("file: must end in .glb, not {}", file.display())));
        }
        match file.parent() {
            Some(dir) if !dir.as_os_str().is_empty() && !dir.is_dir() => {
                return Err(Invalid(format!("file: the folder {} does not exist", dir.display())));
            }
            _ => {}
        }
        let started = std::time::Instant::now();
        let mut rows: Vec<Timing> = Vec::new();
        let source = self.session.source().cloned().ok_or_else(|| {
            NoDocument("no map is open: source.open a map, or doc.open {\"map\": ...}".into())
        })?;
        if let Some(why) = self.open_map_stays(Way::Export) {
            return Err(Refused(why));
        }
        let of_the_disc = !self.structure_is_the_makers();
        let (mut map, mut raw, mut files) = timing::timed(&mut rows, "read", || {
            let map = source.open().map_err(|e| Failed(format!("reading the map: {e}")))?;
            let raw = scenario_edit::geometry::RawFiles::open(&source)
                .map_err(|e| Failed(format!("reading the map's resources: {e}")))?;
            Ok::<_, StructureError>((map, raw, scenario_edit::scene::resource_files(&source)))
        })?;
        let exported = timing::timed(&mut rows, "export", || {
            structure_import::level::export(&mut map, &mut raw, &mut files, bsp, opts)
        });
        let out = exported.map_err(|e| {
            let msg = e.to_string();
            if msg.contains("structure") && msg.contains(" of the scenario's ") {
                Invalid(format!("bsp: {msg}"))
            } else {
                Failed(msg)
            }
        })?;
        let bytes = timing::timed(&mut rows, "write", || {
            let mut bytes = structure_import::glb::write(&out.scene).map_err(|e| Failed(e.to_string()))?;
            if of_the_disc {
                bytes = super::disc_mark::marked_glb(&bytes).map_err(Failed)?;
            }
            std::fs::write(file, &bytes).map_err(|e| Failed(format!("{}: {e}", file.display())))?;
            Ok::<_, StructureError>(bytes)
        })?;
        timing::add(&mut rows, "total", started.elapsed().as_secs_f32(), 1);
        Ok(ExportSummary {
            file: file.to_path_buf(),
            bsp: out.bsp,
            meshes: out.scene.meshes.len(),
            triangles: out.scene.triangles(),
            drawn_triangles: out.drawn_triangles,
            collision_triangles: out.collision_triangles,
            portals: out.portals,
            materials: out.scene.materials.len(),
            pictures: out.scene.materials.iter().filter(|m| m.picture.is_some()).count(),
            bytes: bytes.len(),
            notes: out.notes,
            timings: rows,
        })
    }
}

#[cfg(test)]
impl App {
    /// Show `name` as the open package, as opening it does.
    pub(crate) fn open_package_for_test(&mut self, name: &str) {
        self.opened_package = Some(name.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_open_gives_each_item_its_reason() {
        let app = App::new();
        assert_eq!(app.import_mesh_off(), Some("Open your Halo 2 disc first"));
        assert_eq!(app.replace_structure_off(), Some("Open your Halo 2 disc first"));
        assert_eq!(app.export_structure_off(), Some("Open a map first"));
        assert!(app.structure_package().is_none());
    }

    #[test]
    fn no_open_package_has_no_import_problems() {
        assert!(App::new().structure_problem_rows().is_empty());
    }

    /// An import of a map the gate takes starts the Bake button's bake of
    /// BSP 0; a second while it runs is skipped with why.
    #[cfg(unix)]
    #[test]
    fn an_imported_map_starts_the_gpu_bake_of_bsp_0() {
        use std::os::unix::fs::PermissionsExt;
        use super::super::light_bake::gate;
        let t = tempfile::tempdir().unwrap();
        let script = t.path().join("h2");
        std::fs::write(&script, "#!/bin/sh\nsleep 2\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data = t.path().join("data");
        let mut app = App::new();
        app.set_data_root(data.clone());
        app.jobs.set_program(script);
        let dir = gate::studio_map(&data, "yard");
        let w = super::super::new_map::Written {
            name: "yard".into(),
            kind: starter_map::Kind::Multiplayer,
            dir,
            map_id: "yard".into(),
            scenario: r"levels\yard\yard".into(),
            timings: Vec::new(),
        };
        let ImportBake::Job(job) = app.bake_imported(&w) else { panic!("no bake started") };
        let run = app.light_bake.run(job).unwrap();
        assert_eq!(
            run.ask,
            BakeAsk {
                map: "yard".into(),
                bsps: Bsps::One(0),
                tier: DEFAULT_TIER.into(),
                pages: Vec::new(),
                background: false,
                memory: None,
                resume: false,
            }
        );
        let ImportBake::Skipped(why) = app.bake_imported(&w) else { panic!("a second bake started") };
        assert!(why.contains("is running"), "{why}");
        app.light_bake_stop(job).unwrap();
    }

    #[test]
    fn a_skipped_bake_names_the_map_left_flat_and_the_map_baking() {
        let why = "bake 3 of ascension is running: cancel it or wait for it";
        let line = ImportBake::Skipped(why.into()).line("yard");
        assert!(line.starts_with("yard is flat"), "{line}");
        assert!(line.contains("ascension"), "{line}");
        assert_eq!(ImportBake::Job(7).line("yard"), "baking the lighting of yard on the GPU (job 7)");
    }

    #[test]
    fn a_package_name_is_not_a_path() {
        let app = App::new();
        for name in ["", "../x", "a/b", "a\\b"] {
            assert!(matches!(app.structure_package_dir(name), Err(Invalid(_))), "{name:?}");
        }
        assert!(app.structure_package_dir("yard").is_ok());
    }

    #[test]
    fn an_export_checks_its_file_before_the_map() {
        let mut app = App::new();
        assert!(matches!(app.export_structure(Path::new("level.obj"), 0, &ExportOptions::default()), Err(Invalid(_))));
        assert!(matches!(
            app.export_structure(Path::new("/no/such/folder/level.glb"), 0, &ExportOptions::default()),
            Err(Invalid(_))
        ));
        assert!(matches!(app.export_structure(Path::new("level.glb"), 0, &ExportOptions::default()), Err(NoDocument(_))));
    }
}
