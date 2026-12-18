//! Live instances as a render model (docs/apps/studio/blockout.md, "Into
//! the running game"; docs/engine/native-render/objects/native-objects.md,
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

/// World units per texture tile unless the starter set gives the material
/// its own repeat ([`build_with`]), the build's
/// (`blockout_build::build::texture_coordinates`): faces map by their
/// dominant axis, world position over the tile, the second axis flipped,
/// so an instance reads the same texel as the structure a build makes of it.
pub const UNITS_PER_REPEAT: f32 = 2.56;

/// The polygon offset the instances' draws take, in world units: a face
/// coplanar with the structure (a brush not yet baked, over the structure
/// it was built into) draws in front of it. Units pull a hair nearer; the
/// slope term keeps a face seen at a graze in front too.
#[cfg(feature = "gpu")]
pub const DEPTH_OFFSET: crate::pass_state::DepthOffset = crate::pass_state::DepthOffset { units: -0.01, slope: -1.0 };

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
    /// Vertex range per input solid, including empty ranges for rejected faces.
    pub vertices: Vec<std::ops::Range<usize>>,
    /// Index = the model-local material of a draw.
    pub materials: Vec<String>,
    /// A sphere around every vertex.
    pub sphere: ([f32; 3], f32),
}

/// The ambient the level's objects are lit by, as the frame's last lit
/// object's lighting record has it (`+0x10`, words 4 to 6; none until one
/// is read): what the live instances take in place of the model path's
/// default (`game::instance_draw::lighting`).
static AMBIENT: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);

/// The ambient colour of an object's lighting record: its words 4 to 6, when
/// finite and not all black (a black record is an object retail does not
/// light, not a dark level).
pub fn ambient_of(lighting: &frame_scene::Lighting) -> Option<[f32; 3]> {
    let c: [f32; 3] = std::array::from_fn(|k| f32::from_bits(lighting.words[4 + k]));
    (c.iter().all(|v| v.is_finite() && *v >= 0.0) && c.iter().any(|v| *v > 0.0)).then_some(c)
}

/// Notes the ambient the frame's objects are lit by; `None` keeps the last.
pub fn note_ambient(ambient: Option<[f32; 3]>) {
    if ambient.is_some() {
        *AMBIENT.lock().unwrap_or_else(|e| e.into_inner()) = ambient;
    }
}

/// The ambient noted last.
pub fn ambient() -> Option<[f32; 3]> {
    *AMBIENT.lock().unwrap_or_else(|e| e.into_inner())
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

fn uv(p: [f32; 3], n: [f32; 3], t: f32) -> [f32; 2] {
    let (ax, ay, az) = (n[0].abs(), n[1].abs(), n[2].abs());
    if az >= ax && az >= ay {
        [p[0] / t, -p[1] / t]
    } else if ax >= ay {
        [p[1] / t, -p[2] / t]
    } else {
        [p[0] / t, -p[2] / t]
    }
}

/// The model of `solids`, every material at [`UNITS_PER_REPEAT`]. A face of
/// fewer than 3 corners or no normal is left out.
pub fn build(solids: &[Solid]) -> Built {
    build_with(solids, &|_| UNITS_PER_REPEAT)
}

/// The model of `solids`, each face's texture repeating every
/// `repeat(material)` world units (the starter set's, as the build takes
/// them: `blockout_build::Starter::repeat`). A face of fewer than 3 corners
/// or no normal is left out.
pub fn build_with(solids: &[Solid], repeat: &dyn Fn(&str) -> f32) -> Built {
    let mut materials: Vec<String> = Vec::new();
    let mut sections = Vec::new();
    let mut vertices = Vec::with_capacity(solids.len());
    let mut start = 0;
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
            let t = repeat(&face.material);
            for &p in &face.ring {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
                section.positions.push(p);
                section.normals.push(n);
                section.uvs.push(uv(p, n, t));
            }
            for i in 1..face.ring.len() as u16 - 1 {
                parts[part].triangles.push([first, first + i, first + i + 1]);
            }
        }
        section.parts = parts;
        let end = start + section.positions.len();
        vertices.push(start..end);
        start = end;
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
    debug_assert_eq!(start, model.vertices.len());
    Built { model, vertices, materials, sphere }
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
        faces[5].material = "b".into();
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

    #[test]
    fn faces_map_as_the_build_maps_them_over_a_2_56_tile() {
        // blockout_build::build::texture_coordinates: the dominant axis
        // picks the plane, position over the tile, the second axis flipped.
        let t = 2.56;
        assert_eq!(uv([5.12, 2.56, 1.0], [0.0, 0.0, 1.0], t), [2.0, -1.0 + 0.0]);
        assert_eq!(uv([1.0, 5.12, 2.56], [1.0, 0.0, 0.0], t), [5.12 / t, -1.0]);
        assert_eq!(uv([2.56, 1.0, 5.12], [0.0, 1.0, 0.0], t), [1.0, -2.0]);
    }

    #[test]
    fn a_material_with_its_own_repeat_tiles_at_it_and_the_rest_at_the_tile() {
        let mut faces = box_faces("starter/forerunner_floor");
        faces.extend(box_faces("starter/forerunner_light"));
        let repeat = |m: &str| if m == "starter/forerunner_floor" { 5.12 } else { UNITS_PER_REPEAT };
        let built = build_with(&[Solid { faces }], &repeat);
        // The two boxes' vertices are the same points, the first box's half
        // the second's coordinates: one plate spans twice the tile.
        let v = &built.model.vertices;
        let half = v.len() / 2;
        assert_eq!(half, 24);
        for (a, b) in v[..half].iter().zip(&v[half..]) {
            assert_eq!(a.position, b.position);
            for k in 0..2 {
                assert!((a.uv[k] * 2.0 - b.uv[k]).abs() < 1e-6, "{:?} {:?}", a.uv, b.uv);
            }
        }
        // `build` is every material at the tile.
        let plain = build(&[Solid { faces: box_faces("starter/forerunner_floor") }]);
        assert_eq!(plain.model.vertices[..], v[half..]);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_instances_take_a_depth_offset_that_draws_nearer() {
        assert!(DEPTH_OFFSET.units < 0.0 && DEPTH_OFFSET.slope < 0.0);
        assert!(DEPTH_OFFSET.units.abs() < 0.1, "a hair, not a step through a wall");
    }

    #[test]
    fn the_level_ambient_is_the_objects_lighting_records_and_a_black_record_is_not_one() {
        let lighting = |c: [f32; 3]| {
            let mut words = [0u32; frame_scene::LIGHTING_WORDS];
            for k in 0..3 {
                words[4 + k] = c[k].to_bits();
            }
            frame_scene::Lighting { words, root: None, functions: Default::default() }
        };
        assert_eq!(ambient_of(&lighting([0.2, 0.3, 0.4])), Some([0.2, 0.3, 0.4]));
        assert_eq!(ambient_of(&lighting([0.0; 3])), None);
        assert_eq!(ambient_of(&lighting([f32::NAN, 0.1, 0.1])), None);
        note_ambient(Some([0.2, 0.3, 0.4]));
        note_ambient(None);
        assert_eq!(ambient(), Some([0.2, 0.3, 0.4]), "a frame with no lit object keeps the last");
    }
}
