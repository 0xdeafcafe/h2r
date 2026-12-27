//! Projects over the tag tree (docs/tools/workspace/tag-workspace.md, "Projects"
//! and "Layers").
//!
//! A project is a package; each of its `map` items is a level. A level's
//! `map.toml` ([`MapSpec`]) names the map, one file per map. A package with
//! one `map` item is a one-level project and is named by its map or its
//! directory as it always was; a level of any package is named
//! `<package>/<level>` ([`load`], [`levels`]). The fields the tree build
//! reads besides the map item's own:
//!
//! | Field | Means |
//! |---|---|
//! | `edits` | edit files: `assets/tag-edits/<name>.yaml` in Git, or a local file's `<name>` |
//! | `imports` | import layers, `<data>/workspace/imports/<name>/`, top first |
//!
//! The same two fields in the package's `project.toml` ([`SharedSpec`]) are
//! its shared assets, which every level applies first: the shared edit
//! files, then the shared package's own local file
//! `<data>/workspace/edits/<package id>.yaml` (the home of Engine edits: the
//! tags no level owns), then the level's. A level's imports sit above the
//! shared imports. A package without `project.toml` has none, and its one
//! level is as it was.
//!
//! The packages are the checkout's `content/*/` (Git) and
//! `<data>/packages/*/` (local, not `cache/`). A package that does not load
//! stops every tree build, named: its items may be ones a map takes. A map
//! name two items give is an error naming both.
//!
//! [`open_stack`] gives the tags a build reads, top first: the edit files
//! ([`Edited`]), the authored layer (the `tag` items the map takes,
//! [`crate::authored`]), the import layers, the tree, read with the base
//! map's variants. The edit files are the project's `edits` in order, then
//! its own local file `<data>/workspace/edits/<name>.yaml` when there is
//! one (what a save writes). A tree, a base map, an import layer or an edit
//! file that is not there is a named error.
use hostfs::PathExt;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use content::package::{Kind, MANIFEST_FILE};
use serde::Serialize;
use tags::repo::{TagKey, TagRepo, TagSource};

use crate::authored;
use crate::donor;
use crate::build::Loaded;
use crate::edits::{self, EditFile, Edited, Origin, Problem};
use crate::game::{CACHE_DIR, PACKAGES_DIR};
use crate::layer::Layered;
use crate::maps::{MapSpec, Mode, SHARED_FILE, SharedSpec};
use crate::sandbox_source::refit::Refit;

/// Where the packages in Git live: `content/<dir>/package.toml`.
pub const CONTENT_DIR: &str = "content";
/// Under `<data>/workspace/`: the user's import layers.
pub const IMPORTS_DIR: &str = "imports";

/// A project: a `map` item's spec.
pub type Project = MapSpec;

/// What can stop a project.
#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("{0}")]
    Invalid(String),
    #[error(
        "no tag tree at {}: extract the disc first (workspace.extract, h2 tags extract)",
        .0.display()
    )]
    NoTree(PathBuf),
    #[error("{}", edits::problems_text(.0))]
    Edits(Vec<Problem>),
    #[error(transparent)]
    Repo(#[from] tags::repo::Error),
    #[error(transparent)]
    Map(#[from] map::Error),
}

fn invalid(why: impl Into<String>) -> ProjectError {
    ProjectError::Invalid(why.into())
}

/// An entry of a project's `edits`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditRef {
    /// `assets/tag-edits/<name>.yaml`, from the checkout's root.
    Git(String),
    /// `<data>/workspace/edits/<name>.yaml`, by name.
    Local(String),
}

impl EditRef {
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.contains('/') {
            edits::git_path(Path::new(""), s).map_err(|e| format!("edits entry {e}"))?;
            Ok(Self::Git(s.to_owned()))
        } else if edits::is_plain_name(s) {
            Ok(Self::Local(s.to_owned()))
        } else {
            Err(format!(
                "edits entry {s:?}: {}/<name>.{} in Git, or a local edit file's name",
                edits::GIT_DIR,
                edits::EXT
            ))
        }
    }
}

/// `fresh`'s scenario key; `None` for `onto`.
pub fn scenario_key(project: &Project) -> Option<TagKey> {
    project
        .scenario
        .as_ref()
        .map(|s| TagKey::new(map::FourCC(*b"scnr"), s.clone()))
}

/// Where a build reads and writes.
#[derive(Clone, Debug)]
pub struct Roots {
    /// The tag tree (Studio's `tags_root`, `<data>/tags/` unless set).
    pub tree: PathBuf,
    /// The data root: `workspace/`, `packages/` and `maps/` are under it.
    pub data: PathBuf,
    /// The Git checkout our sources are read from (`content/`,
    /// `assets/tag-edits/`); none for a player's machine.
    pub checkout: Option<PathBuf>,
}

/// The Git checkout `path` is in, if any.
pub fn git_checkout(path: &Path) -> Option<PathBuf> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    abs.ancestors()
        .find(|a| a.join(".git").fs_exists())
        .map(Path::to_path_buf)
}

impl Roots {
    pub fn workspace(&self) -> PathBuf {
        self.data.join("workspace")
    }

    pub fn maps(&self) -> PathBuf {
        content::store::maps_dir(&self.data)
    }

    /// The tree and the data root are game data: neither is in a Git
    /// checkout.
    pub fn refuse_checkout(&self) -> Result<(), ProjectError> {
        for (what, dir) in [("tag tree", &self.tree), ("data root", &self.data)] {
            if let Some(repo) = git_checkout(dir) {
                return Err(invalid(format!(
                    "the {what} {} is inside the Git checkout {}: it is game data and never sits in a repository",
                    dir.display(),
                    repo.display()
                )));
            }
        }
        Ok(())
    }
}

/// A package directory [`packages`] finds: loaded, or why not.
#[derive(Clone, Debug)]
pub struct PackageDir {
    pub origin: Origin,
    pub path: PathBuf,
    pub loaded: Result<Loaded, String>,
}

fn package_dirs(root: &Path, skip: Option<&str>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = hostfs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(MANIFEST_FILE).fs_is_file())
        .filter(|p| skip.is_none_or(|s| p.file_name().and_then(|n| n.to_str()) != Some(s)))
        .collect();
    dirs.sort();
    dirs
}

fn read_package(origin: Origin, path: PathBuf) -> PackageDir {
    let loaded = Loaded::from_dir(&path).map_err(|e| e.to_string());
    PackageDir {
        origin,
        path,
        loaded,
    }
}

/// Every package: the checkout's `content/*/`, then `<data>/packages/*/`
/// (not `cache/`), each sorted by path.
pub fn packages(roots: &Roots) -> Vec<PackageDir> {
    let mut out = Vec::new();
    if let Some(checkout) = &roots.checkout {
        for d in package_dirs(&checkout.join(CONTENT_DIR), None) {
            out.push(read_package(Origin::Git, d));
        }
    }
    for d in package_dirs(&roots.data.join(PACKAGES_DIR), Some(CACHE_DIR)) {
        out.push(read_package(Origin::Local, d));
    }
    out
}

/// The packages a tree build reads: every one [`packages`] finds, in its
/// order. One that does not load is the error.
pub fn package_set(found: &[PackageDir]) -> Result<Vec<Loaded>, ProjectError> {
    found
        .iter()
        .map(|d| {
            d.loaded.clone().map_err(|why| {
                invalid(format!(
                    "the package at {} does not load, and a tree build reads every package for the items a map takes: {why}",
                    d.path.display()
                ))
            })
        })
        .collect()
}

/// A project as [`discover`] finds it: read, or why not.
#[derive(Clone, Debug)]
pub struct Found {
    pub origin: Origin,
    /// The package directory.
    pub path: PathBuf,
    /// The package's id and the `map` item's index; `None` when the
    /// package does not load.
    pub package: Option<String>,
    pub item: Option<usize>,
    pub project: Result<Project, String>,
}

fn map_items(d: &PackageDir) -> Vec<Found> {
    let l = match &d.loaded {
        Ok(l) => l,
        Err(why) => {
            return vec![Found {
                origin: d.origin,
                path: d.path.clone(),
                package: None,
                item: None,
                project: Err(why.clone()),
            }];
        }
    };
    let id = l.package.manifest.package.id.clone();
    let mut out = Vec::new();
    for (i, item) in l.package.manifest.items.iter().enumerate() {
        if item.kind != Kind::Map {
            continue;
        }
        let project = item
            .source
            .as_ref()
            .ok_or_else(|| "the map item has no source".to_owned())
            .and_then(|s| {
                l.files
                    .get(s)
                    .ok_or_else(|| format!("the package has no file {s:?}"))
                    .and_then(|b| MapSpec::parse(b).map_err(|e| format!("{s}: {e}")))
            })
            .map_err(|e| format!("{} item {i}: {e}", d.path.display()));
        out.push(Found {
            origin: d.origin,
            path: d.path.clone(),
            package: Some(id.clone()),
            item: Some(i),
            project,
        });
    }
    out
}

/// Every project: each `map` item of [`packages`], and each package that
/// does not load.
pub fn discover(roots: &Roots) -> Vec<Found> {
    packages(roots).iter().flat_map(map_items).collect()
}

/// A package's shared assets as a build sees them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shared {
    /// The package's `project.toml`.
    pub spec: SharedSpec,
    /// The package id when its local edit file `<id>` is the shared own
    /// file: none when the id is not a file name, or is a level's name (that
    /// file is the level's own).
    pub own: Option<String>,
}

/// A project to build: one level (a `map` item) and the packages around it.
#[derive(Clone, Debug)]
pub struct ProjectFile {
    pub project: Project,
    pub origin: Origin,
    /// The package directory.
    pub path: PathBuf,
    /// The package's id and the `map` item's index.
    pub package: String,
    pub item: usize,
    /// The package's shared assets; none without a `project.toml`.
    pub shared: Option<Shared>,
    /// The names every level of the package is served as, in item order.
    pub levels: Vec<String>,
    /// Every package, for the items the map takes.
    pub packages: Vec<Loaded>,
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.fs_canonicalize(), b.fs_canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The names the `map` items of `l` that read are served as, in item order.
fn level_names(l: &Loaded) -> Vec<String> {
    l.package
        .manifest
        .items
        .iter()
        .filter(|i| i.kind == Kind::Map)
        .filter_map(|i| i.source.as_ref().and_then(|s| l.files.get(s)))
        .filter_map(|b| MapSpec::parse(b).ok())
        .map(|p| p.name)
        .collect()
}

fn file_of(
    f: &Found,
    project: &Project,
    packages: Vec<Loaded>,
) -> Result<ProjectFile, ProjectError> {
    let id = f.package.clone().unwrap_or_default();
    let loaded = packages.iter().find(|l| l.package.manifest.package.id == id);
    let levels = loaded.map(level_names).unwrap_or_default();
    let shared = match loaded.and_then(|l| l.files.get(SHARED_FILE)) {
        None => None,
        Some(bytes) => {
            let spec = SharedSpec::parse(bytes)
                .map_err(|e| invalid(format!("the package at {}: {e}", f.path.display())))?;
            let own = (edits::is_plain_name(&id)
                && !levels.iter().any(|n| n.eq_ignore_ascii_case(&id)))
            .then(|| id.clone());
            Some(Shared { spec, own })
        }
    };
    Ok(ProjectFile {
        project: project.clone(),
        origin: f.origin,
        path: f.path.clone(),
        package: id,
        item: f.item.unwrap_or_default(),
        shared,
        levels,
        packages,
    })
}

/// The index in `found` of the package at `dir`, read when [`packages`] did
/// not find it.
fn package_at(roots: &Roots, found: &mut Vec<PackageDir>, dir: &Path) -> usize {
    if let Some(i) = found.iter().position(|d| same_dir(&d.path, dir)) {
        return i;
    }
    let in_checkout = roots
        .checkout
        .as_ref()
        .is_some_and(|c| git_checkout(dir).is_some_and(|g| same_dir(&g, c)));
    let origin = if in_checkout {
        Origin::Git
    } else {
        Origin::Local
    };
    found.push(read_package(origin, dir.to_path_buf()));
    found.len() - 1
}

/// The directory `which` names: a package directory or its `package.toml`.
fn dir_named(which: &str) -> Option<PathBuf> {
    let as_path = PathBuf::from(which);
    if as_path.file_name().is_some_and(|n| n == MANIFEST_FILE) {
        as_path.parent().map(Path::to_path_buf)
    } else if as_path.join(MANIFEST_FILE).fs_is_file() {
        Some(as_path)
    } else {
        None
    }
}

/// The package `which` names: a directory ([`dir_named`]) or a package id.
fn package_named(roots: &Roots, found: &mut Vec<PackageDir>, which: &str) -> Option<usize> {
    if let Some(dir) = dir_named(which) {
        return Some(package_at(roots, found, &dir));
    }
    package_by_id(found, which)
}

fn package_by_id(found: &[PackageDir], id: &str) -> Option<usize> {
    found.iter().position(|d| {
        d.loaded
            .as_ref()
            .is_ok_and(|l| l.package.manifest.package.id == id)
    })
}

/// The levels of the package `package` names (a directory or an id): each
/// `map` item, in item order, read or why not. A package that does not load
/// or is not found is the error; a package with no `map` item has none.
pub fn levels(roots: &Roots, package: &str) -> Result<Vec<Found>, ProjectError> {
    let mut found = packages(roots);
    let at = package_named(roots, &mut found, package)
        .ok_or_else(|| invalid(format!("no package {package:?} (a package id or directory)")))?;
    if let Err(why) = &found[at].loaded {
        return Err(invalid(format!(
            "the package at {} does not load: {why}",
            found[at].path.display()
        )));
    }
    Ok(map_items(&found[at]))
}

/// The level named `level` among `items`, by the map's name.
fn pick_level<'a>(
    items: &'a [Found],
    package: &str,
    level: &str,
) -> Result<&'a Found, ProjectError> {
    let hits: Vec<&Found> = items
        .iter()
        .filter(|f| {
            f.project
                .as_ref()
                .is_ok_and(|p| p.name.eq_ignore_ascii_case(level))
        })
        .collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(invalid(format!(
            "package {package} has no level {level:?} ({})",
            level_list(items, package)
        ))),
        _ => Err(invalid(format!(
            "package {package} has two levels named {level:?}"
        ))),
    }
}

fn level_list(items: &[Found], package: &str) -> String {
    let names: Vec<String> = items
        .iter()
        .map(|f| match &f.project {
            Ok(p) => format!("{package}/{}", p.name),
            Err(_) => format!("item {}", f.item.unwrap_or_default()),
        })
        .collect();
    if names.is_empty() {
        "it has no map item".to_owned()
    } else {
        format!("the levels are: {}", names.join(", "))
    }
}

/// The project at level `level` (or the only one) of `found[at]`.
fn level_in(
    found: &[PackageDir],
    at: usize,
    level: Option<&str>,
) -> Result<ProjectFile, ProjectError> {
    let dir = &found[at].path;
    let id = found[at].loaded.as_ref().map_or_else(
        |_| dir.display().to_string(),
        |l| l.package.manifest.package.id.clone(),
    );
    let items = map_items(&found[at]);
    let f = match level {
        Some(level) => pick_level(&items, &id, level)?.clone(),
        None => match items.as_slice() {
            [one] => one.clone(),
            [] => {
                return Err(invalid(format!(
                    "the package at {} has no map item",
                    dir.display()
                )));
            }
            many => {
                return Err(invalid(format!(
                    "the package at {} has {} map items: name the level ({})",
                    dir.display(),
                    many.len(),
                    level_list(many, &id)
                )));
            }
        },
    };
    let project = f.project.clone().map_err(invalid)?;
    let set = package_set(found)?;
    file_of(&f, &project, set)
}

/// The project `which` names: a package directory (or its `package.toml`)
/// with one `map` item, `<package>/<level>` (the package's id or directory,
/// then the level's map name), or a map's name among [`discover`]'s. A name
/// no item gives, a name two items give, a package with no or several map
/// items named without a level (a package's id alone names its level when
/// it has one) and a package that does not load are errors;
/// so is any package of the set that does not load ([`package_set`]).
pub fn load(roots: &Roots, which: &str) -> Result<ProjectFile, ProjectError> {
    let mut found = packages(roots);
    if let Some(dir) = dir_named(which) {
        let at = package_at(roots, &mut found, &dir);
        return level_in(&found, at, None);
    }
    if let Some((package, level)) = which.rsplit_once('/')
        && let Some(at) = package_named(roots, &mut found, package)
    {
        return level_in(&found, at, Some(level));
    }
    let all: Vec<Found> = found.iter().flat_map(map_items).collect();
    let hits: Vec<(&Found, &Project)> = all
        .iter()
        .filter_map(|f| f.project.as_ref().ok().map(|p| (f, p)))
        .filter(|(_, p)| p.name.eq_ignore_ascii_case(which))
        .collect();
    match hits.as_slice() {
        [(f, p)] => {
            let set = package_set(&found)?;
            file_of(f, p, set)
        }
        [] => {
            // A package's id names its level when it has one, and asks for
            // the level when it has several.
            if let Some(at) = package_by_id(&found, which) {
                return level_in(&found, at, None);
            }
            if let Some(bad) = all.iter().find_map(|f| f.project.as_ref().err()) {
                return Err(invalid(format!(
                    "no project is named {which:?}, and a package does not read: {bad}"
                )));
            }
            let names: Vec<String> = all
                .iter()
                .filter_map(|f| f.project.as_ref().ok().map(|p| p.name.clone()))
                .collect();
            Err(invalid(format!(
                "no project is named {which:?} (the projects are: {})",
                if names.is_empty() {
                    "none".to_owned()
                } else {
                    names.join(", ")
                }
            )))
        }
        many => Err(invalid(format!(
            "two map items are named {which:?}: {}",
            many.iter()
                .map(|(f, _)| format!("{} item {}", f.path.display(), f.item.unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(" and ")
        ))),
    }
}

/// A layer of a project's stack, top first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LayerInfo {
    /// `edits`, `authored`, `import` or `tree`.
    pub kind: &'static str,
    /// The authored layer's is its fingerprint.
    pub name: String,
    /// The authored layer's is empty when it is not kept.
    pub path: String,
}

/// The tags a build reads.
pub type Stack = Edited<Layered>;

/// A project's stack, opened.
pub struct Opened {
    pub stack: Stack,
    /// Top first.
    pub layers: Vec<LayerInfo>,
    /// The authored layer's fingerprint and tags; `None` when the map
    /// takes no `tag` item.
    pub authored: Option<(String, Vec<TagKey>)>,
    /// How many of the stack's edit files, from the first, are the
    /// package's shared ones.
    pub shared_edits: usize,
    /// Each tag the map takes from another map, and which map.
    pub takes: Vec<(TagKey, String)>,
}

/// The edit files `list` names, then the local file `own` when `list` does
/// not name it and it is there. A file that does not parse adds to
/// `problems`; one that is not there is the error.
fn read_edit_files(
    roots: &Roots,
    list: &[String],
    own: Option<&str>,
    out: &mut Vec<EditFile>,
    problems: &mut Vec<Problem>,
) -> Result<(), ProjectError> {
    let workspace = roots.workspace();
    let mut own_listed = false;
    for e in list {
        let (origin, path) = match EditRef::parse(e).map_err(invalid)? {
            EditRef::Git(name) => {
                let checkout = roots.checkout.as_ref().ok_or_else(|| {
                    invalid(format!("edit file {name}: no checkout to read it from"))
                })?;
                (
                    Origin::Git,
                    edits::git_path(checkout, &name).map_err(invalid)?,
                )
            }
            EditRef::Local(name) => {
                own_listed |= own == Some(name.as_str());
                (
                    Origin::Local,
                    edits::local_path(&workspace, &name).map_err(invalid)?,
                )
            }
        };
        if !path.fs_is_file() {
            return Err(invalid(format!(
                "edit file {e} is not at {}",
                path.display()
            )));
        }
        match EditFile::read(e, origin, &path) {
            Ok(f) => out.push(f),
            Err(p) => problems.extend(p),
        }
    }
    if let Some(own) = own.filter(|_| !own_listed) {
        let path = edits::local_path(&workspace, own).map_err(invalid)?;
        if path.fs_is_file() {
            match EditFile::read(own, Origin::Local, &path) {
                Ok(f) => out.push(f),
                Err(p) => problems.extend(p),
            }
        }
    }
    Ok(())
}

/// The project's edit files, in the order they apply (module docs), and how
/// many of them, from the first, are the package's shared ones.
pub fn edit_layers(
    roots: &Roots,
    file: &ProjectFile,
) -> Result<(Vec<EditFile>, usize), ProjectError> {
    let project = &file.project;
    let mut out = Vec::new();
    let mut problems = Vec::new();
    let mut shared_listed: &[String] = &[];
    if let Some(shared) = &file.shared {
        shared_listed = &shared.spec.edits;
        read_edit_files(
            roots,
            &shared.spec.edits,
            shared.own.as_deref(),
            &mut out,
            &mut problems,
        )?;
    }
    let shared_count = out.len();
    // A file the package shares is applied once, below.
    let own: Vec<String> = project
        .edits
        .iter()
        .filter(|e| !shared_listed.contains(e))
        .cloned()
        .collect();
    read_edit_files(roots, &own, Some(&project.name), &mut out, &mut problems)?;
    if !problems.is_empty() {
        return Err(ProjectError::Edits(problems));
    }
    Ok((out, shared_count))
}

/// The project's edit files, in the order they apply (module docs).
pub fn edit_files(roots: &Roots, file: &ProjectFile) -> Result<Vec<EditFile>, ProjectError> {
    edit_layers(roots, file).map(|(files, _)| files)
}

/// A map of the tree a level can be built over: the Halo 2 disc's, or the
/// Multiplayer Map Pack's (docs/formats/tags/tag-repo.md, "The Map Pack"). Both
/// are `base` values of a `map.toml` alike: a level over a Map Pack map
/// reads that map's tags and variants from the same tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BaseMap {
    /// The map's name (`lockout`, `warlock`).
    pub map: String,
    /// `disc` or `mappack`.
    pub set: String,
    /// The path of its scenario tag.
    pub scenario: Option<String>,
}

/// The maps of the tree a level can name as its `base`: every manifest but
/// the shared caches', the disc's maps first, then the Map Pack's, each by
/// name.
pub fn base_maps(roots: &Roots) -> Result<Vec<BaseMap>, ProjectError> {
    if !roots.tree.join("repo.txt").fs_is_file() {
        return Err(ProjectError::NoTree(roots.tree.clone()));
    }
    let tree = TagRepo::open(&roots.tree)?;
    let mut found = Vec::new();
    for name in tree.maps()? {
        if tags::repo::store::is_shared_cache(&name) {
            continue;
        }
        let m = tree.manifest(&name)?;
        found.push((m.set, name, m.scenario.map(|k| k.path)));
    }
    found.sort_by_key(|(set, name, _)| tags::repo::store::extraction_key(*set, name));
    Ok(found
        .into_iter()
        .map(|(set, map, scenario)| BaseMap {
            map,
            set: set.name().to_owned(),
            scenario,
        })
        .collect())
}

/// The tree at `roots.tree`, which must hold `base`.
pub fn open_tree(roots: &Roots, base: &str) -> Result<TagRepo, ProjectError> {
    if !roots.tree.join("repo.txt").fs_is_file() {
        return Err(ProjectError::NoTree(roots.tree.clone()));
    }
    let top = TagRepo::open(&roots.tree)?;
    if !top.has_manifest(base) {
        let held: Vec<String> = base_maps(roots)
            .map(|b| b.into_iter().map(|m| m.map).collect())
            .unwrap_or_default();
        return Err(invalid(format!(
            "the tree at {} has no map {base} (it holds {}): extract it (workspace.extract with \
             maps [{base}]; the Map Pack's maps need the Map Pack found or open)",
            roots.tree.display(),
            if held.is_empty() {
                "none".to_owned()
            } else {
                held.join(", ")
            }
        )));
    }
    Ok(top)
}

/// The project's stack (module docs). With `keep`, the authored layer is
/// written to `<data>/workspace/generated/<fingerprint>/` (once) and read
/// from there; without, it is held in memory and nothing is written.
pub fn open_stack(roots: &Roots, file: &ProjectFile, keep: bool) -> Result<Opened, ProjectError> {
    let project = &file.project;
    let top = open_tree(roots, &project.base)?;
    let base_tags = top.manifest(&project.base)?.tags;
    let candidates: Vec<TagKey> = base_tags.iter().map(|(k, _)| k.clone()).collect();
    let (files, shared_edits) = edit_layers(roots, file)?;
    let mut infos: Vec<LayerInfo> = files
        .iter()
        .map(|f| LayerInfo {
            kind: "edits",
            name: f.name.clone(),
            path: f.path.display().to_string(),
        })
        .collect();
    let mut layered = Layered::new();
    let imports = roots.workspace().join(IMPORTS_DIR);
    let mut lower = Vec::new();
    // The level's imports sit above the package's shared ones.
    let shared_imports = file.shared.iter().flat_map(|s| &s.spec.imports);
    let mut names: Vec<&String> = project.imports.iter().collect();
    names.extend(shared_imports.filter(|n| !project.imports.contains(*n)));
    for name in names {
        let dir = imports.join(name);
        if !dir.join("repo.txt").fs_is_file() {
            return Err(invalid(format!(
                "import layer {name} is not at {}: workspace.import stores it",
                dir.display()
            )));
        }
        let repo = TagRepo::open(&dir)?;
        let repo = if repo.has_manifest(name) {
            TagRepo::for_map(&dir, name)?
        } else {
            repo
        };
        layered.push(Box::new(repo));
        lower.push(LayerInfo {
            kind: "import",
            name: name.clone(),
            path: dir.display().to_string(),
        });
    }
    // The tags the map takes from other maps. A converted level's
    // (`crate::donor`) are read at the level's own copies: what its closure
    // adds is a layer just above the tree, so a tag the map holds stays the
    // map's. Two takes giving one key at two copies is refused.
    let takes = authored::take_keys(&file.packages, &project.served())
        .map_err(|why| invalid(format!("the taken tags of {}: {why}", project.name)))?;
    let mut stamps: BTreeMap<TagKey, String> = BTreeMap::new();
    if let Some((key, taken)) = takes.iter().find(|(_, t)| t.drive.is_some() && top.has_manifest(&t.from)) {
        return Err(invalid(format!(
            "taking {} from {}: a Halo 2 map's vehicles run Halo 2's physics, so `drive` says nothing",
            edits::key_text(key),
            taken.from
        )));
    }
    if takes.iter().any(|(_, t)| !top.has_manifest(&t.from)) {
        let held: BTreeMap<TagKey, Option<String>> = base_tags.iter().cloned().collect();
        let mut given: BTreeMap<TagKey, (String, Option<String>)> = BTreeMap::new();
        for (key, taken) in &takes {
            let from = &taken.from;
            if top.has_manifest(from) {
                continue;
            }
            let Some((layer, mut stamp)) =
                donor::take_layer(&roots.tree, from, key, &project.base, &held).map_err(invalid)?
            else {
                continue;
            };
            if let Some(drive) = &taken.drive {
                stamp = format!("{stamp} on {}", edits::key_text(drive));
            }
            for (k, copy) in layer.copies() {
                let copy = copy.map(str::to_owned);
                match given.get(k) {
                    Some((by, c)) if *c != copy => {
                        return Err(invalid(format!(
                            "{} is taken from {by} and from {stamp} at another copy: take it from one",
                            edits::key_text(k)
                        )));
                    }
                    Some(_) => {}
                    None => {
                        given.insert(k.clone(), (stamp.clone(), copy));
                    }
                }
            }
            match &taken.drive {
                Some(drive) => {
                    let refit = Refit::of(&roots.tree, layer, key, drive);
                    layered.push(Box::new(refit.map_err(|why| invalid(format!("taking {} from {from}: {why}", edits::key_text(key))))?));
                }
                None => layered.push(Box::new(layer)),
            }
            lower.push(LayerInfo {
                kind: "donor",
                name: format!("{key} from {stamp}"),
                path: roots.tree.display().to_string(),
            });
            stamps.insert(key.clone(), stamp);
        }
    }
    layered.push(Box::new(TagRepo::for_map(&roots.tree, &project.base)?));
    lower.push(LayerInfo {
        kind: "tree",
        name: project.base.clone(),
        path: roots.tree.display().to_string(),
    });
    let made = authored::make(&file.packages, &project.served(), &candidates, &mut layered)
        .map_err(|why| invalid(format!("the authored layer of {}: {why}", project.name)))?;
    let authored = match made {
        None => None,
        Some(made) => {
            let path = if keep {
                let (repo, dir) = authored::keep(&roots.workspace(), &made)?;
                layered.put_top(Box::new(repo));
                dir.display().to_string()
            } else {
                layered.put_top(Box::new(authored::InMemory::of(&made)));
                String::new()
            };
            infos.push(LayerInfo {
                kind: "authored",
                name: made.fingerprint.clone(),
                path,
            });
            Some((
                made.fingerprint,
                made.tags.into_iter().map(|t| t.key).collect::<Vec<_>>(),
            ))
        }
    };
    // The tags the map takes from other maps: the tree reads them already
    // (it holds every map's tags), so each is checked and named, and its key
    // joins the roots of a fresh closure and the adds of an onto build.
    let mut authored = authored;
    for (key, crate::tagitem::Taken { from, .. }) in &takes {
        let held = layered
            .read(key)
            .map_err(|e| invalid(format!("taking {key} from {from}: {e}")))?
            .is_some();
        if !held {
            return Err(invalid(format!(
                "taking {key} from {from}: the tree holds no such tag"
            )));
        }
        infos.push(LayerInfo {
            kind: "taken",
            // A converted donor's stamp carries its store revision, so the
            // build key moves when the level is converted again.
            name: format!("{key} from {}", stamps.get(key).unwrap_or(from)),
            path: String::new(),
        });
        match &mut authored {
            Some((_, keys)) => keys.push(key.clone()),
            None => authored = Some((String::new(), vec![key.clone()])),
        }
    }
    infos.extend(lower);
    let stack = Edited::new(layered, files).map_err(ProjectError::Edits)?;
    Ok(Opened {
        stack,
        layers: infos,
        authored,
        shared_edits,
        takes: takes.into_iter().map(|(key, taken)| (key, taken.from)).collect(),
    })
}

/// The authored layers some project's stack asks for, by fingerprint:
/// what `workspace.prune` keeps under `<data>/workspace/generated/`. A
/// project whose stack does not open is the error, so nothing is pruned
/// on a guess.
pub fn wanted_layers(roots: &Roots) -> Result<BTreeSet<String>, String> {
    let found = packages(roots);
    let set = package_set(&found).map_err(|e| e.to_string())?;
    let mut out = BTreeSet::new();
    for d in &found {
        for f in map_items(d) {
            let project = f.project.clone()?;
            let has_tags = !authored::tag_items(&set, &project.served()).is_empty();
            if !has_tags {
                continue;
            }
            let file = file_of(&f, &project, set.clone()).map_err(|e| e.to_string())?;
            let opened = open_stack(roots, &file, false)
                .map_err(|e| format!("project {}: {e}", project.name))?;
            if let Some((fp, _)) = opened.authored {
                out.insert(fp);
            }
        }
    }
    Ok(out)
}

/// A project as `project.list` gives it.
#[derive(Clone, Debug, Serialize)]
pub struct Listed {
    pub name: Option<String>,
    /// The package directory.
    pub path: String,
    pub origin: Origin,
    pub package: Option<String>,
    pub item: Option<usize>,
    /// `<package>/<level>`, which [`load`] takes.
    pub level: Option<String>,
    pub mode: Option<Mode>,
    pub base: Option<String>,
    /// Why the package or its `map.toml` does not read.
    pub error: Option<String>,
}

/// Every project ([`discover`]), each with what it names or why it does
/// not read.
pub fn list(roots: &Roots) -> Vec<Listed> {
    discover(roots)
        .into_iter()
        .map(|f| {
            let (name, mode, base, error) = match f.project {
                Ok(p) => (Some(p.name), Some(p.mode), Some(p.base), None),
                Err(e) => (None, None, None, Some(e)),
            };
            let level = f
                .package
                .as_ref()
                .zip(name.as_ref())
                .map(|(pkg, n)| format!("{pkg}/{n}"));
            Listed {
                name,
                path: f.path.display().to_string(),
                origin: f.origin,
                package: f.package,
                item: f.item,
                level,
                mode,
                base,
                error,
            }
        })
        .collect()
}

/// A package as `project.list` gives it: its levels and shared assets.
#[derive(Clone, Debug, Serialize)]
pub struct ListedPackage {
    /// The package id; none when it does not load.
    pub package: Option<String>,
    /// The package directory.
    pub path: String,
    pub origin: Origin,
    /// Each `map` item's name, in item order (an item that does not read is
    /// left out: its row in [`list`] has the error).
    pub levels: Vec<String>,
    /// The package's `project.toml` `edits` and `imports`.
    pub shared_edits: Vec<String>,
    pub shared_imports: Vec<String>,
    /// Why the package or its `project.toml` does not read.
    pub error: Option<String>,
}

/// Every package ([`packages`]) with its levels and shared assets.
pub fn list_packages(roots: &Roots) -> Vec<ListedPackage> {
    packages(roots)
        .into_iter()
        .map(|d| {
            let mut out = ListedPackage {
                package: None,
                path: d.path.display().to_string(),
                origin: d.origin,
                levels: Vec::new(),
                shared_edits: Vec::new(),
                shared_imports: Vec::new(),
                error: None,
            };
            match &d.loaded {
                Err(why) => out.error = Some(why.clone()),
                Ok(l) => {
                    out.package = Some(l.package.manifest.package.id.clone());
                    out.levels = level_names(l);
                    if let Some(bytes) = l.files.get(SHARED_FILE) {
                        match SharedSpec::parse(bytes) {
                            Ok(s) => {
                                out.shared_edits = s.edits;
                                out.shared_imports = s.imports;
                            }
                            Err(why) => out.error = Some(why),
                        }
                    }
                }
            }
            out
        })
        .collect()
}

/// What `edits.check` gives: every edit of a project applied once over
/// its layers.
#[derive(Clone, Debug, Serialize)]
pub struct Checked {
    pub project: String,
    pub files: Vec<String>,
    /// The tags an edit names, `<group>:<path>`.
    pub edited: Vec<String>,
    pub problems: Vec<Problem>,
    pub overrides: Vec<edits::Override>,
}

/// Apply every edit of `file`'s project over its layers. An edit file that
/// does not parse is listed in `problems`; a missing tree, base, layer or
/// edit file is the error.
pub fn check_edits(roots: &Roots, file: &ProjectFile) -> Result<Checked, ProjectError> {
    let project = &file.project;
    let mut stack = match open_stack(roots, file, false) {
        Ok(o) => o.stack,
        Err(ProjectError::Edits(problems)) => {
            return Ok(Checked {
                project: project.name.clone(),
                files: Vec::new(),
                edited: Vec::new(),
                problems,
                overrides: Vec::new(),
            });
        }
        Err(e) => return Err(e),
    };
    let problems = stack.check();
    Ok(Checked {
        project: project.name.clone(),
        files: stack.files().iter().map(|f| f.name.clone()).collect(),
        edited: stack.edited().iter().map(edits::key_text).collect(),
        problems,
        overrides: stack.overrides().to_vec(),
    })
}

/// The hash an edit made now on `tag` records as its `was`: the tag as the
/// project's layers give it, below every edit file.
pub fn was_of(
    roots: &Roots,
    file: &ProjectFile,
    tag: &TagKey,
) -> Result<content_hash::Sha256, ProjectError> {
    let mut stack = open_stack(roots, file, false)?.stack;
    let t = stack.below_mut().read(tag)?.ok_or_else(|| {
        invalid(format!(
            "no layer of project {} holds {}",
            file.project.name,
            edits::key_text(tag)
        ))
    })?;
    Ok(edits::loose_hash(&t))
}
