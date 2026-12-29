//! A mesh file to a model of its own (docs/apps/studio/structure-import.md,
//! "A model of its own").
//!
//! [`keep`] makes the file one `.glb` that stands alone, with how it is taken
//! ([`Take`]) in it: the source of a package's `model` item. [`read`] reads
//! such a file, and [`plan`] turns it into the model `content_kit::brought`
//! writes as tags, with its size and every change made to it in words.
//!
//! Its axes and unit are turned as a level's are ([`crate::build`]). Its
//! bones are its own, or those of a game model ([`Skeleton`]) matched by
//! name.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use content::disc_mark;
use content_kit::brought::{self, Bone, Brought, Face, MAX_BONES, MAX_PARTS, PART_TRIANGLES, PART_VERTICES, Paint, Part, Vertex, name_of, numbered};
use content_kit::texture::Rgba;
use map::build::{Block, FixupKind};
use map::TagId;
use serde::{Deserialize, Serialize};

use crate::build::{Options, Space};
use crate::gltf::{self, Follows, Joint, Skin};
use crate::scene::{Material, Mesh, Picture, Scene, Triangle, Up};
use crate::{Error, Result, glb, obj, picture};

/// The longest side of a picture, once taken.
const PICTURE: u32 = 1024;
/// The colour of what the file gives no material.
const PLAIN: [f32; 4] = [0.6, 0.6, 0.6, 1.0];
/// A length past which a thing's size is asked about, and one under which it
/// is, in world units: 60 metres, and 3 centimetres.
const ODD: [f32; 2] = [0.01, 20.0];
/// Faces that meet at less than this are shaded as one round surface where the
/// file has no shading, in degrees.
const ROUND: f32 = 30.0;

/// How a file is taken. What is not given is as the file has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Take {
    /// The axis that points up in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub up: Option<Up>,
    /// World units to the file's unit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    /// The game model whose bones it has, `hlmt:<path>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bones: Option<String>,
    /// What it weighs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mass: Option<f32>,
    /// Vehicle document compiled with this mesh when a package builds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<asset_flow::Asset>,
}

/// The bones of a game model, and the graph that moves them.
#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    /// What the model is called.
    pub name: String,
    pub bones: Vec<Bone>,
    pub animation: Option<TagId>,
}

/// `hlmt`: the animation graph's datum, the nodes and one node's size.
const HLMT_ANIMATION: u32 = 0x10;
const HLMT_NODES: u32 = 0x78;
const HLMT_NODE: usize = 0x5c;

impl Skeleton {
    /// The bones of the `hlmt` laid out as `root`.
    pub fn of(name: &str, root: &Block) -> Result<Self> {
        let bad = |why: &str| Error::Read(format!("{name}: {why}"));
        let nodes = root.fixups.iter().find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == HLMT_NODES => Some((*count as usize, child)),
            _ => None,
        });
        let (count, nodes) = nodes.filter(|(n, _)| *n > 0).ok_or_else(|| bad("the model has no bones"))?;
        let names: HashMap<u32, &str> = nodes
            .fixups
            .iter()
            .filter_map(|f| match &f.kind {
                FixupKind::StringId(s) => Some((f.offset, s.as_str())),
                _ => None,
            })
            .collect();
        let bones = (0..count).map(|i| {
            let row = nodes.bytes.get(i * HLMT_NODE..(i + 1) * HLMT_NODE).ok_or_else(|| bad("its bones are cut short"))?;
            let float = |at: usize| f32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
            let parent = i16::from_le_bytes([row[4], row[5]]);
            Ok(Bone {
                name: names.get(&((i * HLMT_NODE) as u32)).map_or_else(|| format!("bone_{i}"), |n| (*n).to_owned()),
                parent: usize::try_from(parent).ok().filter(|p| *p < count),
                rotation: std::array::from_fn(|k| float(0x18 + 4 * k)),
                translation: std::array::from_fn(|k| float(0xc + 4 * k)),
            })
        });
        let animation = root.tag_at(HLMT_ANIMATION).filter(|id| *id != TagId::NULL);
        Ok(Self { name: name.to_owned(), bones: bones.collect::<Result<_>>()?, animation })
    }
}

/// A file read to be taken: its scene, its bones, and how it is taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub scene: Scene,
    pub skin: Skin,
    pub take: Take,
}

/// The file at `path` as one `.glb` that stands alone, taken as `take` says.
pub fn keep(path: &Path, take: &Take) -> Result<Vec<u8>> {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let bytes = hostfs::read(path).map_err(|e| Error::Read(format!("{}: {e}", path.display())))?;
    keep_bytes(&bytes, &end, path.parent(), take)
}

/// What [`keep`] writes in the file.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Note {
    take: Take,
    /// What was lost on the way to a `.glb`, which it can't say itself.
    notes: Vec<String>,
}

impl Note {
    fn of(bytes: &[u8]) -> Result<Self> {
        let note = gltf::settings(bytes)?;
        if note.is_null() {
            return Ok(Self::default());
        }
        serde_json::from_value(note).map_err(|e| Error::Read(format!("how the model is taken: {e}")))
    }

    fn json(&self) -> Result<serde_json::Value> {
        serde_json::to_value(self).map_err(|e| Error::Write(e.to_string()))
    }
}

/// [`keep`] of the file `bytes`, whose name ends in `end`. One made from the
/// player's disc still says so: it is never written without.
pub fn keep_bytes(bytes: &[u8], end: &str, dir: Option<&Path>, take: &Take) -> Result<Vec<u8>> {
    let kept = packed(bytes, end, dir, take)?;
    if !disc_mark::holds(bytes) {
        return Ok(kept);
    }
    disc_mark::seal_glb(&kept).ok_or_else(|| Error::Write("it can't be marked as built from your disc".to_owned()))
}

fn packed(bytes: &[u8], end: &str, dir: Option<&Path>, take: &Take) -> Result<Vec<u8>> {
    match end {
        "glb" | "gltf" => {
            // One of our own says what it lost before; another's note is not ours.
            let notes = Note::of(bytes).unwrap_or_default().notes;
            gltf::pack(bytes, dir, &Note { take: take.clone(), notes }.json()?)
        }
        "obj" => {
            let scene = obj::read(bytes, dir)?;
            let mut notes = scene.notes.clone();
            notes.push("An .obj has no unit: it is read as metres".to_owned());
            gltf::pack(&glb::write(&scene)?, None, &Note { take: take.clone(), notes }.json()?)
        }
        _ => Err(Error::Unsupported(format!("a .{end} file. A model is brought in from a .glb, a .gltf or an .obj"))),
    }
}

/// A file [`keep`] made.
pub fn read(bytes: &[u8]) -> Result<Source> {
    let Note { take, notes } = Note::of(bytes)?;
    let (mut scene, skin) = gltf::read_skinned(bytes, None)?;
    scene.notes.splice(0..0, notes);
    if disc_mark::holds(bytes) {
        scene.notes.insert(0, "It was taken from your disc, so a package or a map with it stays on this machine".to_owned());
    }
    Ok(Source { scene, skin, take })
}

/// `bytes`, a file [`keep`] made, taken as `take` says from now on.
pub fn taken_as(bytes: &[u8], take: &Take) -> Result<Vec<u8>> {
    keep_bytes(bytes, "glb", None, take)
}

/// Keep the vehicle's model and its other authored inputs together for a
/// level's bring patch. Files are stored as bytes in the GLB binary buffer.
pub fn taken_as_with_inputs(bytes: &[u8], take: &Take, inputs: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    if inputs.is_empty() {
        return taken_as(bytes, take);
    }
    let notes = Note::of(bytes)?.notes;
    let packed = gltf::pack_with_inputs(bytes, None, &Note { take: take.clone(), notes }.json()?, inputs)?;
    if !disc_mark::holds(bytes) || disc_mark::holds(&packed) {
        return Ok(packed);
    }
    disc_mark::seal_glb(&packed).ok_or_else(|| Error::Write("it can't be marked as built from your disc".to_owned()))
}

/// Recover the inputs of a vehicle model written by Studio.
pub fn vehicle_inputs(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    gltf::inputs(bytes)
}

/// A model, and what became of the file on the way to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub model: Brought,
    /// The axis taken as up, and the world units to the file's unit.
    pub up: Up,
    pub scale: f32,
    /// How long, wide and tall it is, in world units.
    pub size: [f32; 3],
    /// The bones of the file that are the game model's, and all of them.
    pub matched: Option<[usize; 2]>,
    /// Every change made, a line each.
    pub notes: Vec<String>,
}

/// Names no two of which are the same.
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    fn give(&mut self, text: &str, none: &str) -> String {
        let name = name_of(text, none);
        let free = |n: &String| !self.0.contains(n);
        let name = Some(name.clone()).filter(free).unwrap_or_else(|| (2..).map(|n| numbered(&name, n)).find(free).expect("a number is free"));
        self.0.insert(name.clone());
        name
    }
}

/// "3 of them: a, b, c", the first few by name.
fn some(names: &[String]) -> String {
    const SAID: usize = 5;
    let said = names.iter().take(SAID).map(|n| if n.is_empty() { "one with no name" } else { n.as_str() }).collect::<Vec<_>>().join(", ");
    if names.len() > SAID { format!("{said} and {} more", names.len() - SAID) } else { said }
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// `source` as the model `name`, on the bones of `skeleton` when it is given
/// one. What can't be taken is refused, and what is changed is said.
pub fn plan(source: &Source, name: &str, skeleton: Option<&Skeleton>) -> Result<Plan> {
    let Source { scene, skin, take } = source;
    let refused = |why: String| Error::Build(why);
    if take.scale.is_some_and(|s| !s.is_finite() || s <= 0.0) {
        return Err(refused("its size is not a number over nothing".into()));
    }
    let up = take.up.unwrap_or(scene.up);
    let space = Space::new(scene, &Options { up: Some(up), scale: take.scale, ..Options::default() })?;
    let mut notes = scene.notes.clone();
    let mut matched = None;
    let (bones, bone_of) = match skeleton {
        Some(s) => {
            let (of, n) = onto(skin, s, &mut notes);
            matched = Some([n, skin.bones.len()]);
            (s.bones.clone(), of)
        }
        None => own_bones(skin, &space, &mut notes),
    };
    if bones.len() > MAX_BONES {
        return Err(refused(format!("it has {} bones, and a model takes {MAX_BONES}", bones.len())));
    }
    let by_name: HashMap<&str, usize> = bones.iter().enumerate().map(|(i, b)| (b.name.as_str(), i)).collect();

    let mut making = Making::default();
    let mut parts = Vec::new();
    for (i, mesh) in scene.meshes.iter().enumerate() {
        let follows = skin.meshes.get(i).cloned().unwrap_or_default();
        // With no skin, the bone called what it is, or what holds it, is.
        let named = || follows.names.iter().find_map(|n| by_name.get(name_of(n, "").as_str()).copied());
        let bone = named().or_else(|| follows.bone.and_then(|b| bone_of.get(b).copied())).unwrap_or(0);
        if let Some(part) = making.part(scene, mesh, &follows, &space, &bone_of, bone) {
            parts.push(part);
        }
    }
    if parts.is_empty() {
        return Err(refused("it has no triangles".into()));
    }
    let parts = fewer(parts, &mut notes);
    making.said.tell(&mut notes);
    let paints = making.paints.all(scene, &mut notes);
    let model = Brought { name: name_of(name, "model"), bones, paints, parts, mass: take.mass };
    let shapes = brought::shapes(&model).map_err(|e| refused(format!("{e:#}")))?;
    notes.extend(shapes.notes);
    let (lo, hi) = model.bounds();
    let size: [f32; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
    let long = size.iter().fold(0.0f32, |a, b| a.max(*b));
    if long < ODD[0] || long > ODD[1] {
        notes.insert(0, format!("It is {} long: check its size", length(long)));
    }
    Ok(Plan { model, up, scale: space.scale(), size, matched, notes })
}

/// A part as it was made to look since: what [`reshaped`] puts in its place.
/// In the model's space and world units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub positions: Vec<[f32; 3]>,
    /// One a position.
    pub normals: Vec<[f32; 3]>,
    /// One a position, `v` running down the picture.
    pub uvs: Vec<[f32; 2]>,
    /// Three positions each, and the place of its material in the model's.
    pub triangles: Vec<([u32; 3], usize)>,
}

/// Why no part of `source` can be put back in its file changed.
pub fn reshape_refusal(source: &Source) -> Option<String> {
    let bones = !source.skin.bones.is_empty() || source.take.bones.is_some();
    bones.then(|| "Its file has bones, and a shape changed here can't be put on them again. Change it where the file was made, and bring that in".into())
}

/// `bytes`, a file [`keep`] made, with the parts `changed` names, by their
/// place in the model, as they are there. It is written again as the model
/// was taken: up is up, and its size is its size. One made from the player's
/// disc still says so.
pub fn reshaped(bytes: &[u8], changed: &[(usize, Shape)]) -> Result<Vec<u8>> {
    let source = read(bytes)?;
    if let Some(why) = reshape_refusal(&source) {
        return Err(Error::Build(why));
    }
    let Plan { model, .. } = plan(&source, "model", None)?;
    // One of these is drawn as several, and is not one place in the model.
    if let Some(p) = model.parts.iter().find(|p| p.faces.len() > PART_TRIANGLES || p.vertices.len() > PART_VERTICES) {
        return Err(Error::Build(format!("{} has more triangles than one part draws, so its shape can't be put back in its file", p.name)));
    }
    let materials: Vec<Material> = model
        .paints
        .iter()
        .map(|p| {
            let picture = Picture { name: p.name.clone(), width: p.picture.width, height: p.picture.height, rgba: p.picture.pixels.clone() };
            Material { name: p.name.clone(), colour: [1.0; 4], picture: Some(picture), two_sided: false, cut_out: false }
        })
        .collect();
    let mut scene = Scene { up: Up::Z, metres: Some(metres(1.0)), materials, meshes: Vec::new(), notes: Vec::new() };
    for (i, part) in model.parts.iter().enumerate() {
        let (triangles, mut mesh) = match changed.iter().find(|(at, _)| *at == i) {
            Some((_, s)) => {
                let mesh = Mesh { name: part.name.clone(), object: None, positions: s.positions.clone(), normals: s.normals.clone(), uvs: s.uvs.clone(), triangles: Vec::new() };
                (s.triangles.clone(), mesh)
            }
            None => {
                let mesh = Mesh {
                    name: part.name.clone(),
                    object: None,
                    positions: part.vertices.iter().map(|v| v.position).collect(),
                    normals: part.vertices.iter().map(|v| v.normal).collect(),
                    uvs: part.vertices.iter().map(|v| v.uv).collect(),
                    triangles: Vec::new(),
                };
                (part.faces.iter().map(|f| (f.vertices, f.paint)).collect(), mesh)
            }
        };
        mesh.triangles = triangles.into_iter().map(|(vertices, m)| Triangle { vertices, material: Some(m as u32) }).collect();
        scene.meshes.push(mesh);
    }
    if scene.triangles() == 0 {
        return Err(Error::Build("nothing is left of it".into()));
    }
    let take = Take { mass: source.take.mass, vehicle: source.take.vehicle, ..Take::default() };
    let kept = keep_bytes(&glb::write(&scene)?, "glb", None, &take)?;
    if !disc_mark::holds(bytes) {
        return Ok(kept);
    }
    disc_mark::seal_glb(&kept).ok_or_else(|| Error::Write("it can't be marked as built from your disc".to_owned()))
}

/// World units in metres.
pub fn metres(units: f32) -> f32 {
    units * crate::build::METRES_PER_UNIT
}

/// Metres in world units.
pub fn units(metres: f32) -> f32 {
    metres / crate::build::METRES_PER_UNIT
}

/// A length in world units, in metres or centimetres.
pub fn length(units: f32) -> String {
    let metres = metres(units);
    if metres < 1.0 { format!("{:.0} cm", metres * 100.0) } else { format!("{metres:.1} m") }
}

/// Which bone of `to` each bone of the file is, and how many are one.
fn onto(skin: &Skin, to: &Skeleton, notes: &mut Vec<String>) -> (Vec<usize>, usize) {
    let game: HashMap<String, usize> = to.bones.iter().enumerate().rev().map(|(i, b)| (plain(&b.name), i)).collect();
    let mut of: Vec<usize> = Vec::new();
    let mut lost = Vec::new();
    for b in &skin.bones {
        let same = game.get(&plain(&b.name)).copied();
        if same.is_none() {
            lost.push(b.name.clone());
        }
        of.push(same.or_else(|| b.parent.map(|p| of[p])).unwrap_or(0));
    }
    let n = skin.bones.len() - lost.len();
    if skin.bones.is_empty() {
        notes.push(format!("It has no bones of its own: each part follows the bone of {} it is named for, or the first", to.name));
    } else if !lost.is_empty() {
        notes.push(format!("{} has no {}: what follows them follows the bone they hang from", to.name, some(&lost)));
    }
    (of, n)
}

/// A bone's name without what tools put before it.
fn plain(name: &str) -> String {
    let name = name_of(name, "");
    let rest = ["bip01_", "bip001_", "bone_", "b_", "def_"].iter().find_map(|p| name.strip_prefix(p));
    rest.unwrap_or(&name).to_owned()
}

/// The file's own bones, and where each went in the list. One that holds the
/// rest comes first when the file has several that hang from none, or none.
fn own_bones(skin: &Skin, space: &Space, notes: &mut Vec<String>) -> (Vec<Bone>, Vec<usize>) {
    let root = Bone { name: "frame".into(), parent: None, rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3] };
    let mut names = Names::default();
    let held = skin.bones.iter().filter(|b| b.parent.is_none()).count();
    let mut out = Vec::new();
    if held != 1 {
        names.give("frame", "frame");
        out.push(root);
        if held > 1 {
            notes.push(format!("{held} of its bones hang from none: a bone called frame holds them"));
        }
    }
    let first = out.len();
    let places: Vec<Place> = skin.bones.iter().map(|b| Place::of(b, space)).collect();
    for (b, at) in skin.bones.iter().zip(&places) {
        let (rotation, translation) = at.within(b.parent.map(|p| &places[p]));
        let parent = b.parent.map(|p| p + first).or((first > 0).then_some(0));
        out.push(Bone { name: names.give(&b.name, "bone"), parent, rotation, translation });
    }
    (out, (first..first + skin.bones.len()).collect())
}

/// A bone's place in the game's axes and units, with no scale of its own.
struct Place {
    r: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Place {
    const NONE: Place = Place { r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] };

    fn of(joint: &Joint, space: &Space) -> Self {
        let column = |c: usize| space.turn(std::array::from_fn(|r| joint.place[r][c] as f32));
        let unit = |v: [f32; 3], none: [f32; 3]| {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if len > 1e-9 { v.map(|c| c / len) } else { none }
        };
        let x = unit(column(0), [1.0, 0.0, 0.0]);
        let y = column(1);
        let d = x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
        let y = unit(std::array::from_fn(|k| y[k] - x[k] * d), if x[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] });
        let z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        Self { r: std::array::from_fn(|r| [x[r], y[r], z[r]]), t: space.point(std::array::from_fn(|r| joint.place[r][3] as f32)) }
    }

    /// Its turn and place in `parent`.
    fn within(&self, parent: Option<&Place>) -> ([f32; 4], [f32; 3]) {
        let p = parent.unwrap_or(&Self::NONE);
        let away: [f32; 3] = std::array::from_fn(|k| self.t[k] - p.t[k]);
        let r: [[f32; 3]; 3] = std::array::from_fn(|a| std::array::from_fn(|b| (0..3).map(|k| p.r[k][a] * self.r[k][b]).sum()));
        (turn_of(&r), std::array::from_fn(|a| (0..3).map(|k| p.r[k][a] * away[k]).sum()))
    }
}

/// The quaternion of a turn, `i, j, k, w`.
fn turn_of(m: &[[f32; 3]; 3]) -> [f32; 4] {
    let trace = m[0][0] + m[1][1] + m[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, s / 4.0]
    } else {
        let i = (0..3).fold(0, |a, b| if m[b][b] > m[a][a] { b } else { a });
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let s = (1.0 + m[i][i] - m[j][j] - m[k][k]).max(1e-12).sqrt() * 2.0;
        let mut q = [0.0; 4];
        q[i] = s / 4.0;
        q[j] = (m[j][i] + m[i][j]) / s;
        q[k] = (m[k][i] + m[i][k]) / s;
        q[3] = (m[k][j] - m[j][k]) / s;
        q
    };
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len > 0.0 { q.map(|c| c / len) } else { [0.0, 0.0, 0.0, 1.0] }
}

/// What the parts have in common to say, once for all of them.
#[derive(Default)]
struct Said {
    no_normals: Vec<String>,
    no_wrap: Vec<String>,
    both_sides: usize,
    thin: usize,
}

impl Said {
    fn tell(self, notes: &mut Vec<String>) {
        if !self.no_normals.is_empty() {
            notes.push(format!("No shading of its own on {}: made from its faces", some(&self.no_normals)));
        }
        if !self.no_wrap.is_empty() {
            notes.push(format!("No wrap (UVs) on {}: its pictures are laid flat on from its six sides", some(&self.no_wrap)));
        }
        if self.both_sides > 0 {
            notes.push(format!("{} drawn from both sides: each has a second one facing the other way", count(self.both_sides, "triangle is", "triangles are")));
        }
        if self.thin > 0 {
            notes.push(format!("{} no area and left out", count(self.thin, "triangle has", "triangles have")));
        }
    }
}

/// The materials in use, by their place in the file; `None` for no material.
#[derive(Default)]
struct Paints(Vec<Option<u32>>);

impl Paints {
    fn at(&mut self, material: Option<u32>) -> usize {
        self.0.iter().position(|m| *m == material).unwrap_or_else(|| {
            self.0.push(material);
            self.0.len() - 1
        })
    }

    fn all(self, scene: &Scene, notes: &mut Vec<String>) -> Vec<Paint> {
        let mut names = Names::default();
        let (mut bare, mut cut, mut clear) = (Vec::new(), Vec::new(), Vec::new());
        let all = self.0.iter().map(|m| {
            let none = Material { name: String::new(), colour: PLAIN, picture: None, two_sided: false, cut_out: false };
            let m = m.and_then(|m| scene.materials.get(m as usize)).unwrap_or(&none);
            let name = names.give(&m.name, "material");
            let tint = m.colour.map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 1.0 });
            let mut picture = match &m.picture {
                Some(p) => {
                    let fit = picture::fit(p, PICTURE);
                    if (fit.width, fit.height) != (p.width, p.height) {
                        cut.push(format!("{name} ({} by {} is {} by {})", p.width, p.height, fit.width, fit.height));
                    }
                    let mut pixels = fit.rgba;
                    for px in pixels.chunks_exact_mut(4) {
                        for (c, t) in px.iter_mut().zip(tint) {
                            *c = (f32::from(*c) * screen(t)).round() as u8;
                        }
                    }
                    Rgba { width: fit.width, height: fit.height, pixels }
                }
                None => {
                    bare.push(name.clone());
                    let colour = tint.map(|t| (screen(t) * 255.0).round() as u8);
                    Rgba { width: 4, height: 4, pixels: colour.repeat(16) }
                }
            };
            if picture.pixels.chunks_exact(4).any(|p| p[3] < 250) {
                clear.push(name.clone());
                picture.pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            }
            Paint { name, picture }
        });
        let all = all.collect();
        if !bare.is_empty() {
            notes.push(format!("No picture on {}: it is one plain colour", some(&bare)));
        }
        if !cut.is_empty() {
            notes.push(format!("Pictures are made to sides the game takes: {}", some(&cut)));
        }
        if !clear.is_empty() {
            notes.push(format!("What is see-through is drawn solid: {}. Give it a see-through material here", some(&clear)));
        }
        all
    }
}

/// A linear colour as a screen has it: a file's colours are linear, and its
/// pictures are not.
fn screen(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// What the parts made so far have used.
#[derive(Default)]
struct Making {
    names: Names,
    paints: Paints,
    said: Said,
}

impl Making {
    /// One object of the file as a part, which follows `bone` where it has no
    /// skin; `None` when nothing of it is left.
    fn part(&mut self, scene: &Scene, mesh: &Mesh, follows: &Follows, space: &Space, bone_of: &[usize], bone: usize) -> Option<Part> {
        let Self { names, paints, said } = self;
        let places: Vec<[f32; 3]> = mesh.positions.iter().map(|p| space.point(*p)).collect();
        let across = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|v| places[v as usize]);
            let (u, v): ([f32; 3], [f32; 3]) = (std::array::from_fn(|k| b[k] - a[k]), std::array::from_fn(|k| c[k] - a[k]));
            [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
        };
        let long = |v: &[f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let whole = |v: u32| places[v as usize].iter().all(|c| c.is_finite());
        let faces: Vec<_> = mesh.triangles.iter().filter(|t| t.vertices.iter().all(|v| whole(*v)) && long(&across(&t.vertices)) > 1e-12).collect();
        said.thin += mesh.triangles.len() - faces.len();
        if faces.is_empty() {
            return None;
        }
        let name = names.give(&mesh.name, "part");
        // Shading the file has not got: a corner takes the faces that meet at
        // its place and lie nearly the way its own does, so a box keeps its
        // edges and a barrel is round.
        let place = |v: u32| places[v as usize].map(|c| (c + 0.0).to_bits());
        let mut meets: HashMap<[u32; 3], Vec<[f32; 3]>> = HashMap::new();
        if mesh.normals.is_empty() {
            said.no_normals.push(name.clone());
            for t in &faces {
                let n = across(&t.vertices);
                for v in t.vertices {
                    meets.entry(place(v)).or_default().push(n);
                }
            }
        }
        let made = |v: u32, own: [f32; 3]| {
            let near = |n: &&[f32; 3]| (0..3).map(|k| n[k] * own[k]).sum::<f32>() >= ROUND.to_radians().cos() * long(n) * long(&own);
            let all = meets.get(&place(v)).into_iter().flatten();
            all.filter(near).fold([0.0f32; 3], |sum, n| std::array::from_fn(|k| sum[k] + n[k]))
        };
        let soft: Vec<[f32; 3]> = mesh.normals.iter().map(|n| space.turn(*n)).collect();
        if mesh.uvs.is_empty() {
            said.no_wrap.push(name.clone());
        }
        let moved = |v: usize| -> [(i16, f32); 4] {
            let none = (-1, 0.0);
            let Some(row) = follows.weights.get(v) else { return [(bone as i16, 1.0), none, none, none] };
            // Two bones of the file may be one of the game's.
            let mut by: BTreeMap<usize, f32> = BTreeMap::new();
            for (b, w) in row.iter().filter(|(_, w)| *w > 0.0) {
                *by.entry(bone_of.get(*b).copied().unwrap_or(0)).or_default() += w;
            }
            let mut by: Vec<_> = by.into_iter().map(|(b, w)| (b as i16, w)).collect();
            by.sort_by(|a, b| b.1.total_cmp(&a.1));
            std::array::from_fn(|k| by.get(k).copied().unwrap_or(if k == 0 { (bone as i16, 1.0) } else { none }))
        };
        let corner = |v: u32, normal: [f32; 3], side: Option<usize>, other: bool| {
            let v = v as usize;
            let len = long(&normal);
            let normal = if len > 1e-9 { normal.map(|c| c / len) } else { [0.0, 0.0, 1.0] };
            let p = places[v];
            let uv = match side {
                // A picture a world unit across.
                Some(k) => [p[[1, 0, 0][k]], -p[[2, 2, 1][k]]],
                None => mesh.uvs[v].map(|c| if c.is_finite() { c } else { 0.0 }),
            };
            Vertex { position: p, normal: if other { normal.map(|c| -c) } else { normal }, uv, bones: moved(v) }
        };
        let (mut vertices, mut out) = (Vec::new(), Vec::new());
        let mut seen: HashMap<(u32, [u32; 3], Option<usize>, bool), u32> = HashMap::new();
        for t in faces {
            let both = t.material.and_then(|m| scene.materials.get(m as usize)).is_some_and(|m| m.two_sided);
            said.both_sides += usize::from(both);
            let own = across(&t.vertices);
            let n = own.map(f32::abs);
            let side = mesh.uvs.is_empty().then(|| (0..3).fold(0, |a, b| if n[b] > n[a] { b } else { a }));
            let paint = paints.at(t.material);
            for other in [false, true].into_iter().take(1 + usize::from(both)) {
                let mut vertices = t.vertices.map(|v| {
                    let normal = soft.get(v as usize).copied().unwrap_or_else(|| made(v, own));
                    *seen.entry((v, normal.map(f32::to_bits), side, other)).or_insert_with(|| {
                        vertices.push(corner(v, normal, side, other));
                        vertices.len() as u32 - 1
                    })
                });
                if other {
                    vertices.swap(1, 2);
                }
                out.push(Face { vertices, paint });
            }
        }
        Some(Part { name, vertices, faces: out })
    }
}

/// `parts` with the smallest put together until there are as many as a model
/// takes.
fn fewer(mut parts: Vec<Part>, notes: &mut Vec<String>) -> Vec<Part> {
    let had = parts.len();
    if had <= MAX_PARTS {
        return parts;
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.faces.len()));
    let rest = parts.split_off(MAX_PARTS - 1);
    let n = rest.len();
    let mut one = Part { name: "rest".into(), vertices: Vec::new(), faces: Vec::new() };
    if parts.iter().any(|p| p.name == one.name) {
        one.name = numbered(&one.name, 2);
    }
    for p in rest {
        let base = one.vertices.len() as u32;
        one.vertices.extend(p.vertices);
        one.faces.extend(p.faces.into_iter().map(|f| Face { vertices: f.vertices.map(|v| v + base), ..f }));
    }
    notes.push(format!("It is {had} objects and a model takes {MAX_PARTS} parts: the {n} smallest are one part, {}", one.name));
    parts.push(one);
    parts
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
