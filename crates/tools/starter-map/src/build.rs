//! The build (crate docs): the floor's fresh map, the pieces, the
//! placements, and the derived package.

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use content::disc_mark;
use content::manifest::{ListInfo, MANIFEST_FILE};
use map::scenario_layout::game_types;
use map::{FourCC, Map, ResourceFile};
use scenario_edit::recipe::{self, Anchor, Builder, Clear as Blocks, Fidelity, Place, Recipe};
use scenario_edit::{PackageForm, Session};
use serde::Serialize;
use content_kit::stage::kit::{Facts, Keys};
use content_kit::stage::timing::{self, Timing};
use content_kit::stage::map::{
    Base, Over, Project, Rebuild, Report as StageReport, child, edit_scenario_with_scenery, empty_block, git_checkout,
    keys_free_with, lost_block,
};
use tags::repo::{Body, TagKey, TagSource};
use structure_pack::Placements;
use tag_repo_build::{MapSource, SharedFiles};
use tags::schema::Schema;

use crate::ai;
use crate::coverage::Census;
use crate::disc::{Disc, Either, Whole};
use crate::placed::{self, load_placed};
use crate::progress;
use crate::replaced;
use crate::template::{Kind, Mode, Template, map_name};
use crate::{Error, Result};

/// The shared caches a base reads resources from, by file stem (as
/// `content_kit::stage::fresh` reads them).
pub const SHARED: [(&str, ResourceFile); 3] = [
    ("mainmenu", ResourceFile::MainMenu),
    ("shared", ResourceFile::Shared),
    ("single_player_shared", ResourceFile::SinglePlayerShared),
];

/// The brushes of a map of ours, in its package: `sources/<map>/blockout.yaml`.
pub const BLOCKOUT_FILE: &str = "blockout.yaml";

/// What the user asked for: a title, the map name it gives, and a kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The map's file and package name ([`map_name`] of the title).
    pub name: String,
    /// The package's display name.
    pub title: String,
    pub kind: Kind,
    /// Where the shared caches are for the editor's session (the disc
    /// image or a maps folder); `None` when the map needs none.
    pub shared: Option<PathBuf>,
    /// The folder of the tags made for the level, `<slug>-<id>`
    /// (`content::package::space_of`), which its own tag goes in. A map that
    /// is built again keeps its package's; `None` is the template's path.
    pub space: Option<String>,
}

impl Request {
    pub fn new(title: &str, kind: Kind) -> Result<Request> {
        Ok(Request {
            name: map_name(title)?,
            title: title.trim().to_owned(),
            kind,
            shared: None,
            space: None,
        })
    }
}

/// One piece as placed: its template name, its definition's canonical
/// name, its crate palette row and its corner.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PieceRow {
    pub name: String,
    pub def: String,
    pub row: u32,
    pub at: [f32; 3],
}

/// The build report, `report.json` in the package.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    /// SHA-256 over the version, the template, the request and the
    /// base's name and header.
    pub key: String,
    pub version: u32,
    pub name: String,
    pub title: String,
    pub kind: Kind,
    /// The template the map was made from (`blockout.build` takes it
    /// again).
    pub template: String,
    pub base: String,
    pub scenario: String,
    pub pieces: Vec<PieceRow>,
    /// What the pieces' tags and palette took, and the headroom they fit.
    pub pieces_tag_memory: u64,
    pub headroom: u64,
    /// Entries per scenario block after the placements.
    pub placed: BTreeMap<String, usize>,
    pub notes: Vec<String>,
    /// What the structure of brushes built (`blockout-build`), when the
    /// template has one.
    pub structure: Option<blockout_build::Report>,
    /// What the imported mesh built, when the structure is a mesh and not
    /// brushes.
    pub imported: Option<structure_import::Report>,
    /// The modes the map starts (multiplayer).
    pub modes: Vec<Mode>,
    /// The squad, zone and order (campaign).
    pub ai: Option<ai::Written>,
    /// The floor's fresh build.
    pub stage: StageReport,
    /// Wall time by stage: the import's rows, then the kit's and the map's,
    /// then `total`, this build's own wall time. A caller that read the file
    /// puts its `read` first ([`timing::with_read`]).
    pub timings: Vec<Timing>,
}

/// A built map, open in a session over its bytes.
pub struct Built {
    pub request: Request,
    pub base: String,
    pub description: String,
    pub session: Session,
    pub report: Report,
    /// The brushes the structure was built from, as `blockout.yaml`
    /// holds them ([`write`] saves it in the package).
    pub structure: Option<blockout_build::Document>,
    /// The mesh the structure was imported from ([`write`] saves it in the
    /// package).
    pub mesh: Option<Mesh>,
    /// The map's own sky as it was built with it ([`write`] writes it down).
    pub worn: Option<crate::sky::Worn>,
    /// The sky the template starts it under, for the package to keep. `None`
    /// when the sky is the package's already, or there is none.
    pub sky: Option<sky_edit::Sky>,
    /// Its own mist, by the hour, for the package to keep.
    pub fog: Option<content::fog_doc::LevelFog>,
    /// The ground it was built with, for the package to keep.
    pub land: Option<crate::ground::Recipe>,
}

/// A structure imported from a mesh file, in place of the template's brushes.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub scene: structure_import::Scene,
    pub options: structure_import::Options,
    /// The path the user imported, for display.
    pub origin: String,
    /// The source the package keeps (`sources/<map>/structure.glb`, or
    /// `structure.gltf` for glTF JSON): the
    /// bytes of the `.glb` or `.gltf` the scene was read from when they
    /// stand alone ([`structure_import::read_kept`]), else the scene once
    /// written as a GLB ([`Mesh::settled`]). `None` writes the scene when
    /// it is needed.
    pub kept: Option<Arc<[u8]>>,
    /// Whether its file was marked as taken from the disc
    /// ([`disc_mark`]): the source and the map built with it are too.
    pub of_the_disc: bool,
}

impl Mesh {
    /// A mesh with no source kept: a scene made in code.
    pub fn new(scene: structure_import::Scene, options: structure_import::Options, origin: impl Into<String>) -> Mesh {
        Mesh { scene, options, origin: origin.into(), kept: None, of_the_disc: false }
    }

    /// The mesh file at `file` with `options`, keeping a `.glb` or
    /// `.gltf` that stands alone as its source.
    pub fn read(file: &Path, options: structure_import::Options) -> structure_import::Result<Mesh> {
        let (scene, kept) = structure_import::read_kept(file)?;
        let of_the_disc = match &kept {
            Some(bytes) => disc_mark::holds(bytes),
            None => hostfs::read(file).is_ok_and(|bytes| disc_mark::holds(&bytes)),
        };
        Ok(Mesh {
            scene,
            options,
            origin: file.display().to_string(),
            kept: kept.map(Arc::from),
            of_the_disc,
        })
    }

    /// The source the package keeps: [`Mesh::kept`], or the scene written
    /// as a GLB when there is none, marked when its file was.
    pub fn source(&self) -> Result<Arc<[u8]>> {
        if let Some(bytes) = &self.kept {
            return Ok(bytes.clone());
        }
        let glb = structure_import::glb::write(&self.scene).map_err(|e| Error::Structure(e.to_string()))?;
        if !self.of_the_disc {
            return Ok(glb.into());
        }
        let marked = disc_mark::seal_glb(&glb);
        marked.map(Arc::from).ok_or_else(|| Error::Structure("the mesh can't be marked as built from your disc".into()))
    }

    /// This mesh with its source made once ([`Mesh::source`]), so the
    /// build key and the package share it.
    pub fn settled(&self) -> Result<Mesh> {
        Ok(Mesh { kept: Some(self.source()?), ..self.clone() })
    }

    /// The file name the source takes in `sources/<map>/`: [`MESH`] for a
    /// GLB, [`MESH_GLTF`] for glTF JSON.
    ///
    /// [`MESH`]: structure_import::doc::MESH
    /// [`MESH_GLTF`]: structure_import::doc::MESH_GLTF
    pub fn file_name(source: &[u8]) -> &'static str {
        if source.starts_with(b"glTF") { structure_import::doc::MESH } else { structure_import::doc::MESH_GLTF }
    }
}

/// Writes `mesh`'s source and its record into `sources`, and removes the
/// source of the other name an earlier build may have left.
fn keep_mesh(sources: &Path, mesh: &Mesh, source: &[u8], io: &dyn Fn(std::io::Error) -> Error) -> Result<()> {
    let name = Mesh::file_name(source);
    content::store::write_atomic(&sources.join(name), source).map_err(io)?;
    for other in [structure_import::doc::MESH, structure_import::doc::MESH_GLTF] {
        if other != name {
            remove_if_there(&sources.join(other)).map_err(io)?;
        }
    }
    let mut doc = structure_import::doc::Document::new(&mesh.origin, &mesh.options);
    doc.file = name.to_owned();
    let yaml = doc.to_yaml().map_err(|e| Error::Structure(e.to_string()))?;
    content::store::write_atomic(&sources.join(structure_import::doc::FILE), yaml.as_bytes()).map_err(io)
}

pub(crate) fn remove_if_there(at: &Path) -> std::io::Result<()> {
    match hostfs::remove_file(at) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// What [`write`] wrote.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Written {
    pub name: String,
    pub kind: Kind,
    pub dir: PathBuf,
    /// The package's `MapId`, which `maps.load` takes.
    pub map_id: String,
    pub scenario: String,
    /// The map it took the place of, by its number ([`crate::replaced`]).
    pub replaced: Option<u32>,
    /// The level as it was before its structure was replaced, by its number
    /// ([`crate::replaced`]).
    pub before: Option<u32>,
    /// Wall time by stage, as [`Report::timings`]; the build's from [`write`].
    pub timings: Vec<Timing>,
}

fn base_err(e: impl std::fmt::Display) -> Error {
    Error::Base(e.to_string())
}

/// Builds `req` from `template` over the base map `disc` reads, by file
/// stem: the base itself and, when it leans on them, the shared caches.
pub fn build(
    template: &Template,
    req: &Request,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
) -> Result<Built> {
    build_with(template, req, disc, None)
}

/// [`build`] with the structure an imported mesh when `mesh` is given.
///
/// The base's tags come through the process's memo for these files
/// (`content_kit::stage::memo`): a later build over the same base and
/// shared caches takes them from there instead of reading and hashing
/// them again.
pub fn build_with(
    template: &Template,
    req: &Request,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    mesh: Option<&Mesh>,
) -> Result<Built> {
    build_from(template, req, &Whole::new(disc), mesh)
}

/// [`build_with`] over any disc.
pub fn build_from<D: Disc>(template: &Template, req: &Request, disc: &D, mesh: Option<&Mesh>) -> Result<Built> {
    let started = timeline::host_clock::Instant::now();
    let mut rows = Vec::new();
    let (template, sky) = timing::timed(&mut rows, "prepare", || {
        let (mut template, sky) = template.prepared_from(req.kind, disc)?;
        template.space.clone_from(&req.space);
        template.cut_sky(req.kind, &req.name, disc)?;
        Ok::<_, Error>((template, sky))
    })?;
    let (template, sky) = (&template, &sky);
    let common = template.common(req.kind);
    let reading = timeline::host_clock::Instant::now();
    let base_file = disc
        .open(common.base)
        .map_err(|e| Error::Base(format!("the base map {}: {e}", common.base)))?;
    let schema = Schema::builtin();
    timing::starts(progress::DISC);
    let caches = caches_of(disc);
    let files: Vec<_> =
        std::iter::once((common.base, &base_file)).chain(caches.iter().map(|(stem, _, file)| (*stem, file))).collect();
    let memo = disc.memo(&files);
    drop(files);
    let mut shared = shared_from(schema, caches)?;
    let map = Map::from_reader(base_file)
        .map_err(|e| Error::Base(format!("the base map {}: {e}", common.base)))?;
    let mut src = MapSource::new(schema, map, &mut shared).map_err(base_err)?;
    let base = Base::from_map(&mut src, common.base)?;
    let mut kept = content_kit::stage::memo::Memoised::new(&mut src, memo);
    timing::add(&mut rows, "base", reading.elapsed().as_secs_f32(), 1);
    let mut built = build_over_with(template, req, &mut kept, &base, mesh)?;
    built.sky.clone_from(sky);
    let prelude = started.elapsed().as_secs_f32() - timing::sum(&built.report.timings, &["total"]);
    timing::add(&mut built.report.timings, "total", prelude.max(0.0), 0);
    rows.append(&mut built.report.timings);
    built.report.timings = rows;
    Ok(built)
}

/// Opens the base map `base` from `disc` with the shared caches it leans
/// on, as [`build`] does, and runs `read` over its tags: the gauges
/// (`blockout.gauges`) read the base's biped and vehicles this way.
pub fn open<R>(
    base: &str,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    read: impl FnOnce(&mut dyn TagSource) -> Result<R>,
) -> Result<R> {
    let disc = Whole::new(disc);
    let base_file = disc.open(base).map_err(|e| Error::Base(format!("the base map {base}: {e}")))?;
    let schema = Schema::builtin();
    let mut shared = shared_from(schema, caches_of(&disc))?;
    let map = Map::from_reader(base_file)
        .map_err(|e| Error::Base(format!("the base map {base}: {e}")))?;
    let mut src = MapSource::new(schema, map, &mut shared).map_err(base_err)?;
    read(&mut src)
}

/// The shared caches `disc` holds ([`SHARED`]), by stem. A map that does not
/// lean on a cache needs none of them; one that does stops the build naming
/// the pointer.
fn caches_of<D: Disc>(disc: &D) -> Vec<(&'static str, ResourceFile, D::File)> {
    SHARED.into_iter().filter_map(|(stem, file)| disc.open(stem).ok().map(|f| (stem, file, f))).collect()
}

/// The shared caches of [`caches_of`], opened.
fn shared_from<R: Read + Seek>(
    schema: &'static Schema,
    caches: Vec<(&'static str, ResourceFile, R)>,
) -> Result<SharedFiles<R>> {
    let mut shared = SharedFiles::default();
    for (stem, file, bytes) in caches {
        let map = Map::from_reader(bytes)
            .map_err(|e| Error::Base(format!("the shared cache {stem}: {e}")))?;
        shared
            .set(schema, file, map)
            .map_err(|e| Error::Base(format!("the shared cache {stem}: {e}")))?;
    }
    Ok(shared)
}

/// The tags of a map of ours as it was saved, with the lists that outgrew
/// their tag in it.
pub(crate) fn read_saved<R: Read + Seek>(map: Map<R>, shared: &mut SharedFiles<R>) -> Result<MapSource<'_, R>> {
    let mut src = MapSource::new(Schema::builtin(), map, shared).map_err(base_err)?;
    src.read_grown().map_err(base_err)?;
    Ok(src)
}

/// What of a template's own mist its map is built with: the same mist at
/// another hour is another map.
fn fog_key(template: &Template) -> String {
    let fog = template.fog.as_ref().map(|f| (f, crate::fog::hour_of(template)));
    fog.map(|f| serde_json::to_string(&f).unwrap_or_default()).unwrap_or_default()
}

/// The build key (see [`Report::key`]).
pub fn build_key(template: &Template, req: &Request, base: &Base) -> String {
    let mut text = Vec::new();
    text.extend_from_slice(&crate::VERSION.to_le_bytes());
    text.extend_from_slice(&content_kit::stage::version().to_le_bytes());
    let t = serde_json::to_string(template).unwrap_or_default();
    let doc = template
        .structure
        .as_ref()
        .and_then(|d| blockout_build::build::key(d).ok())
        .unwrap_or_default();
    for part in [t.as_str(), doc.as_str(), req.name.as_str(), req.kind.name(), base.map.as_str()] {
        text.extend_from_slice(&(part.len() as u64).to_le_bytes());
        text.extend_from_slice(part.as_bytes());
    }
    text.extend_from_slice(&base.header);
    if let Some(sky) = &template.worn {
        text.extend_from_slice(sky.worn.key.as_bytes());
    }
    text.extend_from_slice(fog_key(template).as_bytes());
    if let Some(space) = &template.space {
        text.extend_from_slice(space.as_bytes());
    }
    tags::repo::hex(&tags::repo::sha256(&text))
}

/// [`build`] over any tag source: a disc map, the extracted tag tree
/// (`Base::from_repo`), or a tag-workspace project's source.
pub fn build_over(
    template: &Template,
    req: &Request,
    src: &mut dyn TagSource,
    base: &Base,
) -> Result<Built> {
    build_over_with(template, req, src, base, None)
}

/// [`build_over`] with the structure an imported mesh when `mesh` is given:
/// the template's structure, clip and cut brushes are not built, and its
/// `piece` brushes and everything after the structure are unchanged. A
/// template with ground of its own has been through [`Template::prepared`].
pub fn build_over_with(
    template: &Template,
    req: &Request,
    src: &mut dyn TagSource,
    base: &Base,
    mesh: Option<&Mesh>,
) -> Result<Built> {
    let started = timeline::host_clock::Instant::now();
    let mut rows = Vec::new();
    let kind = req.kind;
    let common = template.common(kind);
    if map_name(&req.name)? != req.name {
        return Err(Error::Name(format!("{:?} is not a map name", req.name)));
    }
    // The source the package keeps, made once: the build key and `write` share it.
    let settled = mesh.map(Mesh::settled).transpose()?;
    let mesh = settled.as_ref();

    // 1. The floor, or the structure of brushes in its place, and the ground.
    let ground = template.ground_ready()?;
    let import = |scene: &structure_import::Scene, options: &structure_import::Options| {
        structure_import::build(scene, options, &|name| shader_of(base, name))
            .map_err(|e| Error::Structure(e.to_string()))
    };
    let mut mesh_notes = Vec::new();
    let (brushed, structure, imported) = match (mesh, &template.structure) {
        (Some(mesh), doc) => {
            let skipped = doc.as_ref().map_or(0, |d| {
                d.of_form(blockout_build::Form::Structure).count()
                    + d.of_form(blockout_build::Form::Clip).count()
                    + d.of_form(blockout_build::Form::Cut).count()
            });
            if skipped > 0 {
                mesh_notes.push(format!(
                    "{skipped} brushes of the template are not built: the structure is the imported mesh"
                ));
            }
            let built = match ground {
                Some(ground) => {
                    let (scene, options) = ground.under(Some((&mesh.scene, &mesh.options)))?;
                    import(&scene, &options)?
                }
                None => import(&mesh.scene, &mesh.options)?,
            };
            (Some(built.brushed), None, Some(built.report))
        }
        (None, Some(doc)) if doc.has_structure() => {
            let mut doc = doc.clone();
            doc.map = req.name.clone();
            doc.base = common.base.to_owned();
            let starter = blockout_build::Starter::builtin()
                .map_err(|e| Error::Structure(e.to_string()))?;
            let built = blockout_build::build(&doc, &starter)
                .map_err(|e| Error::Structure(e.to_string()))?;
            match ground {
                Some(ground) => {
                    let own = structure_import::join::of_brushed(&built.brushed);
                    let (scene, options) = ground.under(Some((&own, &structure_import::Options::default())))?;
                    let stood = import(&scene, &options)?;
                    (Some(stood.brushed), Some((doc, Some(built.report))), Some(stood.report))
                }
                None => (Some(built.brushed), Some((doc, Some(built.report))), None),
            }
        }
        (None, doc) => match ground {
            Some(ground) => {
                let (scene, options) = ground.under(None)?;
                let built = import(&scene, &options)?;
                // Its brushes are none yet: the package keeps that there can
                // be some.
                let doc = doc.clone().map(|mut doc| {
                    doc.map = req.name.clone();
                    doc.base = common.base.to_owned();
                    (doc, None)
                });
                (Some(built.brushed), doc, Some(built.report))
            }
            None => (None, None, None),
        },
    };
    let brushed = match (brushed, ground) {
        (Some(mut brushed), Some(ground)) => {
            let to_sun = template.to_sun()?;
            timing::timed(&mut rows, "dress", || ground.dress(&mut brushed, to_sun))?;
            mesh_notes.push(ground.note());
            Some(brushed)
        }
        (brushed, _) => brushed,
    };
    let facts = Facts::read_for(src, &base.globals, common.biped)?;
    let layout = template.lit_layout(facts.player)?;
    let scenario = common.scenario_path(&req.name);
    let keys = Keys::new(&scenario);
    let pictures = brushed
        .as_ref()
        .map(|b| content_kit::stage::map::picture_keys(b, &keys))
        .unwrap_or_default();
    keys_free_with(base, &keys, &pictures)?;
    let mut scnr = src
        .read(&base.scenario)
        .map_err(content_kit::stage::Error::from)?
        .ok_or_else(|| Error::Base(format!("{}: no {}", base.map, base.scenario)))?;
    let mut cleared = Vec::new();
    if kind == Kind::Campaign {
        let Body::Tree(tree) = &mut scnr.body else {
            return Err(Error::Base(format!("{} is an alias", base.scenario)));
        };
        let mut offsets = Vec::new();
        for c in &template.campaign.clear {
            offsets.push((c.offset()?, c.name.clone()));
        }
        let root_len = tree.nodes.first().map_or(0, |n| n.bytes.len());
        if let Some((at, name)) = offsets.iter().find(|(at, _)| *at as usize + 8 > root_len) {
            return Err(Error::Base(format!(
                "{}: the root is {root_len:#x} bytes, too short for {name} (+{at:#x})",
                base.scenario
            )));
        }
        // What extraction lost in a block emptied here does not matter.
        tree.losses
            .retain(|line| !lost_block(line).is_some_and(|o| offsets.iter().any(|(at, _)| *at == o)));
        for (at, name) in &offsets {
            cleared.push((name.clone(), empty_block(tree, 0, *at)));
        }
    }
    let sky = if template.base_environment && template.worn.is_none() {
        let Body::Tree(tree) = &scnr.body else {
            return Err(Error::Base(format!("{} is an alias", base.scenario)));
        };
        let first = child(tree, 0, content_kit::stage::sky::SKIES)
            .and_then(|i| tree.nodes.get(i as usize))
            .and_then(|n| n.fields.iter().find_map(|(offset, value)| match value {
                tags::repo::Value::Ref(k) if *offset == 4 && k.group == FourCC(*b"sky ") => Some(k.clone()),
                _ => None,
            }));
        Some(first.ok_or_else(|| Error::Base(format!("{} has no first sky", base.scenario)))?)
    } else {
        template.sky_for(kind)
    };
    let (mut scnr, mut scenario_edit) =
        edit_scenario_with_scenery(scnr, base, &keys, &layout, template.base_environment)?;
    scenario_edit.cleared.extend(cleared);
    let mut roots = Vec::new();
    let written_ai = match kind {
        Kind::Campaign => {
            let Body::Tree(tree) = &mut scnr.body else {
                return Err(Error::Base(format!("{} is an alias", base.scenario)));
            };
            let spec = template.stood_ai();
            roots.push(TagKey::new(ai::CHAR, spec.character.clone()));
            Some(ai::write(tree, &spec)?)
        }
        Kind::Multiplayer => {
            for it in &template.multiplayer.items {
                let (group, path) = it.key()?;
                roots.push(TagKey::new(FourCC(group), path));
            }
            None
        }
    };
    // What the template keeps of the base beside what it places: the
    // closure walks each as a root, so it is in the map with all it reaches.
    roots.extend(template.kept(kind)?);
    let project = Project {
        name: req.name.clone(),
        mode: "fresh".into(),
        base: base.map.clone(),
        scenario: scenario.clone(),
        kits: vec!["new-map".into()],
    };
    let mut key = build_key(template, req, base);
    if let Some(mesh) = mesh {
        let mut text = key.into_bytes();
        text.extend_from_slice(&mesh.source()?);
        text.extend_from_slice(format!("{:?}", mesh.options).as_bytes());
        key = tags::repo::hex(&tags::repo::sha256(&text));
    }
    let floor = content_kit::stage::map::build_over(
        src,
        base,
        &project,
        Over {
            layout,
            facts,
            keys,
            scenario: scnr,
            scenario_edit,
            roots,
            key: key.clone(),
            brushed,
            sky,
            volume: template.volume.map(|v| v.bounds()),
            live_surfaces: if template.name == "incursion" && req.name == "incursion"
                && kind == Kind::Multiplayer && mesh.is_none() {
                Some(pathfind::incursion::append)
            } else {
                None
            },
        },
    )?;

    // 2. The pieces.
    let defs = template.defs();
    let headroom = forge_build::blockout::headroom(&floor.bytes)
        .map_err(|e| Error::Pieces(e.to_string()))?;
    let crates = template.crates();
    let (bytes, pieces, pieces_tag_memory) = if defs.is_empty() {
        (floor.bytes.clone(), Vec::new(), 0)
    } else {
        let installed = forge_build::blockout::install(&floor.bytes, &defs, false, headroom)
            .map_err(|e| Error::Pieces(e.to_string()))?;
        let rows = installed.report.palette_rows();
        let mut pieces = Vec::new();
        for p in &crates {
            let def = p.def().name();
            let row = *rows.get(&def).ok_or_else(|| {
                Error::Pieces(format!("piece {}: {def} has no crate row", p.name))
            })?;
            pieces.push(PieceRow {
                name: p.name.clone(),
                def,
                row,
                at: p.at,
            });
        }
        let bytes = installed
            .bytes
            .ok_or_else(|| Error::Pieces("the block-out build added nothing".into()))?;
        (bytes, pieces, installed.report.tag_memory)
    };

    let (bytes, fog_notes) = crate::fog::lay(bytes, template, &req.name, &scenario)?;
    let bytes = crate::sky::lay_clouds(bytes, template, &req.name)?;
    let (bytes, weather_notes) = crate::sky::lay_weather(bytes, template, &req.name)?;

    // The pictures of its ground are the disc's, and its mesh may be.
    let of_the_disc = template.land.is_some() || mesh.is_some_and(|m| m.of_the_disc);
    let bytes = if of_the_disc { placed::marked(&bytes)? } else { bytes };

    // 3. The placements.
    timing::starts(progress::PLACE);
    let (session, placed) = place(template, req, bytes)?;
    let modes = match kind {
        Kind::Multiplayer => template.multiplayer.modes.clone(),
        Kind::Campaign => Vec::new(),
    };
    let timings = run_timings(rows, imported.as_ref(), &floor.report, started);
    let report = Report {
        key,
        version: crate::VERSION,
        name: req.name.clone(),
        title: req.title.clone(),
        kind,
        template: template.name.clone(),
        base: base.map.clone(),
        scenario,
        pieces,
        pieces_tag_memory,
        headroom,
        placed: placed.counts,
        notes: {
            let mut notes = placed.notes;
            notes.extend(mesh_notes);
            notes.extend(template.worn.iter().flat_map(|w| w.notes.iter().map(|n| format!("sky: {n}"))));
            notes.extend(weather_notes);
            notes.extend(fog_notes);
            notes
        },
        structure: structure.as_ref().and_then(|(_, r)| r.clone()),
        imported,
        modes,
        ai: written_ai,
        stage: floor.report,
        timings,
    };
    Ok(Built {
        request: req.clone(),
        base: base.map.clone(),
        description: template.description.clone(),
        session,
        report,
        structure: structure.map(|(d, _)| d),
        mesh: settled,
        worn: template.worn.as_ref().map(|w| w.worn.clone()),
        sky: None,
        fog: template.fog.clone(),
        land: template.land.as_ref().map(crate::ground::Land::recipe).transpose()?,
    })
}

/// A placement of `block` at a world point, nothing else set.
fn at(block: &str, at: [f32; 3], facing: f32) -> Place {
    Place {
        block: block.into(),
        at,
        facing,
        grid: None,
        tag: None,
        each: None,
        step: [0.0; 3],
        floor: false,
        team: None,
        teams: None,
        fields: BTreeMap::new(),
    }
}

/// The names of a netgame equipment entry's four game-type slots
/// (`scenario_layout`'s `NetgameEquipment` fields).
pub(crate) const ITEM_SLOTS: [&str; 4] = ["game type 1", "game type 2", "game type 3", "game type 4"];

/// The recipe that places the template's pieces and spawns for `kind`,
/// from the world origin, every point as the template gives it, over the
/// ground when the template has any.
pub fn recipe(template: &Template, req: &Request) -> Result<Recipe> {
    let mut place = Vec::new();
    for p in &template.crates() {
        let mut x = at("crates", p.at, p.facing);
        x.tag = Some(p.def().tag_path());
        place.push(x);
    }
    match req.kind {
        Kind::Multiplayer => {
            let mp = &template.multiplayer;
            for s in &mp.spawns {
                let mut x = at("starting_locations", template.stood(s.at), s.facing);
                x.team = s.team;
                place.push(x);
            }
            for f in &mp.flags {
                let mut x = at("netgame_flags", template.stood(f.at), f.facing);
                x.team = f.team;
                x.fields
                    .insert("type".into(), serde_json::json!(f.flag_type()));
                if let Some(rules) = f.rules {
                    x.fields.insert("flags".into(), serde_json::json!(rules));
                }
                place.push(x);
            }
            for it in &mp.items {
                let (_, path) = it.key()?;
                let mut x = at("netgame_equipment", template.stood(it.at), it.facing);
                x.tag = Some(path.to_owned());
                // The four game-type slots hold 12 (every engine): an entry
                // is a copy of the base's first, whose slots name another
                // engine (`map::scenario_layout::game_types::slot_matches`).
                let games = it.games.unwrap_or([i64::from(game_types::ALL); 4]);
                for (slot, game) in ITEM_SLOTS.into_iter().zip(games) {
                    x.fields.insert(slot.into(), serde_json::json!(game));
                }
                if let Some(secs) = it.respawn {
                    x.fields.insert("respawn time".into(), serde_json::json!(secs));
                }
                place.push(x);
            }
        }
        Kind::Campaign => {
            let s = &template.campaign.start;
            place.push(at("starting_locations", template.stood(s.at), s.facing));
        }
    }
    let r = Recipe {
        name: "new-map".into(),
        title: template.title.clone(),
        purpose: template.description.clone(),
        base: req.name.clone(),
        fidelity: Fidelity::Full,
        builder: Builder::Placements,
        note: None,
        variant: "slayer".into(),
        anchor: Anchor {
            from: None,
            index: 0,
            at: Some([0.0; 3]),
            facing: Some(0.0),
        },
        clear: Blocks::All("all".into()),
        allow_growth: true,
        set: Vec::new(),
        place,
        stand: Vec::new(),
        expect: Vec::new(),
    };
    r.validate().map_err(|e| Error::Place(e.to_string()))?;
    Ok(r)
}

/// The starting-equipment entry a multiplayer map of `template` has, for
/// every game type: the collections it starts a player with, by their ids in
/// the map `sc` is of, or none of them when the game type's own loadout is
/// used (the spawn pass needs a matching entry before it looks at that).
/// `None` when the template asks for neither. The references it does not use
/// are null, the reserved sixth too (scnr.txt, starting_equipment).
fn starting_equipment(template: &Template, sc: &scenario_edit::Scenario) -> Result<Option<Vec<u8>>> {
    let mp = &template.multiplayer;
    let starts = mp.starts()?;
    if starts.is_empty() && !mp.variant_loadout {
        return Ok(None);
    }
    let def = map::scenario_layout::block(scenario_edit::BlockKind::StartingEquipment);
    let mut row = vec![0; def.stride as usize];
    for slot in 0..game_types::SLOT_COUNT {
        let at = game_types::ITEM_SLOTS as usize + slot * 2;
        row[at..at + 2].copy_from_slice(&game_types::ALL.to_le_bytes());
    }
    row[0x3c..0x6c].fill(0xff);
    for (k, key) in starts.iter().enumerate() {
        let id = sc
            .tags
            .iter()
            .filter(|(_, t)| t.group == key.group && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&key.path)))
            .map(|(id, _)| id.0)
            .min()
            .ok_or_else(|| Error::Place(format!("the built map has no itmc:{}", key.path)))?;
        let at = 0x3c + 8 * k;
        row[at..at + 4].copy_from_slice(&u32::from_be_bytes(key.group.0).to_le_bytes());
        row[at + 4..at + 8].copy_from_slice(&id.to_le_bytes());
    }
    Ok(Some(row))
}

/// Opens `bytes` (the floor with its pieces) as a new map and places the
/// recipe through the session. Every tag the template names must be in
/// the map by its exact path, and the scenario read back must hold what
/// the kind needs.
pub fn place(template: &Template, req: &Request, bytes: Vec<u8>) -> Result<(Session, recipe::Built)> {
    let source = scenario_edit::MapSource {
        path: PathBuf::from(format!("{}.map", req.name)),
        region: None,
        store: None,
        bytes: Some(Arc::from(bytes)),
        shared: req.shared.clone(),
    };
    let mut s = Session::new();
    s.build_scenes = false;
    s.open_derived(source, &req.name, None, "")
        .map_err(|e| Error::Place(format!("opening the built map: {e}")))?;
    let sc = s
        .scenario()
        .ok_or_else(|| Error::Place("the built map has no scenario".into()))?;
    let held = |group: [u8; 4], path: &str| {
        sc.tags
            .values()
            .any(|t| t.group.0 == group && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path)))
    };
    let mut named: Vec<([u8; 4], String)> = template
        .crates()
        .iter()
        .map(|p| (*b"bloc", p.def().tag_path()))
        .collect();
    if req.kind == Kind::Multiplayer {
        for it in &template.multiplayer.items {
            let (g, p) = it.key()?;
            named.push((g, p.to_owned()));
        }
    }
    for k in template.kept(req.kind)? {
        named.push((k.group.0, k.path));
    }
    if let Some((g, p)) = named.iter().find(|(g, p)| !held(*g, p)) {
        return Err(Error::Place(format!(
            "the built map has no {}:{p}",
            String::from_utf8_lossy(g)
        )));
    }
    let r = recipe(template, req)?;
    let mut placed = recipe::build(&mut s, &r).map_err(|e| Error::Place(e.to_string()))?;
    let start = match (req.kind, s.scenario()) {
        (Kind::Multiplayer, Some(sc)) => starting_equipment(template, sc)?,
        _ => None,
    };
    if let Some(row) = start {
        // The recipe clears the base map's entries. Add our own after it.
        let kind = scenario_edit::BlockKind::StartingEquipment;
        s.apply(scenario_edit::Command::add(kind, row))
            .map_err(|e| Error::Place(format!("starting equipment: {e}")))?;
        placed.counts.insert(kind.name().into(), 1);
        placed.done.push(match template.multiplayer.starts_with.as_slice() {
            [] => "starting equipment from the game variant".into(),
            with => format!("starting equipment: {}", with.join(", ")),
        });
    }
    let sc = s
        .scenario()
        .ok_or_else(|| Error::Place("the built map has no scenario".into()))?;
    check(template, req.kind, sc)?;
    Ok((s, placed))
}

/// The scenario holds what `kind` needs: every claimed mode's placements
/// and the equipment for a multiplayer map ([`Census`]); one start and one
/// crate a piece for both.
pub fn check(template: &Template, kind: Kind, sc: &scenario_edit::Scenario) -> Result<()> {
    use scenario_edit::BlockKind;
    let crates = sc.block(BlockKind::Crates).len();
    let wanted = template.crates().len();
    if crates != wanted {
        return Err(Error::Coverage(format!(
            "{crates} crates for {wanted} pieces"
        )));
    }
    let starts = sc.block(BlockKind::StartingLocations).len();
    match kind {
        Kind::Multiplayer => {
            let mp = &template.multiplayer;
            if let Some(row) = starting_equipment(template, sc)? {
                let block = sc.block(BlockKind::StartingEquipment);
                if block.len() != 1 || block.entry(0) != Some(row.as_slice()) {
                    return Err(Error::Coverage(
                        "expected one starting-equipment entry, as the template starts its players".into(),
                    ));
                }
            }
            if starts != mp.spawns.len() {
                return Err(Error::Coverage(format!(
                    "{starts} starting locations for {} spawns",
                    mp.spawns.len()
                )));
            }
            Census::read(sc)?
                .covers(&mp.modes)
                .map_err(Error::Coverage)
        }
        Kind::Campaign if starts == 1 => Ok(()),
        Kind::Campaign => Err(Error::Coverage(format!(
            "{starts} starting locations; a campaign map has the player's one"
        ))),
    }
}

/// Writes `built` as a new map's package, `<data>/maps/<name>/`: the map
/// with its pieces as the first layer, the placements as the second
/// (`scenario_edit::package::save_package` with `derived`), and
/// `report.json`. A multiplayer map lists as its base's entry gives it
/// (`[list] base`). A data directory in a Git checkout is refused, and so is
/// an existing package of the name, but with `replace`: that one is then kept
/// aside with all that goes by its name ([`crate::replaced`]), and nothing of
/// it is in the new map.
pub fn write(built: &Built, data_root: &Path, replace: bool) -> Result<Written> {
    not_in_git(data_root)?;
    let name = &built.request.name;
    let replaced = if replace { replaced::put_aside(data_root, name)? } else { None };
    match write_over(built, data_root, false) {
        Ok(written) => {
            replaced::trim(data_root, name);
            Ok(Written { replaced, ..written })
        }
        Err(why) => {
            if let Some(id) = replaced {
                replaced::undo(data_root, name, id).map_err(|e| Error::Package(format!("{why}. And {e}")))?;
            }
            Err(why)
        }
    }
}

fn not_in_git(data_root: &Path) -> Result<()> {
    let Some(repo) = git_checkout(data_root) else { return Ok(()) };
    Err(Error::Package(format!(
        "{} is in the Git checkout {}; new maps go to the user's data directory",
        data_root.display(),
        repo.display()
    )))
}

/// Writes the package of `built`. One that is there needs `again` and is
/// written over, which leaves what else is in it.
fn write_over(built: &Built, data_root: &Path, again: bool) -> Result<Written> {
    not_in_git(data_root)?;
    let req = &built.request;
    let maps = content::store::maps_dir(data_root);
    let form = PackageForm {
        name: req.title.clone(),
        description: built.description.clone(),
        dir: req.name.clone(),
        // A map made here is the user's own: the game lists it under
        // Custom Maps (docs/extensions/game/map-select.md).
        tool: Some(content::manifest::STUDIO_TOOL.to_owned()),
        space: req.space.clone(),
        ..PackageForm::default()
    };
    let s = &built.session;
    let (Some(source), Some(sc)) = (s.source(), s.scenario()) else {
        return Err(Error::Package("the built map is not open".into()));
    };
    let saved = scenario_edit::package::save_package(
        &maps,
        &req.name,
        source,
        sc,
        &form,
        again.then_some(form.dir.as_str()),
        true,
    )
    .map_err(|e| Error::Package(e.to_string()))?;
    let io = |e: std::io::Error| Error::Package(format!("{}: {e}", saved.dir.display()));
    if req.kind == Kind::Multiplayer {
        let mut m = saved.manifest.clone();
        m.list = Some(ListInfo {
            base: Some(built.base.clone()),
            sort: None,
            name: BTreeMap::new(),
            description: BTreeMap::new(),
        });
        content::store::write_atomic(&saved.dir.join(MANIFEST_FILE), m.to_toml().as_bytes())
            .map_err(io)?;
    }
    let mut report = serde_json::to_value(&built.report)
        .map_err(|e| Error::Package(format!("the report: {e}")))?;
    if again {
        replaced::still(data_root, &req.name, &mut report);
    }
    let report = serde_json::to_vec_pretty(&report)
        .map_err(|e| Error::Package(format!("the report: {e}")))?;
    content::store::write_atomic(&saved.dir.join("report.json"), &report).map_err(io)?;
    if let Some(doc) = &built.structure {
        let yaml = doc
            .to_yaml()
            .map_err(|e| Error::Package(format!("blockout.yaml: {e}")))?;
        let at = saved.dir.join("sources").join(&req.name).join(BLOCKOUT_FILE);
        content::store::write_atomic(&at, yaml.as_bytes()).map_err(io)?;
    }
    let sources = saved.dir.join("sources").join(&req.name);
    if let Some(mesh) = &built.mesh {
        keep_mesh(&sources, mesh, &mesh.source()?, &io)?;
    } else {
        // A mesh left by an earlier build of the package is not this map's.
        for file in [structure_import::doc::FILE, structure_import::doc::MESH, structure_import::doc::MESH_GLTF] {
            remove_if_there(&sources.join(file)).map_err(io)?;
        }
    }
    crate::sky::keep(&sources, built.worn.as_ref()).map_err(io)?;
    if let Some(sky) = &built.sky {
        crate::sky::write(&sources, sky).map_err(io)?;
    }
    let fog = crate::fog::doc_of(&req.name, &built.report.scenario, built.fog.as_ref());
    crate::fog::write(&sources, fog.as_ref())?;
    crate::fog::keep_built(&sources, fog.as_ref())?;
    // A map built from its template has none of the placements the last had.
    crate::plants::write(&sources, None)?;
    let land = built.land.clone().map(crate::ground::Recipe::as_made);
    crate::ground::keep(&sources, land.as_ref()).map_err(io)?;
    crate::ground::keep_built(&sources, land.as_ref()).map_err(io)?;
    // Nor are the structures that stood in it ([`write_again`] keeps them).
    remove_if_there(&sources.join(structure_pack::placed::FILE)).map_err(io)?;
    crate::made::write(&sources, &Default::default())?;
    Ok(Written {
        name: req.name.clone(),
        kind: req.kind,
        dir: saved.dir.clone(),
        map_id: saved.id.to_string(),
        scenario: built.report.scenario.clone(),
        replaced: None,
        before: None,
        timings: built.report.timings.clone(),
    })
}

/// The note [`restructure`] adds to `report.json`.
pub const RESTRUCTURED: &str = "structure replaced; the scenario kept";

/// What a rebuild changes of a map ([`rebuild`]).
#[derive(Default)]
struct Change<'a> {
    /// A new mesh in place of the structure the package keeps.
    mesh: Option<&'a Mesh>,
    /// The structures of the pack that stand in it from here on.
    placed: Option<&'a Placements>,
    /// Asked once all is built and nothing is written: no leaves the package
    /// as it was.
    go: Option<&'a dyn Fn() -> bool>,
}

/// Stands exactly the structures of `placed` in package `name`, a map
/// [`write`] made (docs/apps/studio/structure-pack.md, "In a level"): its
/// own mesh or brushes and the structures, read from the player's pack, are
/// built as one structure BSP, and the scenario stays but for what the
/// structures bring. The package keeps which and where, never the geometry,
/// and the built map has the mark of what comes from the player's disc.
pub fn place_structures(
    data_root: &Path,
    name: &str,
    placed: &Placements,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
) -> Result<Written> {
    rebuild(data_root, name, Change { placed: Some(placed), ..Change::default() }, &Whole::new(disc))
}

/// [`place_structures`], which asks `go` once the map is built and before
/// anything of the package is written. On no it is [`Error::Stopped`] and the
/// package is as it was, for an editor whose user has changed the map since.
pub fn place_structures_if(
    data_root: &Path,
    name: &str,
    placed: &Placements,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    go: &dyn Fn() -> bool,
) -> Result<Written> {
    rebuild(data_root, name, Change { placed: Some(placed), go: Some(go), ..Change::default() }, &Whole::new(disc))
}

/// Builds package `name`, a map [`write`] made, again from what it keeps now:
/// its ground, its brushes or its mesh, and its sky. The scenario stays as it
/// is saved.
pub fn build_again(
    data_root: &Path,
    name: &str,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
) -> Result<Written> {
    rebuild(data_root, name, Change::default(), &Whole::new(disc))
}

/// [`build_again`], or [`place_structures`] with `placed`, over any disc.
pub fn rebuild_from<D: Disc>(
    data_root: &Path,
    name: &str,
    placed: Option<&Placements>,
    disc: &D,
) -> Result<Written> {
    rebuild(data_root, name, Change { placed, ..Change::default() }, disc)
}

/// What the build of package `name` in `dir` said of itself.
pub(crate) fn own_report(dir: &Path, name: &str) -> Result<serde_json::Value> {
    let at = dir.join("report.json");
    let bytes = hostfs::read(&at).map_err(|e| Error::Package(format!("{}: {e}", at.display())))?;
    serde_json::from_slice(&bytes).map_err(|e| Error::Package(format!("{name}'s report: {e}")))
}

/// What is solid in the built map of package `name` besides its ground, for a
/// game that has the ground as live patches from here on. `brushes` are those
/// it was built with, when they have changed since. The surfaces' materials
/// are numbered as in the built map.
pub fn solid_besides_ground(
    data_root: &Path,
    name: &str,
    brushes: Option<blockout_build::Document>,
) -> Result<tags::collision::Bsp> {
    let dir = content::store::maps_dir(data_root).join(name);
    let sources = dir.join("sources").join(name);
    let recipe = crate::ground::read_built(&sources)
        .ok_or_else(|| Error::Ground(format!("{name} has no ground built in it")))?;
    let report = own_report(&dir, name)?;
    let (_, mut template) = own_template(&dir, name, &report)?;
    if let Some(doc) = brushes {
        template = template.with_structure(doc);
    }
    // A sheet that was taken away since still stands in the built map.
    let template = template.with_land(Some(recipe.clone()));
    let mesh = load_mesh(&dir, name)?;
    let own = own_structure(mesh.as_ref(), &template)?;
    let (own_scene, options) = match own {
        Own::Mesh(mesh) => (Some(mesh.scene), mesh.options),
        Own::Brushes(built) => {
            (Some(structure_import::join::of_brushed(&built.brushed)), structure_import::Options::default())
        }
        Own::Ground => (None, structure_import::Options::default()),
    };
    let gone = crate::ground::gone(&recipe)?;
    let (mut scene, options) = gone.under(own_scene.as_ref().map(|scene| (scene, &options)))?;
    let placed = load_placed(&dir, name)?;
    let structures = placed::read_all(data_root, &placed)?;
    if !structures.is_empty() {
        scene = placed::stand_in(data_root, scene, &options, &placed, &structures)?;
    }
    let scene = crate::made::read(&sources)?.stand_in(scene, &options)?;
    // Every material by its own name: what it is drawn with does not matter.
    let named = |name: &str| Some(TagKey::new(FourCC(*b"shad"), name));
    let built = structure_import::build(&scene, &options, &named).map_err(|e| Error::Structure(e.to_string()))?;
    Ok(built.brushed.collision)
}

/// Writes `built` over the package it was built from, which keeps all it has:
/// its buildings, its water, its plan, the structures that stand in it and
/// the faces made by hand. Nothing is written when the pack does not have them. They are
/// the package's before they are built, so a build that fails loses none of
/// them and the next one stands them.
pub fn write_again(
    built: &Built,
    data_root: &Path,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
) -> Result<Written> {
    let name = &built.request.name;
    let dir = content::store::maps_dir(data_root).join(name);
    let placed = load_placed(&dir, name)?;
    let made = crate::made::read(&dir.join("sources").join(name))?;
    placed::read_all(data_root, &placed)?;
    let written = write_over(built, data_root, true)?;
    if placed.placed.is_empty() && made.is_empty() {
        return Ok(written);
    }
    placed::keep_placed(&written.dir, name, &placed)?;
    crate::made::write(&written.dir.join("sources").join(name), &made)?;
    rebuild(data_root, name, Change::default(), &Whole::new(disc))
}

/// Replaces the structure of package `name` under `<data>/maps/`, a map
/// [`write`] made, with `mesh`, and keeps its scenario as the user left it:
/// every placement, palette, script and name.
///
/// The package's map with its edits applied is the source and the base
/// (`content_kit::stage::map::rebuild_over`); `disc` reads the shared
/// caches by file stem, as in [`build`]. The layout is the lit layout of
/// the template `report.json` names, with the mood of
/// `sources/<name>/blockout.yaml` when the package keeps one. The new map
/// is the package's first layer and its edit layer is empty (the edits are
/// in the map); the package's name, list entry, packs and image stay.
/// A sky document in the package ([`crate::sky`]) is worn in place of the
/// template's sky and light.
/// The mesh's source (`sources/<name>/structure.glb`, or
/// `structure.gltf`) and `structure.yaml` are written, and
/// `report.json` gets the import report as `imported`, `structure` null,
/// the new build's `stage` report, and the note [`RESTRUCTURED`]. A
/// package with no `report.json`, or not a derived map, is
/// [`Error::Package`]. The structures placed in the map stand in the new
/// structure too.
pub fn restructure(
    data_root: &Path,
    name: &str,
    mesh: &Mesh,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
) -> Result<Written> {
    rebuild(data_root, name, Change { mesh: Some(mesh), ..Change::default() }, &Whole::new(disc))
}

/// The folder of the tags of the level `name` under `<data>/maps/`, as its
/// package keeps it.
pub fn own_space(data_root: &Path, name: &str) -> Option<String> {
    let at = content::store::maps_dir(data_root).join(name).join(content::manifest::MANIFEST_FILE);
    let text = hostfs::read_to_string(at).ok()?;
    content::Manifest::from_toml(&text).ok()?.package.space
}

/// What package `name` in `dir` was made from, by its `report`: the template,
/// with the brushes and the ground the package keeps, and no sky yet.
pub(crate) fn own_template(dir: &Path, name: &str, report: &serde_json::Value) -> Result<(Kind, Template)> {
    let kind = Kind::parse(report["kind"].as_str().unwrap_or("multiplayer"))?;
    let template = Template::named(report["template"].as_str().unwrap_or("courtyard"))?;
    let sources = dir.join("sources").join(name);
    let template = template.with_land(crate::ground::read(&sources)?);
    let blockout_at = sources.join(BLOCKOUT_FILE);
    let Ok(text) = hostfs::read_to_string(&blockout_at) else { return Ok((kind, template)) };
    let doc = blockout_build::Document::parse(&text)
        .map_err(|e| Error::Package(format!("{}: {e}", blockout_at.display())))?;
    Ok((kind, template.with_structure(doc)))
}

/// Where a build of package `name` in `dir` takes its sky's fog
/// ([`Template::eye`]); `None` when the package is no map [`write`] made, so
/// no build puts it under a sky of its own.
pub fn own_eye(dir: &Path, name: &str) -> Option<[f32; 3]> {
    let report = serde_json::from_slice(&hostfs::read(dir.join("report.json")).ok()?).ok()?;
    let (kind, template) = own_template(dir, name, &report).ok()?;
    Some(template.eye(kind))
}

fn rebuild<D: Disc>(
    data_root: &Path,
    name: &str,
    change: Change,
    disc: &D,
) -> Result<Written> {
    let started = timeline::host_clock::Instant::now();
    not_in_git(data_root)?;
    let maps = content::store::maps_dir(data_root);
    let pkg = |e: &dyn std::fmt::Display| Error::Package(format!("{name}: {e}"));
    let lib = content::Library::open(&maps);
    let package = lib
        .packages()
        .iter()
        .find(|p| p.dir_name() == name)
        .cloned()
        .ok_or_else(|| Error::Package(format!("no valid package {name} in {}", maps.display())))?;
    if !package.manifest.base.derived {
        return Err(Error::Package(format!(
            "{name} edits the disc's {}; only a map made by map.new has its structure replaced",
            package.manifest.base.map
        )));
    }
    let report_at = package.dir.join("report.json");
    let mut report: serde_json::Value = hostfs::read(&report_at)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(serde_json::Value::is_object)
        .ok_or_else(|| {
            Error::Package(format!(
                "{}: no report.json; only a map made by map.new has its structure replaced",
                package.dir.display()
            ))
        })?;
    let (kind, template) = own_template(&package.dir, name, &report)?;
    let eye = template.eye(kind);
    let worn = crate::sky::from_package(&package.dir.join("sources").join(name), eye)?;
    let (mut template, _) = template.with_sky(worn).prepared_from(kind, disc)?;
    template.space.clone_from(&package.manifest.package.space);
    template.fog = crate::fog::read(&package.dir.join("sources").join(name))?;
    let plants = crate::plants::read(&package.dir.join("sources").join(name))?;
    let made = crate::made::read(&package.dir.join("sources").join(name))?;
    template.cut_sky(kind, name, disc)?;
    let mut rows = Vec::new();
    timing::add(&mut rows, "prepare", started.elapsed().as_secs_f32(), 1);
    let ground = template.ground_ready()?;

    let had = load_placed(&package.dir, name)?;
    let mut standing = change.placed.unwrap_or(&had).clone();
    let structures = placed::read_all(data_root, &standing)?;
    let loaded = match change.mesh {
        Some(_) => None,
        None => load_mesh(&package.dir, name)?,
    };
    let own = own_structure(change.mesh.or(loaded.as_ref()), &template)?;

    let reading = timeline::host_clock::Instant::now();
    // The package's map as the user left it: the derived map's layers need
    // no disc map.
    let mut none: &[u8] = &[];
    let resolved = lib.resolve_package(&package, &mut none).map_err(|e| pkg(&e))?;
    let mut none: &[u8] = &[];
    let bytes = resolved.read_all(&mut none).map_err(|e| pkg(&e))?;
    let mut text = Vec::new();
    text.extend_from_slice(&crate::VERSION.to_le_bytes());
    text.extend_from_slice(&content_kit::stage::version().to_le_bytes());
    text.extend_from_slice(&bytes);
    // The source the package keeps, made once: the key and the package share it.
    text.extend_from_slice(template.worn.as_ref().map_or("", |w| w.worn.key.as_str()).as_bytes());
    text.extend_from_slice(fog_key(&template).as_bytes());
    if let Some(plants) = &plants {
        text.extend_from_slice(plants.to_toml().map_err(|e| pkg(&e))?.as_bytes());
    }
    let kept = match &own {
        Own::Mesh(mesh) => Some(mesh.source()?),
        Own::Brushes(_) | Own::Ground => None,
    };
    if let Some(land) = &template.land {
        text.extend_from_slice(land.recipe()?.text().map_err(|e| pkg(&e))?.as_bytes());
    }
    match &own {
        Own::Mesh(mesh) => {
            text.extend_from_slice(kept.as_deref().unwrap_or_default());
            text.extend_from_slice(format!("{:?}", mesh.options).as_bytes());
        }
        Own::Brushes(_) => {
            let doc = template.structure.as_ref().map(blockout_build::build::key).transpose();
            let doc = doc.map_err(|e| Error::Structure(e.to_string()))?.unwrap_or_default();
            text.extend_from_slice(doc.as_bytes());
        }
        Own::Ground => {}
    }
    text.extend_from_slice(standing.to_toml().as_bytes());
    for structure in &structures {
        text.extend_from_slice(&structure.encode());
    }
    if !made.is_empty() {
        text.extend_from_slice(&serde_json::to_vec(&made).map_err(|e| pkg(&e))?);
    }
    let key = tags::repo::hex(&tags::repo::sha256(&text));
    drop(text);

    let schema = Schema::builtin();
    let caches = caches_of(disc).into_iter().map(|(stem, file, f)| (stem, file, Either::Disc(f))).collect();
    let mut shared = shared_from(schema, caches)?;
    let map = Map::from_reader(Either::Held(Cursor::new(bytes))).map_err(|e| pkg(&e))?;
    let mut src = read_saved(map, &mut shared)?;
    let base = Base::from_map(&mut src, name)?;
    timing::add(&mut rows, "base", reading.elapsed().as_secs_f32(), 1);
    let keys = Keys::new(&base.scenario.path);
    // A material named for a shader of the last import (an exported level
    // names them so) takes the file's picture: that shader goes with the
    // old structure.
    let hidden = content_kit::stage::map::rebuild_hidden(&keys, &base.keys);
    let import = |scene: &structure_import::Scene, options: &structure_import::Options| {
        structure_import::build(scene, options, &|n| shader_among(&base, n, &hidden))
            .map_err(|e| Error::Structure(e.to_string()))
    };
    let (own_scene, options) = match &own {
        Own::Mesh(mesh) => (Some(mesh.scene.clone()), mesh.options.clone()),
        Own::Brushes(built) => {
            let scenes = !structures.is_empty() || ground.is_some() || !made.is_empty();
            let scene = scenes.then(|| structure_import::join::of_brushed(&built.brushed));
            (scene, structure_import::Options::default())
        }
        Own::Ground => (None, structure_import::Options::default()),
    };
    let (own_scene, options) = match ground {
        Some(ground) => {
            let (scene, options) = ground.under(own_scene.as_ref().map(|scene| (scene, &options)))?;
            (Some(scene), options)
        }
        None => (own_scene, options),
    };
    let (mut brushed, imported) = match (own_scene, &own) {
        (Some(scene), _) => {
            let scene = if structures.is_empty() {
                scene
            } else {
                placed::stand_in(data_root, scene, &options, &standing, &structures)?
            };
            let scene = made.stand_in(scene, &options)?;
            if standing.has_whole_or_part() {
                timing::timed(&mut rows, "count", || crate::takes::refuse_too_much(&scene, &options))?;
            }
            let built = import(&scene, &options)?;
            (built.brushed, Some(built.report))
        }
        // The last structure is gone: the brushes as the block-out has them.
        (None, Own::Brushes(built)) => (built.brushed.clone(), None),
        (None, Own::Mesh(_) | Own::Ground) => unreachable!("a mesh and a ground have their scenes"),
    };
    if let Some(ground) = ground {
        let to_sun = template.to_sun()?;
        timing::timed(&mut rows, "dress", || ground.dress(&mut brushed, to_sun))?;
    }
    let facts = Facts::read_for(&mut src, &base.globals, template.common(kind).biped)?;
    let layout = template.lit_layout(facts.player)?;
    let project = Project {
        name: name.to_owned(),
        mode: "fresh".into(),
        base: report["base"].as_str().unwrap_or(&base.map).to_owned(),
        scenario: base.scenario.path.clone(),
        kits: vec!["new-map".into()],
    };
    let floor = content_kit::stage::map::rebuild_over(
        &mut src,
        &base,
        &project,
        Rebuild {
            layout,
            facts,
            keys,
            key,
            brushed,
            sky: None,
        },
    )?;
    let timings = run_timings(rows, imported.as_ref(), &floor.report, started);

    let mesh_is = matches!(&own, Own::Mesh(mesh) if mesh.of_the_disc);
    let of_the_disc = !structures.is_empty() || template.land.is_some() || mesh_is || made.of_the_disc;
    let (floor_bytes, fog_notes) = crate::fog::lay(floor.bytes, &template, name, &base.scenario.path)?;
    let floor_bytes = crate::sky::lay_clouds(floor_bytes, &template, name)?;
    let (floor_bytes, plant_notes) = crate::plants::lay(floor_bytes, plants.as_ref())?;
    let (floor_bytes, weather_notes) = crate::sky::lay_weather(floor_bytes, &template, name)?;
    let floor_bytes = if of_the_disc { placed::marked(&floor_bytes)? } else { floor_bytes };

    timing::starts(progress::PLACE);
    // The package saved in place: the new map its first layer, and what the
    // structures bring its only edits.
    let source = scenario_edit::MapSource {
        path: PathBuf::from(format!("{name}.map")),
        region: None,
        store: None,
        bytes: Some(Arc::from(floor_bytes)),
        shared: None,
    };
    let mut s = Session::new();
    s.build_scenes = false;
    s.set_data_root(data_root);
    s.open_derived(source, name, Some(name.to_owned()), "")
        .map_err(|e| Error::Package(format!("opening the rebuilt map: {e}")))?;
    let mut stands = placed::Report {
        structures: structures.len(),
        triangles: structures.iter().map(|p| p.faces.len()).sum(),
        ..placed::Report::default()
    };
    // A map just made anew has no such report, and nothing they brought.
    let before = if report["placed_structures"].is_null() { Placements::default() } else { had };
    placed::bring(&mut s, &before, &mut standing, &structures, &mut stands)?;
    if change.go.is_some_and(|go| !go()) {
        return Err(Error::Stopped);
    }
    let copy = change.mesh.map(|_| replaced::keep_copy(data_root, name, &mut report)).transpose()?;
    let saved = s
        .rewrite_package()
        .map_err(|e| Error::Package(e.to_string()))?;

    let io = |e: std::io::Error| Error::Package(format!("{}: {e}", saved.dir.display()));
    let sources = saved.dir.join("sources").join(name);
    crate::sky::keep(&sources, template.worn.as_ref().map(|w| &w.worn)).map_err(io)?;
    let land = template.land.as_ref().map(crate::ground::Land::recipe).transpose()?;
    crate::ground::keep_built(&sources, land.as_ref()).map_err(io)?;
    let fog = crate::fog::doc_of(name, &base.scenario.path, template.fog.as_ref());
    crate::fog::keep_built(&sources, fog.as_ref())?;
    if let (Some(mesh), Some(kept)) = (change.mesh, &kept) {
        keep_mesh(&sources, mesh, kept, &io)?;
    }
    placed::keep_placed(&saved.dir, name, &standing)?;

    let json = |e: serde_json::Error| Error::Package(format!("the report: {e}"));
    report["imported"] = serde_json::to_value(&imported).map_err(json)?;
    report["structure"] = match &own {
        Own::Brushes(built) => serde_json::to_value(&built.report).map_err(json)?,
        Own::Mesh(_) | Own::Ground => serde_json::Value::Null,
    };
    report["placed_structures"] = serde_json::to_value(&stands).map_err(json)?;
    report["stage"] = serde_json::to_value(&floor.report).map_err(json)?;
    report["timings"] = serde_json::to_value(&timings).map_err(json)?;
    if !report["notes"].is_array() {
        report["notes"] = serde_json::json!([]);
    }
    if let Some(notes) = report["notes"].as_array_mut()
    {
        if change.mesh.is_some() {
            notes.push(RESTRUCTURED.into());
        }
        let again = ["sky: ", "ground: ", crate::fog::SAID, crate::plants::SAID];
        notes.retain(|n| !n.as_str().is_some_and(|n| again.iter().any(|a| n.starts_with(a))));
        notes.extend(weather_notes.into_iter().chain(fog_notes).chain(plant_notes).map(serde_json::Value::from));
        notes.extend(ground.map(|g| serde_json::Value::from(g.note())));
        notes.extend(template.worn.iter().flat_map(|w| w.notes.iter().map(|n| serde_json::Value::from(format!("sky: {n}")))));
    }
    let out = serde_json::to_vec_pretty(&report)
        .map_err(|e| Error::Package(format!("the report: {e}")))?;
    content::store::write_atomic(&saved.dir.join("report.json"), &out).map_err(io)?;
    if copy.is_some() {
        replaced::trim(data_root, name);
    }
    Ok(Written {
        name: name.to_owned(),
        kind,
        dir: saved.dir.clone(),
        map_id: saved.id.to_string(),
        scenario: base.scenario.path.clone(),
        replaced: None,
        before: copy,
        timings,
    })
}

/// The structure a map has of its own.
pub(crate) enum Own {
    Mesh(Mesh),
    Brushes(Box<blockout_build::Built>),
    /// Nothing but its ground.
    Ground,
}

pub(crate) fn own_structure(mesh: Option<&Mesh>, template: &Template) -> Result<Own> {
    if let Some(mesh) = mesh {
        return Ok(Own::Mesh(mesh.clone()));
    }
    let Some(doc) = template.structure.as_ref().filter(|d| d.has_structure()) else {
        if template.land.is_some() {
            return Ok(Own::Ground);
        }
        let why = "the map has no ground, no brushes and no mesh of its own to stand a structure in";
        return Err(Error::Structure(why.into()));
    };
    let starter = blockout_build::Starter::builtin().map_err(|e| Error::Structure(e.to_string()))?;
    let built = blockout_build::build(doc, &starter).map_err(|e| Error::Structure(e.to_string()))?;
    Ok(Own::Brushes(Box::new(built)))
}

/// The rows of a build's `timings`: its own, the import's, the stage's, then
/// `total`, the wall time since `started`.
fn run_timings(
    own: Vec<Timing>,
    imported: Option<&structure_import::Report>,
    stage: &StageReport,
    started: timeline::host_clock::Instant,
) -> Vec<Timing> {
    let mut rows = own;
    rows.extend(imported.into_iter().flat_map(|r| r.timings.iter().cloned()));
    rows.extend(stage.timings.iter().cloned());
    timing::add(&mut rows, "total", started.elapsed().as_secs_f32(), 1);
    rows
}

/// The map of package `name` under `<data>/maps/` with its saved edits
/// applied: what [`restructure`] rebuilds. A derived map's layers need no
/// disc map.
pub fn package_map(data_root: &Path, name: &str) -> Result<Vec<u8>> {
    let maps = content::store::maps_dir(data_root);
    let lib = content::Library::open(&maps);
    let package = lib
        .packages()
        .iter()
        .find(|p| p.dir_name() == name)
        .cloned()
        .ok_or_else(|| Error::Package(format!("no valid package {name} in {}", maps.display())))?;
    let pkg = |e: &dyn std::fmt::Display| Error::Package(format!("{name}: {e}"));
    let mut none: &[u8] = &[];
    let resolved = lib.resolve_package(&package, &mut none).map_err(|e| pkg(&e))?;
    let mut none: &[u8] = &[];
    resolved.read_all(&mut none).map_err(|e| pkg(&e))
}

/// The shader of `base` a material of an imported mesh names: the `shad` tag
/// whose path equals `name` ignoring case, `/` read as `\`; else the one
/// whose last path segment equals it, when exactly one does; else `None`.
pub fn shader_of(base: &Base, name: &str) -> Option<TagKey> {
    shader_among(base, name, &HashSet::new())
}

/// [`shader_of`] over the shaders of `base` not in `hidden`: a rebuild
/// hides the shaders of the map's last import, which the new structure
/// cannot name ([`restructure`]).
fn shader_among(base: &Base, name: &str, hidden: &HashSet<TagKey>) -> Option<TagKey> {
    let want = name.replace('/', "\\").to_ascii_lowercase();
    let shaders = || {
        base.keys
            .iter()
            .filter(|k| k.group == FourCC(*b"shad") && !hidden.contains(*k))
    };
    if let Some(k) = shaders().find(|k| k.path.to_ascii_lowercase() == want) {
        return Some(k.clone());
    }
    let mut leaves = shaders().filter(|k| {
        k.path
            .rsplit('\\')
            .next()
            .is_some_and(|leaf| leaf.eq_ignore_ascii_case(&want))
    });
    let first = leaves.next()?;
    leaves.next().is_none().then(|| first.clone())
}

/// The mesh a package keeps for map `name`: `Ok(None)` when
/// `sources/<name>/structure.yaml` is absent; else the record read, its
/// `file` read beside it, and the options and origin the record holds.
pub fn load_mesh(package_dir: &Path, name: &str) -> Result<Option<Mesh>> {
    let dir = package_dir.join("sources").join(name);
    let yaml_at = dir.join(structure_import::doc::FILE);
    let yaml = match hostfs::read_to_string(&yaml_at) {
        Ok(y) => y,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::Structure(format!("{}: {e}", yaml_at.display()))),
    };
    let fail = |at: &Path, e: &dyn std::fmt::Display| Error::Structure(format!("{}: {e}", at.display()));
    let doc = structure_import::doc::Document::parse(&yaml).map_err(|e| fail(&yaml_at, &e))?;
    let options = doc.options().map_err(|e| fail(&yaml_at, &e))?;
    let mesh_at = dir.join(&doc.file);
    let bytes = hostfs::read(&mesh_at).map_err(|e| fail(&mesh_at, &e))?;
    let (scene, alone) = structure_import::gltf::read_whole(&bytes, Some(&dir)).map_err(|e| fail(&mesh_at, &e))?;
    Ok(Some(Mesh {
        scene,
        options,
        origin: doc.origin,
        of_the_disc: disc_mark::holds(&bytes),
        kept: alone.then(|| Arc::from(bytes)),
    }))
}

#[cfg(test)]
#[path = "mesh_tests.rs"]
mod mesh_tests;
