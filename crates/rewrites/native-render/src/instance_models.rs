//! Live instances as a render model (docs/apps/studio/blockout.md, "Into
//! the running game"; docs/rewrites/native-render/objects/native-objects.md,
//! "Live instances"): the convex solids `world.instance.set` keeps, as one
//! [`Model`] for the bodies' stage to draw (`bodies`, `frame_graph::bodies`).
//!
//! Each instance is one section; each face a flat-shaded fan of its ring
//! (wound counter-clockwise from outside, as the request says); each
//! distinct material name a model-local material, in order of first use,
//! one part per (instance, material). The vertices are already in world
//! space, so the model's one node is the identity and its body sits at the
//! origin. Pure data: nothing here reads guest memory.

use crate::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};

/// World units per texture repeat; faces map by their dominant axis.
pub const UNITS_PER_REPEAT: f32 = 1.0;

/// One face to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub ring: Vec<[f32; 3]>,
    pub material: String,
}

/// One instance's faces, every hull's together.
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub faces: Vec<Face>,
}

/// The model of a set of solids and the name of each model-local material.
#[derive(Clone, Debug)]
pub struct Built {
    pub model: Model,
    /// Index = the model-local material of a draw.
    pub materials: Vec<String>,
    /// A sphere around every vertex.
    pub sphere: ([f32; 3], f32),
}

/// A ring's unit normal by Newell's method (counter-clockwise from outside
/// points outward); zero for a degenerate ring.
pub fn ring_normal(ring: &[[f32; 3]]) -> [f32; 3] {
    let mut n = [0.0f32; 3];
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len < 1e-12 { [0.0; 3] } else { [n[0] / len, n[1] / len, n[2] / len] }
}

fn uv(p: [f32; 3], n: [f32; 3]) -> [f32; 2] {
    let s = 1.0 / UNITS_PER_REPEAT;
    let (ax, ay, az) = (n[0].abs(), n[1].abs(), n[2].abs());
    if az >= ax && az >= ay {
        [p[0] * s, p[1] * s]
    } else if ax >= ay {
        [p[1] * s, p[2] * s]
    } else {
        [p[0] * s, p[2] * s]
    }
}

/// The model of `solids`. A face of fewer than 3 corners or no normal is
/// left out.
pub fn build(solids: &[Solid]) -> Built {
    let mut materials: Vec<String> = Vec::new();
    let mut sections = Vec::new();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for solid in solids {
        let mut section = ModelSectionInput::default();
        let mut parts: Vec<ModelPartInput> = Vec::new();
        for face in &solid.faces {
            if face.ring.len() < 3 {
                continue;
            }
            let n = ring_normal(&face.ring);
            if n == [0.0; 3] || section.positions.len() + face.ring.len() > usize::from(u16::MAX) {
                continue;
            }
            let material = match materials.iter().position(|m| *m == face.material) {
                Some(i) => i,
                None => {
                    materials.push(face.material.clone());
                    materials.len() - 1
                }
            } as u16;
            let part = match parts.iter().position(|p| p.material == material) {
                Some(i) => i,
                None => {
                    parts.push(ModelPartInput { material, transparent: false, triangles: Vec::new() });
                    parts.len() - 1
                }
            };
            let first = section.positions.len() as u16;
            for &p in &face.ring {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
                section.positions.push(p);
                section.normals.push(n);
                section.uvs.push(uv(p, n));
            }
            for i in 1..face.ring.len() as u16 - 1 {
                parts[part].triangles.push([first, first + i, first + i + 1]);
            }
        }
        section.parts = parts;
        if !section.positions.is_empty() {
            sections.push(section);
        }
    }
    let model = Model::build(&ModelInput { inverse_binds: vec![NodeMatrix::IDENTITY], sections });
    let sphere = if lo[0] > hi[0] {
        ([0.0; 3], 0.0)
    } else {
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
        let d = [hi[0] - c[0], hi[1] - c[1], hi[2] - c[2]];
        (c, (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
    };
    Built { model, materials, sphere }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit box at the origin: six faces, counter-clockwise from outside.
    fn box_faces(material: &str) -> Vec<Face> {
        let q = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| Face { ring: vec![a, b, c, d], material: material.into() };
        vec![
            q([0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]),
            q([0., 1., 0.], [1., 1., 0.], [1., 0., 0.], [0., 0., 0.]),
            q([1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]),
            q([0., 1., 0.], [0., 0., 0.], [0., 0., 1.], [0., 1., 1.]),
            q([1., 1., 0.], [0., 1., 0.], [0., 1., 1.], [1., 1., 1.]),
            q([0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]),
        ]
    }

    #[test]
    fn a_box_is_one_draw_of_its_material() {
        let built = build(&[Solid { faces: box_faces("starter/human_floor") }]);
        assert_eq!(built.materials, ["starter/human_floor"]);
        assert_eq!(built.model.draws.len(), 1);
        assert_eq!((built.model.draws[0].material, built.model.draws[0].index_count), (0, 36));
        assert_eq!(built.model.vertices.len(), 24);
        assert_eq!(built.model.stats.dropped_triangles, 0);
        assert_eq!(built.model.vertices[0].normal, [0.0, 0.0, 1.0], "the first face looks up");
    }

    #[test]
    fn each_material_is_a_draw_and_names_are_shared_across_instances() {
        let mut faces = box_faces("a");
        faces[0].material = "b".into();
        let built = build(&[Solid { faces }, Solid { faces: box_faces("b") }]);
        assert_eq!(built.materials, ["a", "b"]);
        let mut by: Vec<_> = built.model.draws.iter().map(|d| (d.material, d.index_count)).collect();
        by.sort();
        assert_eq!(by, [(0, 30), (1, 6), (1, 36)]);
    }

    #[test]
    fn a_degenerate_face_is_left_out_and_the_sphere_holds_the_box() {
        let mut faces = box_faces("a");
        faces.push(Face { ring: vec![[0.; 3], [1., 0., 0.]], material: "a".into() });
        faces.push(Face { ring: vec![[0.; 3], [1., 0., 0.], [2., 0., 0.]], material: "a".into() });
        let built = build(&[Solid { faces }]);
        assert_eq!(built.model.draws[0].index_count, 36);
        let (c, r) = built.sphere;
        assert_eq!(c, [0.5, 0.5, 0.5]);
        assert!((r - 0.75f32.sqrt()).abs() < 1e-6);
    }
}
