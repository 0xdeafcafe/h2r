//! Mesh files in and out of a map's structure, as the window and the
//! `structure.*` methods run them (docs/apps/studio/structure-import.md): a
//! new map built over a mesh, a package's structure replaced, and a
//! structure BSP written as a GLB. The builds are `start_new_map_mesh` and
//! `start_restructure` (app/new_map.rs); the caller waits for one
//! (`wait_new_map`, the API) or lets `poll_new_map` finish it (the window).
use std::fmt;
use std::path::{Path, PathBuf};

use content_kit::stage::timing::{self, Timing};
use structure_import::Options;
use structure_import::level::ExportOptions;

use super::App;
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

/// The package's `report.json`, null when it has none.
pub fn read_report(dir: &Path) -> serde_json::Value {
    std::fs::read(dir.join("report.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(serde_json::Value::Null)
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
        template: &str,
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
        let dir = self.structure_package_dir(name)?;
        let report = read_report(&dir);
        if report.is_null() {
            return Err(Refused(format!(
                "{}: no report.json; structure.import rebuilds a map made by map.new",
                dir.display()
            )));
        }
        let kind = starter_map::Kind::parse(report["kind"].as_str().unwrap_or("multiplayer"))
            .map_err(|e| Refused(e.to_string()))?;
        if keep {
            if self.opened_package() == Some(name) && self.session.is_dirty() {
                return Err(Refused(format!(
                    "{name} has unsaved edits; save it first: the structure is replaced in the saved package"
                )));
            }
            let mesh = self.read_mesh(file, options)?;
            return self.start_restructure(name, kind, mesh).map_err(Refused);
        }
        let title = report["title"].as_str().unwrap_or(name).to_owned();
        let template = template
            .or(report["template"].as_str())
            .unwrap_or("empty")
            .to_owned();
        self.start_mesh_map(&title, kind, &template, file, options, true)
    }

    fn start_mesh_map(
        &mut self,
        title: &str,
        kind: starter_map::Kind,
        template: &str,
        file: &Path,
        options: Options,
        replace: bool,
    ) -> Result<(), StructureError> {
        let template = starter_map::Template::named(template)
            .map_err(|e| Invalid(format!("template: {e}")))?;
        let mesh = self.read_mesh(file, options)?;
        self.start_new_map_mesh(title, kind, replace, template, Some(mesh))
            .map_err(Refused)
    }

    /// Reads the mesh `file`, timing it as the import's `read`
    /// ([`Self::structure_read_seconds`]).
    fn read_mesh(&mut self, file: &Path, options: Options) -> Result<starter_map::Mesh, StructureError> {
        let started = std::time::Instant::now();
        let scene = structure_import::read(file).map_err(|e| Invalid(format!("file: {e}")))?;
        self.structure_read = started.elapsed().as_secs_f32();
        Ok(starter_map::Mesh { scene, options, origin: file.display().to_string() })
    }

    /// Seconds the last import took to read its file.
    pub fn structure_read_seconds(&self) -> f32 {
        self.structure_read
    }

    /// Write structure BSP `bsp` of the open map to `file` as a GLB. The
    /// map is read from its file on disk, so unsaved edits are not in it.
    /// `opts` picks the collision geometry and the portals.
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
            let bytes = structure_import::glb::write(&out.scene).map_err(|e| Failed(e.to_string()))?;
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
