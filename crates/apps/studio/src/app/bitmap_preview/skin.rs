//! What wears a picture, to paint on (docs/apps/studio/design/picture.md,
//! "Wrap"): its faces that show the picture laid on it
//! ([`bitmap_edit::MeshMap`]), the outline of each piece of it, and where a
//! point of the drawn preview meets it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bitmap_edit::{MeshFace, MeshHit, MeshMap};
use scenario_edit::geometry::{self, Camera};

use super::{App, Mesh, Shape, Subject, piece_mesh, shape_mesh};
use crate::app::art_reads::Got;
use crate::app::model_view::{self, Orbit};

/// Rings of pixels round each piece that are painted with it: the game
/// reads a little past its edge.
const PAD: u32 = 4;
/// Two corners of a picture's piece are one within this much of it.
const SAME: f32 = 4096.0;

struct Face {
    corners: [[f32; 3]; 3],
    uv: [[f32; 2]; 3],
    /// Its number in the map, when it shows the picture.
    ours: Option<u32>,
}

/// A thing that wears the picture, laid on it.
pub(crate) struct Skin {
    faces: Vec<Face>,
    bounds: ([f32; 3], [f32; 3]),
    pub map: MeshMap,
    /// The edges round each piece of it on the picture, in pixels.
    pub outline: Vec<[[f32; 2]; 2]>,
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

/// The edges that only one of the faces `uv` has, on a picture of `size`:
/// the line round each piece.
fn outline(uv: impl Iterator<Item = [[f32; 2]; 3]>, size: [f32; 2]) -> Vec<[[f32; 2]; 2]> {
    let key = |p: [f32; 2]| p.map(|v| (v * SAME).round() as i32);
    let mut seen: HashMap<[[i32; 2]; 2], (u32, [[f32; 2]; 2])> = HashMap::new();
    let mut order = Vec::new();
    let mut laid = HashSet::new();
    for face in uv {
        // A repeated picture shows the same pixels wherever a face lies.
        let mid = mix(face, [1.0 / 3.0; 3]).map(f32::floor);
        let face = face.map(|p| [p[0] - mid[0], p[1] - mid[1]]);
        // The halves of a mirrored model lie on the same pixels: once is
        // enough.
        let mut same = face.map(key);
        same.sort_unstable();
        if !laid.insert(same) {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (face[k], face[(k + 1) % 3]);
            let (ka, kb) = (key(a), key(b));
            let k = if ka <= kb { [ka, kb] } else { [kb, ka] };
            let e = seen.entry(k).or_insert_with(|| {
                order.push(k);
                (0, [a, b])
            });
            e.0 += 1;
        }
    }
    let alone = order
        .iter()
        .filter_map(|k| seen.get(k).filter(|e| e.0 == 1));
    alone
        .map(|(_, e)| e.map(|p| [p[0] * size[0], p[1] * size[1]]))
        .collect()
}

impl Skin {
    /// The faces of `mesh` of a material in `painted` (and every face of a
    /// shape) on a picture of `size`.
    pub(crate) fn new(mesh: &Mesh, painted: &[u16], size: [u32; 2]) -> Result<Skin, String> {
        let bounds = mesh.bounds().ok_or("it has no faces")?;
        let mut on_map = Vec::new();
        let mut faces = Vec::new();
        for (t, material) in &mesh.triangles {
            let t = t.map(|i| i as usize);
            let (Some(corners), Some(uv)) = (corners(&mesh.positions, t), corners(&mesh.uvs, t))
            else {
                continue;
            };
            let ours = material.is_none_or(|m| painted.contains(&m)).then(|| {
                on_map.push(MeshFace { corners, uv });
                on_map.len() as u32 - 1
            });
            faces.push(Face { corners, uv, ours });
        }
        if on_map.is_empty() {
            return Err("none of its faces show this picture".to_owned());
        }
        let map = MeshMap::new(&on_map, size[0], size[1], PAD).map_err(|e| e.to_string())?;
        let outline = outline(on_map.iter().map(|f| f.uv), size.map(|v| v as f32));
        Ok(Skin {
            faces,
            bounds,
            map,
            outline,
        })
    }

    /// The camera a picture of it of `size` is drawn with.
    fn camera(&self, orbit: &Orbit, size: [u32; 2]) -> Camera {
        orbit.camera(self.bounds, size)
    }

    /// Where the point `at` (0 to 1 from the top left) of the picture drawn
    /// from `orbit` meets it, when what is nearest there shows the picture.
    pub(crate) fn met(&self, orbit: &Orbit, size: [u32; 2], at: [f32; 2]) -> Option<Met> {
        let camera = self.camera(orbit, size);
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        let mut best: Option<(f32, &Face, [f32; 3])> = None;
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
            if let Some((share, far)) = within(p, at)
                && best.is_none_or(|(b, ..)| far < b)
            {
                best = Some((far, face, share));
            }
        }
        let (_, face, bary) = best?;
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

impl App {
    /// What the preview shows the picture in front on, laid on it, once it
    /// is read and worked out (on a worker). One that cannot be drawn is the
    /// flat sheet, as in the preview.
    pub(crate) fn bitmap_skin(&mut self) -> Option<Got<Arc<Skin>>> {
        let (Some(tag), Some(now)) = (self.pixels.tag.clone(), self.pixels.canvas()) else {
            return Some(Err("no picture is open".to_owned()));
        };
        let size = [now.width(), now.height()];
        if self.bitmap_preview_waits(&tag) {
            return None;
        }
        let users = self.bitmap_users(&tag).unwrap_or_default();
        let subject = self.bitmap_preview_subject(&users);
        let mut shape = Shape::Plane;
        let mut worn = None;
        match &subject {
            Subject::Shape(s) => shape = *s,
            Subject::User(k) => {
                if let Some(user) = users.iter().find(|u| u.key() == *k)
                    && let Ok(piece) = self.bitmap_preview_piece(user)
                {
                    worn = Some((k.clone(), piece, user.materials.clone()));
                }
            }
        }
        let name = worn.as_ref().map_or(shape.id(), |(k, ..)| k).to_owned();
        let key = (self.anim_graph_key(map::TagId::NULL), name, size);
        if let Some((k, skin)) = &self.bitmap_preview.skin
            && *k == key
        {
            return Some(skin.clone());
        }
        let want = (key.1.clone(), size);
        let skin = self.art_read(
            &want,
            |art| &mut art.skins,
            move |_| {
                Ok(move || {
                    let skin = match worn {
                        Some((_, piece, materials)) => {
                            Skin::new(&piece_mesh(&piece), &materials, size)
                        }
                        None => Skin::new(&shape_mesh(shape), &[], size),
                    };
                    skin.map(Arc::new)
                })
            },
        )?;
        self.bitmap_preview.skin = Some((key, skin.clone()));
        Some(skin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [200, 200];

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
            normals: Vec::new(),
            triangles: vec![([0, 1, 2], Some(0)), ([3, 4, 5], Some(1))],
        };
        let orbit = Orbit {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            on: None,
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

    #[test]
    fn the_outline_goes_round_a_piece_and_not_through_it() {
        // Two triangles of one square, moved one whole picture across.
        let square = [
            [[1.0, 0.0], [2.0, 0.0], [2.0, 1.0]],
            [[1.0, 0.0], [2.0, 1.0], [1.0, 1.0]],
        ];
        // The other half of a mirrored model lies on it as well.
        let mirrored = square.map(|[a, b, c]| [c, b, a]);
        let edges = outline(square.into_iter().chain(mirrored), [8.0, 4.0]);
        assert_eq!(edges.len(), 4);
        assert!(
            edges.iter().flatten().all(|p| p[0] <= 8.0 && p[1] <= 4.0),
            "{edges:?}"
        );
        assert!(!edges.contains(&[[0.0, 0.0], [8.0, 4.0]]));
    }
}
