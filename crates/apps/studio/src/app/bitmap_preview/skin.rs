//! What wears a picture, to paint on (docs/apps/studio/design/picture.md,
//! "Wrap"): its faces that show the picture laid on it
//! ([`bitmap_edit::MeshMap`]), how they lie there
//! ([`bitmap_edit::unwrap`]), and where a point of the drawn preview meets
//! it.

use std::collections::BTreeSet;
use std::sync::Arc;

use bitmap_edit::unwrap::{self, FaceName, Lay, Line, Lines, Unwrap};
use bitmap_edit::{Mask, MeshFace, MeshHit, MeshMap};
use scenario_edit::geometry::{self, Camera};

use super::shared::Shared;
use super::{App, GraphKey, Mesh, Shape, Subject, Worn, shape_mesh};
use crate::app::art_reads::Got;
use crate::app::model_view::{self, Orbit};

/// Rings of pixels round each piece that are painted with it: the game
/// reads a little past its edge.
const PAD: u32 = 4;
/// A corner farther from the picture than this many copies of it is a fault
/// of the model's.
const FAR: f32 = 1024.0;
/// What does not show the picture, beside the colours of how far it is
/// stretched.
const BESIDE: [u8; 3] = [64, 64, 64];
/// How much more than what is looked at is in sight, a share of it.
const ROUND: f32 = 0.15;
/// The level, the picture and what it is on, and its size.
pub(super) type SkinKey = (GraphKey, String, [u32; 2]);

/// The one material [`Skin::unwrap`] has: all of it shows this picture.
const OURS: u32 = 0;

struct Face {
    corners: [[f32; 3]; 3],
    uv: [[f32; 2]; 3],
    /// Its number in the map, when it shows the picture.
    ours: Option<u32>,
}

/// A thing that wears the picture, laid on it.
pub(crate) struct Skin {
    faces: Vec<Face>,
    pub(super) bounds: ([f32; 3], [f32; 3]),
    pub map: MeshMap,
    /// The same faces by the same numbers, laid out.
    pub unwrap: Unwrap,
    /// The lines round each face on the picture and round each piece, in
    /// pixels.
    pub faces_round: Vec<Line>,
    pub pieces_round: Vec<Line>,
    /// Each face on the picture, in pixels, in the colour of how far it
    /// stretches it.
    pub stretched: Vec<([[f32; 2]; 3], [u8; 3])>,
    /// How wide its pixels are where they are narrowest and widest, 1 being
    /// usual.
    pub spread: [f32; 2],
    /// The same colours by the mesh's triangles.
    pub(super) tints: Vec<[u8; 3]>,
    /// Which triangle of the mesh each face is.
    pub(super) triangles: Vec<usize>,
    /// The sides each face has alone: where its piece ends.
    pub(super) ends: Vec<[bool; 3]>,
    /// The thing's parts, and which of them each face is of
    /// ([`Skin::named`]).
    pub(super) parts: Vec<String>,
    pub(super) part_of: Vec<Option<u16>>,
    /// What of the picture is worn in more places than one
    /// ([`Skin::shared`]).
    pub(super) shared: Option<Shared>,
}

/// The lines round a face, or round the piece it is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Marked {
    pub face: u32,
    pub piece: bool,
    /// In pixels.
    pub on_picture: Vec<Line>,
    on_model: Vec<[[f32; 3]; 2]>,
}

/// Where the pointer meets the thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Met {
    pub hit: MeshHit,
    /// The place on the thing, and the way it looks there.
    pub at: [f32; 3],
    pub facing: [f32; 3],
    /// The pixel of the picture there.
    pub pixel: [f32; 2],
}

/// How much of each corner of the triangle `p` is at `at`, by the screen,
/// and how far off it is; `None` off the triangle. `p` is on the screen,
/// its third number how far off.
fn within(p: [[f32; 3]; 3], at: [f32; 2]) -> Option<([f32; 3], f32)> {
    let edge =
        |a: [f32; 3], b: [f32; 3]| (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]);
    let area =
        (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
    if area.abs() < 1e-12 || !area.is_finite() || p.iter().any(|q| q[2] <= 1e-6) {
        return None;
    }
    let (w0, w1) = (edge(p[1], p[2]) / area, edge(p[2], p[0]) / area);
    let w = [w0, w1, 1.0 - w0 - w1];
    if w.iter().any(|w| *w < 0.0) {
        return None;
    }
    // What is nearer is larger: a share counts by how near its corner is.
    let near = [0, 1, 2].map(|k| w[k] / p[k][2]);
    let sum = near[0] + near[1] + near[2];
    Some((near.map(|v| v / sum), 1.0 / sum))
}

fn mix<const N: usize>(corners: [[f32; N]; 3], share: [f32; 3]) -> [f32; N] {
    std::array::from_fn(|k| (0..3).map(|c| corners[c][k] * share[c]).sum())
}

impl Skin {
    /// The faces of `mesh` of a material in `painted` (and every face of a
    /// shape) on a picture of `size`.
    pub(crate) fn new(mesh: &Mesh, painted: &[u16], size: [u32; 2]) -> Result<Skin, String> {
        let bounds = mesh.bounds().ok_or("it has no faces")?;
        let mut on_map = Vec::new();
        let mut laid = Vec::new();
        let mut faces = Vec::new();
        // Which triangle of the mesh each face laid on the picture is.
        let mut triangles = Vec::new();
        for (n, (t, material)) in mesh.triangles.iter().enumerate() {
            let t = t.map(|i| i as usize);
            let (Some(corners), Some(uv)) = (corners(&mesh.positions, t), corners(&mesh.uvs, t))
            else {
                continue;
            };
            let sound = corners.iter().flatten().all(|v| v.is_finite())
                && uv.iter().flatten().all(|v| v.abs() <= FAR);
            let ours = sound && material.is_none_or(|m| painted.contains(&m));
            let ours = ours.then(|| {
                on_map.push(MeshFace { corners, uv });
                laid.push(unwrap::Face {
                    name: FaceName {
                        section: 0,
                        face: n as u32,
                    },
                    material: OURS,
                    at: corners,
                    uv,
                });
                triangles.push(n);
                on_map.len() as u32 - 1
            });
            faces.push(Face { corners, uv, ours });
        }
        if on_map.is_empty() {
            return Err("none of its faces show this picture".to_owned());
        }
        let map = MeshMap::new(&on_map, size[0], size[1], PAD).map_err(|e| e.to_string())?;
        let unwrap = Unwrap::new(laid);
        let round = |lines| unwrap::in_pixels(&unwrap.outline(OURS, lines, Lay::OnPicture), size);
        let (faces_round, pieces_round) = (round(Lines::Faces), round(Lines::Pieces));
        let mut tints = vec![BESIDE; mesh.triangles.len()];
        let mut stretched = Vec::new();
        let mut spread = [1.0f32; 2];
        for (face, stretch) in unwrap.stretches(OURS, size) {
            let colour = unwrap::stretch_colour(stretch);
            spread = [spread[0].min(stretch), spread[1].max(stretch)];
            tints[triangles[face]] = colour;
            if let Some(uv) = unwrap.on_picture(face) {
                let at = uv.map(|p| [p[0] * size[0] as f32, p[1] * size[1] as f32]);
                stretched.push((at, colour));
            }
        }
        let mut skin = Skin {
            faces,
            bounds,
            map,
            faces_round,
            pieces_round,
            stretched,
            spread,
            tints,
            ends: unwrap.ends(),
            triangles,
            parts: Vec::new(),
            part_of: Vec::new(),
            shared: None,
            unwrap,
        };
        skin.shared = skin.count_shared();
        Ok(skin)
    }

    /// `worn` on a picture of `size`, its parts by their names.
    pub(super) fn of_worn(worn: &Worn, size: [u32; 2]) -> Result<Skin, String> {
        let skin = Skin::new(&worn.mesh, &worn.painted, size)?;
        Ok(skin.named(&worn.mesh, &worn.bones, &worn.names))
    }

    /// The face at `pixel` of the picture, and with `last` the next one that
    /// lies there.
    pub(crate) fn next_at(&self, pixel: [f32; 2], last: Option<u32>) -> Option<u32> {
        let size = [self.map.width() as f32, self.map.height() as f32];
        let uv = [pixel[0] / size[0], pixel[1] / size[1]];
        let last = last.map(|n| n as usize);
        self.unwrap.next_at(uv, OURS, last).map(|n| n as u32)
    }

    /// Every face that lies at `pixel` of the picture, on whichever copy of
    /// it. In the padding round a piece they are the piece's.
    fn faces_at(&self, pixel: [f32; 2]) -> Vec<u32> {
        let size = [self.map.width(), self.map.height()];
        let there = |at: [f32; 2]| -> Vec<u32> {
            let uv = std::array::from_fn(|k| at[k] / size[k] as f32);
            self.unwrap.all_at(uv, OURS).map(|n| n as u32).collect()
        };
        let on = there(pixel);
        if !on.is_empty() {
            return on;
        }
        let [x, y] = std::array::from_fn(|k| {
            (pixel[k].floor() as i64).rem_euclid(i64::from(size[k])) as u32
        });
        let home = self.map.home_of(x, y);
        home.map_or_else(Vec::new, |(x, y)| there([x as f32 + 0.5, y as f32 + 0.5]))
    }

    /// The pixels that a stroke which begins on one of `faces` may paint:
    /// those of the pieces they are in. `None` when there are none.
    pub(crate) fn cover(&self, faces: &[u32]) -> Result<Option<Mask>, String> {
        let pieces: BTreeSet<u32> = faces
            .iter()
            .filter_map(|n| self.unwrap.piece_of(*n as usize))
            .collect();
        if pieces.is_empty() {
            return Ok(None);
        }
        let all = pieces
            .iter()
            .flat_map(|p| self.unwrap.piece(*p))
            .map(|n| n as u32);
        self.map.cover_of(all).map(Some).map_err(|e| e.to_string())
    }

    /// [`Skin::cover`] of what lies at `pixel`, and with `mirror` at the
    /// same place on the other side of the picture's middle too.
    pub(crate) fn cover_at(&self, pixel: [f32; 2], mirror: bool) -> Result<Option<Mask>, String> {
        let mut on = self.faces_at(pixel);
        if mirror {
            on.extend(self.faces_at([self.map.width() as f32 - pixel[0], pixel[1]]));
        }
        self.cover(&on)
    }

    /// The faces of the piece `n` is in, or `n` alone.
    fn with(&self, n: u32, piece: bool) -> Vec<usize> {
        match self.unwrap.piece_of(n as usize).filter(|_| piece) {
            Some(piece) => self.unwrap.piece(piece).collect(),
            None => vec![n as usize],
        }
    }

    /// The lines round face `n`, or round the piece it is in.
    pub(crate) fn marked(&self, n: u32, piece: bool) -> Marked {
        let lines = match self.unwrap.piece_of(n as usize).filter(|_| piece) {
            Some(piece) => self.unwrap.piece_outline(piece, Lay::OnPicture),
            None => self.unwrap.face_outline(n as usize, Lay::OnPicture),
        };
        Marked {
            face: n,
            piece,
            on_picture: unwrap::in_pixels(&lines, [self.map.width(), self.map.height()]),
            on_model: self.unwrap.on_model(self.with(n, piece)),
        }
    }

    /// The lines round every piece that one of `faces` is in.
    pub(crate) fn around(&self, faces: &[u32]) -> Marked {
        let of = |n: &u32| self.unwrap.piece_of(*n as usize);
        let pieces: BTreeSet<u32> = faces.iter().filter_map(of).collect();
        let size = [self.map.width(), self.map.height()];
        let mut all = Marked {
            face: faces.first().copied().unwrap_or_default(),
            piece: true,
            ..Marked::default()
        };
        for piece in pieces {
            let lines = self.unwrap.piece_outline(piece, Lay::OnPicture);
            all.on_picture.extend(unwrap::in_pixels(&lines, size));
            let on_model = self.unwrap.on_model(self.unwrap.piece(piece));
            all.on_model.extend(on_model);
        }
        all
    }

    /// The lines of `m` on the thing, in the picture of it that is drawn
    /// from `orbit` (0 to 1 from the top left).
    pub(crate) fn seen(&self, m: &Marked, orbit: &Orbit, size: [u32; 2]) -> Vec<Line> {
        let camera = self.camera(orbit, size);
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        let at = |p| model_view::project(&camera, aspect, p).map(|(uv, _)| uv);
        let lines = m.on_model.iter();
        lines
            .filter_map(|[a, b]| Some([at(*a)?, at(*b)?]))
            .collect()
    }

    /// The box round face `n` or its piece, with some room round it: what to
    /// look at to see it.
    pub(crate) fn round(&self, n: u32, piece: bool) -> Option<([f32; 3], [f32; 3])> {
        let all = self.unwrap.faces();
        let of = self.with(n, piece);
        let mut points = of.iter().filter_map(|n| all.get(*n)).flat_map(|f| f.at);
        let first = points.next()?;
        let (lo, hi) = points.fold((first, first), |(lo, hi), p| {
            (
                std::array::from_fn(|k| lo[k].min(p[k])),
                std::array::from_fn(|k| hi[k].max(p[k])),
            )
        });
        let long = (0..3).map(|k: usize| hi[k] - lo[k]).fold(1e-3, f32::max);
        let by = long * ROUND;
        Some((lo.map(|v| v - by), hi.map(|v| v + by)))
    }

    /// The camera a picture of it of `size` is drawn with.
    pub(super) fn camera(&self, orbit: &Orbit, size: [u32; 2]) -> Camera {
        orbit.camera(self.bounds, size)
    }

    /// Where the point `at` (0 to 1 from the top left) of the picture drawn
    /// from `orbit` meets it, when what is nearest there shows the picture.
    pub(crate) fn met(&self, orbit: &Orbit, size: [u32; 2], at: [f32; 2]) -> Option<Met> {
        self.met_along(orbit, size, &[at]).pop().flatten()
    }

    /// Where each of `points` meets it, as [`Skin::met`] says.
    pub(crate) fn met_along(
        &self,
        orbit: &Orbit,
        size: [u32; 2],
        points: &[[f32; 2]],
    ) -> Vec<Option<Met>> {
        let camera = self.camera(orbit, size);
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        let mut best: Vec<Option<(f32, &Face, [f32; 3])>> = vec![None; points.len()];
        for face in &self.faces {
            let mut p = [[0.0; 3]; 3];
            let mut whole = true;
            for (to, corner) in p.iter_mut().zip(face.corners) {
                match model_view::project(&camera, aspect, corner) {
                    Some((uv, far)) => *to = [uv[0], uv[1], far],
                    None => whole = false,
                }
            }
            if !whole {
                continue;
            }
            let ends = |i: usize| {
                let v = p.map(|q| q[i]);
                (
                    v[0].min(v[1]).min(v[2]) - 1e-6,
                    v[0].max(v[1]).max(v[2]) + 1e-6,
                )
            };
            let ((left, right), (top, bottom)) = (ends(0), ends(1));
            for (at, best) in points.iter().zip(&mut best) {
                if at[0] >= left
                    && at[0] <= right
                    && at[1] >= top
                    && at[1] <= bottom
                    && let Some((share, far)) = within(p, *at)
                    && best.is_none_or(|(b, ..)| far < b)
                {
                    *best = Some((far, face, share));
                }
            }
        }
        let found = best.into_iter();
        found
            .map(|b| b.and_then(|(_, f, bary)| self.on(f, bary)))
            .collect()
    }

    /// The place `bary` of `face`, when that shows the picture.
    fn on(&self, face: &Face, bary: [f32; 3]) -> Option<Met> {
        let [a, b, c] = face.corners;
        let uv = mix(face.uv, bary);
        let size = [self.map.width() as f32, self.map.height() as f32];
        let facing = geometry::normalize(geometry::cross(geometry::sub(b, a), geometry::sub(c, a)));
        Some(Met {
            hit: MeshHit {
                face: face.ours?,
                bary,
                pressure: 1.0,
            },
            at: mix(face.corners, bary),
            facing,
            pixel: [0, 1].map(|i| (uv[i] - uv[i].floor()) * size[i]),
        })
    }

    /// Where `hit` is.
    pub(crate) fn place(&self, hit: &MeshHit) -> Option<Met> {
        let face = self.faces.iter().find(|f| f.ours == Some(hit.face))?;
        self.on(face, hit.bary)
    }

    /// A ring of `across` round `met`, flat on what it is on, in the picture
    /// drawn from `orbit` (0 to 1 from the top left).
    pub(crate) fn ring(
        &self,
        orbit: &Orbit,
        size: [u32; 2],
        met: &Met,
        across: f32,
    ) -> Vec<[f32; 2]> {
        const PARTS: usize = 32;
        let camera = self.camera(orbit, size);
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        let n = met.facing;
        // The axis it leans on least makes the first way along the surface.
        let least = (0..3).fold(0, |b, k| if n[k].abs() < n[b].abs() { k } else { b });
        let axis = std::array::from_fn(|k| if k == least { 1.0 } else { 0.0 });
        let u = geometry::normalize(geometry::cross(n, axis));
        let v = geometry::cross(n, u);
        let at = |k: usize| {
            let (s, c) = (k as f32 / PARTS as f32 * std::f32::consts::TAU).sin_cos();
            let r = across * 0.5;
            let p = std::array::from_fn(|i| met.at[i] + r * (c * u[i] + s * v[i]));
            model_view::project(&camera, aspect, p).map(|(uv, _)| uv)
        };
        (0..=PARTS).filter_map(at).collect()
    }
}

fn corners<const N: usize>(all: &[[f32; N]], t: [usize; 3]) -> Option<[[f32; N]; 3]> {
    Some([*all.get(t[0])?, *all.get(t[1])?, *all.get(t[2])?])
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What the preview shows the picture in front on, laid on it, once it
    /// is read and worked out (on a worker). One that cannot be drawn is the
    /// flat sheet, as in the preview.
    pub(crate) fn bitmap_skin(&mut self) -> Option<Got<Arc<Skin>>> {
        let Some(tag) = self.pixels.tag.clone() else {
            return Some(Err("no picture is open".to_owned()));
        };
        if self.bitmap_preview_waits(&tag) {
            return None;
        }
        let (key, job) = match self.skin_job(&tag) {
            Ok(work) => work,
            Err(why) => return Some(Err(why)),
        };
        if let Some((k, skin)) = &self.bitmap_preview.skin
            && *k == key
        {
            return Some(skin.clone());
        }
        let want = (key.1.clone(), key.2);
        let skin = self.art_read(&want, |art| &mut art.skins, move |_| Ok(job))?;
        self.bitmap_preview.skin = Some((key, skin.clone()));
        Some(skin)
    }

    /// [`App::bitmap_skin`] worked out here and now, for a call that answers
    /// at once.
    pub(crate) fn bitmap_skin_now(&mut self) -> Got<Arc<Skin>> {
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let (key, job) = self.skin_job(&tag)?;
        if let Some((k, skin)) = &self.bitmap_preview.skin
            && *k == key
        {
            return skin.clone();
        }
        let skin = job();
        self.bitmap_preview.skin = Some((key, skin.clone()));
        skin
    }

    /// What lays the picture in front on what wears it, and the name of that
    /// work.
    fn skin_job(
        &mut self,
        tag: &str,
    ) -> Result<
        (
            SkinKey,
            impl FnOnce() -> Got<Arc<Skin>> + Send + 'static + use<>,
        ),
        String,
    > {
        let now = self.pixels.canvas().ok_or("no picture is open")?;
        let size = [now.width(), now.height()];
        let users = self.bitmap_users(tag).unwrap_or_default();
        let subject = self.bitmap_preview_subject(&users);
        let mut shape = Shape::Plane;
        let mut worn = None;
        match &subject {
            Subject::Shape(s) => shape = *s,
            Subject::User(k) => {
                if let Some(user) = users.iter().find(|u| u.key() == *k)
                    && let Ok(read) = self.bitmap_worn(user)
                {
                    worn = Some((k.clone(), read));
                }
            }
        }
        // Another picture of the same thing is on other faces of it.
        let on = worn.as_ref().map_or(shape.id(), |(k, _)| k);
        let mut name = format!("{tag} {on}");
        if let (Some((way, player)), Some(_)) = (self.bitmap_preview.seen_as(), &worn) {
            name = format!("{name} {} {player:?}", way.id());
        }
        let key = (self.anim_graph_key(map::TagId::NULL), name, size);
        let job = move || {
            let skin = match worn {
                Some((_, worn)) => Skin::of_worn(&worn, size)?,
                None => Skin::new(&shape_mesh(shape), &[], size)?,
            };
            Ok(Arc::new(skin))
        };
        Ok((key, job))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SIZE: [u32; 2] = [200, 200];

    /// Has the picture in front worn by two sheets that lie apart: one shows
    /// its left half and one its right, each a piece of its own.
    pub(crate) fn wear_halves(app: &mut App) {
        let mut mesh = Mesh::default();
        for (at, from) in [(0.0, 0.0), (3.0, 0.5)] {
            let ends = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            mesh.quad(
                ends.map(|[x, y]| [at + x, y, 0.0]),
                ends.map(|[x, y]| [from + x * 0.5, y]),
            );
        }
        let tag = app.pixels.tag.clone().unwrap();
        let (key, _) = app.skin_job(&tag).unwrap();
        let skin = Skin::new(&mesh, &[], key.2).unwrap();
        assert_eq!(skin.unwrap.pieces(), 2);
        app.bitmap_preview.skin = Some((key, Ok(Arc::new(skin))));
    }

    /// A stroke's piece is found from the pixel it begins at, in the padding
    /// round it too, and with the mirror from the other side as well.
    #[test]
    fn a_piece_is_found_from_a_pixel_of_it_or_beside_it() {
        let mut mesh = Mesh::default();
        for at in [0.25, 0.75] {
            let ends = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            mesh.quad(
                ends.map(|[x, y]| [at * 9.0 + x, y, 0.0]),
                ends.map(|[x, y]| [at - 0.0625 + x * 0.125, 0.25 + y * 0.5]),
            );
        }
        let skin = Skin::new(&mesh, &[], [64, 64]).unwrap();
        let held = |at, mirror| {
            let cover = skin.cover_at(at, mirror).unwrap();
            cover.map(|m| [16, 48].map(|x| m.value(x, 32) > 0))
        };
        assert_eq!(held([16.5, 32.5], false), Some([true, false]));
        assert_eq!(
            held([10.5, 32.5], false),
            Some([true, false]),
            "its padding"
        );
        assert_eq!(
            held([48.5 + 64.0, 32.5], false),
            Some([false, true]),
            "another copy"
        );
        assert_eq!(held([16.5, 32.5], true), Some([true, true]));
        assert_eq!(held([32.5, 2.5], false), None);
        assert!(skin.cover(&[]).unwrap().is_none());
    }

    /// Seen from in front, the middle of a box's near face is the middle of
    /// the picture, and a point beside the box meets nothing.
    #[test]
    fn a_point_of_the_preview_is_a_pixel_of_the_picture() {
        let skin = Skin::new(&shape_mesh(Shape::Cube), &[], [64, 32]).unwrap();
        let orbit = Orbit {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            on: None,
            moved: [0.0; 3],
            held: None,
        };
        let met = skin.met(&orbit, SIZE, [0.5; 2]).unwrap();
        assert!(
            (met.pixel[0] - 32.0).abs() < 0.6 && (met.pixel[1] - 16.0).abs() < 0.6,
            "{met:?}"
        );
        assert!((met.hit.bary.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert!(
            met.facing[0].abs() > 0.99,
            "it looks along the way it is seen: {met:?}"
        );
        assert_eq!(skin.met(&orbit, SIZE, [0.01; 2]), None);
        let along = skin.met_along(&orbit, SIZE, &[[0.01; 2], [0.5; 2]]);
        assert_eq!(along, [None, Some(met)]);
        assert_eq!(skin.place(&met.hit), Some(met));

        let ring = skin.ring(&orbit, SIZE, &met, 0.5);
        let wide = ring.iter().map(|p| p[0]).fold(0.0, f32::max)
            - ring.iter().map(|p| p[0]).fold(1.0, f32::min);
        assert!(ring.len() > 30 && wide > 0.1 && wide < 0.9, "{wide}");
    }

    /// What is in front of the picture hides it from the brush.
    #[test]
    fn a_face_of_another_material_is_in_the_way() {
        let square = |x: f32| [[x, -1.0, -1.0], [x, 1.0, -1.0], [x, 0.0, 1.0]];
        let mesh = Mesh {
            positions: [square(1.0), square(-1.0)].concat(),
            uvs: [[0.0, 1.0], [1.0, 1.0], [0.5, 0.0]].repeat(2),
            triangles: vec![([0, 1, 2], Some(0)), ([3, 4, 5], Some(1))],
            ..Mesh::default()
        };
        let orbit = Orbit {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            on: None,
            moved: [0.0; 3],
            held: None,
        };
        let met = [0, 1].map(|m| {
            Skin::new(&mesh, &[m], [32, 32])
                .unwrap()
                .met(&orbit, SIZE, [0.5; 2])
                .is_some()
        });
        assert_eq!(
            met.iter().filter(|m| **m).count(),
            1,
            "only the near one takes paint: {met:?}"
        );
        assert!(Skin::new(&mesh, &[7], [32, 32]).is_err());
    }

    /// Both ways between a place on the picture and the face that lies
    /// there, and what is drawn of it.
    #[test]
    fn a_face_is_found_from_either_side_and_has_its_lines_on_both() {
        let skin = Skin::new(&shape_mesh(Shape::Plane), &[], [32, 32]).unwrap();
        let orbit = Orbit {
            yaw: 0.0,
            pitch: 1.4,
            zoom: 1.0,
            on: None,
            moved: [0.0; 3],
            held: None,
        };
        // The sheet has the picture twice each way: each of its two faces
        // shows every place.
        let first = skin.next_at([8.0, 8.0], None).unwrap();
        let second = skin.next_at([8.0, 8.0], Some(first)).unwrap();
        assert_ne!(first, second);
        assert_eq!(skin.next_at([8.0, 8.0], Some(second)), Some(first));
        assert_eq!(skin.unwrap.pieces(), 1);
        let (face, whole) = (skin.marked(first, false), skin.marked(first, true));
        assert_eq!((face.on_picture.len(), whole.on_picture.len()), (3, 4));
        assert_eq!(skin.seen(&face, &orbit, SIZE).len(), 3);
        assert_eq!(skin.seen(&whole, &orbit, SIZE).len(), 4);
        let met = skin.met(&orbit, SIZE, [0.5, 0.45]).unwrap();
        assert!([first, second].contains(&met.hit.face), "{met:?}");
        let (lo, hi) = skin.round(first, true).unwrap();
        assert!((0..2).all(|k| lo[k] <= -0.5 && hi[k] >= 0.5));
        assert_eq!(skin.tints.len(), 2);
        assert_eq!(skin.stretched.len(), 2);
        // The piece they are both in is round them once.
        let both = skin.around(&[first, second]);
        assert_eq!(both.on_picture, whole.on_picture);
        assert_eq!(skin.seen(&both, &orbit, SIZE).len(), 4);
        assert!(skin.around(&[]).on_picture.is_empty());
    }

    #[test]
    fn a_face_that_lies_nowhere_sound_takes_no_paint_and_stops_no_other() {
        let mesh = Mesh {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            uvs: vec![
                [0.0, 0.0],
                [1.0, 0.0],
                [0.0, 1.0],
                [0.0, 0.0],
                [f32::NAN, 0.0],
                [9.0e5, 1.0],
            ],
            triangles: vec![([0, 1, 2], Some(0))],
            ..Mesh::default()
        };
        let mut wrong = mesh.clone();
        wrong.positions.extend(mesh.positions.clone());
        wrong.triangles.insert(0, ([3, 4, 5], Some(0)));
        let skin = Skin::new(&wrong, &[0], [16, 16]).unwrap();
        assert_eq!((skin.unwrap.faces().len(), skin.tints.len()), (1, 2));
        assert_eq!(skin.next_at([2.0, 2.0], None), Some(0));
    }
}
