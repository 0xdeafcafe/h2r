//! New vehicles, weapons and skyboxes, each a tab with its steps
//! (docs/apps/studio/new-asset-flow.md). The document is
//! [`asset_flow::Asset`], saved in a package under
//! `assets/<name>/asset.yaml`; the pages (`ui/screens/asset`) and `asset.*`
//! (`api/asset_flow.rs`) both change it through what is here, so a call is a
//! step the person can undo.
//!
//! A picture or a model made on the way is a file with a number of its own
//! that is never written over, so Undo finds the one before.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use asset_flow::{Asset, Fix, History, Kind, Start, State, Step, StepId, steps};

use super::App;
use super::file_pictures::{FilePictures, Seen};
use super::into_package::Puts;
use super::map_pack::Picture;
use super::package_doc;
use super::shell::Doc;

mod concept;
mod joins;
mod marks;
mod model;
mod things;

pub(crate) use concept::{Asked, JobSort};
pub(crate) use concept::{LIKES, TRIES, tag_of};
pub(crate) use model::{Loaded, STAND, painted};
pub use things::{NewForm, address};

/// The key of an asset's tab: `asset:<package>/<name>`.
pub const KEY: &str = "asset";

/// Where the Model page compares its shape with its concept or sheet.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Comparison {
    Hidden,
    #[default]
    Corner,
    Beside,
}

impl Comparison {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Corner => "corner",
            Self::Beside => "beside",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        [Self::Hidden, Self::Corner, Self::Beside].into_iter().find(|mode| mode.word() == word)
    }
}

/// A command of the asset's pages.
#[derive(Clone, Debug, PartialEq)]
pub enum AssetAction {
    Make { package: String, name: String, kind: Kind, start: Start },
    Open { package: String, name: String },
    Save(u64),
    Step { id: u64, step: StepId },
    /// The document as it is to be, in one step called `words`. `run` names a
    /// drag, which is one step.
    Edit { id: u64, words: String, run: Option<u64>, next: Box<Asset> },
    /// Make `count` pictures; like the try `like` when there is one.
    Pictures { id: u64, count: usize, like: Option<usize> },
    /// The model sheet of the picture that is picked.
    Sheet(u64),
    /// Stops the pictures that are being made.
    StopPictures(u64),
    /// Opens a blank Picture document of the asset's own.
    DrawConcept(u64),
    /// A picture of the person's own, as the concept.
    OwnPicture { id: u64, path: PathBuf },
    /// A picture to go by, from a file.
    LikeFile { id: u64, path: PathBuf },
    /// A picture to go by: a thing of the game (`vehi:...`).
    Like { id: u64, like: String },
    /// The model sheet from a file.
    OwnSheet { id: u64, path: PathBuf },
    /// The line on the sheet, in its pixels, is so many metres long.
    Scale { id: u64, from: [f32; 2], to: [f32; 2], metres: f32 },
    /// A picture of the person's own as the colours of a material.
    Colour { id: u64, material: String, path: PathBuf },
    /// The model from a mesh file.
    ModelFile { id: u64, path: PathBuf },
    /// The model of the pieces put together on the page.
    ModelBuilt(u64),
    /// The model by AI, from the sheet.
    ModelAi(u64),
    ModelAiStop(u64),
    /// Turn the model a quarter left.
    ModelTurn(u64),
    /// Make each loose piece of the model a part.
    ModelApart(u64),
    /// Marks where the model says they are, all of them again.
    Guess(u64),
    MarksCopy { id: u64, from: String },
    DamageFile { id: u64, state: asset_flow::Hurt, path: PathBuf },
    AttachmentFile { id: u64, step: StepId, when: String, path: PathBuf },
    /// Put a fault right.
    Mend { id: u64, fix: Fix },
    /// Put right all a step can by itself.
    MendAll { id: u64, step: StepId },
    /// Into the open level's draft, and on to Try it.
    TryIt(u64),
}

/// One open asset.
pub struct Open {
    pub id: u64,
    pub package: String,
    pub history: History,
    pub step: StepId,
    /// Only the steps with something missing show in the tree.
    pub missing_only: bool,
    /// The Concept page shows the four views in place of the picture.
    pub(crate) sheet_shown: bool,
    pub(crate) perspective: bool,
    pub(crate) show_triangles: bool,
    pub(crate) see_through: bool,
    pub(crate) model_focus: Option<String>,
    pub(crate) model_comparison: Comparison,
    pub(crate) damage_preview: Option<asset_flow::Hurt>,
    /// The model's file as it was read, or why it was not.
    model: Option<(String, Result<Arc<Loaded>, String>)>,
    /// Pieces put together for the model, while they are.
    pub(crate) build: Option<super::model_build::Body>,
    /// The try that is looked at, and the pictures being made.
    pub looks_at: usize,
    pub(crate) asked: Vec<Asked>,
    /// Why the last thing asked for was not done.
    pub refused: Option<String>,
}

impl Open {
    pub fn asset(&self) -> &Asset {
        self.history.now()
    }

    pub fn key(&self) -> String {
        format!("{KEY}:{}/{}", self.package, self.asset().name)
    }

    /// `farm_truck.vehicle`, as its tab says.
    pub fn title(&self) -> String {
        format!("{}.{}", self.asset().name, kind_word(self.asset().kind))
    }

    pub(crate) fn loaded(&self) -> Option<&Arc<Loaded>> {
        self.model.as_ref()?.1.as_ref().ok()
    }

    /// Why the model's file does not read.
    pub fn model_fault(&self) -> Option<&str> {
        self.model.as_ref()?.1.as_ref().err().map(String::as_str)
    }

    /// Every step, with what is measured of the model.
    pub fn steps(&self) -> Vec<Step> {
        let facts = self.loaded().map(|l| l.facts(self.asset()));
        steps(self.asset(), facts.as_ref())
    }

    /// The first step in the way of a level, or the last one.
    pub fn next_missing(&self) -> StepId {
        let all = self.steps();
        all.iter().find(|s| s.state == State::Missing).or(all.last()).map_or(StepId::Concept, |s| s.id)
    }
}

pub fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Vehicle => "vehicle",
        Kind::Weapon => "weapon",
        Kind::Skybox => "skybox",
    }
}

pub fn kind_of(word: &str) -> Option<Kind> {
    [Kind::Vehicle, Kind::Weapon, Kind::Skybox].into_iter().find(|k| kind_word(*k) == word)
}

/// The class a thing of `kind` begins from.
pub fn group_of(kind: Kind) -> map::FourCC {
    map::FourCC(match kind {
        Kind::Vehicle => *b"vehi",
        Kind::Weapon => *b"weap",
        Kind::Skybox => *b"sky ",
    })
}

/// A step by the word the API has for it.
pub fn step_word(step: StepId) -> &'static str {
    match step {
        StepId::Concept => "concept",
        StepId::Model => "model",
        StepId::Materials => "materials",
        StepId::Physics => "physics",
        StepId::Damage => "damage",
        StepId::Effects => "effects",
        StepId::Sounds => "sounds",
        StepId::TryIt => "try_it",
    }
}

pub fn step_of(word: &str) -> Option<StepId> {
    StepId::VEHICLE.into_iter().find(|s| step_word(*s) == word)
}

/// One asset there is in a package.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub package: String,
    pub name: String,
    /// What it is, or why its file does not read.
    pub kind: Result<Kind, String>,
}

#[derive(Default)]
pub struct AssetDocs {
    open: Vec<Open>,
    last: u64,
    /// Pictures of the packages, by their file. Each is a file of its own that
    /// is never written over.
    pictures: FilePictures,
    /// The asset whose model AI builds, what it is at, and how far.
    building: Option<(u64, String, Option<f32>)>,
}

impl AssetDocs {
    pub fn all(&self) -> &[Open] {
        &self.open
    }

    pub fn get(&self, id: u64) -> Result<&Open, String> {
        self.open.iter().find(|o| o.id == id).ok_or_else(|| format!("no asset {id} is open"))
    }

    pub fn get_mut(&mut self, id: u64) -> Result<&mut Open, String> {
        self.open.iter_mut().find(|o| o.id == id).ok_or_else(|| format!("no asset {id} is open"))
    }

    pub fn find(&self, package: &str, name: &str) -> Option<&Open> {
        self.open.iter().find(|o| o.package == package && o.asset().name.eq_ignore_ascii_case(name))
    }

    pub fn close(&mut self, id: u64) {
        self.open.retain(|o| o.id != id);
    }
}

/// The asset saved in the package folder `dir`.
fn read(dir: &Path, name: &str) -> Result<Asset, String> {
    let file = format!("assets/{name}/asset.yaml");
    let bytes = hostfs::read(dir.join(&file)).map_err(|e| format!("{file}: {e}"))?;
    let asset: Asset = serde_yaml_ng::from_slice(&bytes).map_err(|e| format!("{file} does not read: {e}"))?;
    asset.check().map_err(|e| format!("{file}: {e}"))?;
    if asset.name != name {
        return Err(format!("{file} calls itself {}", asset.name));
    }
    Ok(asset)
}

impl App {
    fn asset_dir(&self, package: &str) -> Result<PathBuf, String> {
        package_doc::package_dir(&self.data_root(), package)
    }

    /// The file `rel` of the package an open asset is in.
    pub(crate) fn asset_file(&self, id: u64, rel: &str) -> Result<PathBuf, String> {
        let open = self.asset_docs.get(id)?;
        if !::workspace::h2pkg::safe_path(rel) {
            return Err(format!("{rel} is not a file in the package"));
        }
        Ok(self.asset_dir(&open.package)?.join(rel))
    }

    /// Every asset of the packages that are this person's.
    pub fn assets_there(&self) -> Vec<Found> {
        let mut out = Vec::new();
        for (package, _) in self.local_packages() {
            let Ok(dir) = package_doc::local_dir(&self.data_root(), &package) else { continue };
            let Ok(names) = std::fs::read_dir(dir.join("assets")) else { continue };
            for entry in names.flatten().filter(|e| e.path().join("asset.yaml").is_file()) {
                let name = entry.file_name().to_string_lossy().into_owned();
                let kind = read(&dir, &name).map(|a| a.kind);
                out.push(Found { package: package.clone(), name, kind });
            }
        }
        out.sort_by(|a, b| (&a.package, &a.name).cmp(&(&b.package, &b.name)));
        out
    }

    /// Why `name` can't be made in `package`.
    pub fn asset_name_refusal(&self, package: &str, name: &str) -> Option<String> {
        if !asset_flow::doc::is_name(name) {
            return Some("Give it a name of letters, digits and _, up to 31 long".into());
        }
        let there = |dir: PathBuf| dir.join("assets").join(name).exists();
        package_doc::local_dir(&self.data_root(), package).is_ok_and(there).then(|| format!("{package} has a {name} already"))
    }

    /// Makes an asset, saves it, and shows it. Its id.
    pub fn asset_make(&mut self, package: &str, name: &str, kind: Kind, start: Start) -> Result<u64, String> {
        if let Some(why) = self.asset_name_refusal(package, name) {
            return Err(why);
        }
        let from = match &start {
            Start::Scratch => None,
            Start::From(address) => {
                let (group, _) = address.split_once(':').ok_or("say what it starts from as class:path")?;
                if group.trim() != String::from_utf8_lossy(&group_of(kind).0).trim() {
                    return Err(format!("a {} starts from another {}, not from {address}", kind_word(kind), kind_word(kind)));
                }
                Some(address.clone())
            }
        };
        let mut asset = Asset::new(name, kind, start).map_err(|e| e.to_string())?;
        if let Some(from) = from {
            // Until it has its own, what it started from lends the rest.
            let slots: &[&str] = match kind {
                Kind::Vehicle => &["seat_animations", "engine_sound", "dust_effect", "destroyed_effect"],
                Kind::Weapon => &["hold_animations", "fire_sound", "fire_effect"],
                Kind::Skybox => &[],
            };
            asset.borrowed = slots.iter().map(|s| ((*s).to_owned(), from.clone())).collect();
        }
        let history = History::new(asset, false);
        let id = self.asset_hold(package, history);
        if let Err(why) = self.asset_save(id) {
            self.asset_docs.close(id);
            return Err(why);
        }
        self.asset_show(id);
        Ok(id)
    }

    fn asset_hold(&mut self, package: &str, history: History) -> u64 {
        self.asset_docs.last += 1;
        let id = self.asset_docs.last;
        let looks_at = history.now().concept.picked.unwrap_or_default();
        self.asset_docs.open.push(Open {
            id,
            package: package.to_owned(),
            history,
            step: StepId::Concept,
            missing_only: false,
            sheet_shown: false,
            perspective: true,
            show_triangles: false,
            see_through: false,
            model_focus: None,
            model_comparison: Comparison::default(),
            damage_preview: None,
            model: None,
            build: None,
            looks_at,
            asked: Vec::new(),
            refused: None,
        });
        id
    }

    fn asset_show(&mut self, id: u64) {
        self.sync_tabs();
        self.open_tab(Doc::Asset(id));
    }

    /// Opens a saved asset on the first step that is missing, or shows it
    /// when it is open. Its id.
    pub fn asset_open(&mut self, package: &str, name: &str) -> Result<u64, String> {
        if let Some(id) = self.asset_docs.find(package, name).map(|o| o.id) {
            self.asset_show(id);
            return Ok(id);
        }
        let dir = package_doc::local_dir(&self.data_root(), package).map_err(|e| e.to_string())?;
        let id = self.asset_hold(package, History::new(read(&dir, name)?, true));
        self.asset_model_turn(id);
        if let Ok(open) = self.asset_docs.get_mut(id) {
            open.step = open.next_missing();
        }
        self.asset_show(id);
        Ok(id)
    }

    /// Opens the asset a tab's key names after `asset:`.
    pub(super) fn asset_open_key(&mut self, rest: &str) -> Result<u64, String> {
        let (package, name) = rest.split_once('/').ok_or_else(|| format!("no asset is {rest}: say package/name"))?;
        self.asset_open(package, name)
    }

    /// Writes the document in its package, and has the package list it with
    /// what its tags are built from: only a listed file is read or shared.
    pub fn asset_save(&mut self, id: u64) -> Result<(), String> {
        let open = self.asset_docs.get(id)?;
        let (package, asset) = (open.package.clone(), open.asset().clone());
        asset.check().map_err(|e| e.to_string())?;
        let dir = self.asset_dir(&package)?;
        let text = serde_yaml_ng::to_string(&asset).map_err(|e| e.to_string())?;
        let mut puts = Puts::new(&dir);
        puts.file(&asset.file(), text.as_bytes())?;
        puts.record(&package)?;
        self.asset_listed(&package, &dir, &asset)?;
        self.asset_docs.get_mut(id)?.history.mark_saved();
        Ok(())
    }

    fn asset_listed(&self, package: &str, dir: &Path, asset: &Asset) -> Result<(), String> {
        use ::content::package::{Item, Kind as ItemKind};
        let data = self.data_root();
        let (loaded, _) = package_doc::loaded_local(&data, package).map_err(|e| e.to_string())?;
        let source = asset.file();
        let had = loaded.package.manifest.items.iter().find(|i| i.kind == ItemKind::Data && i.source.as_deref() == Some(source.as_str())).cloned();
        let mut inputs = asset.inputs();
        // What the model builder listed beside its recipe stays.
        let recipe = format!("{}/recipe/", asset.folder());
        inputs.extend(had.iter().flat_map(|i| &i.inputs).filter(|f| f.starts_with(&recipe)).cloned());
        inputs.sort();
        inputs.dedup();
        inputs.retain(|f| dir.join(f).is_file());
        let item = had.unwrap_or(Item { kind: ItemKind::Data, source: Some(source.clone()), inputs: Vec::new(), tag: None, maps: Default::default(), replaces: None, was: None, like: None, preset: None });
        package_doc::keep_item(&data, package, ItemKind::Data, &source, Some(Item { inputs, ..item })).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Writes a file of the asset's own under a number nothing has yet, and
    /// answers its place in the package.
    fn asset_put(&mut self, id: u64, folder: &str, ending: &str, bytes: &[u8]) -> Result<String, String> {
        let open = self.asset_docs.get(id)?;
        let (package, under) = (open.package.clone(), format!("{}/{folder}", open.asset().folder()));
        let dir = self.asset_dir(&package)?;
        let rel = (1..).map(|n| format!("{under}/{n}.{ending}")).find(|rel| !dir.join(rel).exists()).ok_or("no number is free")?;
        if bytes.len() as u64 > ::workspace::MAX_FILE_BYTES {
            return Err(format!("It is {} MB, and a package holds files of up to {} MB", bytes.len() >> 20, ::workspace::MAX_FILE_BYTES >> 20));
        }
        let mut puts = Puts::new(&dir);
        puts.file(&rel, bytes)?;
        puts.record(&package)?;
        Ok(rel)
    }

    /// Changes the document in one step called `words`.
    pub fn asset_edit(&mut self, id: u64, words: &str, run: Option<u64>, next: Asset) -> Result<(), String> {
        next.check().map_err(|e| e.to_string())?;
        let open = self.asset_docs.get_mut(id)?;
        open.history.change(words, run, next);
        open.refused = None;
        self.asset_model_turn(id);
        Ok(())
    }

    /// `f` on a copy of the document, as one step.
    pub fn asset_change<T>(&mut self, id: u64, words: &str, f: impl FnOnce(&mut Asset) -> T) -> Result<T, String> {
        let mut next = self.asset_docs.get(id)?.asset().clone();
        let out = f(&mut next);
        self.asset_edit(id, words, None, next)?;
        Ok(out)
    }

    pub(super) fn asset_undo_redo(&mut self, id: u64, undo: bool) -> Result<bool, String> {
        let open = self.asset_docs.get_mut(id)?;
        let done = if undo { open.history.undo() } else { open.history.redo() }.is_some();
        open.looks_at = open.looks_at.min(open.asset().concept.tries.len().saturating_sub(1));
        self.asset_model_turn(id);
        Ok(done)
    }

    /// Closes its tab: what is still being made for it stops.
    pub(super) fn asset_close(&mut self, id: u64) {
        let _ = self.asset_stop_pictures(id);
        if self.asset_ai_work(id).is_some() {
            let _ = self.asset_model_ai_stop();
        }
        self.asset_docs.close(id);
    }

    pub(super) fn asset_discard(&mut self, id: u64) {
        if let Ok(open) = self.asset_docs.get_mut(id) {
            open.history.discard();
            open.build = None;
        }
        self.asset_model_turn(id);
    }

    /// Puts a fault right, in one step.
    pub fn asset_mend(&mut self, id: u64, fix: &Fix) -> Result<(), String> {
        match fix {
            Fix::Cut(most) => self.asset_cut(id, *most),
            Fix::Split(part) => self.asset_split(id, part),
            Fix::Paint(_) => self.asset_step(id, StepId::Materials),
            Fix::Guess => self.asset_guess(id, false),
            Fix::WayIn(seat) => {
                let shapes = self.asset_docs.get(id)?.loaded().ok_or("It has no model yet")?.shapes.clone();
                let found = self.asset_change(id, "Way in", |a| asset_flow::guess::way_in(a, &shapes, seat))?;
                if found { Ok(()) } else { Err(format!("there is no seat {seat}")) }
            }
            Fix::Go(step) => self.asset_step(id, *step),
        }
    }

    pub fn asset_step(&mut self, id: u64, step: StepId) -> Result<(), String> {
        let open = self.asset_docs.get_mut(id)?;
        if !open.steps().iter().any(|s| s.id == step) {
            return Err(format!("a {} has no {} step", kind_word(open.asset().kind), step.words()));
        }
        (open.step, open.refused) = (step, None);
        Ok(())
    }

    /// Marks where the model says they are: all of them again, or only what
    /// is missing.
    pub fn asset_guess(&mut self, id: u64, again: bool) -> Result<(), String> {
        let loaded = self.asset_docs.get(id)?.loaded().cloned().ok_or("It has no model yet: make that first")?;
        self.asset_change(id, "Marks from the model", |a| {
            if again {
                asset_flow::guess::set(a, &loaded.shapes);
            } else {
                asset_flow::guess::fill(a, &loaded.shapes);
            }
        })
    }

    pub(super) fn run_asset(&mut self, action: AssetAction) {
        use AssetAction as A;
        let on = match &action {
            A::Make { .. } | A::Open { .. } => None,
            A::Save(id) | A::Sheet(id) | A::StopPictures(id) | A::DrawConcept(id) | A::ModelBuilt(id) | A::ModelAi(id) | A::ModelAiStop(id) | A::ModelTurn(id) | A::ModelApart(id) | A::Guess(id) | A::TryIt(id) => Some(*id),
            A::Step { id, .. } | A::Edit { id, .. } | A::Pictures { id, .. } | A::OwnPicture { id, .. } | A::LikeFile { id, .. } | A::Like { id, .. } | A::OwnSheet { id, .. } | A::Colour { id, .. } | A::Scale { id, .. } | A::MendAll { id, .. } | A::ModelFile { id, .. } | A::Mend { id, .. } => Some(*id),
            A::MarksCopy { id, .. } | A::DamageFile { id, .. } | A::AttachmentFile { id, .. } => Some(*id),
        };
        let done = match action {
            A::Make { package, name, kind, start } => self.asset_make(&package, &name, kind, start).map(drop),
            A::Open { package, name } => self.asset_open(&package, &name).map(drop),
            A::Save(id) => self.asset_save(id),
            A::Step { id, step } => self.asset_step(id, step),
            A::Edit { id, words, run, next } => self.asset_edit(id, &words, run, *next),
            A::Pictures { id, count, like } => self.asset_pictures(id, count, like, true).map(drop),
            A::Sheet(id) => self.asset_sheet(id, true).map(drop),
            A::StopPictures(id) => self.asset_stop_pictures(id),
            A::DrawConcept(id) => self.asset_draw_concept(id).map(drop),
            A::OwnPicture { id, path } => self.asset_own_picture(id, &path).map(drop),
            A::LikeFile { id, path } => self.asset_like_file(id, &path),
            A::Like { id, like } => self.asset_like(id, like),
            A::OwnSheet { id, path } => self.asset_own_sheet(id, &path).map(drop),
            A::Colour { id, material, path } => self.asset_colour(id, &material, &path).map(drop),
            A::Scale { id, from, to, metres } => self.asset_scale(id, from, to, metres).map(drop),
            A::ModelFile { id, path } => self.asset_model_file(id, &path),
            A::ModelBuilt(id) => self.asset_model_built(id),
            A::ModelAi(id) => self.asset_model_ai_start(id),
            A::ModelAiStop(_) => self.asset_model_ai_stop(),
            A::ModelTurn(id) => self.asset_model_turned(id),
            A::ModelApart(id) => self.asset_apart(id).map(drop),
            A::Guess(id) => self.asset_guess(id, true),
            A::MarksCopy { id, from } => self.asset_marks_copy(id, &from),
            A::DamageFile { id, state, path } => self.asset_damage_file(id, state, &path).map(drop),
            A::AttachmentFile { id, step, when, path } => self.asset_attachment_file(id, step, &when, &path).map(drop),
            A::Mend { id, fix } => self.asset_mend(id, &fix),
            A::MendAll { id, step } => self.asset_mend_all(id, step).map(drop),
            A::TryIt(id) => self.asset_try(id),
        };
        if let Err(why) = done {
            if let Some(open) = on.and_then(|id| self.asset_docs.get_mut(id).ok()) {
                open.refused = Some(why.clone());
            }
            self.error(why);
        }
    }

    /// Takes in what was finished since: pictures, and the AI's model.
    pub fn poll_assets(&mut self) {
        if self.asset_docs.open.is_empty() {
            return;
        }
        self.asset_pictures_turn();
        self.asset_model_ai_turn();
    }

    /// The picture in the file `rel` of the asset's package, once it is read.
    pub(crate) fn asset_picture(&mut self, id: u64, rel: &str) -> Option<Arc<Picture>> {
        self.asset_picture_seen(id, rel).picture()
    }

    /// [`Self::asset_picture`], for a page that says why there is none.
    pub(crate) fn asset_picture_seen(&mut self, id: u64, rel: &str) -> Seen {
        let aside = self.reads_kept_aside();
        let Ok(path) = self.asset_file(id, rel) else { return Seen::Unreadable };
        self.asset_docs.pictures.get(&path, None, aside, |path| {
            let bytes = hostfs::read(path).ok()?;
            let (width, height, rgba) = decode(&bytes).ok()?;
            Some(Arc::new(Picture { width, height, rgba }))
        })
    }
}

/// A picture of a kind the pages take.
fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let rgba = image::load_from_memory(bytes).map_err(|e| format!("it is not a picture that reads: {e}"))?.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err("it is empty, or over 8192 pixels on a side".into());
    }
    Ok((w, h, rgba.into_raw()))
}

#[cfg(test)]
mod tests;
