//! The model of an asset: read from a mesh file, put together of pieces, or
//! made by AI, and always kept in the package as one `.glb` standing in the
//! asset's own space, `+X` ahead, `+Y` left, `+Z` up, world units, the
//! ground at nothing.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use ::structure_import::model::{self as file, Take};
use ::structure_import::{Material, Mesh, Scene, Triangle, Up, glb};
use asset_flow::{Asset, Facts, Fix, Kind, Part, Role, Shaped, State, StepId, Way, cut, shape};
use map::TagId;

use super::super::map_pack::Picture;
use super::super::model_build::Body;
use super::super::{App, disc_mark};
use super::joins::{Ai, AiWork};

/// How far off the ground still counts as on it, in world units.
pub(crate) const STAND: f32 = 0.01;

/// The picture of the package that colours `material`: none where a shader of
/// the game does.
pub(crate) fn painted(material: &asset_flow::Material) -> Option<&str> {
    material.colour.as_deref().filter(|_| material.shader.is_none() && material.way == Way::Import)
}

/// The model's file, read.
#[derive(Debug)]
pub(crate) struct Loaded {
    /// Each part with its box.
    pub shapes: Vec<Shaped>,
    /// Its parts, as the pages draw them.
    pub body: Body,
    scene: Scene,
    of_the_disc: bool,
    facts: Facts,
}

impl Loaded {
    pub(super) fn new(scene: Scene, of_the_disc: bool) -> Self {
        let triangles: Vec<Vec<[u32; 3]>> = scene.meshes.iter().map(|m| m.triangles.iter().map(|t| t.vertices).collect()).collect();
        let raw: Vec<shape::Raw<'_>> = scene.meshes.iter().zip(&triangles).map(|(m, triangles)| shape::Raw { name: &m.name, points: &m.positions, triangles }).collect();
        let shapes = shape::boxes(&raw);
        let names = scene.materials.iter().map(|m| m.name.clone()).collect();
        let facts = shape::facts(&asset_flow::Model::default(), &raw, names);
        Self { shapes, body: Body::of_scene(&scene, of_the_disc), scene, of_the_disc, facts }
    }

    /// What is measured, against the parts `asset` lists.
    pub(crate) fn facts(&self, asset: &Asset) -> Facts {
        let moves = |r: Role| matches!(r, Role::Wheel | Role::TurretYaw | Role::TurretPitch);
        let there = |name: &str| self.shapes.iter().any(|s| s.name == name);
        let joined = asset.model.parts.iter().filter(|p| moves(p.role) && !there(&p.name)).map(|p| p.name.clone()).collect();
        Facts { joined, ..self.facts.clone() }
    }

    pub(crate) fn triangles(&self) -> usize {
        self.facts.triangles
    }

    /// Whether a picture lies on every part of it: its corners say where on
    /// the picture they are, and not all at one place.
    pub(crate) fn paintable(&self) -> bool {
        !self.scene.meshes.is_empty() && self.scene.meshes.iter().all(|m| m.uvs.len() == m.positions.len() && m.uvs.windows(2).any(|w| w[0] != w[1]))
    }

    /// Its materials, each with the picture `asset` has for it once `read` has
    /// it: what a build puts on it (`workspace::model`).
    pub(crate) fn materials(&self, asset: &BTreeMap<String, asset_flow::Material>, mut read: impl FnMut(&str) -> Option<Arc<Picture>>) -> Vec<Material> {
        let dressed = |own: &Material| {
            let mut own = own.clone();
            if let Some(picture) = asset.get(&own.name).and_then(painted).and_then(&mut read) {
                let (width, height, rgba) = (picture.width, picture.height, picture.rgba.clone());
                own.picture = Some(::structure_import::Picture { name: own.name.clone(), width, height, rgba });
                own.colour = [1.0; 4];
            }
            own
        };
        self.scene.materials.iter().map(dressed).collect()
    }

    /// How long, wide and tall it is, in world units.
    pub(crate) fn size(&self) -> [f32; 3] {
        shape::whole(&self.shapes).map_or([0.0; 3], |b| b.size())
    }
}

/// `scene` in the asset's space: up is up, in world units, the longer way
/// along `X`, its middle over the origin and its foot on the ground. Its
/// parts and its materials each get a name of their own.
pub(super) fn stood(mut scene: Scene, take: &Take) -> Scene {
    let up = take.up.unwrap_or(scene.up);
    let scale = take.scale.unwrap_or_else(|| file::units(scene.metres.unwrap_or(1.0)));
    let turned = |v: [f32; 3]| if up == Up::Y { [v[0], -v[2], v[1]] } else { v };
    scene.meshes.retain(|m| !m.triangles.is_empty());
    for mesh in &mut scene.meshes {
        mesh.positions.iter_mut().for_each(|p| *p = turned(*p).map(|c| c * scale));
        mesh.normals.iter_mut().for_each(|n| *n = turned(*n));
    }
    let (low, high) = ends(&scene);
    if high[1] - low[1] > 1.05 * (high[0] - low[0]) {
        quarter(&mut scene);
    }
    let (low, high) = ends(&scene);
    let to = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, low[2]];
    for p in scene.meshes.iter_mut().flat_map(|m| &mut m.positions) {
        *p = std::array::from_fn(|n| p[n] - to[n]);
    }
    let mut taken = BTreeMap::new();
    for (n, mesh) in scene.meshes.iter_mut().enumerate() {
        mesh.name = shape::name_from(&mesh.name, "part", &taken);
        taken.insert(mesh.name.clone(), n);
    }
    let mut taken = BTreeMap::new();
    for (n, material) in scene.materials.iter_mut().enumerate() {
        material.name = shape::name_from(&material.name, "material", &taken);
        taken.insert(material.name.clone(), n);
    }
    // What has none is painted with one of its own, so it can be found.
    if scene.meshes.iter().flat_map(|m| &m.triangles).any(|t| t.material.is_none()) {
        let name = shape::name_from("plain", "plain", &taken);
        scene.materials.push(Material { name, colour: crate::ui::kit::tokens::NO_MATERIAL, picture: None, two_sided: false, cut_out: false });
        let plain = scene.materials.len() as u32 - 1;
        for t in scene.meshes.iter_mut().flat_map(|m| &mut m.triangles) {
            t.material.get_or_insert(plain);
        }
    }
    (scene.up, scene.metres) = (Up::Z, Some(file::metres(1.0)));
    scene
}

fn ends(scene: &Scene) -> ([f32; 3], [f32; 3]) {
    let mut all = scene.meshes.iter().flat_map(|m| &m.positions);
    let Some(first) = all.next().copied() else { return Default::default() };
    all.fold((first, first), |(lo, hi), p| (std::array::from_fn(|n| lo[n].min(p[n])), std::array::from_fn(|n| hi[n].max(p[n]))))
}

/// Turns it a quarter left, seen from above.
fn quarter(scene: &mut Scene) {
    let turned = |v: [f32; 3]| [-v[1], v[0], v[2]];
    for mesh in &mut scene.meshes {
        mesh.positions.iter_mut().for_each(|p| *p = turned(*p));
        mesh.normals.iter_mut().for_each(|n| *n = turned(*n));
    }
}

/// `mesh` with only `triangles`, and only the corners they use.
fn only(mesh: &Mesh, name: &str, triangles: impl IntoIterator<Item = Triangle>) -> Mesh {
    let mut out = Mesh { name: name.to_owned(), object: None, positions: Vec::new(), normals: Vec::new(), uvs: Vec::new(), triangles: Vec::new() };
    let mut at: BTreeMap<u32, u32> = BTreeMap::new();
    for t in triangles {
        let vertices = t.vertices.map(|v| {
            *at.entry(v).or_insert_with(|| {
                let n = v as usize;
                out.positions.push(mesh.positions[n]);
                out.normals.extend(mesh.normals.get(n));
                out.uvs.extend(mesh.uvs.get(n));
                out.positions.len() as u32 - 1
            })
        });
        out.triangles.push(Triangle { vertices, material: t.material });
    }
    out
}

/// The parts of `scene`, with the role and the pivot each had in `was`.
fn parts(scene: &Scene, was: &[Part]) -> Vec<Part> {
    let boxed = |m: &Mesh| {
        let t: Vec<[u32; 3]> = m.triangles.iter().map(|t| t.vertices).collect();
        shape::boxes(&[shape::Raw { name: &m.name, points: &m.positions, triangles: &t }]).pop()
    };
    let one = |m: &Mesh| {
        let role = was.iter().find(|p| p.name == m.name).map_or_else(|| shape::role(&m.name), |p| p.role);
        Part { name: m.name.clone(), role, pivot: boxed(m).map(|b| b.middle()).unwrap_or_default() }
    };
    scene.meshes.iter().map(one).collect()
}

impl App {
    /// Reads the model's file when it is another one than was read.
    pub(super) fn asset_model_turn(&mut self, id: u64) {
        let Ok(open) = self.asset_docs.get(id) else { return };
        let wanted = open.asset().model.file.clone();
        if open.model.as_ref().map(|m| &m.0) == wanted.as_ref() {
            return;
        }
        let read = wanted.map(|rel| {
            let path = self.asset_file(id, &rel);
            let read = path.and_then(|path| std::fs::read(&path).map_err(|e| format!("{rel}: {e}"))).and_then(|bytes| {
                let source = file::read(&bytes).map_err(|e| e.to_string())?;
                // One of ours stands already; one from elsewhere is stood.
                let scene = if source.scene.up == Up::Y { back(source.scene) } else { source.scene };
                Ok(Arc::new(Loaded::new(scene, ::content::disc_mark::holds(&bytes))))
            });
            (rel, read)
        });
        if let Ok(open) = self.asset_docs.get_mut(id) {
            open.model = read;
        }
    }

    /// Keeps `scene` as the model, in one step.
    fn asset_put_model(&mut self, id: u64, scene: &Scene, of_the_disc: bool, way: Option<Way>, words: &str) -> Result<(), String> {
        if scene.triangles() == 0 {
            return Err("There is nothing in it to draw".into());
        }
        let mut bytes = glb::write(scene).map_err(|e| e.to_string())?;
        if of_the_disc {
            bytes = disc_mark::marked_glb(&bytes)?;
        }
        let bytes = file::keep_bytes(&bytes, "glb", None, &Take::default()).map_err(|e| e.to_string())?;
        let rel = self.asset_put(id, "model", "glb", &bytes)?;
        self.asset_change(id, words, |a| {
            a.model.parts = parts(scene, &a.model.parts);
            a.model.file = Some(rel);
            if let Some(way) = way {
                (a.model.way, a.model.recipe) = (way, None);
            }
        })
    }

    /// The model from a mesh file: `.glb`, `.gltf` or `.obj`.
    pub(crate) fn asset_model_file(&mut self, id: u64, path: &Path) -> Result<(), String> {
        if self.asset_docs.get(id)?.asset().kind == Kind::Skybox {
            return Err("A sky has no model".into());
        }
        let bytes = file::keep(path, &Take::default()).map_err(|e| e.to_string())?;
        let source = file::read(&bytes).map_err(|e| e.to_string())?;
        let scene = stood(source.scene, &source.take);
        self.asset_put_model(id, &scene, ::content::disc_mark::holds(&bytes), Some(Way::Import), "Import a model")
    }

    /// The model of the pieces on the page.
    pub(crate) fn asset_model_built(&mut self, id: u64) -> Result<(), String> {
        let body = self.asset_docs.get(id)?.build.clone().ok_or("Nothing is being built")?;
        if body.pieces().is_empty() {
            return Err("There is no piece yet".into());
        }
        let scene = stood(body.scene(), &Take::default());
        self.asset_put_model(id, &scene, body.of_the_disc(), Some(Way::Build), "Build a model")?;
        self.asset_docs.get_mut(id)?.build = None;
        Ok(())
    }

    fn asset_loaded(&self, id: u64) -> Result<Arc<Loaded>, String> {
        let open = self.asset_docs.get(id)?;
        match (open.loaded(), open.model_fault()) {
            (Some(loaded), _) => Ok(loaded.clone()),
            (None, Some(why)) => Err(why.to_owned()),
            (None, None) => Err("It has no model yet: make that first".into()),
        }
    }

    /// Turns the model a quarter left. Marks go with it.
    pub(crate) fn asset_model_turned(&mut self, id: u64) -> Result<(), String> {
        let loaded = self.asset_loaded(id)?;
        let mut scene = loaded.scene.clone();
        quarter(&mut scene);
        let turned = |v: [f32; 3]| [-v[1], v[0], v[2]];
        // The marks and the file are one step: the document is made whole
        // before it is changed.
        let mut marks = self.asset_docs.get(id)?.asset().physics.marks.clone();
        for m in &mut marks {
            m.at = turned(m.at);
            if let asset_flow::What::Seat(s) = &mut m.what {
                s.enter = s.enter.map(turned);
                s.from = s.enter.and_then(|at| shape::whole(&loaded.shapes).map(|_| at)).map_or(s.from, |at| {
                    let (low, high) = ends(&scene);
                    Some(asset_flow::guess::side_of(at, &Shaped { name: String::new(), low, high }))
                });
            }
        }
        self.asset_put_model(id, &scene, loaded.of_the_disc, None, "Turn the model")?;
        let mut next = self.asset_docs.get(id)?.asset().clone();
        next.physics.marks = marks;
        self.asset_docs.get_mut(id)?.history.amend(next);
        Ok(())
    }

    /// Fewer triangles: down to `most`, shared between the parts by how many
    /// each has. A model that does not go that low is left as it is.
    pub(crate) fn asset_cut(&mut self, id: u64, most: usize) -> Result<(), String> {
        let loaded = self.asset_loaded(id)?;
        let all = loaded.triangles();
        if all <= most {
            return Err(format!("It has {all} triangles already"));
        }
        let mut scene = loaded.scene.clone();
        for mesh in &mut scene.meshes {
            let triangles: Vec<[u32; 3]> = mesh.triangles.iter().map(|t| t.vertices).collect();
            // No part is cut to nothing.
            let share = (triangles.len() * most / all).max(12.min(triangles.len()));
            let left = cut::cut(&mesh.positions, &triangles, share);
            let left = left.into_iter().map(|(n, vertices)| Triangle { vertices, material: mesh.triangles[n].material });
            *mesh = only(mesh, &mesh.name, left.collect::<Vec<_>>());
        }
        scene.meshes.retain(|m| !m.triangles.is_empty());
        let now = scene.triangles();
        if now > most {
            return Err(format!("It was left as it is: {now} triangles is as low as it goes without changing its shape, and {most} were asked for. Join or take out small parts to go lower"));
        }
        self.asset_put_model(id, &scene, loaded.of_the_disc, None, "Fewer triangles")
    }

    /// Makes `part` a part of its own: the loose piece of the model that is
    /// where it says it turns.
    pub(crate) fn asset_split(&mut self, id: u64, part: &str) -> Result<(), String> {
        let loaded = self.asset_loaded(id)?;
        let pivot = self.asset_docs.get(id)?.asset().part(part).ok_or_else(|| format!("there is no part {part}"))?.pivot;
        let mut near: Option<(f32, usize, Vec<usize>)> = None;
        for (n, mesh) in loaded.scene.meshes.iter().enumerate() {
            let triangles: Vec<[u32; 3]> = mesh.triangles.iter().map(|t| t.vertices).collect();
            let pieces = cut::loose(&mesh.positions, &triangles);
            // One piece is all of a part: there is nothing to take out of it.
            for piece in pieces.into_iter().skip(1) {
                let only: Vec<[u32; 3]> = piece.iter().map(|t| triangles[*t]).collect();
                let Some(b) = shape::boxes(&[shape::Raw { name: "", points: &mesh.positions, triangles: &only }]).pop() else { continue };
                let off = (0..3).map(|k| (b.middle()[k] - pivot[k]).powi(2)).sum::<f32>().sqrt();
                let reach = b.size().into_iter().fold(0.0f32, f32::max) / 2.0;
                if off <= reach && near.as_ref().is_none_or(|(least, ..)| off < *least) {
                    near = Some((off, n, piece));
                }
            }
        }
        let Some((_, n, piece)) = near else {
            return Err(format!("{part} is one piece with what it is on, so there is no edge to cut along. Take it apart where the model was made, or make another draft"));
        };
        let mut scene = loaded.scene.clone();
        let mesh = scene.meshes[n].clone();
        let (out, stay): (Vec<_>, Vec<_>) = mesh.triangles.iter().enumerate().partition(|(t, _)| piece.contains(t));
        scene.meshes[n] = only(&mesh, &mesh.name, stay.into_iter().map(|(_, t)| *t));
        scene.meshes.push(only(&mesh, part, out.into_iter().map(|(_, t)| *t)));
        self.asset_put_model(id, &scene, loaded.of_the_disc, None, "Cut a part off")
    }

    /// Makes every loose piece of the parts a part of its own, up to what a
    /// model holds. How many parts there are then.
    pub(crate) fn asset_apart(&mut self, id: u64) -> Result<usize, String> {
        let loaded = self.asset_loaded(id)?;
        let most = ::content_kit::brought::MAX_PARTS;
        let mut scene = loaded.scene.clone();
        let mut found: Vec<(usize, Vec<usize>)> = Vec::new();
        for (n, mesh) in scene.meshes.iter().enumerate() {
            let triangles: Vec<[u32; 3]> = mesh.triangles.iter().map(|t| t.vertices).collect();
            found.extend(cut::loose(&mesh.positions, &triangles).into_iter().skip(1).map(|p| (n, p)));
        }
        if found.is_empty() {
            return Err("Each part is one piece already".into());
        }
        // The largest get a part of their own; the rest stay where they are.
        found.sort_by_key(|(n, p)| (std::cmp::Reverse(p.len()), *n));
        found.truncate(most.saturating_sub(scene.meshes.len()));
        if found.is_empty() {
            return Err(format!("A model has up to {most} parts, and this one has them"));
        }
        let mut taken: BTreeMap<String, usize> = scene.meshes.iter().enumerate().map(|(n, m)| (m.name.clone(), n)).collect();
        let mut new = Vec::new();
        for (n, mesh) in scene.meshes.iter_mut().enumerate() {
            let mut stay: Vec<bool> = vec![true; mesh.triangles.len()];
            for (_, piece) in found.iter().filter(|(on, _)| *on == n) {
                piece.iter().for_each(|t| stay[*t] = false);
                let name = shape::name_from(&mesh.name, "part", &taken);
                taken.insert(name.clone(), 0);
                new.push(only(mesh, &name, piece.iter().map(|t| mesh.triangles[*t])));
            }
            let left: Vec<Triangle> = mesh.triangles.iter().zip(&stay).filter(|(_, stay)| **stay).map(|(t, _)| *t).collect();
            *mesh = only(mesh, &mesh.name, left);
        }
        scene.meshes.extend(new);
        self.asset_put_model(id, &scene, loaded.of_the_disc, None, "Take the parts apart")?;
        Ok(scene.meshes.len())
    }

    pub(crate) fn asset_model_ai_start(&mut self, id: u64) -> Result<(), String> {
        if let Some(why) = self.asset_ai_off() {
            return Err(why.into());
        }
        let open = self.asset_docs.get(id)?;
        let asset = open.asset();
        let Some(sheet) = &asset.concept.sheet else { return Err("Make the model sheet on the Concept page first".into()) };
        if sheet.scale <= 0.0 {
            return Err("Drag a known length on the model sheet first, so it comes out its real size".into());
        }
        let (package, name) = (open.package.clone(), asset.name.clone());
        // It reads the saved file, and refuses one that was changed since.
        self.asset_save(id)?;
        self.ai_start(&package, &name)?;
        Ok(())
    }

    pub(crate) fn asset_model_started(&mut self) {
        let state = self.asset_model_ai.json();
        self.asset_docs.building = state["package"].as_str().zip(state["asset"].as_str())
            .and_then(|(package, name)| self.asset_docs.find(package, name))
            .map(|open| (open.id, "Reading the model sheet".to_owned(), None));
    }

    pub(crate) fn asset_model_ai_stop(&mut self) -> Result<(), String> {
        self.ai_stop()
    }

    /// The model that is being built for `id`.
    pub(crate) fn asset_ai_work(&self, id: u64) -> Option<AiWork> {
        self.asset_docs.building.as_ref().filter(|b| b.0 == id).map(|(_, words, done)| AiWork { words: words.clone(), done: *done })
    }

    pub(crate) fn asset_model_ai_turn(&mut self) {
        let Some((id, ..)) = self.asset_docs.building else { return };
        let end = match self.ai_says() {
            Ai::Running(AiWork { words, done }) => {
                self.asset_docs.building = Some((id, words, done));
                return;
            }
            Ai::Idle => Ok(()),
            Ai::Done => self.asset_reread(id),
            Ai::Failed(why) => Err(why),
        };
        self.asset_docs.building = None;
        if let Err(why) = end {
            if let Ok(open) = self.asset_docs.get_mut(id) {
                open.refused = Some(why.clone());
            }
            self.error(why);
        }
    }

    /// Takes in the file another part of ick wrote, as one step.
    fn asset_reread(&mut self, id: u64) -> Result<(), String> {
        let open = self.asset_docs.get(id)?;
        if open.history.dirty() {
            return Err("You changed the open asset while the model was being built. Your edits are still open and the model is saved in the package".into());
        }
        let (package, name) = (open.package.clone(), open.asset().name.clone());
        let saved = super::read(&self.asset_dir(&package)?, &name)?;
        let words = if self.asset_model_ai.json()["source"] == "recipe" { "Build from recipe" } else { "Model by AI" };
        self.asset_edit(id, words, None, saved)?;
        self.asset_docs.get_mut(id)?.build = None;
        self.asset_docs.get_mut(id)?.history.mark_saved();
        Ok(())
    }

    /// Why the asset does not go in a level yet: the first thing to mend,
    /// and then what the level itself lacks.
    pub(crate) fn asset_try_off(&self, id: u64) -> Option<String> {
        let open = self.asset_docs.get(id).ok()?;
        match open.asset().kind {
            Kind::Vehicle => {}
            Kind::Weapon => return Some("The compiler cannot build weapon tags yet".to_owned()),
            Kind::Skybox => return Some("The compiler cannot build skybox tags yet".to_owned()),
        }
        if let Some(why) = ::asset_compile::authored_refusal(open.asset()) {
            return Some(why.to_string());
        }
        let all = open.steps();
        let stops = all.iter().filter(|s| s.id != StepId::TryIt);
        for step in stops {
            if let Some(f) = step.faults.iter().find(|f| f.stops) {
                return Some(format!("{}: {}", step.id.words(), f.words));
            }
            if step.state == State::Missing {
                return Some(format!("{} is missing", step.id.words()));
            }
        }
        self.asset_compile_off().map(str::to_owned)
    }

    pub(crate) fn asset_put_off(&self, id: u64) -> Option<String> {
        self.asset_try_off(id).or_else(|| {
            if self.asset_placed_tag(id).is_some() {
                return None;
            }
            let Some(kind) = self.placing_block(map::FourCC(*b"vehi")) else {
                return Some("This level has no vehicle palette".into());
            };
            if let Some(why) = self.session.add_refusal(kind) {
                return Some(why.to_owned());
            }
            self.session.ground_below(self.session.camera().target).is_none()
                .then(|| "Point the level's camera at ground where the vehicle can stand".to_owned())
        })
    }

    /// Puts it in the open level's draft and shows it there.
    pub(crate) fn asset_try(&mut self, id: u64) -> Result<(), String> {
        self.asset_try_at(id, None).map(drop)
    }

    pub(crate) fn asset_try_at(&mut self, id: u64, at: Option<[f32; 3]>) -> Result<TagId, String> {
        if let Some(why) = self.asset_try_off(id) {
            return Err(why);
        }
        self.asset_save(id)?;
        let open = self.asset_docs.get(id)?;
        let (package, name) = (open.package.clone(), open.asset().name.clone());
        let path = self.asset_tag_path(id)?;
        let tag = self.asset_compiled(&package, &name, &path, at)?;
        self.bring_world_forward();
        self.frame_selection();
        Ok(tag)
    }

    /// Everything the page mends by itself, one press.
    pub(crate) fn asset_mend_all(&mut self, id: u64, step: StepId) -> Result<usize, String> {
        let history = self.asset_docs.get(id)?.history.clone();
        let result: Result<_, String> = (|| {
            let mut done = 0;
            // A mend can change what else is wrong: each is asked for afresh.
            for _ in 0..16 {
                let open = self.asset_docs.get(id)?;
                let faults = open.steps().into_iter().filter(|s| s.id == step).flat_map(|s| s.faults);
                let Some(fix) = faults.filter_map(|f| f.fix).find(|f| !matches!(f, Fix::Go(_) | Fix::Paint(_))) else { break };
                let before = open.asset().clone();
                self.asset_mend(id, &fix)?;
                if self.asset_docs.get(id)?.asset() == &before {
                    break;
                }
                done += 1;
            }
            Ok((done, self.asset_docs.get(id)?.asset().clone()))
        })();
        self.asset_docs.get_mut(id)?.history = history;
        self.asset_model_turn(id);
        let (done, next) = result?;
        if done > 0 {
            self.asset_edit(id, &format!("Fix {}", step.words()), None, next)?;
        }
        Ok(done)
    }
}

/// A file of ours read back: `glb` writes `(x, y, z)` as `(x, z, -y)`, in
/// metres.
pub(super) fn back(mut scene: Scene) -> Scene {
    let scale = file::units(scene.metres.unwrap_or(1.0));
    for mesh in &mut scene.meshes {
        mesh.positions.iter_mut().for_each(|p| *p = [p[0], -p[2], p[1]].map(|c| c * scale));
        mesh.normals.iter_mut().for_each(|n| *n = [n[0], -n[2], n[1]]);
    }
    (scene.up, scene.metres) = (Up::Z, Some(file::metres(1.0)));
    scene
}
