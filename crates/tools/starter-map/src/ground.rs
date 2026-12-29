//! A map's own ground in its build (docs/apps/studio/ground.md, "In the
//! built map"): the height sheet as faces and collision of the structure BSP,
//! its paint as pictures of the disc's own ground, its light as one.
//!
//! ```text
//! terrain.json ─► Recipe ─► Ground ─┬─► triangles, a pair of materials each ─► a scene, built
//!                                   │                                          with what else stands
//! the level that has each material ─┴─► its square: colour, grain ─► dressed ◄─┘
//!                                       the sun's way ─► what each place sees ─► its chart
//! ```
//!
//! The scene names each pair of materials ([`over_name`]) with a small plain
//! picture, so the structure's build does with the ground what it does with
//! any other mesh. [`Ready::dress`] then puts the ground's own in their place.

use std::collections::HashMap;
use std::io::{Cursor, ErrorKind, Read, Seek};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use assets::ResourceFiles;
use blockout_build::Starter;
use blockout_build::ground::{self as disc_ground, Found, Part};
use blockout_build::materials::Resolved;
use content_kit::stage::brushed::{Blend, Brushed, Chart, ChartPoint, Lighting, Material, Picture, Relief};
use content_kit::stage::texture::{self, Image};
use content_kit::stage::timing;
use ground_edit::blend::{Pair, Tones, settle};
use ground_edit::cave::is_mouth;
use ground_edit::{Budget, Ground, Kind, Look};
use map::{Map, ResourceFile, TagId};
use serde::{Deserialize, Serialize};
use structure_import::join::{Corner, collision_of, mesh_of};
use structure_import::{Options, Scene};

pub use ground_edit::recipe::{FILE, Recipe};

use crate::build::SHARED;
use crate::disc::{Disc, Whole, length};
use crate::{Error, Result, progress};

/// How far under its lowest place the ground reaches down, in world units: a
/// block of earth, solid to whatever comes at it from beside or below.
const DEEP: f32 = 4.0;
/// Light points to the world unit, and the most along a side: they share the
/// lightmap's page with everything that stands on the ground.
const FINE: f32 = 7.8;
const MOST_POINTS: u32 = 1_500;
/// How many squares of ground are remembered between builds, 20 megabytes
/// each at the most.
const REMEMBERED: usize = 8;
/// The most points a side of the picture on a cave's rock has.
const MOST_ROCK: u32 = 1_024;
/// The name the scene and the map have for that picture. It is none a build
/// makes for ground ([`disc_ground::draws_built`]).
const ROCK: &str = "cave_rock";

/// The ground a template begins with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Land {
    pub sheet: Recipe,
    /// Laid over the sheet once its steps are done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
}

impl Land {
    /// The ground of a package, which has its look among its steps.
    pub fn of(sheet: Recipe) -> Land {
        Land { sheet, look: None }
    }

    /// The sheet with its look as its last step: what the package keeps.
    pub fn recipe(&self) -> Result<Recipe> {
        match self.look {
            Some(look) => self.sheet.clone().dressed(look).map_err(fail),
            None => Ok(self.sheet.clone()),
        }
    }
}

fn fail(e: impl std::fmt::Display) -> Error {
    Error::Ground(e.to_string())
}

/// The ground a map was last built with, beside [`FILE`] and as it is
/// written: the two are the same until the ground is changed.
pub const BUILT_FILE: &str = "terrain-built.json";

fn read_file(at: &Path) -> Result<Option<Recipe>> {
    match hostfs::read_to_string(at) {
        Ok(text) => Recipe::parse(&text).map(Some).map_err(|e| fail(format!("{}: {e}", at.display()))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(fail(format!("{}: {e}", at.display()))),
    }
}

/// The recipe in `sources` (`sources/<map>` of a package); `None` when the
/// map has no ground of its own.
pub fn read(sources: &Path) -> Result<Option<Recipe>> {
    read_file(&sources.join(FILE))
}

/// The ground that is in the built map; `None` when it has none.
pub fn read_built(sources: &Path) -> Option<Recipe> {
    read_file(&sources.join(BUILT_FILE)).ok()?
}

fn write(at: &Path, recipe: Option<&Recipe>) -> std::io::Result<()> {
    match recipe {
        Some(r) => content::store::write_atomic(at, r.text().map_err(std::io::Error::other)?.as_bytes()),
        None => crate::build::remove_if_there(at),
    }
}

/// Writes `recipe` in `sources` as the map's ground, or that it has none.
pub(crate) fn keep(sources: &Path, recipe: Option<&Recipe>) -> std::io::Result<()> {
    write(&sources.join(FILE), recipe)
}

/// Writes down that the map was built with `recipe`, or with no ground.
pub(crate) fn keep_built(sources: &Path, recipe: Option<&Recipe>) -> std::io::Result<()> {
    write(&sources.join(BUILT_FILE), recipe)
}

/// One material of the ground: its grain, a picture that repeats, and its
/// colour, which the picture laid once over the ground has.
#[derive(Clone, Debug, PartialEq)]
struct Cloth {
    picture: Arc<Picture>,
    tones: Tones,
    /// The picture with its colours, for the rock of a cave: nothing lies
    /// over that.
    tile: Arc<Image>,
    /// World units one repeat of it is across.
    across: f32,
    /// The global material it is made of.
    made_of: &'static str,
}

/// A ground ready to be built.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    ground: Ground,
    /// Every triangle's corners, and which of `pairs` it is drawn with.
    faces: Vec<([Corner; 3], u16)>,
    pairs: Vec<Pair>,
    /// By the material's place in the paint; `None` for one no triangle has.
    cloths: Vec<Option<Cloth>>,
    /// The rock of its caves and round their mouths, its coordinates in world
    /// units, and the material that is.
    rock: Vec<[Corner; 3]>,
    rock_of: usize,
    /// The ground's bumps, and how many world units one repeat of them is
    /// across.
    relief: Option<(Arc<Picture>, f32)>,
    /// How far the furthest place is from the triangle over it.
    worst: f32,
    /// There are no sides to it: it is not the block of earth ([`gone`]).
    alone: bool,
}

/// The name the scene and the map have for a pair's picture
/// ([`disc_ground::draws_built`]).
fn over_name([a, b]: Pair) -> String {
    format!("{}{a}_{b}", disc_ground::BUILT)
}

/// The ground of `recipe`, with every material that shows on it read from
/// the level that has it. A shader no list has is looked for in `base`.
pub fn ready(
    recipe: &Recipe,
    base: &str,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
) -> Result<Ready> {
    ready_from(recipe, base, &Whole::new(disc))
}

/// [`ready`] over any disc.
pub fn ready_from<D: Disc>(recipe: &Recipe, base: &str, disc: &D) -> Result<Ready> {
    let mut ready = shaped(recipe)?;
    let materials = ready.ground.paint().materials.clone();
    let cloths = materials.iter().enumerate().map(|(k, material)| match ready.shows(k) {
        true => cloth(&material.name, base, disc).map(|c| Some(c.laid_as(material))),
        false => Ok(None),
    });
    // More than one of them may be of the same level.
    let cloths = disc.held(|| cloths.collect::<Result<Vec<_>>>())?;
    ready.wear(cloths);
    Ok(ready)
}

/// Collision that nothing meets, for a map with nothing left in it: a scrap
/// far under everything.
pub fn nothing_solid() -> Result<tags::collision::Bsp> {
    let gone = gone(&Recipe { at: [0, 0], blocks: [1, 1], z: -100.0, steps: Vec::new(), pools: Vec::new() })?;
    let (scene, options) = gone.under(None)?;
    let built = structure_import::build(&scene, &options, &|_| None).map_err(fail)?;
    Ok(built.brushed.collision)
}


/// The parts of the built map `file` that are its own ground, each its
/// cluster and its place in it ([`disc_ground::parts_with`]).
pub fn parts(file: Vec<u8>) -> Result<Vec<[usize; 2]>> {
    let bytes: Arc<[u8]> = file.into();
    let mut files = ResourceFiles::new();
    files.set_bytes(ResourceFile::Local, bytes.clone());
    let mut map = Map::from_reader(Cursor::new(bytes)).map_err(fail)?;
    disc_ground::parts_with(&mut map, &mut Raw(&mut files), &disc_ground::draws_built).map_err(fail)
}

/// The ground of `recipe` taken out of the map again: a scrap of each of its
/// materials far below where it was, so the rest of the structure counts its
/// materials as it did with it. The rock of its caves stays: live patches
/// have their mouths open, and no rock.
pub(crate) fn gone(recipe: &Recipe) -> Result<Ready> {
    let mut ready = shaped(recipe)?;
    let low = ready.low() - DEEP;
    let [x, y] = ready.ground.place(0, 0).map(|v| v as f32);
    let mut first = Vec::new();
    for (_, pair) in &ready.faces {
        if !first.contains(pair) {
            first.push(*pair);
        }
    }
    let scrap = |(k, pair): (usize, u16)| {
        let at = |dx: f32, dy: f32| ([x + k as f32 + dx, y + dy, low], [0.0, 0.0, 1.0], [dx, dy]);
        ([at(0.0, 0.0), at(0.5, 0.0), at(0.0, 0.5)], pair)
    };
    ready.faces = first.into_iter().enumerate().map(scrap).collect();
    ready.alone = true;
    Ok(ready)
}

/// The triangles of `recipe`, each with its pair, and no picture yet.
pub(crate) fn shaped(recipe: &Recipe) -> Result<Ready> {
    let ground = recipe.make().map_err(fail)?;
    let built = ground.triangles_keeping(&Budget::default(), &ground.meetings()).map_err(fail)?;
    if built.count() == 0 {
        return Err(fail("there is nothing of it left: all of it is cut out"));
    }
    let from = ground.place(0, 0).map(|v| v as f32);
    let size = ground.size();
    let corner = |p: [f32; 3], n: [f32; 3]| -> Corner { (p, n, [0, 1].map(|k| (p[k] - from[k]) / size[k])) };
    let (mut faces, mut pairs) = (Vec::with_capacity(built.count()), Vec::with_capacity(built.count()));
    for b in &built.blocks {
        pairs.extend(ground.pairs(b));
        let at = |i: u16| corner(b.positions[usize::from(i)], b.normals[usize::from(i)]);
        faces.extend(b.triangles.iter().map(|t| t.map(at)));
    }
    // What meets a cave's rim is its rock too: it stays with it when a game
    // has the ground as live patches.
    let mut rock: Vec<[Corner; 3]> = Vec::new();
    for s in built.strips.iter().filter(|s| is_mouth(&s.id)) {
        let at = |i: u16| {
            let p = s.positions[usize::from(i)];
            (p, s.normals[usize::from(i)], [p[0], p[1]])
        };
        rock.extend(s.triangles.iter().map(|t| t.map(at)));
    }
    rock.extend(built.linings.iter().flat_map(|l| &l.faces));
    for s in built.strips.iter().filter(|s| !is_mouth(&s.id)) {
        for t in &s.triangles {
            let t = t.map(|i| corner(s.positions[usize::from(i)], s.normals[usize::from(i)]));
            let middle = [0, 1].map(|k| (t[0].0[k] + t[1].0[k] + t[2].0[k]) / 3.0);
            pairs.push([ground.material_at(middle).unwrap_or(0); 2]);
            faces.push(t);
        }
    }
    let (pairs, of) = settle(&pairs);
    let faces = faces.into_iter().zip(of).collect();
    let rock_of = ground.rock();
    Ok(Ready { ground, faces, pairs, cloths: Vec::new(), rock, rock_of, relief: None, worst: built.worst, alone: false })
}

/// A level's own file and the shared ones, for its faces.
struct Raw<'a>(&'a mut ResourceFiles);

impl tags::geometry::RawSource for Raw<'_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        let read = self.0.read(pointer.file, pointer.offset, size);
        read.map_err(|_| tags::Error::MissingResource(pointer.file))
    }
}

/// A square of ground by the start of the level's file and the material's
/// name.
type Known = HashMap<([u8; 32], String), Cloth>;

/// The squares read last, so that a map built again does not measure its
/// levels again.
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn known<T>(with: impl FnOnce(&mut Known) -> T) -> T {
    with(KNOWN.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(Known::new))
}

/// `image`, a square of ground, as the cloth of `name`.
fn woven(name: String, image: Image, across: f32, made_of: &'static str) -> Result<Cloth> {
    let square = disc_ground::Picture { width: image.width, height: image.height, rgba: image.pixels };
    let grain = disc_ground::grain(&square).ok_or_else(|| fail(format!("{name}: its picture is not its size")))?;
    let tile = structure_import::Picture { name: name.clone(), width: square.width, height: square.height, rgba: square.rgba };
    let tile = structure_import::picture::resize(&tile, tile.width.min(MOST_ROCK), tile.height.min(MOST_ROCK));
    let tile = Arc::new(Image { width: tile.width, height: tile.height, pixels: tile.rgba });
    let image = Image { width: grain.picture.width, height: grain.picture.height, pixels: grain.picture.rgba };
    let picture = Arc::new(Picture { name, image, cut_out: false });
    Ok(Cloth { picture, tones: Tones(grain.tones), tile, across, made_of })
}

impl Cloth {
    /// It in the size and turn, and with the sound, its layer gives it.
    fn laid_as(mut self, layer: &ground_edit::Material) -> Cloth {
        if let Some(times) = layer.times {
            self.across = ground_edit::lay::across(times);
        }
        if layer.turns > 0 {
            // The built ground's coordinates go up where a live patch's go
            // down, so the same turn is the other way round here.
            let turns = 4 - layer.turns % 4;
            let turned = |image: &Image| {
                let p = disc_ground::Picture { width: image.width, height: image.height, rgba: image.pixels.clone() };
                let p = disc_ground::turned(&p, turns);
                Image { width: p.width, height: p.height, pixels: p.rgba }
            };
            let name = format!("{}_{}", self.picture.name, layer.turns);
            self.picture = Arc::new(Picture { name, image: turned(&self.picture.image), cut_out: self.picture.cut_out });
            self.tile = Arc::new(turned(&self.tile));
        }
        if layer.sounds.is_some() {
            self.made_of = made_of(layer.sounds);
        }
        self
    }
}

/// The material `name`, from the level that has it.
fn cloth<D: Disc>(name: &str, base: &str, disc: &D) -> Result<Cloth> {
    let starter = Starter::builtin().map_err(fail)?;
    let shader = match starter.resolve(name).map_err(fail)? {
        Resolved::Base(shader) => shader,
        Resolved::Dev => return woven("ground_dev".into(), texture::ruler(), 1.0, made_of(None)),
    };
    let listed = disc_ground::source(name);
    let (level, part) = match listed {
        Some(s) => (s.map, s.part),
        None => (starter.map_of_path(&shader).unwrap_or(base), Part::Whole),
    };
    let why = |e: &dyn std::fmt::Display| fail(format!("{name}, which {level} has: {e}"));
    let [mut level_file, mut raw] = disc.pair(level).map_err(|e| why(&e))?;
    let mut start = Vec::new();
    level_file.by_ref().take(2_048).read_to_end(&mut start).map_err(|e| why(&e))?;
    level_file.rewind().map_err(|e| why(&e))?;
    let key = (tags::repo::sha256(&start), name.to_owned());
    if let Some(cloth) = known(|all| all.get(&key).cloned()) {
        return Ok(cloth);
    }
    timing::starts(progress::DISC);
    let mut files = ResourceFiles::new();
    let len = length(&mut raw).map_err(|e| why(&e))?;
    files.set_reader(ResourceFile::Local, raw, 0, len);
    for (stem, file) in SHARED {
        // A folder of maps may have no shared ones. What needs one says so.
        if let Ok(mut raw) = disc.open(stem) {
            let len = length(&mut raw).map_err(|e| why(&e))?;
            files.set_reader(file, raw, 0, len);
        }
    }
    let mut map = Map::from_reader(level_file).map_err(|e| why(&e))?;
    let found = Found::named(&mut map, &shader, part).map_err(|e| why(&e))?;
    let laid = disc_ground::laid(&mut map, &mut Raw(&mut files), found.shader).map_err(|e| why(&e))?;
    let laid = laid.ok_or_else(|| why(&format!("none of its faces are drawn with {shader}")))?;
    let mut decode = |id: TagId| {
        let image = tags::Image::read(&mut map, id, 0).ok()?;
        let levels = assets::decode_image(&image, &mut files).ok()?.levels;
        let first = levels.into_iter().find(|l| l.level == 0 && l.face == 0)?;
        Some(disc_ground::Picture { width: first.width, height: first.height, rgba: first.rgba })
    };
    let tile = found.tile(&laid, &mut decode).ok_or_else(|| why(&"a picture of it does not read"))?;
    let image = Image { width: tile.width, height: tile.height, pixels: tile.rgba };
    let made_of = made_of(listed.map(|s| s.kind));
    let cloth = woven(format!("ground_{}", plain(name)), image, disc_ground::TILE, made_of)?;
    known(|all| {
        if all.len() >= REMEMBERED {
            all.clear();
        }
        all.insert(key, cloth.clone());
    });
    Ok(cloth)
}

/// The leaf of `name` in the letters a picture's name has.
fn plain(name: &str) -> String {
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or(name);
    leaf.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// The global material a kind of ground is: what footsteps, impacts and
/// wheels do on it.
fn made_of(kind: Option<Kind>) -> &'static str {
    match kind {
        Some(Kind::Grass) => "tough_terrain_grass",
        Some(Kind::Dirt) => "tough_terrain_dirt",
        Some(Kind::Sand) => "tough_terrain_sand",
        Some(Kind::Snow) => "soft_terrain_snow",
        Some(Kind::Rock | Kind::ForerunnerFloor | Kind::ForerunnerWall) | None => "hard_terrain_stone",
    }
}

impl Ready {
    /// Whether material `k` is on any of it.
    fn shows(&self, k: usize) -> bool {
        self.pairs.iter().any(|p| p.contains(&k)) || (!self.rock.is_empty() && self.rock_of == k)
    }

    /// Takes `cloths` as its materials, by their places in the paint, and has
    /// the bumps of all that repeat as the most of them do.
    fn wear(&mut self, cloths: Vec<Option<Cloth>>) {
        let across = cloths.iter().flatten().map(|c| c.across).fold(0.0, f32::max);
        let alike = cloths.iter().flatten().filter(|c| c.across == across);
        let pictures: Vec<disc_ground::Picture> = alike
            .map(|c| {
                let Image { width, height, pixels } = c.picture.image.clone();
                disc_ground::Picture { width, height, rgba: pixels }
            })
            .collect();
        let relief = disc_ground::relief(&pictures.iter().collect::<Vec<_>>());
        self.relief = relief.map(|p| {
            let image = Image { width: p.width, height: p.height, pixels: p.rgba };
            (Arc::new(Picture { name: "ground_relief".into(), image, cut_out: false }), across)
        });
        self.cloths = cloths;
    }

    /// `at`, whose z is its height over the ground there, in the world. A
    /// place with no ground under it stays as it is.
    pub(crate) fn over(&self, at: [f32; 3]) -> [f32; 3] {
        let under = self.ground.at_place([at[0], at[1]]);
        [at[0], at[1], at[2] + under.map_or(0.0, |p| p.z)]
    }

    /// Of each pair, the material that most of its triangles have more of:
    /// a triangle is one global material, so its steps and marks are of that.
    pub(crate) fn mostly(&self) -> Vec<usize> {
        let mut second = vec![0i64; self.pairs.len()];
        for (corners, pair) in &self.faces {
            let k = usize::from(*pair);
            let middle = [0, 1].map(|i| corners.iter().map(|c| c.0[i]).sum::<f32>() / 3.0);
            second[k] += if self.ground.material_at(middle) == Some(self.pairs[k][1]) { 1 } else { -1 };
        }
        self.pairs.iter().zip(second).map(|(pair, n)| pair[usize::from(n > 0)]).collect()
    }

    /// For the report: how much ground there is and how true it is.
    pub(crate) fn note(&self) -> String {
        let [w, h] = self.ground.size();
        let mut out = format!("ground: {w} by {h} units in {} triangles, no place more than {:.2} off", self.faces.len(), self.worst);
        match self.ground.caves() {
            [] => {}
            [_] => out += &format!(", and a cave in {}", self.rock.len()),
            caves => out += &format!(", and {} caves in {}", caves.len(), self.rock.len()),
        }
        for (cave, at) in self.ground.thin_roofs() {
            out += &format!("; the ground comes through the roof of the cave \"{cave}\" at ({:.1}, {:.1})", at[0], at[1]);
        }
        out
    }

    /// The ground as a scene of its own: what is drawn, and what is solid.
    fn scene(&self) -> Scene {
        let rock = (!self.rock.is_empty()).then(|| ROCK.to_owned());
        let of_rock = self.pairs.len() as u32;
        let materials = self.pairs.iter().map(|pair| over_name(*pair)).chain(rock).enumerate().map(|(k, name)| {
            // Different, so that no two are taken for one.
            let rgba = [k as u8, (k >> 8) as u8, 0, 255].repeat(16);
            structure_import::Material {
                name: name.clone(),
                colour: [1.0; 4],
                picture: Some(structure_import::Picture { name, width: 4, height: 4, rgba }),
                two_sided: false,
                cut_out: false,
            }
        });
        let drawn = mesh_of("ground", self.faces.iter().map(|(t, pair)| (*t, u32::from(*pair))));
        let across = self.cloths.get(self.rock_of).and_then(Option::as_ref).map_or(disc_ground::TILE, |c| c.across);
        let laid = |t: &[Corner; 3]| t.map(|(p, n, uv)| (p, n, uv.map(|v| v / across)));
        let cave = mesh_of("cave", self.rock.iter().map(|t| (laid(t), of_rock)));
        let mut rings: Vec<(Vec<[f32; 3]>, u32)> =
            self.faces.iter().map(|(t, pair)| (t.map(|c| c.0).to_vec(), u32::from(*pair))).collect();
        rings.extend(self.rock.iter().map(|t| (t.map(|c| c.0).to_vec(), of_rock)));
        rings.extend(self.sides().into_iter().map(|ring| (ring, 0)));
        let solid = collision_of(rings.iter().map(|(r, m)| (r.as_slice(), *m)));
        Scene {
            up: structure_import::Up::Z,
            metres: Some(structure_import::level::METRES_PER_UNIT),
            materials: materials.collect(),
            meshes: std::iter::once(drawn).chain((!self.rock.is_empty()).then_some(cave)).chain([solid]).collect(),
            notes: Vec::new(),
        }
    }

    /// The whole unit under its lowest place.
    fn low(&self) -> f32 {
        let faces = self.faces.iter().map(|(t, _)| t).chain(&self.rock);
        faces.flatten().map(|c| c.0[2]).fold(f32::MAX, f32::min).floor()
    }

    /// The outsides of the block of earth under the ground: a wall down from
    /// each edge of the sheet, and its underside when nothing is cut out. A
    /// cave's rock closes what its mouths take out.
    fn sides(&self) -> Vec<Vec<[f32; 3]>> {
        if self.alone {
            return Vec::new();
        }
        let [x0, y0] = self.ground.place(0, 0).map(|v| v as f32);
        let [w, h] = self.ground.size();
        let (x1, y1) = (x0 + w, y0 + h);
        let low = self.low() - DEEP;
        // Places on the sheet are whole halves of a unit, so they compare.
        let outside = |a: [f32; 3], b: [f32; 3]| {
            let on = |k: usize, v: f32| a[k] == v && b[k] == v;
            on(0, x0) || on(0, x1) || on(1, y0) || on(1, y1)
        };
        let mut out = Vec::new();
        for (t, _) in &self.faces {
            for k in 0..3 {
                let (a, b) = (t[k].0, t[(k + 1) % 3].0);
                if outside(a, b) {
                    out.push(vec![b, a, [a[0], a[1], low], [b[0], b[1], low]]);
                }
            }
        }
        let (columns, rows) = (self.ground.columns() - 1, self.ground.rows() - 1);
        let holes = (0..rows).any(|r| (0..columns).any(|c| self.ground.hole(c, r)));
        if !holes && self.ground.joins().iter().all(|j| is_mouth(&j.id)) {
            out.push(vec![[x0, y0, low], [x0, y1, low], [x1, y1, low], [x1, y0, low]]);
        }
        out
    }

    /// `own`, the map's brushes or its mesh, with the ground under it, to
    /// build with the options that come back.
    pub(crate) fn under(&self, own: Option<(&Scene, &Options)>) -> Result<(Scene, Options)> {
        let scene = self.scene();
        let Some((own, options)) = own else { return Ok((scene, Options::default())) };
        let joined = structure_import::join::join(own, options, &scene).map_err(fail)?;
        Ok((joined, options.clone()))
    }

    /// Puts the ground's pictures and its light in a structure built with it.
    /// `to_sun` is the unit way to the sun the map is lit by.
    pub(crate) fn dress(&self, brushed: &mut Brushed, to_sun: [f32; 3]) -> Result<()> {
        let mut ours = vec![false; brushed.materials.len()];
        let tones: Vec<Option<Tones>> = self.cloths.iter().map(|c| c.as_ref().map(|c| c.tones)).collect();
        for ((pair, most), over) in self.pairs.iter().zip(self.mostly()).zip(self.ground.overs(&self.pairs, &tones)) {
            let name = over_name(*pair);
            let at = brushed.materials.iter().position(|m| matches!(m, Material::Picture(p) if p.name == name));
            let at = at.ok_or_else(|| fail(format!("the structure came back without {name}")))?;
            let [a, b] = pair.map(|k| self.cloths.get(k).and_then(Option::as_ref));
            let (Some(a), Some(b)) = (a, b) else { return Err(fail(format!("{name} has no picture"))) };
            let made_of = if most == pair[0] { a.made_of } else { b.made_of };
            brushed.materials[at] = Material::Blend(Blend {
                name,
                over: Image { width: over.width, height: over.height, pixels: over.rgba },
                pictures: [a.picture.clone(), b.picture.clone()],
                times: [self.ground.repeats(a.across), self.ground.repeats(b.across)],
                relief: self.relief.as_ref().map(|(picture, across)| Relief {
                    picture: picture.clone(),
                    times: self.ground.repeats(*across),
                }),
                made_of: made_of.into(),
            });
            ours[at] = true;
        }
        if !self.rock.is_empty() {
            let at = brushed.materials.iter().position(|m| matches!(m, Material::Picture(p) if p.name == ROCK));
            let at = at.ok_or_else(|| fail("the structure came back without the rock of its caves"))?;
            let rock = self.cloths.get(self.rock_of).and_then(Option::as_ref);
            let rock = rock.ok_or_else(|| fail("the rock of its caves has no picture"))?;
            brushed.materials[at] = Material::Picture(Picture { name: ROCK.into(), image: (*rock.tile).clone(), cut_out: false });
        }
        let faces = brushed.material.iter().enumerate().filter(|(_, m)| ours[usize::from(**m)]);
        let faces = faces.map(|(i, _)| i as u32).collect();
        let size = self.ground.size();
        let [columns, rows] = points(size);
        let seen = self.ground.seen(to_sun, columns as usize, rows as usize);
        brushed.chart = Some(Chart {
            faces,
            from: self.ground.place(0, 0).map(|v| v as f32),
            size,
            columns,
            points: seen.iter().map(|s| ChartPoint { z: s.z, normal: s.normal, sky: s.sky, sun: s.sun }).collect(),
        });
        brushed.lighting = Lighting::Quick;
        Ok(())
    }
}

/// Points of light along the two sides of a sheet of `size`.
fn points(size: [f32; 2]) -> [u32; 2] {
    let fine = FINE.min(MOST_POINTS as f32 / size[0].max(size[1]));
    size.map(|s| ((s * fine) as u32).max(2))
}

#[cfg(test)]
#[path = "ground_tests.rs"]
pub(crate) mod tests;
