//! One cancellable job for the Model step (docs/tools/mesh-recipe/recipe.md).
//! The worker has no access to the open document. It hands back a set of
//! files for the package journal, only applied if the inputs still match.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::{fs, thread};

use asset_flow::{Asset, Material, Way};
use image::RgbaImage;
use mesh_recipe::{SheetViews, steps};
use serde_json::{Value, json};

use super::activity::Amount;
use super::asset_maker::picture_references::{provenance_has_halo, read_reference};
use super::rush_session::Harness;
use super::{App, package_doc, rush_run};
use crate::asset_maker::references::Origin;

mod writer;
use writer::{Connection, Stop};

const TRIES: usize = 4;
const ATLAS: u32 = 1024;
type Files = BTreeMap<String, Option<Vec<u8>>>;

#[derive(Default)]
pub struct State {
    id: Option<u64>,
    status: &'static str,
    step: String,
    attempt: usize,
    limit: usize,
    asset: String,
    package: String,
    source: String,
    result: Value,
    stop: Arc<Stop>,
}

impl State {
    pub(super) fn running(&self) -> bool {
        self.status == "running"
    }

    pub(super) fn activity(&self, id: u64) -> Option<(&str, Amount, Option<&'static str>)> {
        if self.id != Some(id) || self.status != "running" {
            return None;
        }
        let amount = Amount::Steps { done: self.attempt.saturating_sub(1) as u64, of: self.limit as u64 };
        let tip = (!self.stop.cancelled()).then_some("Stop building the model and keep the existing files");
        Some((&self.step, amount, tip))
    }

    pub fn json(&self) -> Value {
        let Some(id) = self.id else { return json!({"state":"idle"}) };
        let state = if self.status == "running" && self.stop.cancelled() { "stopping" } else { self.status };
        json!({"id":id, "state":state, "asset":self.asset, "package":self.package, "source":self.source,
            "step":self.step, "attempt":self.attempt, "limit":self.limit, "result":self.result})
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn asset_model_provider(&self) -> &'static str {
        if self.imagegen.source_name() == "claude" { "claude" } else { "codex" }
    }

    pub fn asset_model_state(&mut self) -> Value {
        self.poll_jobs();
        self.asset_model_ai_turn();
        self.asset_model_ai.json()
    }

    pub fn asset_model_stop(&mut self) -> Result<(), String> {
        let id = self.asset_model_ai.id.filter(|_| self.asset_model_ai.status == "running")
            .ok_or("There is no model build running")?;
        self.jobs.stop(id)
    }
}

struct Input {
    asset: Asset,
    folder: String,
    sheet: Vec<u8>,
    concept: Option<Vec<u8>>,
    recipe: Option<String>,
    agent: Option<Harness>,
}

struct Output {
    files: Files,
    result: Value,
}

enum Update {
    Stage(usize, String),
    End(Result<Output, String>),
}

pub(super) struct Work {
    rx: mpsc::Receiver<Update>,
    stop: Arc<Stop>,
    before: Files,
    directory: PathBuf,
    by: String,
}

// Package-relative paths only. A link could substitute a picture from the
// disc or direct a write outside the package.
fn path(dir: &Path, relative: &str) -> Result<PathBuf, String> {
    if !::workspace::h2pkg::safe_path(relative) {
        return Err(format!("{relative:?} is not a file in this package"));
    }
    let mut path = dir.to_owned();
    for piece in relative.split('/') {
        path.push(piece);
        if path.is_symlink() {
            return Err(format!("Choose a file in the package. {relative} goes through a link"));
        }
    }
    Ok(path)
}

fn snapshot(dir: &Path, file: &str) -> Result<Option<Vec<u8>>, String> {
    let path = path(dir, file)?;
    match fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{file}: {e}")),
        Ok(m) if !m.is_file() || m.len() > ::workspace::MAX_FILE_BYTES => Err(format!("{file} is not a file the package can hold")),
        Ok(_) => fs::read(&path).map(Some).map_err(|e| format!("{file}: {e}")),
    }
}

fn picture(app: &App, dir: &Path, file: &str, sends: bool, window: bool) -> Result<Vec<u8>, String> {
    let path = path(dir, file)?;
    let bytes = read_reference(&path)?;
    if sends && content::disc_mark::holds(&bytes) {
        return Err(format!("ai.disc_upload: {file} is a picture of the game. Use a concept or sheet made from it"));
    }
    if sends && app.picture_file_origin(&path) != Origin::Own {
        let derived = fs::read(path.with_extension("provenance.json"))
            .is_ok_and(|bytes| provenance_has_halo(&bytes));
        if !derived || !window {
            return Err(format!("ai.disc_upload: {file} uses pictures of the game. Press AI from the concept in the window to use a concept or sheet made from those pictures"));
        }
    }
    Ok(bytes)
}

impl Work {
    pub fn start(app: &mut App, id: u64, params: &Value, window: bool) -> Result<Self, String> {
        if app.asset_model_ai.status == "running" {
            return Err("Stop the current model build or let it finish first".into());
        }
        app.asset_model_ai_turn();
        let name = params["asset"].as_str().ok_or("Choose an asset")?;
        if !asset_flow::doc::is_name(name) { return Err("Give the asset's name in the package".into()); }
        let data = app.data_root();
        let package = params["package"].as_str().map(str::to_owned).or_else(|| package_doc::target(&data))
            .ok_or("Choose a local package for the asset")?;
        let directory = package_doc::local_dir(&data, &package).map_err(|e| e.to_string())?
            .canonicalize().map_err(|e| e.to_string())?;
        let source = params["source"].as_str().unwrap_or_else(|| app.asset_model_provider());
        let agent = match source {
            "codex" => Some(Harness::Codex),
            "claude" => Some(Harness::Claude),
            "recipe" => None,
            _ => return Err("Choose codex, claude or recipe".into()),
        };
        let recipe_path = params["recipe"].as_str();
        if agent.is_some() && recipe_path.is_some() {
            return Err("Choose the recipe source to use a local YAML file".into());
        }
        let file = format!("assets/{name}/asset.yaml");
        let text = snapshot(&directory, &file)?.ok_or_else(|| format!("Save {name} in {package} first"))?;
        let asset: Asset = serde_yaml_ng::from_slice(&text).map_err(|e| format!("{file}: {e}"))?;
        asset.check().map_err(|e| e.to_string())?;
        if name != asset.name { return Err(format!("{file} describes another asset")); }
        let mut before = BTreeMap::from([(file, Some(text))]);
        let drawing = asset.concept.sheet.as_ref().ok_or("Make the four-view model sheet first")?;
        if drawing.scale <= 0.0 {
            return Err("Mark a known length on the model sheet first".into());
        }
        let sheet = picture(app, &directory, &drawing.picture, agent.is_some(), window)?;
        before.insert(drawing.picture.clone(), Some(sheet.clone()));
        let (concept, recipe) = if agent.is_some() {
            let picked = asset.picture().ok_or("Pick a concept picture first")?;
            let bytes = picture(app, &directory, &picked.picture, true, window)?;
            before.insert(picked.picture.clone(), Some(bytes.clone()));
            (Some(bytes), None)
        } else {
            let bytes = if let Some(file) = recipe_path {
                let file = Path::new(file);
                let meta = fs::metadata(file).map_err(|why| format!("Reading the recipe {}: {why}", file.display()))?;
                if !meta.is_file() || meta.len() > ::workspace::MAX_FILE_BYTES {
                    return Err("Choose a YAML file small enough for the package".into());
                }
                fs::read(file).map_err(|why| format!("Reading the recipe {}: {why}", file.display()))?
            } else {
                let file = asset.model.recipe.as_deref().ok_or("This model has no saved recipe")?;
                let bytes = snapshot(&directory, file)?.ok_or_else(|| format!("The recipe {file} is missing"))?;
                before.insert(file.to_owned(), Some(bytes.clone()));
                bytes
            };
            (None, Some(String::from_utf8(bytes).map_err(|_| "Save the recipe as UTF-8 YAML")?))
        };
        let folder = next_folder(&directory, &asset)?;
        for file in outputs(&folder) {
            before.insert(file, None);
        }
        let stop = Arc::new(Stop::default());
        let signal = stop.clone();
        let (tx, rx) = mpsc::channel();
        let input = Input { asset, folder, sheet, concept, recipe, agent };
        thread::Builder::new().name("model recipe".into()).spawn(move || {
            let result = input.build(signal, &tx);
            let _ = tx.send(Update::End(result));
        }).map_err(|e| format!("Starting the model build: {e}"))?;
        *app.asset_model_ai = State {
            id: Some(id), status: "running", asset: name.into(), package,
            source: source.into(), step: "Reading the model sheet".into(), stop: stop.clone(),
            limit: if agent.is_some() { TRIES } else { 1 }, ..Default::default()
        };
        app.asset_model_started();
        Ok(Self { rx, stop, before, directory, by: super::package_journal::by() })
    }

    pub fn cancel(&self) { self.stop.cancel(); }

    pub fn advance(&mut self, app: &mut App, mut log: impl FnMut(String)) -> Result<Option<()>, String> {
        loop {
            let state = &mut app.asset_model_ai;
            let outcome = match self.rx.try_recv() {
                Ok(Update::Stage(attempt, step)) => {
                    state.attempt = attempt;
                    state.step = format!("Try {attempt} of {}. {step}", state.limit);
                    log(state.step.clone());
                    continue;
                }
                Ok(Update::End(result)) => result,
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(mpsc::TryRecvError::Disconnected) => Err("The model worker ended without a result".into()),
            };
            if self.stop.cancelled() {
                state.status = "stopped";
                state.step = "Stopped".into();
                return Ok(Some(()));
            }
            let saved = outcome.and_then(|out| self.save(app, out));
            let state = &mut app.asset_model_ai;
            return match saved {
                Ok(result) => {
                    state.status = "done";
                    state.step = if result["matched"] == true { "Built the model" } else { "Draft saved. Check the outlines" }.into();
                    log(state.step.clone());
                    state.result = result;
                    Ok(Some(()))
                }
                Err(why) => {
                    state.status = "failed";
                    state.step = why.clone();
                    Err(why)
                }
            };
        }
    }

    fn save(&self, app: &App, mut out: Output) -> Result<Value, String> {
        let data = app.data_root();
        let state = &app.asset_model_ai;
        let (loaded, dir) = package_doc::loaded_local(&data, &state.package).map_err(|e| e.to_string())?;
        if dir.canonicalize().map_err(|e| e.to_string())? != self.directory {
            return Err("The package has moved. Reopen the asset".into());
        }
        for (file, was) in &self.before {
            if snapshot(&self.directory, file)?.as_ref() != was.as_ref() {
                return Err(format!("{file} changed while the model was being built. Your edit is kept"));
            }
        }
        let manifest = &loaded.package.manifest;
        let mut after = manifest.clone();
        register(&mut after, &state.asset, &out.files);
        let change = super::package_journal::as_by(&self.by, || package_doc::put_asset_set(&data, &state.package, manifest, &after, &out.files,
            format!("Build the model for {}", state.asset))).map_err(|e| e.to_string())?;
        out.result["change"] = json!(change);
        Ok(out.result)
    }
}

// The compiler reads Loaded::files. Register the source and its generated
// inputs together as data, without creating any tags at the Model step.
fn register(manifest: &mut ::content::package::Manifest, name: &str, files: &Files) {
    use ::content::package::{Item, Kind};
    let doc = format!("assets/{name}/asset.yaml");
    let prefix = format!("assets/{name}/recipe/");
    let inputs = files.keys().filter(|file| file.starts_with(&prefix)).cloned();
    if let Some(item) = manifest.items.iter_mut().find(|i| i.kind == Kind::Data && i.source.as_ref() == Some(&doc)) {
        item.inputs.retain(|file| !file.starts_with(&prefix));
        item.inputs.extend(inputs);
    } else {
        manifest.items.push(Item {
            kind: Kind::Data, source: Some(doc), inputs: inputs.collect(),
            tag: None, maps: Default::default(), replaces: None, was: None, like: None, preset: None,
        });
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if !self.stop.cancelled() { self.cancel(); }
    }
}

// The tab's undo restores paths. Keep older files intact so they still
// show the right shape and paint when that happens.
fn next_folder(dir: &Path, asset: &Asset) -> Result<String, String> {
    let root = format!("{}/recipe", asset.folder());
    for n in 1..=u32::MAX {
        let folder = format!("{root}/{n}");
        if !path(dir, &folder)?.try_exists().map_err(|e| format!("{folder}: {e}"))? {
            return Ok(folder);
        }
    }
    Err("There is no free model number".into())
}

fn outputs(folder: &str) -> [String; 7] {
    ["model.glb", "model.yaml", "colour.png", "left.png", "front.png", "top.png", "back.png"]
        .map(|file| format!("{folder}/{file}"))
}

fn png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    bitmap_edit::encode_png(image.width(), image.height(), image.as_raw()).map_err(|e| e.to_string())
}

fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let (w, h) = reader.into_dimensions().map_err(|e| format!("Reading the picture: {e}"))?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w * h > 24_000_000 {
        return Err("Use a picture up to 24 megapixels and 8192 pixels on either side".into());
    }
    image::load_from_memory(bytes).map(|p| p.into_rgba8()).map_err(|e| e.to_string())
}

impl Input {
    fn build(mut self, stop: Arc<Stop>, tx: &mpsc::Sender<Update>) -> Result<Output, String> {
        let stage = |n, step: &str| {
            stop.check()?;
            tx.send(Update::Stage(n, step.to_owned())).map_err(|_| "The model job closed".to_owned())
        };
        stage(1, "Reading the four views")?;
        let sheet = self.asset.concept.sheet.as_ref().ok_or("Make the model sheet first")?;
        let drawing = decode(&self.sheet)?;
        let views = SheetViews::new(sheet, &drawing)?;
        let result = if let Some(agent) = self.agent {
            let concept = png(&decode(self.concept.as_ref().ok_or("Pick a concept picture")?)?)?;
            let sheet_png = png(&drawing)?;
            let mut writer = Connection {
                agent, concept: &concept, sheet: &sheet_png, stop: stop.clone(),
                run: rush_run::system_runner(), rush: rush_run::find_rush()?,
            };
            steps::run(&mut writer, sheet, &views, &self.asset.concept.words, TRIES, stage)?
        } else {
            stage(1, "Rebuilding the edited recipe")?;
            let recipe = self.recipe.ok_or("Choose a recipe")?;
            let mesh = mesh_recipe::build(&recipe)?;
            let differences = mesh_recipe::compare(&mesh, &views);
            let best = steps::Draft { recipe, mesh, differences, attempt: 1 };
            steps::ResultOfSteps { best, attempts: 1, last_fault: None }
        };
        let mut draft = result.best;
        stage(result.attempts, "Painting the colour texture")?;
        let colour = mesh_recipe::paint(&draft.mesh, &views, ATLAS);
        draft.mesh.stand();
        let glb = mesh_recipe::glb(&draft.mesh, &colour)?;
        stage(result.attempts, "Checking the game model")?;
        let source = structure_import::model::read(&glb).map_err(|e| e.to_string())?;
        let plan = structure_import::model::plan(&source, &self.asset.name, None).map_err(|e| e.to_string())?;
        plan.model.check().map_err(|e| e.to_string())?;
        let [model, recipe, texture, left, front, top, back] = outputs(&self.folder);
        let mut files = Files::new();
        let mut views = Vec::new();
        for (d, file) in draft.differences.iter().zip([left, front, top, back]) {
            views.push(json!({"view":d.view, "overlap":d.overlap, "too_big":d.too_big, "too_small":d.too_small, "picture":file}));
            files.insert(file, Some(png(&d.picture)?));
        }
        let matched = draft.worst_overlap() >= steps::TARGET;
        let way = if self.agent.is_some() { Way::Ai } else { Way::Build };
        let previous_colour = self.asset.model.recipe.as_deref()
            .and_then(|path| path.strip_suffix("/model.yaml"))
            .map(|dir| format!("{dir}/colour.png"));
        self.asset.model.way = way;
        self.asset.model.file = Some(model.clone());
        self.asset.model.recipe = Some(recipe.clone());
        self.asset.model.parts = draft.mesh.parts.iter().map(|p| p.info.clone()).collect();
        let mut counts = BTreeMap::new();
        for part in &draft.mesh.parts {
            counts.insert(&part.info.name, part.triangles.len());
            for triangle in &part.triangles {
                let m = self.asset.materials.entry(triangle.material.clone()).or_insert_with(Material::default);
                if m.shader.is_none() && (m.colour.is_none() || m.colour == previous_colour) {
                    m.colour = Some(texture.clone());
                    m.way = way;
                }
            }
        }
        self.asset.check().map_err(|e| e.to_string())?;
        let asset_yaml = serde_yaml_ng::to_string(&self.asset).map_err(|e| e.to_string())?;
        files.insert(self.asset.file(), Some(asset_yaml.into_bytes()));
        files.insert(model.clone(), Some(glb));
        files.insert(recipe.clone(), Some(draft.recipe.into_bytes()));
        files.insert(texture.clone(), Some(png(&colour)?));
        let result = json!({"file":model,"recipe":recipe,"colour":texture,"views":views,"matched":matched,
            "attempt":draft.attempt,"triangles":draft.mesh.triangles(),"parts":counts,"notes":plan.notes,
            "last_fault":result.last_fault});
        stop.check()?;
        Ok(Output { files, result })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_flow::{Kind, Sheet, Start, View};
    use image::Rgba;

    const BOX: &str = "parts:\n  - name: block\n    role: body\n    pivot: [0.25, 0, 0]\n    shapes:\n      - {type: box, size: [1,1,1], material: paint}\n";

    fn drawing() -> (Sheet, Vec<u8>) {
        let mut picture = RgbaImage::from_pixel(84, 22, Rgba([255; 4]));
        let mut sheet = Sheet { picture: "assets/block/sheet.png".into(), views: BTreeMap::new(), scale: 1. / 16. };
        for (i, view) in View::ALL.into_iter().enumerate() {
            let x = 2 + i as u32 * 20;
            sheet.views.insert(view, [x, 2, 16, 16]);
            for u in x..x + 16 {
                for v in 2..18 { picture.put_pixel(u, v, Rgba([140, 50, 20, 255])); }
            }
        }
        (sheet, png(&picture).unwrap())
    }

    #[test]
    fn edited_recipe_passes_the_model_importer_with_its_scale_pivot_and_paint() {
        let (sheet, bytes) = drawing();
        let mut asset = Asset::new("block", Kind::Weapon, Start::Scratch).unwrap();
        asset.concept.sheet = Some(sheet);
        let input = Input { asset, folder: "assets/block/recipe/1".into(), sheet: bytes, concept: None, agent: None, recipe: Some(BOX.into()) };
        let (tx, _rx) = mpsc::channel();
        let output = input.build(Arc::default(), &tx).unwrap();
        let result = &output.result;
        assert_eq!(result["matched"], true);
        assert_eq!(result["parts"]["block"], 12);
        assert_eq!(result["views"].as_array().unwrap().len(), 4);
        let glb = output.files[result["file"].as_str().unwrap()].as_ref().unwrap();
        let source = structure_import::model::read(glb).unwrap();
        let plan = structure_import::model::plan(&source, "block", None).unwrap();
        assert!(plan.size.iter().all(|v| (v - 1.).abs() < 1e-5));
        assert_eq!(plan.model.parts[0].name, "block");
        let bone = plan.model.bones.iter().position(|b| b.name == "block").unwrap();
        assert!((plan.model.bones[bone].translation[0] - 0.25).abs() < 1e-5);
        assert!((plan.model.places()[bone].t[2] - 0.5).abs() < 1e-5);
        assert!(plan.model.bounds().0[2].abs() < 1e-5);
        assert!(plan.model.parts[0].vertices.iter().all(|v| v.bones[0] == (bone as i16, 1.)));
        assert_eq!(plan.model.paints[0].name, "paint");
        assert_eq!(output.files[result["recipe"].as_str().unwrap()].as_deref(), Some(BOX.as_bytes()));
    }

    #[test]
    fn two_rigid_parts_and_their_paints_reach_the_game_tags() {
        use ::workspace::{base::Base, brought};
        let tmp = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(tmp.path().join("data"));
        app.session.build_scenes = false;
        let map = tmp.path().join("court.map");
        let bytes = content_kit::fixture::fixture(0);
        fs::write(&map, &bytes).unwrap();
        app.dispatch(crate::app::Action::OpenSource(map));
        let text = format!("{BOX}  - name: lid\n    role: door\n    pivot: [0,-0.5,0.5]\n    shapes:\n      - {{type: plate, size: [1,1,0.125], at: [0,0,0.5625], material: trim}}");
        let mesh = mesh_recipe::build(&text).unwrap();
        let atlas = RgbaImage::from_pixel(32, 32, Rgba([81, 103, 200, 255]));
        let glb = mesh_recipe::glb(&mesh, &atlas).unwrap();
        let path = r"mine\block";
        let plan = app.mesh_reading(path, glb.clone()).unwrap().plan.unwrap();
        assert_eq!(plan.model.parts.len(), 2);
        assert_eq!(plan.model.paints.len(), 2);
        assert!((plan.size[2] - 1.125).abs() < 1e-5);
        let lid = plan.model.parts.iter().find(|p| p.name == "lid").unwrap();
        let joint = plan.model.bones.iter().position(|b| b.name == "lid").unwrap();
        assert!((plan.model.places()[joint].t[1] + 0.5).abs() < 1e-5);
        assert!(lid.vertices.iter().all(|v| v.bones[0] == (joint as i16, 1.)));
        let paint = &plan.model.paints[lid.faces[0].paint];
        assert_eq!(paint.name, "trim");
        assert_eq!(&paint.picture.pixels[..4], &[81, 103, 200, 255]);
        let built = brought::build(Base::Bytes(&bytes), &[brought::Mesh { path, glb: &glb }]).unwrap();
        for group in ["hlmt", "mode", "bitm", "shad"] {
            assert!(built.models[0].iter().any(|(g, _, _)| g.to_string() == group), "{group}");
        }
    }

    #[test]
    fn stopped_and_stale_results_cannot_replace_the_asset() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(tmp.path().to_owned());
        package_doc::new(tmp.path(), "mine", "Mine").unwrap();
        let dir = package_doc::local_dir(tmp.path(), "mine").unwrap().canonicalize().unwrap();
        let file = "assets/block/asset.yaml".to_owned();
        fs::create_dir_all(dir.join("assets/block")).unwrap();
        fs::write(dir.join(&file), b"edited").unwrap();
        let (tx, rx) = mpsc::channel();
        let mut job = Work {
            directory: dir.clone(), before: BTreeMap::from([(file.clone(), Some(b"old".to_vec()))]),
            stop: Arc::default(), by: "owner".into(), rx,
        };
        app.asset_model_ai.package = "mine".into();
        app.asset_model_ai.asset = "block".into();
        let send = || tx.send(Update::End(Ok(Output {
            files: BTreeMap::from([(file.clone(), Some(b"new".to_vec()))]), result: json!({}),
        }))).unwrap();
        send();
        assert!(job.advance(&mut app, |_| {}).unwrap_err().contains("changed"));
        job.before.insert(file.clone(), Some(b"edited".to_vec()));
        send();
        job.cancel();
        assert_eq!(job.advance(&mut app, |_| {}).unwrap(), Some(()));
        assert_eq!(fs::read(dir.join(&file)).unwrap(), b"edited");
        let prior = ::workspace::journal::read(&dir).unwrap().changes.len();
        let asset = Asset::new("block", Kind::Weapon, Start::Scratch).unwrap();
        let folder = next_folder(&dir, &asset).unwrap();
        let glb = format!("{folder}/model.glb");
        let output = Output {
            files: BTreeMap::from([(file.clone(), Some(b"new".to_vec())), (glb.clone(), Some(vec![1]))]),
            result: json!({}),
        };
        job.stop = Arc::default();
        tx.send(Update::End(Ok(output))).unwrap();
        job.advance(&mut app, |_| {}).unwrap();
        let changes = ::workspace::journal::read(&dir).unwrap().changes;
        assert_eq!(changes.len(), prior + 1);
        assert_eq!(app.asset_model_ai.result["change"], changes[prior].id);
        let (loaded, _) = package_doc::loaded_local(tmp.path(), "mine").unwrap();
        assert_eq!(loaded.files[&file], b"new");
        assert_eq!(loaded.files[&glb], [1]);
        assert_ne!(next_folder(&dir, &asset).unwrap(), folder);
    }
}
