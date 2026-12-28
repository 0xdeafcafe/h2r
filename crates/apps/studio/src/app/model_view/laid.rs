//! How the pictures of a model's materials lie on it: which pictures a
//! material has and how often each repeats, the faces that show one laid
//! over it, and the same faces on the posed model
//! (docs/apps/studio/design/model.md, "Wrap"). The laying out is
//! `bitmap_edit::unwrap`'s. A model's corners have one place on a picture
//! each, so every picture of a material lies the same way but for how often
//! it repeats.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use bitmap_edit::unwrap::{self, FaceName, Lay, Line, Lines, Look, Unwrap};
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Matrix, Piece};
use scenario_edit::scene::{BitmapRole, bitmap_role, shader_bitmaps};
use shader_edit::instance::{Lane, ShaderTag, Slot, SlotKind, SlotValue};

use super::depth::{Depth, Place};
use super::{BACKGROUND, Posed, pick, project, raster};
use crate::app::map_pack::Picture;
use crate::app::{App, tag_api};

pub mod held;
mod pieces;
pub mod points;
mod taken;
pub use self::pieces::{EVEN, Row, Survey};
pub(super) use self::taken::lain_on;
pub use self::taken::others;

/// The one material an [`Unwrap`] of [`Laid`] has.
const OURS: u32 = 0;
/// A corner farther from the picture than this many copies of it is a fault
/// of the model's.
const FAR: f32 = 1024.0;
/// What the numbers of a tiling do, in their order.
const WAYS: [&str; 4] = ["Across", "Down", "Shift across", "Shift down"];
/// What is not of the material that is looked at, beside its squares and its
/// colours (sRGB).
const BESIDE: [u8; 3] = [96, 96, 96];

/// How often a picture repeats over the model's own places, and where it
/// starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub times: [f32; 2],
    pub from: [f32; 2],
}

impl Default for Tile {
    fn default() -> Self {
        Self { times: [1.0; 2], from: [0.0; 2] }
    }
}

impl Tile {
    pub(super) fn at(&self, uv: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| uv[i] * self.times[i] + self.from[i])
    }

    /// The tiling the four numbers of a slot are, when they are one.
    fn of(lanes: &[Lane], v: [f32; 4]) -> Option<Self> {
        let whole = lanes.len() == WAYS.len() && lanes.iter().enumerate().all(|(n, l)| l.at == n && l.name == WAYS[n]);
        (whole && v.iter().all(|v| v.is_finite())).then_some(Self { times: [v[0], v[1]], from: [v[2], v[3]] })
    }
}

/// A picture of a material.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// What the material uses it for: `Base map`.
    pub name: String,
    pub bitmap: TagId,
    /// Which of the bitmap's pictures.
    pub image: usize,
    /// Nothing while the material doesn't say.
    pub tile: Option<Tile>,
}

/// A material the model is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    /// Its element in the render model.
    pub material: u16,
    /// Its shader, as `group:name`.
    pub shader: String,
    /// Its pictures that lie on the faces, the base map first.
    pub sheets: Vec<Sheet>,
}

/// Of the materials that have a picture, the one most of what `piece` draws
/// is made of. The first of two that are even.
pub fn most_worn(piece: &Piece, made: &[Made]) -> Option<u16> {
    let mut faces: HashMap<u16, usize> = HashMap::new();
    for (.., material) in triangles(piece) {
        *faces.entry(material).or_default() += 1;
    }
    let worn = |m: &Made| faces.get(&m.material).copied().unwrap_or(0);
    made.iter().filter(|m| !m.sheets.is_empty()).rev().max_by_key(|m| worn(m)).map(|m| m.material)
}

/// The triangles `piece` draws, each once: its number, its corners and its
/// material.
pub(super) fn triangles(piece: &Piece) -> Vec<(u32, [u32; 3], u16)> {
    let model = &piece.model.model;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for d in model.draws.iter().chain(&model.transparents) {
        let first = d.first_index / 3;
        for n in first..first + d.index_count / 3 {
            let at = n as usize * 3;
            let Some(&[a, b, c]) = model.indices.get(at..at + 3) else { break };
            if seen.insert(n) {
                out.push((n, [a, b, c], d.material));
            }
        }
    }
    out
}

/// How many triangles `piece` draws with each material.
pub fn faces_of(piece: &Piece) -> HashMap<u16, usize> {
    let mut out = HashMap::new();
    triangles(piece).into_iter().for_each(|(.., material)| *out.entry(material).or_default() += 1);
    out
}

/// The materials `piece` draws with, in the render model's order.
pub fn materials(piece: &Piece) -> Vec<u16> {
    let model = &piece.model.model;
    let mut used: Vec<u16> = model.draws.iter().chain(&model.transparents).map(|d| d.material).collect();
    used.sort_unstable();
    used.dedup();
    used
}

/// The pictures of `shader` by their names, each with its tiling. One that
/// shows what is round the model does not lie on it.
pub(crate) fn named_sheets(shader: &ShaderTag, find: impl Fn(&str) -> Option<TagId>) -> Vec<Sheet> {
    let names = shader.names();
    let each = |kind| (0..shader.slots(kind)).map(move |n| Slot::new(kind, n));
    let tiles: Vec<(String, Option<Tile>)> = each(SlotKind::Vector)
        .filter_map(|slot| {
            let named = names.of(slot)?;
            let of = named.name.strip_suffix(" tiling")?.to_owned();
            let Some(SlotValue::Vector(v)) = shader.value(slot) else { return None };
            Some((of, Tile::of(&named.lanes, v)))
        })
        .collect();
    let mut out: Vec<Sheet> = each(SlotKind::Bitmap)
        .filter_map(|slot| {
            let Some(SlotValue::Bitmap { path: Some(path), image, .. }) = shader.value(slot) else { return None };
            let name = names.of(slot).map_or_else(|| "Picture".to_owned(), |n| n.name.clone());
            if name.starts_with("Reflection map") || stand_in(&path) {
                return None;
            }
            let short = name.strip_suffix(" map").unwrap_or(&name);
            let tile = tiles.iter().find(|(of, _)| of == short).and_then(|(_, t)| *t);
            Some(Sheet { bitmap: find(&path)?, image: usize::try_from(image).unwrap_or(0), tile, name })
        })
        .collect();
    out.sort_by_key(|s| s.name != "Base map");
    out
}

/// Whether `path` is one of the plain pictures the game puts where a
/// material names none, or one the renderer itself works with (the fade of
/// every shadow): neither is the look of the model that names it.
fn stand_in(path: &str) -> bool {
    path.starts_with("rasterizer\\") || path.split('\\').any(|p| p == "default_bitmaps")
}

/// The faces of one material laid over one of its pictures. A face goes by
/// the number of its triangle in the piece.
#[derive(Clone)]
pub struct Laid {
    pub material: u16,
    /// The picture's, in pixels.
    pub size: [u32; 2],
    pub tile: Tile,
    unwrap: Unwrap,
    /// The lines round each face and round each piece, in pixels.
    pub faces_round: Vec<Line>,
    pub pieces_round: Vec<Line>,
    /// Each face in the colour of how far it stretches the picture.
    pub stretched: Vec<([[f32; 2]; 3], [u8; 3])>,
    /// How wide its pixels are where they are narrowest and widest, 1 being
    /// usual.
    pub spread: [f32; 2],
    colours: HashMap<u32, [u8; 3]>,
    /// How wide the pixels on each face are, 1 being usual.
    wide: HashMap<u32, f32>,
    points: OnceLock<points::Points>,
    pub cuts: Cuts,
    /// The corners that are pinned, in the same way.
    pub pins: Cuts,
    /// The cells of the picture that others of the model lie on.
    others: Arc<HashSet<u32>>,
}

/// Where faces that lie side by side are cut apart: each by its triangle in
/// the piece and the corner of that the side starts from, for both faces.
pub type Cuts = Arc<BTreeSet<(u32, u8)>>;

impl Laid {
    pub fn new(piece: &Piece, material: u16, tile: Tile, size: [u32; 2]) -> Self {
        Self::cut(piece, material, tile, size, Cuts::default())
    }

    pub fn cut(piece: &Piece, material: u16, tile: Tile, size: [u32; 2], cuts: Cuts) -> Self {
        let vertices = &piece.model.model.vertices;
        let face = |(n, t, _): (u32, [u32; 3], u16)| {
            let corner = |i: u32| vertices.get(i as usize);
            let [a, b, c] = [corner(t[0])?, corner(t[1])?, corner(t[2])?];
            let uv = [a.uv, b.uv, c.uv].map(|uv| tile.at(uv));
            let near = uv.iter().flatten().all(|v| v.abs() <= FAR * tile.times.iter().fold(1.0, |m, t| t.abs().max(m)));
            let name = FaceName { section: 0, face: n };
            near.then_some(unwrap::Face { name, material: OURS, at: [a.position, b.position, c.position], uv })
        };
        let of = triangles(piece).into_iter().filter(|t| t.2 == material);
        let along = cuts.iter().map(|(face, k)| (FaceName { section: 0, face: *face }, *k)).collect();
        let unwrap = Unwrap::cut(of.filter_map(face).collect(), &along);
        let round = |lines| unwrap::in_pixels(&unwrap.outline(OURS, lines, Lay::OnPicture), size);
        let (faces_round, pieces_round) = (round(Lines::Faces), round(Lines::Pieces));
        let (mut spread, mut stretched, mut colours, mut wide) = ([1.0f32; 2], Vec::new(), HashMap::new(), HashMap::new());
        for (n, stretch) in unwrap.stretches(OURS, size) {
            let colour = unwrap::stretch_colour(stretch);
            spread = [spread[0].min(stretch), spread[1].max(stretch)];
            colours.insert(unwrap.faces()[n].name.face, colour);
            wide.insert(unwrap.faces()[n].name.face, stretch);
            if let Some(uv) = unwrap.on_picture(n) {
                stretched.push((uv.map(|p| [p[0] * size[0] as f32, p[1] * size[1] as f32]), colour));
            }
        }
        Self { material, size, tile, unwrap, faces_round, pieces_round, stretched, spread, colours, wide, points: OnceLock::new(), cuts, pins: Cuts::default(), others: Arc::default() }
    }

    /// The same with `pins`.
    pub fn with_pins(mut self, pins: Cuts) -> Self {
        self.pins = pins;
        self
    }

    /// The same with what else lies on its picture being `others`
    /// ([`others`]): nothing is laid there.
    pub fn with_others(mut self, others: HashSet<u32>) -> Self {
        self.others = Arc::new(others);
        self
    }

    pub fn others(&self) -> &HashSet<u32> {
        &self.others
    }

    /// Where a corner that is at `uv` of its own lies, in pixels.
    pub(super) fn lies(&self, uv: [f32; 2]) -> [f32; 2] {
        let at = self.tile.at(uv);
        [0, 1].map(|i| at[i] * self.size[i] as f32)
    }

    /// The other way: what a corner is that lies at `at`, on that `copy` of
    /// the picture. The picture has to lie on the material.
    pub(super) fn own(&self, at: [f32; 2], copy: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (at[i] / self.size[i] as f32 + copy[i] - self.tile.from[i]) / self.tile.times[i])
    }

    pub fn faces(&self) -> usize {
        self.unwrap.faces().len()
    }

    /// How many pieces its faces hang together in.
    pub fn pieces(&self) -> usize {
        self.unwrap.pieces() as usize
    }

    fn index(&self, face: u32) -> Option<usize> {
        self.unwrap.index_of(FaceName { section: 0, face })
    }

    /// Whether `face` is of this material.
    pub fn has(&self, face: u32) -> bool {
        self.index(face).is_some()
    }


    /// The pixels to a world unit on `face`, and how wide they are beside
    /// the usual here.
    pub fn density(&self, face: u32) -> Option<(f32, f32)> {
        let to = bitmap_edit::density::to_a_unit(&self.unwrap.faces()[self.index(face)?], self.size)?;
        Some((to, *self.wide.get(&face)?))
    }

    /// The first `most` faces that lie at `uv` of the picture, 0 to 1.
    pub fn all_at(&self, uv: [f32; 2], most: usize) -> Vec<u32> {
        let there = self.unwrap.all_at(uv, OURS).take(most);
        there.map(|n| self.unwrap.faces()[n].name.face).collect()
    }


    /// Where `faces` lie on the picture, in pixels.
    pub fn lie(&self, faces: &[u32]) -> Vec<[[f32; 2]; 3]> {
        let size = self.size.map(|v| v as f32);
        let on = faces.iter().filter_map(|n| self.unwrap.on_picture(self.index(*n)?));
        on.map(|uv| uv.map(|p| [p[0] * size[0], p[1] * size[1]])).collect()
    }

}

/// Where the pointer meets the model: the face there with its material, and
/// which of its corners and of its sides is the nearest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Met {
    pub face: u32,
    pub material: u16,
    pub corner: u8,
    pub side: [u8; 2],
}

/// The faces of a posed model where they are, to find one under the pointer
/// and to draw round it. One is looked at from one place: a model that is
/// turned gets another.
pub struct Skinned {
    points: Vec<[f32; 3]>,
    rest: Vec<[f32; 3]>,
    faces: Vec<[u32; 3]>,
    /// The number and the material of each of them.
    of: Vec<(u32, u16)>,
    by: HashMap<u32, usize>,
    /// Where its points are in the picture, and what is in front there.
    view: OnceCell<(Vec<Option<Place>>, Depth)>,
}

impl Skinned {
    pub fn new(piece: &Piece, nodes: &[Matrix]) -> Self {
        let model = &piece.model.model;
        let points = model.vertices.iter().map(|v| model.skin(v, nodes)).collect();
        Self::of(points, model.vertices.iter().map(|v| v.position).collect(), triangles(piece))
    }

    fn of(points: Vec<[f32; 3]>, rest: Vec<[f32; 3]>, triangles: Vec<(u32, [u32; 3], u16)>) -> Self {
        let held = points.len().min(rest.len()) as u32;
        let (of, faces): (Vec<_>, Vec<_>) = triangles.into_iter().filter(|(_, t, _)| t.iter().all(|i| *i < held)).map(|(n, t, m)| ((n, m), t)).unzip();
        let by = of.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect();
        Self { points, rest, faces, of, by, view: OnceCell::new() }
    }

    /// The same faces, to be seen by another camera.
    pub fn again(&self) -> Self {
        Self { points: self.points.clone(), rest: self.rest.clone(), faces: self.faces.clone(), of: self.of.clone(), by: self.by.clone(), view: OnceCell::new() }
    }

    fn view(&self, camera: &Camera, aspect: f32) -> &(Vec<Option<Place>>, Depth) {
        self.view.get_or_init(|| {
            let at: Vec<_> = self.points.iter().map(|&p| project(camera, aspect, p)).collect();
            let faces = self.faces.iter().filter_map(|f| Some([at[f[0] as usize]?, at[f[1] as usize]?, at[f[2] as usize]?]));
            let depth = Depth::new(aspect, faces);
            (at, depth)
        })
    }

    /// `faces` as `camera` sees them, 0 to 1 from the top left. One that is
    /// behind the model is left out.
    pub fn front(&self, faces: &[u32], camera: &Camera, aspect: f32) -> Vec<[[f32; 2]; 3]> {
        let (at, depth) = self.view(camera, aspect);
        let held = faces.iter().filter_map(|n| self.faces.get(*self.by.get(n)?));
        let there = held.filter_map(|f| Some([at[f[0] as usize]?, at[f[1] as usize]?, at[f[2] as usize]?]));
        there.filter(|c| depth.sees_middle(c)).map(|c| c.map(|(p, _)| p)).collect()
    }

    /// Visible faces of this material with all their corners inside the box.
    pub fn front_in(&self, material: u16, camera: &Camera, aspect: f32, [a, b]: [[f32; 2]; 2]) -> Vec<u32> {
        let (at, depth) = self.view(camera, aspect);
        let inside = |p: [f32; 2]| (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]));
        self.faces.iter().zip(&self.of).filter_map(|(face, &(id, slot))| {
            if slot != material {
                return None;
            }
            let [a, b, c] = face.map(|n| at[n as usize]);
            let corners = [a?, b?, c?];
            (corners.iter().all(|(p, _)| inside(*p)) && depth.sees_middle(&corners)).then_some(id)
        }).collect()
    }

    /// The face nearest the eye under `at` (0 to 1 from the top left), its
    /// material and how far off it is there.
    pub fn at(&self, camera: &Camera, aspect: f32, at: [f32; 2]) -> Option<(u32, u16, f32)> {
        let (n, far) = pick::nearest(&self.points, &self.faces, camera, aspect, at)?;
        let (face, material) = self.of[n];
        Some((face, material, far))
    }

    /// What is the nearest to `at` of `face`, which [`Self::at`] found there.
    pub fn met(&self, (face, material): (u32, u16), camera: &Camera, aspect: f32, at: [f32; 2]) -> Met {
        let flat = |[x, y]: [f32; 2]| [x * aspect, y];
        let corners = || {
            let mut out = [[0.0; 2]; 3];
            for (to, i) in out.iter_mut().zip(self.faces.get(*self.by.get(&face)?)?) {
                *to = flat(project(camera, aspect, self.points[*i as usize])?.0);
            }
            Some(out)
        };
        let (mut corner, mut side) = (0, 0);
        if let Some(c) = corners() {
            let to = flat(at);
            let least = |far: [f32; 3]| (0..3u8).min_by(|a, b| far[usize::from(*a)].total_cmp(&far[usize::from(*b)])).unwrap_or(0);
            corner = least(c.map(|p| (p[0] - to[0]).hypot(p[1] - to[1])));
            side = least([0, 1, 2].map(|k| points::beside(to, [c[k], c[(k + 1) % 3]])));
        }
        Met { face, material, corner, side: [side, (side + 1) % 3] }
    }

    /// The sides of `faces` that only one of them has, by their corners.
    /// Corners in one place at rest are one, whatever their pictures do.
    pub fn rim(&self, faces: &[u32]) -> Vec<[u32; 2]> {
        let key = |i: u32| self.rest[i as usize].map(|v| (v + 0.0).to_bits());
        let mut seen: HashMap<[[u32; 3]; 2], (usize, u32)> = HashMap::new();
        let mut sides = Vec::new();
        for t in faces.iter().filter_map(|n| self.faces.get(*self.by.get(n)?)) {
            for k in 0..3 {
                let side = [t[k], t[(k + 1) % 3]];
                let (a, b) = (key(side[0]), key(side[1]));
                let of = seen.entry(if a <= b { [a, b] } else { [b, a] }).or_insert_with(|| {
                    sides.push(side);
                    (sides.len() - 1, 0)
                });
                of.1 += 1;
            }
        }
        let mut alone: Vec<usize> = seen.into_values().filter_map(|(at, times)| (times == 1).then_some(at)).collect();
        alone.sort_unstable();
        alone.into_iter().map(|at| sides[at]).collect()
    }

    /// Sides by their face and which two of its corners they are between, as
    /// [`Self::rim`] has them.
    pub fn sides(&self, of: impl IntoIterator<Item = (u32, [u8; 2])>) -> Vec<[u32; 2]> {
        of.into_iter().filter_map(|(n, side)| Some(side.map(|k| self.faces.get(*self.by.get(&n)?)?.get(usize::from(k)).copied()))).filter_map(|[a, b]| Some([a?, b?])).collect()
    }

    /// `rim` as `camera` sees it, 0 to 1 from the top left. A side that is
    /// behind the model is left out.
    pub fn seen(&self, rim: &[[u32; 2]], camera: &Camera, aspect: f32) -> Vec<[[f32; 2]; 2]> {
        let (at, depth) = self.view(camera, aspect);
        let there = rim.iter().filter_map(|[a, b]| Some([at[*a as usize]?, at[*b as usize]?]));
        there.filter(|c| depth.sees_middle(c)).map(|c| c.map(|(p, _)| p)).collect()
    }

    /// The box round `faces`, with some room round it.
    pub fn bounds(&self, faces: &[u32]) -> Option<([f32; 3], [f32; 3])> {
        const ROUND: f32 = 0.15;
        let corners = faces.iter().filter_map(|n| self.faces.get(*self.by.get(n)?)).flatten();
        let mut points = corners.map(|i| self.points[*i as usize]);
        let first = points.next()?;
        let (lo, hi) = points.fold((first, first), |(lo, hi), p| (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k]))));
        let by = (0..3).map(|k: usize| hi[k] - lo[k]).fold(1e-3, f32::max) * ROUND;
        Some((lo.map(|v| v - by), hi.map(|v| v + by)))
    }
}

/// How the model is drawn while the way a picture lies is looked at: the
/// squares or the colours of `laid` on its faces, the rest of it grey.
#[derive(Clone)]
pub struct Shown {
    pub laid: Arc<Laid>,
    pub look: Look,
    pub squares: Arc<Picture>,
}

impl Shown {
    pub fn draw(&self, posed: &Posed, camera: &Camera, size: [u32; 2]) -> raster::Canvas {
        let mut canvas = raster::Canvas::new(size, BACKGROUND);
        self.paint(&mut canvas, posed, camera, self.look);
        self.things(&mut canvas, posed, camera);
        canvas
    }

    /// The colours at the left of a line that stands `along` the picture (0
    /// to 1), the squares at its right.
    pub fn split(&self, posed: &Posed, camera: &Camera, size: [u32; 2], along: f32) -> raster::Canvas {
        let mut canvas = raster::Canvas::new(size, BACKGROUND);
        let line = (canvas.width as f32 * along).round() as u32;
        canvas.only(0, line);
        self.paint(&mut canvas, posed, camera, Look::Stretch);
        canvas.only(line, canvas.width);
        self.paint(&mut canvas, posed, camera, Look::Checker);
        canvas.only(0, canvas.width);
        self.things(&mut canvas, posed, camera);
        canvas
    }

    fn things(&self, canvas: &mut raster::Canvas, posed: &Posed, camera: &Camera) {
        for thing in &posed.things {
            raster::surface(canvas, &thing.piece, &thing.nodes, camera, false);
        }
    }

    fn paint(&self, canvas: &mut raster::Canvas, posed: &Posed, camera: &Camera, look: Look) {
        let vertices = &posed.piece.model.model.vertices;
        let ours: HashMap<u32, [[f32; 2]; 3]> = triangles(&posed.piece)
            .into_iter()
            .filter(|t| t.2 == self.laid.material)
            .filter_map(|(n, t, _)| Some((n, [vertices.get(t[0] as usize)?.uv, vertices.get(t[1] as usize)?.uv, vertices.get(t[2] as usize)?.uv])))
            .collect();
        raster::painted(canvas, &posed.piece, &posed.nodes, camera, |n, share| match (look, ours.get(&n)) {
            (Look::Stretch, Some(_)) => self.laid.colours.get(&n).copied().unwrap_or(BESIDE),
            (Look::Checker, Some(uv)) => {
                let at = [0, 1].map(|i| (0..3).map(|c| uv[c][i] * share[c]).sum::<f32>());
                texel(&self.squares, self.laid.tile.at(at))
            }
            _ => BESIDE,
        });
    }
}

/// The colours of the stretch from the widest pixels to the narrowest, as
/// the window draws them.
pub fn stretch_inks() -> [[f32; 4]; 9] {
    std::array::from_fn(|n| {
        let [r, g, b] = unwrap::stretch_colour(2f32.powf(2.0 - n as f32 * 0.5)).map(|v| f32::from(v) / 255.0);
        [r, g, b, 1.0]
    })
}

/// The pixel of `picture` at `uv`, which goes round.
fn texel(picture: &Picture, uv: [f32; 2]) -> [u8; 3] {
    let at = |v: f32, side: u32| ((v - v.floor()) * side as f32) as u32 % side.max(1);
    let (x, y) = (at(uv[0], picture.width), at(uv[1], picture.height));
    let i = (y * picture.width + x) as usize * 4;
    picture.rgba.get(i..i + 3).map_or(BESIDE, |c| [c[0], c[1], c[2]])
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The materials `piece` is drawn with, and the pictures of each.
    pub fn model_materials(&self, piece: &Piece) -> Vec<Made> {
        self.materials_of(piece.mode, |_| materials(piece))
    }

    /// Every material render model `mode` has, drawn or not.
    pub(super) fn all_materials(&self, mode: TagId) -> Vec<Made> {
        self.materials_of(mode, |n| (0..n).collect())
    }

    /// The materials of `mode` that `which` picks, told how many there are.
    fn materials_of(&self, mode: TagId, which: impl FnOnce(u16) -> Vec<u16>) -> Vec<Made> {
        let read = tag_api::read_tag(self.shown_tags(), mode).unwrap_or_default();
        let all = &read["fields"]["materials"];
        let made = |material: u16| {
            let shader = all[usize::from(material)]["shader"].as_str().unwrap_or_default().to_owned();
            let sheets = tag_api::lookup(self.shown_tags(), &serde_json::json!(shader)).map(|id| self.shader_sheets(id)).unwrap_or_default();
            Made { material, shader, sheets }
        };
        let many = all.as_array().map_or(0, |a| u16::try_from(a.len()).unwrap_or(u16::MAX));
        which(many).into_iter().map(made).collect()
    }

    /// The pictures of `shader` that lie on what wears it. One whose
    /// template does not read still has the pictures it names, with nothing
    /// known of how they repeat.
    pub(super) fn shader_sheets(&self, shader: TagId) -> Vec<Sheet> {
        let find = |path: &str| tag_api::lookup(self.shown_tags(), &serde_json::json!(format!("bitm:{path}"))).ok();
        if let Ok(open) = self.shader_doc(shader) {
            let sheets = named_sheets(&open.shader, find);
            if !sheets.is_empty() {
                return sheets;
            }
        }
        let Ok(mut map) = self.open_shown_map_edited() else { return Vec::new() };
        let Ok((_, bitmaps)) = shader_bitmaps(&mut map, shader) else { return Vec::new() };
        let named = bitmaps.into_iter().filter_map(|id| Some((id, self.shown_tags().tag(id)?.name.clone())));
        let mut out: Vec<(bool, Sheet)> = named
            .filter(|(_, name)| !stand_in(name))
            .map(|(bitmap, name)| {
                let base = bitmap_role(&name) == BitmapRole::Diffuse;
                let name = if base { "Base map" } else { "Picture" }.to_owned();
                (!base, Sheet { name, bitmap, image: 0, tile: None })
            })
            .collect();
        out.sort_by_key(|(last, _)| *last);
        out.into_iter().map(|(_, s)| s).collect()
    }
}

#[cfg(test)]
#[path = "laid_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "laid/held_tests.rs"]
mod held_tests;
