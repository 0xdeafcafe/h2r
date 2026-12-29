//! A structure as the pack holds it (docs/apps/studio/structure-pack.md,
//! "The pack"): on its own, in a space where it stands on the ground and
//! faces +x, with all it needs to be placed again.
//!
//! These are bytes, not files: the caller puts the mark on them and writes
//! them. The same structure gives the same bytes.

use building_kit::{Corner, Face, Material, MaterialKind, Opening, Part, Structure};
use mesh_edit::math::Vec3;
use serde::{Deserialize, Serialize};

use crate::along::{Field, Thing, ThingKind};
use crate::collide::{Collision, Solid};
use crate::find::Proposal;
use crate::joint::Joint;
use crate::level::{EMPTY, Level, grow};
use crate::recipe::{Kind, Recipe};

/// The pack's package.
pub const PACKAGE: &str = "disc-structures";
/// Where it is in the player's data directory.
pub const FOLDER: &str = "packages/disc-structures";
/// The file that lists what is in it.
pub const INDEX: &str = "structures.h2s";
/// What the version of a structure's file and of the list is.
///
/// A change to this crate, or to what `[[level]]` rows mean, that makes the
/// same recipe cut or close differently leaves it as it is and raises
/// `starter_map::VERSION` and `building_chunks::stock::CUTTER` instead: a
/// shared map is cut again by who receives it. A corrected cut in the recipe
/// file raises neither, since a shared map carries its own.
///
/// What the pack has to hold for a structure to be drawn as it is raises
/// this one, so that a pack without it says that it is old. 2 has
/// [`Look::cut_out`], without which leaves and gratings are solid.
pub const FORMAT: u32 = 2;
const START: [u8; 4] = *b"H2ST";

/// Where a structure's own file is.
pub fn file_of(key: &str) -> String {
    format!("structures/{key}.h2s")
}

/// Where its picture is.
pub fn picture_of(key: &str) -> String {
    format!("pictures/{key}.png")
}

/// Where the structure stands and which way it faces, in a level.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stand {
    /// The middle of it, at the height of the ground.
    pub at: Vec3,
    /// Degrees from +x towards +y its front faces.
    #[serde(default)]
    pub turn: f32,
}

impl Stand {
    /// Where the disc has it: `bounds` are round all it has there.
    pub fn of(recipe: &Recipe, bounds: &[Vec3; 2]) -> Stand {
        let middle = |k: usize| 0.5 * (bounds[0][k] + bounds[1][k]);
        Stand {
            at: [middle(0), middle(1), recipe.ground],
            turn: recipe.front,
        }
    }

    fn sin_cos(&self) -> (f32, f32) {
        // Quarter turns are exact, so that a wall square to the axes stays
        // square to them.
        match self.turn.rem_euclid(360.0) {
            0.0 => (0.0, 1.0),
            90.0 => (1.0, 0.0),
            180.0 => (0.0, -1.0),
            270.0 => (-1.0, 0.0),
            turn => turn.to_radians().sin_cos(),
        }
    }

    /// A direction of the structure's, in the level.
    pub fn vector(&self, [x, y, z]: Vec3) -> Vec3 {
        let (s, c) = self.sin_cos();
        [c * x - s * y, s * x + c * y, z]
    }

    /// A place of the structure's, in the level.
    pub fn point(&self, p: Vec3) -> Vec3 {
        let p = self.vector(p);
        std::array::from_fn(|k| p[k] + self.at[k])
    }

    pub fn vector_back(&self, [x, y, z]: Vec3) -> Vec3 {
        let (s, c) = self.sin_cos();
        [c * x + s * y, c * y - s * x, z]
    }

    pub fn point_back(&self, p: Vec3) -> Vec3 {
        self.vector_back(std::array::from_fn(|k| p[k] - self.at[k]))
    }
}

/// A material, and the picture it is drawn with where a map does not have
/// its shader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// The shader, by path.
    pub shader: String,
    pub kind: MaterialKind,
    /// A file of the pack. Without one the material is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The picture's clear texels are holes in it, as between leaves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut_out: bool,
}

/// What a material of a level is drawn with, as the pack is given it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// The picture's file.
    pub file: String,
    /// As [`Look::cut_out`]: the level's shader tests its alpha.
    pub cut_out: bool,
}

impl Look {
    /// The look of a material drawn as `drawn` says.
    pub fn new(of: &Material, drawn: Option<Drawn>) -> Look {
        Look {
            shader: of.name.clone(),
            kind: of.kind,
            cut_out: drawn.as_ref().is_some_and(|d| d.cut_out),
            picture: drawn.map(|d| d.file),
        }
    }
}

/// What a structure is, and what is wrong with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// Which structure, and what of which level it is.
    pub recipe: Recipe,
    /// The level's name for a person.
    pub from: String,
    /// Width, depth and height facing +x, in world units.
    pub size: Vec3,
    pub triangles: usize,
    /// Placed objects that are part of it.
    pub objects: usize,
    pub holes_closed: usize,
    pub holes_left: usize,
    /// Where another piece can join it.
    pub joints: usize,
    /// How many ways round it meets the ground.
    pub rims: usize,
    pub solid_faces: usize,
    pub ladders: usize,
    /// Square units that are drawn and can be walked through.
    pub open: f32,
    /// Objects that are not solid.
    pub open_objects: usize,
    /// Things that come along, by kind.
    pub things: Vec<(ThingKind, usize)>,
    /// Of those: teleporters and devices parted from their other half.
    pub parted: usize,
    /// Materials with no picture, by shader.
    pub missing: Vec<String>,
}

/// A line of the pack's list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    #[serde(flatten)]
    pub summary: Summary,
    /// The files of the pack it draws on.
    pub pictures: Vec<String>,
}

impl Row {
    /// Whether each word of `find` is in its name, its level, its style, its
    /// kind or its tags.
    pub fn fits(&self, find: &str) -> bool {
        let r = &self.summary.recipe;
        let own = [
            r.name.as_str(),
            self.summary.from.as_str(),
            r.style.key(),
            r.kind.key(),
        ];
        let tags = r.tags.iter().map(String::as_str);
        let words: Vec<String> = own.into_iter().chain(tags).map(str::to_lowercase).collect();
        find.to_lowercase()
            .split_whitespace()
            .all(|f| words.iter().any(|w| w.contains(f)))
    }
}

/// What is in the pack, in the recipe file's order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub format: u32,
    pub structures: Vec<Row>,
}

impl Default for Index {
    fn default() -> Index {
        Index {
            format: FORMAT,
            structures: Vec::new(),
        }
    }
}

impl Index {
    pub fn get(&self, key: &str) -> Option<&Row> {
        self.structures.iter().find(|r| r.summary.recipe.key == key)
    }

    /// Puts `rows` in the place of those with the same key, and the rest at
    /// the end.
    pub fn renew(&mut self, rows: Vec<Row>) {
        for row in rows {
            let key = &row.summary.recipe.key;
            let had = |r: &&mut Row| r.summary.recipe.key == *key;
            match self.structures.iter_mut().find(had) {
                Some(at) => *at = row,
                None => self.structures.push(row),
            }
        }
    }

    /// Those that fit `find`, by kind, as the library shows them.
    pub fn groups(&self, find: &str) -> Vec<(Kind, Vec<&Row>)> {
        let of = |kind: Kind| {
            let is = |r: &&Row| r.summary.recipe.kind == kind && r.fits(find);
            (kind, self.structures.iter().filter(is).collect::<Vec<_>>())
        };
        let groups = Kind::ALL.into_iter().map(of);
        groups.filter(|(_, rows)| !rows.is_empty()).collect()
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    pub fn decode(bytes: &[u8]) -> Result<Index, Unreadable> {
        let index: Index =
            serde_json::from_slice(bytes).map_err(|e| Unreadable::Words(e.to_string()))?;
        if index.format != FORMAT {
            return Err(Unreadable::Format(index.format));
        }
        Ok(index)
    }
}

/// A structure on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Packed {
    pub summary: Summary,
    pub materials: Vec<Look>,
    pub faces: Vec<Face>,
    pub openings: Vec<Opening>,
    pub collision: Collision,
    pub things: Vec<Thing>,
    /// Each closed way round where ground met it.
    pub rims: Vec<Vec<Vec3>>,
    pub joints: Vec<Joint>,
}

/// All of a structure's file but its faces.
#[derive(Serialize, Deserialize)]
struct Words {
    summary: Summary,
    materials: Vec<Look>,
    openings: Vec<Vec<Vec3>>,
    solid_materials: Vec<String>,
    things: Vec<Thing>,
    rims: Vec<Vec<Vec3>>,
    joints: Vec<Joint>,
}

/// Why a file of the pack does not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreadable {
    NotOne,
    Format(u32),
    Short,
    Words(String),
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unreadable::NotOne => f.write_str("it is not a structure"),
            Unreadable::Format(n) => {
                let age = if *n < FORMAT { "an older" } else { "a newer" };
                write!(
                    f,
                    "{age} build cut it: it is format {n}, and this build reads {FORMAT}"
                )
            }
            Unreadable::Short => f.write_str("it ends too soon"),
            Unreadable::Words(why) => write!(f, "it does not read: {why}"),
        }
    }
}

impl std::error::Error for Unreadable {}

impl Packed {
    /// A settled structure of `level`. `from` is the level's name for a
    /// person, and `picture` the pack's file for each of the level's
    /// materials.
    pub fn new(
        level: &Level,
        p: &Proposal,
        from: &str,
        picture: &dyn Fn(u16) -> Option<Drawn>,
    ) -> Packed {
        let (closed, collided) = (&p.settled.closed, &p.settled.collided);
        let patches = closed.closed.iter().flat_map(|(_, patches)| patches);
        let patches = patches.flat_map(|p| p.faces.iter().map(|f| f.face));
        let taken = p.taken.faces.iter().map(|f| f.face);
        let mut faces: Vec<Face> = taken.chain(patches).collect();
        let mut bounds = EMPTY;
        let corners = faces.iter().flat_map(|f| f.corners);
        corners.for_each(|c| grow(&mut bounds, c.position));
        // Without its ground a level stands where all of it would.
        let is_bare = p.recipe.is_whole() && !p.recipe.keep_ground;
        let mut stand = Stand::of(&p.recipe, if is_bare { &p.taken.around } else { &bounds });
        if p.recipe.is_whole() {
            stand.at[2] = crate::whole::floor(level);
        }

        let mut materials = Vec::new();
        let mut numbers = vec![None; level.structure.materials.len()];
        let mut own = EMPTY;
        for face in &mut faces {
            for c in &mut face.corners {
                c.position = stand.point_back(c.position);
                c.normal = stand.vector_back(c.normal);
                grow(&mut own, c.position);
            }
            let from = face.material;
            face.material = *numbers[usize::from(from)].get_or_insert_with(|| {
                let of = &level.structure.materials[usize::from(from)];
                materials.push(Look::new(of, picture(from)));
                (materials.len() - 1) as u16
            });
        }
        let back = |ring: &Vec<Vec3>| ring.iter().map(|p| stand.point_back(*p)).collect();
        let solids = collided.collision.solids.iter().map(|s| Solid {
            ring: back(&s.ring),
            ..s.clone()
        });
        let along = &p.settled.along;
        let things = along.things.iter();
        let things = things.map(|i| level.things[*i as usize].back_from(&stand));
        let near = |o: &&Opening| {
            o.points
                .iter()
                .all(|p| (0..3).all(|k| p[k] >= bounds[0][k] - 0.1 && p[k] <= bounds[1][k] + 0.1))
        };
        let openings = level.structure.openings.iter().filter(near);
        let rims = p.settled.foot.rims.iter().map(|r| back(&r.points));
        let joints = p.settled.joints.iter().map(|j| Joint {
            at: stand.point_back(j.at),
            out: stand.vector_back(j.out),
            edges: (j.edges.iter())
                .map(|e| e.map(|p| stand.point_back(p)))
                .collect(),
            ..j.clone()
        });
        let missing = materials.iter().filter(|m: &&Look| m.picture.is_none());
        Packed {
            summary: Summary {
                recipe: p.recipe.clone(),
                from: from.into(),
                size: std::array::from_fn(|k| (own[1][k] - own[0][k]).max(0.0)),
                triangles: faces.len(),
                objects: p.taken.placements.len(),
                holes_closed: closed.closed.len(),
                holes_left: closed.left.len(),
                joints: p.settled.joints.len(),
                rims: p.settled.foot.rims.len(),
                solid_faces: collided.collision.solids.len(),
                ladders: collided.ladders,
                open: collided.open,
                open_objects: collided.open_objects.len(),
                things: along.counts(level),
                parted: along.one_ended.len() + along.parted.len(),
                missing: missing.map(|m| m.shader.clone()).collect(),
            },
            collision: Collision {
                materials: collided.collision.materials.clone(),
                solids: solids.collect(),
            },
            things: things.collect(),
            openings: openings
                .map(|o| Opening {
                    points: back(&o.points),
                })
                .collect(),
            rims: rims.collect(),
            joints: joints.collect(),
            materials,
            faces,
        }
    }

    /// Its line of the list.
    pub fn row(&self) -> Row {
        let mut pictures: Vec<String> = self
            .materials
            .iter()
            .filter_map(|m| m.picture.clone())
            .collect();
        pictures.sort();
        pictures.dedup();
        Row {
            summary: self.summary.clone(),
            pictures,
        }
    }

    /// As the building tool reads a level, for its walls, floors and roofs.
    pub fn structure(&self) -> Structure {
        let recipe = &self.summary.recipe;
        Structure {
            level: recipe.level.clone(),
            bsp: recipe.bsp,
            materials: self
                .materials
                .iter()
                .map(|m| Material::new(&m.shader, m.kind == MaterialKind::Clear))
                .collect(),
            faces: self.faces.clone(),
            openings: self.openings.clone(),
            times: Default::default(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let words = Words {
            summary: self.summary.clone(),
            materials: self.materials.clone(),
            openings: self.openings.iter().map(|o| o.points.clone()).collect(),
            solid_materials: self.collision.materials.clone(),
            things: self.things.clone(),
            rims: self.rims.clone(),
            joints: self.joints.clone(),
        };
        let words = serde_json::to_vec(&words).unwrap_or_default();
        let mut out = Vec::with_capacity(words.len() + 104 * self.faces.len());
        out.extend(START);
        out.extend(FORMAT.to_le_bytes());
        out.extend((words.len() as u32).to_le_bytes());
        out.extend(&words);
        let floats = |out: &mut Vec<u8>, list: &[f32]| {
            list.iter().for_each(|x| out.extend(x.to_le_bytes()));
        };
        out.extend((self.faces.len() as u32).to_le_bytes());
        for f in &self.faces {
            for c in &f.corners {
                floats(&mut out, &c.position);
                floats(&mut out, &c.normal);
                floats(&mut out, &c.uv);
            }
            let (object, number) = match f.part {
                Part::Room(n) => (0u16, n),
                Part::Object(n) => (1, n),
            };
            out.extend(f.material.to_le_bytes());
            out.extend(object.to_le_bytes());
            out.extend(number.to_le_bytes());
        }
        out.extend((self.collision.solids.len() as u32).to_le_bytes());
        for s in &self.collision.solids {
            out.extend(s.material.unwrap_or(u16::MAX).to_le_bytes());
            out.extend(u16::from(s.flags).to_le_bytes());
            out.extend(s.placement.unwrap_or(u32::MAX).to_le_bytes());
            out.extend((s.ring.len() as u32).to_le_bytes());
            floats(&mut out, s.ring.as_flattened());
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Packed, Unreadable> {
        let mut read = Reader(bytes);
        if read.take::<4>().ok() != Some(START) {
            return Err(Unreadable::NotOne);
        }
        let format = read.whole()?;
        if format != FORMAT {
            return Err(Unreadable::Format(format));
        }
        let long = read.whole()? as usize;
        let words = read.0.split_at_checked(long).ok_or(Unreadable::Short)?;
        read.0 = words.1;
        let words: Words =
            serde_json::from_slice(words.0).map_err(|e| Unreadable::Words(e.to_string()))?;
        let mut faces = Vec::new();
        for _ in 0..read.whole()? {
            let mut corners = [Corner::default(); 3];
            for c in &mut corners {
                c.position = read.floats()?;
                c.normal = read.floats()?;
                c.uv = read.floats()?;
            }
            let (material, object, number) = (read.half()?, read.half()?, read.whole()?);
            if usize::from(material) >= words.materials.len() {
                return Err(Unreadable::Words("a face has a material it lacks".into()));
            }
            faces.push(Face {
                corners,
                material,
                part: if object == 0 {
                    Part::Room(number)
                } else {
                    Part::Object(number)
                },
            });
        }
        let mut solids = Vec::new();
        for _ in 0..read.whole()? {
            let (material, flags, placement) = (read.half()?, read.half()?, read.whole()?);
            let corners = read.whole()?;
            let mut ring = Vec::new();
            for _ in 0..corners {
                ring.push(read.floats()?);
            }
            solids.push(Solid {
                ring,
                material: (usize::from(material) < words.solid_materials.len()).then_some(material),
                flags: flags as u8,
                placement: (placement != u32::MAX).then_some(placement),
            });
        }
        let openings = words.openings.into_iter().map(|points| Opening { points });
        Ok(Packed {
            summary: words.summary,
            materials: words.materials,
            faces,
            openings: openings.collect(),
            collision: Collision {
                materials: words.solid_materials,
                solids,
            },
            things: words.things,
            rims: words.rims,
            joints: words.joints,
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], Unreadable> {
        let (first, rest) = self.0.split_first_chunk::<N>().ok_or(Unreadable::Short)?;
        self.0 = rest;
        Ok(*first)
    }

    fn whole(&mut self) -> Result<u32, Unreadable> {
        self.take().map(u32::from_le_bytes)
    }

    fn half(&mut self) -> Result<u16, Unreadable> {
        self.take().map(u16::from_le_bytes)
    }

    fn floats<const N: usize>(&mut self) -> Result<[f32; N], Unreadable> {
        let mut out = [0.0; N];
        for x in &mut out {
            *x = f32::from_le_bytes(self.take()?);
        }
        Ok(out)
    }
}

/// How much of a decal's angle byte is one radian: 127 is half a turn.
const DECAL_TURN: f32 = 127.0 / std::f32::consts::PI;

impl Thing {
    fn moved(&self, point: &dyn Fn(Vec3) -> Vec3, radians: f32) -> Thing {
        let mut out = self.clone();
        out.at = point(self.at);
        let full = std::f32::consts::TAU;
        out.turn[0] = (self.turn[0] + radians + 0.5 * full).rem_euclid(full) - 0.5 * full;
        for (name, value) in &mut out.fields {
            match value {
                Field::Place(p) => *p = point(*p),
                Field::Whole(n) if self.kind == ThingKind::Decal && name == "yaw" => {
                    let turned = f32::from(*n as u8 as i8) + radians * DECAL_TURN;
                    let turned = (turned + 127.0).rem_euclid(254.0) - 127.0;
                    *n = i64::from(turned.round() as i8 as u8);
                }
                Field::Whole(_) | Field::Real(_) => {}
            }
        }
        out
    }

    /// As it is in the level, from as it is in the structure.
    pub fn stood(&self, stand: &Stand) -> Thing {
        self.moved(&|p| stand.point(p), stand.turn.to_radians())
    }

    fn back_from(&self, stand: &Stand) -> Thing {
        self.moved(&|p| stand.point_back(p), -stand.turn.to_radians())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{GLASS, STONE, Sketch, recipe};
    use crate::matter::Words as Matters;
    use crate::recipe::Volume;
    use crate::settle::settle;
    use building_kit::{Library, Settings, Style};

    /// A box eight by six in the ground at half a unit, with a lamp on it.
    fn packed(front: f32) -> (Level, Packed) {
        let mut s = Sketch::new();
        s.ground([-20.0, -20.0], [30.0, 30.0], 0.5);
        s.cuboid([2.0, 1.0, 0.0], [10.0, 7.0, 4.5], STONE);
        s.quad(
            [
                [3.0, 0.9, 1.0],
                [4.0, 0.9, 1.0],
                [4.0, 0.9, 2.0],
                [3.0, 0.9, 2.0],
            ],
            GLASS,
        );
        let mut level = s.level();
        level.collision.materials = vec![r"shaders\human\stone_wall".into()];
        level.collision.solids = vec![Solid {
            ring: vec![[2.0, 1.0, 4.5], [10.0, 1.0, 4.5], [10.0, 7.0, 4.5]],
            material: Some(0),
            flags: 1,
            placement: None,
        }];
        level.things = vec![Thing {
            kind: ThingKind::Light,
            index: 3,
            tag: "lamp".into(),
            at: [10.0, 4.0, 4.5],
            turn: [0.5, 0.1, 0.0],
            scale: 1.0,
            fields: vec![("target point".into(), Field::Place([12.0, 4.0, 4.5]))],
        }];
        let mut recipe = recipe(vec![Volume::Prism {
            prism: vec![[1.0, 0.0], [11.0, 0.0], [11.0, 8.0], [1.0, 8.0]],
            from: -1.0,
            to: 9.0,
        }]);
        (recipe.ground, recipe.front) = (0.5, front);
        let words = Matters::default();
        let library = Library::read(
            &Style::new("invented", "Invented", &["invented"], &[]),
            std::slice::from_ref(&level.structure),
            &Settings::default(),
        )
        .unwrap();
        let (taken, settled) = settle(&level, &recipe, &words, &library);
        let mut p = Proposal::new(recipe, taken);
        p.settled = settled;
        let stone = Drawn {
            file: "textures/stone.png".into(),
            cut_out: true,
        };
        let picture = |m: u16| (m == STONE).then(|| stone.clone());
        let packed = Packed::new(&level, &p, "Invented", &picture);
        (level, packed)
    }

    #[test]
    fn it_stands_on_the_ground_and_faces_x() {
        let (_, p) = packed(90.0);
        // Its front faced +y, so what was wide is deep.
        assert_eq!(p.summary.triangles, 14);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(near(p.summary.size[0], 6.1) && near(p.summary.size[1], 8.0));
        let corners = || p.faces.iter().flat_map(|f| f.corners);
        let low = corners().map(|c| c.position[2]).fold(f32::MAX, f32::min);
        assert!(near(low, -0.5));
        // The light was at the +x end: to the right of the front.
        let light = &p.things[0];
        assert!(near(light.at[1], -4.0) && near(light.at[2], 4.0));
        assert!(near(light.turn[0], 0.5 - 90f32.to_radians()));
        assert_eq!(p.summary.missing, [r"shaders\window_glass"]);
        let cut_out = |m: &Look| m.cut_out == m.picture.is_some();
        assert!(p.materials.iter().all(cut_out), "{:?}", p.materials);
        assert_eq!(Packed::decode(&p.encode()).unwrap().materials, p.materials);
        assert_eq!(p.summary.rims, 1);
    }

    #[test]
    fn placed_where_it_stood_it_is_where_it_was() {
        for front in [0.0, 90.0, 200.0] {
            let (level, p) = packed(front);
            let stand = Stand {
                at: [6.0, 3.95, 0.5],
                turn: front,
            };
            let lamp = p.things[0].stood(&stand);
            let near = |a: Vec3, b: Vec3| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3);
            assert!(near(lamp.at, level.things[0].at), "{:?}", lamp.at);
            assert!(near(lamp.turn, level.things[0].turn));
            let Field::Place(target) = lamp.fields[0].1 else {
                panic!("a place");
            };
            assert!(near(target, [12.0, 4.0, 4.5]));
            let ring = &p.collision.solids[0].ring;
            assert!(near(stand.point(ring[1]), [10.0, 1.0, 4.5]));
        }
    }

    #[test]
    fn a_decals_angle_turns_with_it() {
        let decal = Thing {
            kind: ThingKind::Decal,
            index: 0,
            tag: "sign".into(),
            at: [0.0; 3],
            turn: [0.0; 3],
            scale: 1.0,
            fields: vec![("yaw".into(), Field::Whole(120))],
        };
        let stand = Stand {
            at: [0.0; 3],
            turn: 90.0,
        };
        // 120 and 63.5 are past half a turn: it goes round to -70.
        let turned = decal.stood(&stand).whole("yaw").unwrap();
        assert!((i64::from(turned as u8 as i8) + 70).abs() <= 1, "{turned}");
    }

    #[test]
    fn a_file_reads_back_and_is_the_same_each_time() {
        let (_, p) = packed(35.0);
        let bytes = p.encode();
        assert_eq!(bytes, packed(35.0).1.encode());
        assert_eq!(Packed::decode(&bytes), Ok(p));
        assert_eq!(Packed::decode(b"H2"), Err(Unreadable::NotOne));
        for end in [6, 11, 200, bytes.len() - 3] {
            assert!(Packed::decode(&bytes[..end]).is_err());
        }
        let mut other = bytes;
        other[4] = 9;
        assert_eq!(Packed::decode(&other), Err(Unreadable::Format(9)));
        // One from before what is cut out was in it.
        other[4] = 1;
        let why = Packed::decode(&other).unwrap_err();
        assert_eq!(why, Unreadable::Format(1));
        assert!(
            why.to_string().starts_with("an older build cut it"),
            "{why}"
        );
    }

    #[test]
    fn the_list_keeps_its_order_when_one_is_built_again() {
        let (_, p) = packed(0.0);
        let row = |key: &str, triangles: usize| {
            let mut row = p.row();
            row.summary.recipe.key = key.into();
            row.summary.triangles = triangles;
            row
        };
        let mut index = Index::default();
        index.renew(vec![row("a", 1), row("b", 2)]);
        index.renew(vec![row("c", 3), row("a", 4)]);
        let is = |r: &Row| (r.summary.recipe.key.clone(), r.summary.triangles);
        let rows: Vec<(String, usize)> = index.structures.iter().map(is).collect();
        assert_eq!(rows, [("a".into(), 4), ("b".into(), 2), ("c".into(), 3)]);
        assert_eq!(index.get("a").unwrap().pictures, ["textures/stone.png"]);
        assert_eq!(Index::decode(&index.encode()), Ok(index.clone()));
        index.format = 1;
        assert_eq!(Index::decode(&index.encode()), Err(Unreadable::Format(1)));
    }

    #[test]
    fn the_library_groups_by_kind_and_finds_by_every_word() {
        let (_, p) = packed(0.0);
        let row = |key: &str, name: &str, kind: Kind, tag: &str| {
            let mut row = p.row();
            let r = &mut row.summary.recipe;
            (r.key, r.name, r.kind) = (key.into(), name.into(), kind);
            r.tags = vec![tag.into()];
            row
        };
        let mut index = Index::default();
        index.renew(vec![
            row("whole", "Whole Invented", Kind::Level, "large"),
            row("gate", "Sea gate", Kind::Wall, "ruin"),
            row("keep", "Old keep", Kind::Base, "flag"),
            row("wall", "Long wall", Kind::Wall, "large"),
        ]);
        let found = |find: &str| {
            let groups = index.groups(find).into_iter();
            let keys = |rows: Vec<&Row>| -> Vec<String> {
                let keys = rows.iter().map(|r| r.summary.recipe.key.clone());
                keys.collect()
            };
            groups.map(|(k, rows)| (k, keys(rows))).collect::<Vec<_>>()
        };
        let all = found("");
        let kinds: Vec<Kind> = all.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, [Kind::Base, Kind::Wall, Kind::Level]);
        assert_eq!(all[1].1, ["gate", "wall"]);
        assert_eq!(found("large").len(), 2);
        assert_eq!(
            found("LARGE wall"),
            [(Kind::Wall, vec!["wall".to_string()])]
        );
        assert_eq!(found("ruin invented").len(), 1);
        assert!(found("ruin flag").is_empty());
    }

    #[test]
    fn the_building_tool_reads_a_packed_structure() {
        let (_, p) = packed(0.0);
        let style = Style::new("invented", "Invented", &["invented"], &[]);
        let library = Library::read(&style, &[p.structure()], &Settings::default()).unwrap();
        assert!(!library.pieces.is_empty());
    }
}
