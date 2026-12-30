//! A map shared as its recipe (docs/apps/studio/shared-recipes.md): the
//! player's own documents go to others, never the built map, which holds
//! pictures and faces of the disc.
//!
//! ```text
//! share:  the package ─► documents ─► built afresh ─► + placements ─► <data>/maps/live-<id>/
//! build:  the recipe  ─► documents ─► built afresh ─► + placements ─► the same bytes
//! ```
//!
//! Both go through [`bare`] and [`finished`], in a folder of their own, so
//! what the working map went through before does not matter.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Cursor, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use blockout_build::Document;
use content::level_doc::LevelDoc;
use content::manifest::Layer;
use content::map_recipe::{Builders, MESHES, MapRecipe, TEXTS, is_building, is_building_name};
use content::{Library, Manifest, disc_mark, store};
use content_hash::Sha256;
use content_kit::stage::map::{Base, git_checkout};

use level_packs::lightmap_bundle::{self, Basis, Bundle, EXTENSION};
use level_packs::relight::sun_directory;
use map::Map;
use scenario_edit::Session;
use serde::{Deserialize, Serialize};
use structure_pack::placed::Building;
use structure_pack::{Cutter, Placements};
use tag_repo_build::SharedFiles;
use tags::repo::{Body, TagSource, Tree, Value};

use crate::build::{BLOCKOUT_FILE, Request, build_again, build_with, load_mesh, package_map, read_saved, write};
use crate::placed::{BUILDINGS, has_building, keep_building, load_waiting};
use crate::template::{Kind, Template};
use crate::{Error, Result, VERSION};

/// What a working map's package keeps of its shared copy, in
/// `sources/<map>/`.
pub const FILE: &str = "shared.json";
/// A shared map's package is `live-<the first 16 of its id>`, where a game
/// that fetched it has it too (`live_hle::maps::DIR_PREFIX`).
const DIR_PREFIX: &str = "live-";
/// Where maps are built, in the data directory. Each has a folder that goes
/// when it is done.
const WORK: &str = "cache/shared-maps";

/// What sharing and building take from the machine they run on.
pub struct Tools<'a> {
    /// Reads a map of the disc by its file stem.
    pub disc: &'a dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    /// Cuts structures and buildings from the same disc.
    pub cut: &'a dyn Cutter,
    /// Told what is being done, in words for the player.
    pub say: &'a dyn Fn(&str),
}

/// A map that was shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// The package others are sent, but for its map.
    pub dir: PathBuf,
    pub map_id: String,
    /// The recipe's SHA-256, and how long it is.
    pub recipe: String,
    pub bytes: usize,
    /// What the working map has and the shared one does not, one line each.
    pub left_out: Vec<String>,
}

/// The shared copy of a working map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub dir: PathBuf,
    pub map_id: String,
    /// The working map is as it was when it was shared.
    pub current: bool,
}

/// [`FILE`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    map_id: String,
    recipe: String,
    /// The working map's id when it was shared.
    of: String,
}

fn refused(why: impl Into<String>) -> Error {
    Error::Recipe(why.into())
}

/// The versions that build here.
pub fn builders() -> Builders {
    Builders { starter: VERSION, stage: content_kit::stage::version() }
}

/// Why a recipe of `theirs` cannot be built by `ours`, when it cannot.
fn other_version(title: &str, theirs: Builders, ours: Builders) -> Option<String> {
    if theirs == ours {
        return None;
    }
    Some(if theirs.starter > ours.starter || theirs.stage > ours.stage {
        format!("{title} was shared from a newer version of the game. Update to play it.")
    } else {
        format!("{title} was shared from an older version of the game. Its maker has to share it again.")
    })
}

/// The maps of the disc a build reads. A build with `want` is given what the
/// maker's was, or nothing.
struct Discs<'a> {
    read: &'a dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    title: &'a str,
    want: Option<&'a BTreeMap<String, Sha256>>,
    seen: RefCell<BTreeMap<String, Sha256>>,
    /// Why this disc will not do. A build may go on without a map it asked
    /// for, so it is kept here and looked at when that ends.
    wrong: RefCell<Option<String>>,
}

impl Discs<'_> {
    fn get(&self, stem: &str) -> std::result::Result<Vec<u8>, String> {
        let name = stem.to_ascii_lowercase();
        let want = match self.want {
            Some(all) => Some(all.get(&name).ok_or_else(|| format!("{name} was not read when the map was shared"))?),
            None => None,
        };
        let wrong = |why: String| {
            self.wrong.borrow_mut().get_or_insert_with(|| why.clone());
            why
        };
        let bytes = (self.read)(stem).map_err(|e| match want {
            Some(_) => {
                wrong(format!("{} needs {name} from the Halo 2 disc, and it can't be read here: {e}", self.title))
            }
            None => e,
        })?;
        if !self.seen.borrow().contains_key(&name) {
            let is = Sha256::of(&bytes);
            if want.is_some_and(|want| *want != is) {
                let title = self.title;
                let why = format!("{title} needs {name} as it is on the maker's disc, and yours is another version.");
                return Err(wrong(why));
            }
            self.seen.borrow_mut().insert(name, is);
        }
        Ok(bytes)
    }

    /// What came of a build, or what was wrong with the disc under it.
    fn told<T>(&self, result: Result<T>) -> Result<T> {
        match self.wrong.borrow_mut().take() {
            Some(why) => Err(Error::Recipe(why)),
            None => result,
        }
    }
}

/// A folder to build in, gone when this is.
struct Stage(PathBuf);

impl Stage {
    fn new(data_root: &Path, what: &str) -> Result<Stage> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = data_root.join(WORK).join(format!("{what}-{}-{n}", hostfs::tmp_id()));
        hostfs::create_dir_all(&dir).map_err(|e| unread(&dir, &e))?;
        Ok(Stage(dir))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = hostfs::remove_dir_all(&self.0);
    }
}

fn unread(at: &Path, e: &dyn std::fmt::Display) -> Error {
    Error::Package(format!("{}: {e}", at.display()))
}

/// The file at `at`, or that there is none.
fn found(at: &Path) -> Result<Option<Vec<u8>>> {
    match hostfs::read(at) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(unread(at, &e)),
    }
}

/// Whether building `b` is one a file could name: its key and its file are
/// both paths on the machine that builds it.
fn check_building(b: &Building) -> Result<()> {
    if !is_building_name(&b.key) || !is_building(&b.file) {
        return Err(refused(format!("{:?} in {:?} is not a building", b.key, b.file)));
    }
    Ok(())
}

/// A map's own documents, as others get them.
#[derive(Debug, Default, PartialEq)]
struct Documents {
    texts: BTreeMap<String, String>,
    parts: BTreeMap<String, Vec<u8>>,
}

/// Reads them from `sources` (`sources/<map>` of a package).
fn documents(sources: &Path) -> Result<Documents> {
    let mut out = Documents::default();
    let text = |file: &str| -> Result<Option<String>> {
        let Some(bytes) = found(&sources.join(file))? else { return Ok(None) };
        String::from_utf8(bytes).map(Some).map_err(|_| refused(format!("{file} is not text")))
    };
    for file in TEXTS {
        let Some(text) = text(file)? else { continue };
        out.texts.insert(file.to_owned(), text);
    }
    if let Some(yaml) = out.texts.get_mut(structure_import::doc::FILE) {
        let fail = |e: structure_import::Error| Error::Structure(e.to_string());
        let mut doc = structure_import::doc::Document::parse(yaml).map_err(fail)?;
        // Where the player keeps the file is nobody else's business.
        doc.origin = doc.origin.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        if !MESHES.contains(&doc.file.as_str()) {
            return Err(refused(format!("{} is not the map's own mesh", doc.file)));
        }
        let mesh = found(&sources.join(&doc.file))?;
        let mesh = mesh.ok_or_else(|| refused(format!("the map's mesh {} is not in its package", doc.file)))?;
        *yaml = doc.to_yaml().map_err(fail)?;
        out.parts.insert(doc.file, mesh);
    }
    if let Some(sky) = crate::sky::read(sources)? {
        let wants = sky.wants();
        for name in wants.backdrop.into_iter().chain(wants.art) {
            // One that is not there is left out of the sky here too.
            if let Some(png) = found(&crate::sky::picture_file(sources, name)?)? {
                out.parts.insert(format!("{}/{name}.png", crate::sky::PICTURES), png);
            }
        }
        // Pieces of the game's go by name in the document itself.
        for name in sky.meshes() {
            if let Some(glb) = found(&crate::sky::mesh_file(sources, name)?)? {
                out.parts.insert(format!("{}/{name}.glb", crate::sky::PICTURES), glb);
            }
        }
    }
    if let Some(toml) = out.texts.remove(structure_pack::placed::FILE) {
        let mut placed = Placements::parse(&toml).map_err(refused)?;
        // Their corners are where the disc's are, so they stay here.
        for made in std::mem::take(&mut placed.handmade) {
            placed.placed.retain(|p| p.key != made.key);
        }
        // What they brought is in the working map. The new one is brought it
        // again.
        placed.placed.iter_mut().for_each(|p| p.things.clear());
        for b in &placed.buildings {
            check_building(b)?;
            let form = text(&b.file)?;
            let form =
                form.ok_or_else(|| refused(format!("{}'s file {} is not in the map's package", b.name, b.file)))?;
            out.texts.insert(b.file.clone(), form);
        }
        if !placed.placed.is_empty() {
            out.texts.insert(structure_pack::placed::FILE.to_owned(), placed.to_toml());
        }
    }
    Ok(out)
}

/// Lays a recipe's documents in `dir`, a package or what stands for one.
fn lay(dir: &Path, r: &MapRecipe) -> Result<()> {
    let sources = dir.join("sources").join(&r.name);
    let texts = r.texts.iter().map(|(file, text)| (file, text.as_bytes()));
    let parts = r.parts.iter().map(|(file, bytes)| (file, &bytes[..]));
    for (file, bytes) in texts.chain(parts) {
        let at = sources.join(file);
        store::write_atomic(&at, bytes).map_err(|e| unread(&at, &e))?;
    }
    Ok(())
}

/// The map of `r` with nothing of its placements but what the template and
/// the structures put there, built in the folder `stage`.
fn bare(stage: &Path, r: &MapRecipe, discs: &Discs, tools: &Tools) -> Result<Vec<u8>> {
    let disc = |stem: &str| discs.get(stem);
    let say = |what: &str| (tools.say)(&format!("Building {} from your disc: {what}", r.title));
    let kind = Kind::parse(&r.kind)?;
    let placed = r.texts.get(structure_pack::placed::FILE).map(|text| Placements::parse(text));
    let placed = placed.transpose().map_err(refused)?;

    say("the ground and what is built on it");
    let own = stage.join("documents");
    lay(&own, r)?;
    let mut template = Template::named(&r.template)?.of_package(&own.join("sources").join(&r.name), kind)?;
    if let Some(text) = r.texts.get(BLOCKOUT_FILE) {
        let doc = Document::parse(text).map_err(|e| Error::Structure(format!("{BLOCKOUT_FILE}: {e}")))?;
        template = template.with_structure(doc);
    }
    let req = Request { name: r.name.clone(), title: r.title.clone(), kind, shared: None, space: r.space.clone() };
    let mesh = load_mesh(&own, &r.name)?;
    let written = write(&build_with(&template, &req, &disc, mesh.as_ref())?, stage, true)?;
    let Some(placed) = placed else { return package_map(stage, &r.name) };

    say("the structures");
    // A level is cut through a reader of its own, so what it is on this disc
    // is looked at first.
    for recipe in &placed.recipes {
        disc(&recipe.level).map_err(Error::Base)?;
    }
    tools.cut.structures(stage, &placed.recipes).map_err(Error::Structure)?;
    for b in &placed.buildings {
        check_building(b)?;
        if has_building(stage, &b.key) {
            continue;
        }
        let form = r.texts.get(&b.file);
        let form = form.ok_or_else(|| refused(format!("{} has no file {}", b.name, b.file)))?;
        for level in tools.cut.levels(form).map_err(Error::Structure)? {
            disc(&level).map_err(Error::Base)?;
        }
        let packed = tools.cut.building(&stage.join(BUILDINGS), b, form).map_err(Error::Structure)?;
        if packed.summary.recipe.key != b.key {
            return Err(Error::Structure(format!("{} came out as another building", b.name)));
        }
        keep_building(stage, &packed)?;
    }
    say("the structures into the map");
    lay(&written.dir, r)?;
    build_again(stage, &r.name, &disc)?;
    package_map(stage, &r.name)
}

/// `bytes`, a built map, open.
fn open(bytes: Arc<[u8]>, name: &str) -> Result<Session> {
    let source = scenario_edit::MapSource {
        path: PathBuf::from(format!("{name}.map")),
        region: None,
        store: None,
        bytes: Some(bytes),
        shared: None,
    };
    let mut s = Session::new();
    s.build_scenes = false;
    s.open_derived(source, name, None, "").map_err(|e| Error::Package(format!("opening {name}: {e}")))?;
    Ok(s)
}

/// What takes the placements of the map `bare` to those of `working`, as text;
/// `None` when they are the same.
fn level_of(bare: &Arc<[u8]>, working: Vec<u8>, name: &str) -> Result<Option<String>> {
    let place = |e: &dyn std::fmt::Display| Error::Place(e.to_string());
    let not_open = || Error::Package(format!("{name} is not open"));
    let (new, was) = (open(bare.clone(), name)?, open(working.into(), name)?);
    let levels = [&new, &was].map(|s| s.scenario().ok_or_else(not_open)?.level().map_err(|e| place(&e)));
    let [new_level, was_level] = levels;
    let (new_level, was_level) = (new_level?, was_level?);
    // The tag's own name, which `open_level` holds the document to. A map's
    // header has the path a second time, and may have none.
    let tag = new.scenario().ok_or_else(not_open)?.level_tag().map_err(|e| place(&e))?;
    let now = was_level.over(&new_level).map_err(|e| place(&e))?;
    let next = now.blocks.iter().map(|b| b.ids.len()).max().unwrap_or_default() as u32;
    let doc = LevelDoc::of(name, &tag, &new_level, &now, next).map_err(|e| place(&e))?;
    doc.map(|doc| doc.to_toml()).transpose().map_err(|e| place(&e))
}

/// The map `bare` with the placements of `level`: the map that is played.
fn finished(bare: Arc<[u8]>, name: &str, level: Option<&str>) -> Result<Vec<u8>> {
    let Some(level) = level else { return Ok(bare.to_vec()) };
    let place = |e: &dyn std::fmt::Display| Error::Place(e.to_string());
    let doc = LevelDoc::parse(level).map_err(|e| place(&e))?;
    let is_marked = disc_mark::holds(&bare);
    let mut s = open(bare, name)?;
    // What [`level_of`] says is placements: nothing in it needs a reader.
    s.open_level(&doc, scenario_edit::LevelWrites::default()).map_err(|e| place(&e))?;
    let (Some(source), Some(scenario)) = (s.source(), s.scenario()) else {
        return Err(Error::Package(format!("{name} is not open")));
    };
    let mut out = scenario_edit::package::edited_bytes(source, scenario).map_err(|e| place(&e))?;
    content::repair_checksum(&mut out);
    if is_marked && !disc_mark::holds(&out) {
        return Err(Error::Package(format!("{name} lost what says it was built from your disc")));
    }
    Ok(out)
}

/// Builds the map of a recipe's `file` from this machine's disc, in a folder
/// under `data_root` that goes again. The bytes are the maker's when the disc
/// and the version of the game are; whoever asks compares their hash.
pub fn build(file: &[u8], data_root: &Path, tools: &Tools) -> Result<Vec<u8>> {
    let r = MapRecipe::decode(file).map_err(|e| refused(format!("this map's recipe can't be used: {e}")))?;
    if let Some(why) = other_version(&r.title, r.build, builders()) {
        return Err(refused(why));
    }
    let stage = Stage::new(data_root, &MapRecipe::hash(file).to_string()[..16])?;
    let discs = Discs {
        read: tools.disc,
        title: &r.title,
        want: Some(&r.discs),
        seen: RefCell::default(),
        wrong: RefCell::default(),
    };
    let bytes = discs.told(bare(&stage.0, &r, &discs, tools))?;
    (tools.say)(&format!("Building {} from your disc: what is placed on it", r.title));
    finished(bytes.into(), &r.name, r.level.as_deref())
}

/// [`build`] of the map that a shared package's manifest names: its first
/// layer, or why this machine cannot have it.
pub fn build_for(m: &Manifest, file: &[u8], data_root: &Path, tools: &Tools) -> Result<Vec<u8>> {
    let title = &m.package.name;
    let (Some(recipe), Some(map)) = (&m.recipe, m.patches.first()) else {
        return Err(refused(format!("{title} is not shared as a recipe")));
    };
    let r = MapRecipe::decode(file).map_err(|e| refused(format!("{title}'s recipe can't be used: {e}")))?;
    if MapRecipe::hash(file) != recipe.sha256 || !r.name.eq_ignore_ascii_case(&m.base.map) {
        return Err(refused(format!("{title} came with another map's recipe")));
    }
    let bytes = build(file, data_root, tools)?;
    if Sha256::of(&bytes) != map.sha256 {
        return Err(refused(different(title)));
    }
    Ok(bytes)
}

/// What a player is told of a map that is not what its maker has. It says
/// nothing of whose fault that is: the disc and the recipe were looked at.
pub fn different(title: &str) -> String {
    format!("{title} came out different on this machine, so it can't be played with others.")
}

/// Package `name` of `<data>/maps`, when it is a valid one.
fn package(maps: &Path, name: &str) -> Option<content::Package> {
    Library::open(maps).packages().iter().find(|p| p.dir_name() == name).cloned()
}

/// Makes the copy of map `name`, one New map made, that is played with others:
/// its recipe, and the map built from that. The working map stays as it is.
/// It must be saved, and what was drawn on it built in.
pub fn share(data_root: &Path, name: &str, tools: &Tools) -> Result<Shared> {
    if let Some(repo) = git_checkout(data_root) {
        return Err(Error::Package(format!(
            "{} is in the Git checkout {}; a shared map goes to the user's data directory",
            data_root.display(),
            repo.display()
        )));
    }
    let maps = store::maps_dir(data_root);
    let working = package(&maps, name).ok_or_else(|| unread(&maps, &format!("no valid package {name}")))?;
    let sources = working.dir.join("sources").join(name);
    let title = working.manifest.package.name.clone();
    let report = found(&working.dir.join("report.json"))?;
    let report = report.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let report = report.filter(|r| r.is_object() && working.manifest.base.derived);
    let report = report.ok_or_else(|| refused(format!("{title} was not made with New map, so it has no recipe")))?;
    if crate::ground::read(&sources)? != crate::ground::read_built(&sources) {
        return Err(refused(format!("the ground of {title} was changed after it was built: build it in first")));
    }
    if load_waiting(&working.dir, name)?.is_some() {
        return Err(refused(format!("structures of {title} are not built in yet: build it first")));
    }
    if !working.manifest.packs.is_empty() {
        return Err(refused(format!("{title} has content packages of its own, and a shared recipe holds none")));
    }

    let Documents { texts, parts } = documents(&sources)?;
    let mut r = MapRecipe {
        build: builders(),
        name: name.to_owned(),
        title: title.trim().to_owned(),
        kind: report["kind"].as_str().unwrap_or("multiplayer").to_owned(),
        template: report["template"].as_str().unwrap_or("courtyard").to_owned(),
        discs: BTreeMap::new(),
        texts,
        parts,
        level: None,
        space: working.manifest.package.space.clone(),
    };
    let stage = Stage::new(data_root, name)?;
    let discs =
        Discs { read: tools.disc, title: &title, want: None, seen: RefCell::default(), wrong: RefCell::default() };
    let bytes: Arc<[u8]> = bare(&stage.0, &r, &discs, tools)?.into();
    r.discs = discs.seen.take();
    (tools.say)(&format!("Building {title} from your disc: what is placed on it"));
    let was = package_map(data_root, name)?;
    let mut left_out = left_out(&bytes, &was);
    if has_baked_light(data_root, &was)? {
        left_out.push("the light you baked: the shared map has New map's own".into());
    }
    if crate::plants::read(&sources)?.is_some() {
        left_out.push("the plants you laid: the shared map has none".into());
    }
    if !crate::made::read(&sources)?.is_empty() {
        left_out.push("the faces you made in Geometry: the shared map has none".into());
    }
    if !crate::placed::load_placed(&working.dir, name)?.handmade.is_empty() {
        left_out.push("the bridges and fills you made on open edges: the shared map has none".into());
    }
    r.level = level_of(&bytes, was, name)?;
    // As whoever gets it reads it.
    let file = r.encode().map_err(|e| refused(e.to_string()))?;
    let map = finished(bytes, name, r.level.as_deref())?;

    let mut m = Manifest::retail(name, Sha256::of(&map));
    (m.base.sha256, m.base.derived) = (None, true);
    m.package.name.clone_from(&title);
    m.package.author.clone_from(&working.manifest.package.author);
    m.package.description.clone_from(&working.manifest.package.description);
    m.package.space.clone_from(&working.manifest.package.space);
    // Listed with the maps from others, as on their machines: the working map
    // is the one under Custom Maps.
    m.package.tool = None;
    m.list.clone_from(&working.manifest.list);
    let whole = format!("{name}.map");
    m.patches = vec![Layer { file: whole.clone(), sha256: Sha256::of(&map) }];
    let recipe = Layer { file: r.file_name(), sha256: MapRecipe::hash(&file) };
    m.recipe = Some(recipe.clone());
    let mut image = None;
    if let Some(name) = &working.manifest.package.image {
        let bytes = found(&working.dir.join(name))?;
        if let Some(bytes) = bytes.filter(|b| !disc_mark::holds(b)) {
            m.package.image = Some(name.clone());
            image = Some((name.clone(), bytes));
        } else {
            left_out.push("its picture, which was made from your disc".into());
        }
    }
    let mut files = vec![(whole.as_str(), &map[..]), (recipe.file.as_str(), &file[..])];
    files.extend(image.iter().map(|(name, bytes)| (name.as_str(), &bytes[..])));
    let map_id = m.map_id().to_string();
    let dir = store::write_package(&maps, &dir_of(&map_id), &m, &files, true).map_err(|e| unread(&maps, &e))?;

    let kept = Kept { map_id: map_id.clone(), recipe: recipe.sha256.to_string(), of: working.id.to_string() };
    let before = kept_in(&sources).filter(|k| k.map_id != map_id);
    let at = sources.join(FILE);
    let text = serde_json::to_vec_pretty(&kept).map_err(|e| unread(&at, &e))?;
    store::write_atomic(&at, &text).map_err(|e| unread(&at, &e))?;
    if let Some(before) = before {
        let old = package(&maps, &dir_of(&before.map_id));
        // Only ever a copy this map had.
        if let Some(old) = old.filter(|p| p.manifest.recipe.is_some() && p.manifest.base.map == name) {
            hostfs::remove_dir_all(&old.dir).map_err(|e| unread(&old.dir, &e))?;
        }
    }
    Ok(Shared { dir, map_id, recipe: kept.recipe, bytes: file.len(), left_out })
}

fn dir_of(map_id: &str) -> String {
    format!("{DIR_PREFIX}{}", map_id.get(..16).unwrap_or(map_id))
}

fn kept_in(sources: &Path) -> Option<Kept> {
    serde_json::from_slice(&hostfs::read(sources.join(FILE)).ok()?).ok()
}

/// The shared copy of map `name`, when it has one that is still there.
pub fn copy_of(data_root: &Path, name: &str) -> Option<Copy> {
    let maps = store::maps_dir(data_root);
    let working = package(&maps, name)?;
    let kept = kept_in(&working.dir.join("sources").join(name))?;
    let copy = package(&maps, &dir_of(&kept.map_id)).filter(|p| p.id.to_string() == kept.map_id)?;
    let built = load_waiting(&working.dir, name).is_ok_and(|w| w.is_none());
    let current = built && kept.of == working.id.to_string();
    Some(Copy { dir: copy.dir, map_id: kept.map_id, current })
}

/// What of a scenario no document of ours says: by its place in the scenario,
/// and what a player calls it.
const APART: [(&str, &[u32]); 3] = [
    ("the AI", &[0x158, 0x160, 0x168, 0x240]),
    ("the scripts", &[0x1b0, 0x1b8, 0x1c0, 0x1d8]),
    ("the cutscenes", &[0x110, 0x1e0, 0x1e8, 0x1f0]),
];

/// The scenario of a built map.
fn scenario_of(bytes: &[u8]) -> Result<Tree> {
    let base = |e: &dyn std::fmt::Display| Error::Base(e.to_string());
    let map = Map::from_reader(Cursor::new(bytes)).map_err(|e| base(&e))?;
    let mut shared = SharedFiles::default();
    let mut src = read_saved(map, &mut shared)?;
    let key = Base::from_map(&mut src, "shared")?.scenario;
    match src.read(&key).map_err(|e| base(&e))?.map(|tag| tag.body) {
        Some(Body::Tree(tree)) => Ok(tree),
        _ => Err(Error::Base("the map has no scenario".into())),
    }
}

/// The node of the block or data at `offset` of a tree's root.
fn list(tree: &Tree, offset: u32) -> Option<u32> {
    let of = |(at, v): &(u32, Value)| match v {
        Value::Block(n) | Value::Data(n) if *at == offset => Some(*n),
        _ => None,
    };
    tree.nodes.first()?.fields.iter().find_map(of)
}

/// Whether two lists, each of its own tree, hold the same.
fn alike(a: &Tree, at: Option<u32>, b: &Tree, to: Option<u32>) -> bool {
    let (Some(at), Some(to)) = (at, to) else { return at.is_none() && to.is_none() };
    let (Some(x), Some(y)) = (a.nodes.get(at as usize), b.nodes.get(to as usize)) else { return false };
    let value = |(p, q): (&(u32, Value), &(u32, Value))| {
        p.0 == q.0
            && match (&p.1, &q.1) {
                (Value::Block(m), Value::Block(n)) | (Value::Data(m), Value::Data(n)) => {
                    alike(a, Some(*m), b, Some(*n))
                }
                (Value::Raw(m), Value::Raw(n)) => a.raws.get(*m as usize) == b.raws.get(*n as usize),
                (p, q) => p == q,
            }
    };
    (x.count, &x.bytes) == (y.count, &y.bytes)
        && x.fields.len() == y.fields.len()
        && x.fields.iter().zip(&y.fields).all(value)
}

/// What the working map has that its recipe does not say, one line each.
fn left_out(bare: &[u8], working: &[u8]) -> Vec<String> {
    let (bare, working) = match (scenario_of(bare), scenario_of(working)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            return vec![format!("not known: the scripts and the AI could not be compared ({e})")];
        }
    };
    let differs = |lists: &[u32]| lists.iter().any(|at| !alike(&bare, list(&bare, *at), &working, list(&working, *at)));
    let line = |what: &str| format!("{what} as you changed it: the shared map has New map's own");
    APART.iter().filter(|(_, lists)| differs(lists)).map(|(what, _)| line(what)).collect()
}

/// Whether the game lights the map `bytes`, one New map made, with a bake of
/// Studio's: one in the data directory for its structure, made of these very
/// bytes. Another it does not draw (`level_light::relight`).
fn has_baked_light(data_root: &Path, bytes: &[u8]) -> Result<bool> {
    let map = Map::from_reader(Cursor::new(bytes)).map_err(|e| Error::Base(e.to_string()))?;
    let (name, checksum) = (&map.header().name, map.header().checksum);
    let checksum = tags::bake_lights::own_map_checksum(data_root, name, checksum);
    // New map gives a map one structure.
    let dir = data_root.join(lightmap_bundle::DIRECTORY).join(sun_directory(name, 0));
    let files = match hostfs::read_dir(&dir) {
        Ok(files) => files,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(unread(&dir, &e)),
    };
    let drawn = |m: lightmap_bundle::Manifest| {
        m.basis == Basis::Halo2 && m.bsp == 0 && m.map_checksum == checksum && m.map.eq_ignore_ascii_case(name)
    };
    let bakes = files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == EXTENSION));
    Ok(bakes.filter_map(|p| Bundle::read_manifest(&p).ok()).any(drawn))
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
