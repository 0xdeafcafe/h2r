//! Fit the CE sheet to the model-space bind poses used by the installed
//! animation graphs. The sheet faces left, with depth toward the viewer.
//! Keep the node, marker, region and permutation tables in their source order.

use super::h1;
use super::kit::{Face, Item};
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};

type V = [f32; 3];

fn invalid(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidData, message.into())
}

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross([x, y, z]: V, [a, b, c]: V) -> V {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn unit(v: V) -> Result<V> {
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if length > 0. && length.is_finite() {
        Ok(v.map(|x| x / length))
    } else {
        Err(invalid("degenerate kit face"))
    }
}

// These are model-space points, already in the rest pose. Applying the
// root's axes a second time would turn the first-person Spiker backwards.
fn position(item: Item, fp: bool, [x, y, depth]: V) -> V {
    match item {
        // The two tips straddle the secondary effect at Z .02148. The
        // trigger markers lie at X .08919 and the grip wraps around X 0.
        Item::Pistol => [
            0.08919 + (333. - x) * 0.000315,
            depth * 0.000215,
            0.02148 + (139. - y) * 0.00039,
        ],
        // Center the two red tips on primary_trigger. The silver tusks
        // extend forward of the marker in both views.
        Item::Spiker => [
            0.194103 + (273. - x) * 0.000433,
            depth * 0.0005,
            0.018145 + (372.5 - y) * 0.00042,
        ],
        Item::Shot => {
            // Anchor the rear loop at the hand and the nose on the effect
            // marker. The stock model has a longer blade behind the hand.
            let f = 0.245701 + (101. - x) * 0.00030;
            let l = depth * 0.00024;
            let u = 0.023315 + (814. - y) * 0.00032;
            if fp {
                [f, l, u]
            } else {
                // The world model's forward axis rises 55 degrees in XZ.
                let (s, c) = 55_f32.to_radians().sin_cos();
                [c * f - s * u, 0.018644 + l, s * f + c * u]
            }
        }
        // Shaft X 1214 is the hand axis. The +X striking face, −X hook
        // and ends of the handle match the same bounds in both views.
        Item::Hammer => [
            (1214. - x) * 0.00051,
            depth * 0.000645,
            0.379993 + (22. - y) * (0.668191 / 969.),
        ],
    }
}

fn node(model: &h1::Model, name: &str) -> Result<i16> {
    model
        .nodes
        .iter()
        .position(|n| n.name == name)
        .and_then(|i| i16::try_from(i).ok())
        .ok_or_else(|| invalid(format!("missing kit bind node {name}")))
}

// Classify complete closed pieces by the extents of their profile on the
// design sheet. A single piece can span several paints and UV seams.
fn joint(item: Item, fp: bool, [left, top]: [f32; 2], [right, bottom]: [f32; 2]) -> &'static str {
    match item {
        Item::Pistol if bottom < 90. && left > 550. => "frame face", // side lenses
        Item::Pistol if bottom < 90. => "frame cover",               // raised crown ridges
        Item::Pistol => "frame gun",
        Item::Spiker if fp && left < 300. && right < 400. => {
            if top < 350. {
                "barrel_1"
            } else {
                "barrel_2"
            }
        }
        Item::Spiker if fp && left > 570. && bottom < 380. => "ammo_drum",
        Item::Spiker if fp && left > 340. && right < 480. => "slide", // front housing
        Item::Spiker => "gun",
        Item::Shot if left > 790. => "gun", // hand loop
        Item::Shot if left > 540. && right > 800. => "slide", // drum
        Item::Shot if left < 110. => "barrel", // upper shell
        Item::Shot => "body",
        Item::Hammer => "hammer",
    }
}

fn joints(item: Item, fp: bool, model: &h1::Model, faces: &[Face]) -> Result<Vec<i16>> {
    if item == Item::Hammer {
        // The continuous haft crosses the seam between hammer and shaft.
        // Its individual vertices are weighted below.
        return Ok(vec![node(model, "hammer")?; faces.len()]);
    }
    let mut corners = BTreeMap::new();
    for (i, face) in faces.iter().enumerate() {
        for p in face.p {
            corners
                .entry(p.map(f32::to_bits))
                .or_insert_with(Vec::new)
                .push(i);
        }
    }
    let mut ids = vec![-1; faces.len()];
    for first in 0..faces.len() {
        if ids[first] >= 0 {
            continue;
        }
        let mut piece = vec![first];
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        let mut cursor = 0;
        while cursor < piece.len() {
            for p in faces[piece[cursor]].p {
                for axis in 0..2 {
                    lo[axis] = lo[axis].min(p[axis]);
                    hi[axis] = hi[axis].max(p[axis]);
                }
                if let Some(neighbors) = corners.remove(&p.map(f32::to_bits)) {
                    for i in neighbors {
                        if ids[i] == -1 && i != first {
                            ids[i] = -2;
                            piece.push(i);
                        }
                    }
                }
            }
            cursor += 1;
        }
        let id = node(model, joint(item, fp, lo, hi))?;
        for i in piece {
            ids[i] = id;
        }
    }
    Ok(ids)
}

fn triangle(
    item: Item,
    fp: bool,
    face: &Face,
    joint: i16,
    shaft: Option<i16>,
) -> Result<[h1::Vertex; 3]> {
    let mut p = face.p.map(|v| position(item, fp, v));
    let mut uv = face.uv();
    // The sheet-to-model transform changes handedness. Apply the same
    // permutation to texture coordinates before deriving the tangent frame.
    p.swap(1, 2);
    uv.swap(1, 2);
    let e = sub(p[1], p[0]);
    let f = sub(p[2], p[0]);
    let normal = unit(cross(e, f))?;
    let [[u, v], [s, t], [a, b]] = uv;
    let det = (s - u) * (b - v) - (a - u) * (t - v);
    if !det.is_finite() || det == 0. {
        return Err(invalid("degenerate kit UVs"));
    }
    let tangent = unit(std::array::from_fn(|k| {
        (e[k] * (b - v) - f[k] * (t - v)) / det
    }))?;
    let binormal = cross(normal, tangent).map(|x| x * det.signum());
    Ok(std::array::from_fn(|i| {
        let position = p[i];
        let (nodes, weights) = if let Some(shaft) = shaft {
            // Both supplied meshes split at Z −.04. Use the two adjacent
            // rings to bridge the moving lower grip without tearing it.
            let w = ((-0.032 - position[2]) / 0.010).clamp(0., 1.);
            if w == 1. {
                ([shaft, -1], [1., 0.])
            } else if w > 0. {
                ([joint, shaft], [1. - w, w])
            } else {
                ([joint, -1], [1., 0.])
            }
        } else {
            ([joint, -1], [1., 0.])
        };
        h1::Vertex {
            position,
            normal,
            tangent,
            binormal,
            texcoord: uv[i],
            nodes,
            weights,
        }
    }))
}

/// Fit a generated model to its matching world or first-person rig. Every
/// detail slot shares the CE mesh. The runtime needs a drawable section
/// for every active region, even when Studio can preview a partial model.
pub fn fit(item: Item, first_person: bool, rig: &mut h1::Model) -> Result<()> {
    let (region, permutation) = match (item, first_person) {
        (Item::Pistol, false) => ("__unnamed", "__base"),
        (Item::Pistol, true) => ("__unnamed", "plasma pistol fp"),
        (Item::Shot, _) => ("gun", "standard"),
        (Item::Spiker, false) => ("gun", "base"),
        (Item::Spiker, true) | (Item::Hammer, _) => ("standard", "standard"),
    };
    let find = |region: &str, permutation: &str| {
        rig.regions
            .iter()
            .enumerate()
            .find_map(|(i, r)| {
                if r.name != region {
                    return None;
                }
                r.permutations
                    .iter()
                    .position(|p| p.name == permutation)
                    .map(|j| (i, j))
            })
            .ok_or_else(|| invalid(format!("missing {item:?} region {region}/{permutation}")))
    };
    let selected = find(region, permutation)?;
    // The port calls its front cap "helmet/major". Use the CE front
    // housing for that section, leaving the rest on "standard/standard".
    let cap = if item == Item::Spiker && first_person {
        Some((find("helmet", "major")?, node(rig, "slide")?))
    } else {
        None
    };
    let faces = item.faces();
    let bindings = joints(item, first_person, rig, &faces)?;
    let shaft = (item == Item::Hammer)
        .then(|| node(rig, "shaft"))
        .transpose()?;
    let mut batches = BTreeMap::<(i16, i16), Vec<h1::Vertex>>::new();
    for (face, joint) in faces.iter().zip(bindings) {
        let shader = face.paint as usize;
        if shader >= rig.shaders.len() {
            return Err(invalid(format!("missing kit paint {:?}", face.paint)));
        }
        let vertices = triangle(item, first_person, face, joint, shaft)?;
        batches
            .entry((shader as i16, joint))
            .or_default()
            .extend(vertices);
    }
    if batches.is_empty() {
        return Err(invalid("empty kit geometry"));
    }
    let mut parts = Vec::new();
    for ((shader, joint), vertices) in batches {
        let count = u16::try_from(vertices.len()).map_err(|_| invalid("too many kit vertices"))?;
        let faces: Vec<_> = (0..count).step_by(3).map(|i| [i, i + 1, i + 2]).collect();
        let centroid = std::array::from_fn(|i| {
            vertices.iter().map(|v| v.position[i]).sum::<f32>() / vertices.len() as f32
        });
        parts.push(h1::Part {
            flags: 0,
            shader,
            centroid,
            centroid_nodes: [joint, -1],
            centroid_weights: [1., 0.],
            vertices,
            strip: h1::triangles_strip(&faces),
        });
    }
    let mut geometries = Vec::new();
    if let Some((_, slide)) = cap {
        let (housing, body): (Vec<_>, Vec<_>) = parts
            .into_iter()
            .partition(|p| p.centroid_nodes[0] == slide);
        if housing.is_empty() || body.is_empty() {
            return Err(invalid("Spiker needs both housing and body geometry"));
        }
        geometries.push(h1::Geometry {
            flags: 0,
            parts: housing,
        });
        parts = body;
    }
    let main = geometries.len() as i16;
    geometries.push(h1::Geometry { flags: 0, parts });
    rig.geometries = geometries;
    rig.base_map_scale = [1.; 2];
    for (i, r) in rig.regions.iter_mut().enumerate() {
        for (j, p) in r.permutations.iter_mut().enumerate() {
            p.lods = if (i, j) == selected {
                [main; 5]
            } else if cap.is_some_and(|(slot, _)| slot == (i, j)) {
                [0; 5]
            } else {
                [-1; 5]
            };
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{kit::Paint, mode};
    use std::collections::BTreeSet;

    fn region(name: &str, permutation: &str) -> h1::Region {
        h1::Region {
            name: name.to_owned(),
            permutations: vec![h1::Permutation {
                name: permutation.to_owned(),
                flags: 0,
                lods: [9; 5],
            }],
        }
    }

    fn rig(item: Item, fp: bool) -> h1::Model {
        let (names, regions): (&[&str], _) = match (item, fp) {
            (Item::Pistol, _) => (
                &["frame gun", "frame cover", "frame dial", "frame face"],
                vec![region(
                    "__unnamed",
                    if fp { "plasma pistol fp" } else { "__base" },
                )],
            ),
            (Item::Spiker, false) => (
                &["gun", "barrel", "bullet", "magazine", "slide", "safety"],
                vec![region("gun", "base")],
            ),
            (Item::Spiker, true) => (
                &[
                    "gun",
                    "ammo_drum",
                    "barrel_1",
                    "barrel_2",
                    "clamp_left",
                    "clamp_right",
                    "slide",
                ],
                vec![region("helmet", "major"), region("standard", "standard")],
            ),
            (Item::Shot, false) => (
                &["gun", "body", "barrel", "slide", "ammo_cap"],
                vec![region("gun", "standard")],
            ),
            (Item::Shot, true) => (
                &[
                    "gun",
                    "body",
                    "ammo01",
                    "ammo_feeder",
                    "barrel",
                    "slide",
                    "ammo02",
                    "ammo_cap",
                    "ammo03",
                    "ammo04",
                ],
                vec![region("gun", "standard")],
            ),
            (Item::Hammer, _) => (&["hammer", "shaft"], vec![region("standard", "standard")]),
        };
        h1::Model {
            flags: 0,
            node_list_checksum: 123,
            lod_cutoffs: [0.; 5],
            base_map_scale: [1.; 2],
            markers: vec![],
            nodes: names
                .iter()
                .enumerate()
                .map(|(i, name)| h1::Node {
                    name: (*name).into(),
                    parent: if i == 0 { -1 } else { 0 },
                    first_child: -1,
                    next_sibling: -1,
                    translation: [0.; 3],
                    rotation: [0., 0., 0., 1.],
                    distance_from_parent: 0.,
                })
                .collect(),
            regions,
            geometries: vec![],
            shaders: vec![
                h1::ShaderRef {
                    group: h1_map::Group::new(b"soso"),
                    tag: h1_map::TagId::NONE,
                    permutation: 0
                };
                Paint::ALL.len()
            ],
        }
    }

    fn dot(a: V, b: V) -> f32 {
        a.into_iter().zip(b).map(|(x, y)| x * y).sum()
    }

    #[test]
    fn all_views_preserve_mesh_winding_uvs_and_active_bind_nodes() {
        for item in [Item::Pistol, Item::Spiker, Item::Shot, Item::Hammer] {
            for fp in [false, true] {
                let mut model = rig(item, fp);
                let source = item.faces();
                fit(item, fp, &mut model).unwrap();
                assert_eq!(model.geometries.len(), model.regions.len());
                for (i, region) in model.regions.iter().enumerate() {
                    assert_eq!(region.permutations[0].lods, [i as i16; 5]);
                    assert!(!model.geometries[i].parts.is_empty());
                }
                let mut used = BTreeSet::new();
                let mut volume = 0.;
                let mut count = 0;
                let mut blended = false;
                for part in model.geometries.iter().flat_map(|g| &g.parts) {
                    assert!((part.shader as usize) < Paint::ALL.len());
                    for face in h1::strip_triangles(&part.strip) {
                        let [a, b, c] = face.map(|i| part.vertices[i as usize]);
                        let n = cross(sub(b.position, a.position), sub(c.position, a.position));
                        assert!(dot(n, a.normal) > 0.);
                        volume += dot(a.position, n);
                        count += 1;
                        for v in [a, b, c] {
                            assert!(v.texcoord.iter().all(|x| x.is_finite()));
                            for axis in [v.tangent, v.binormal, v.normal] {
                                assert!((dot(axis, axis) - 1.).abs() < 1e-4);
                            }
                            assert!(dot(v.tangent, v.normal).abs() < 1e-4);
                            assert!((v.weights.iter().sum::<f32>() - 1.).abs() < 1e-6);
                            blended |= v.weights[1] > 0.;
                            for (id, w) in v.nodes.into_iter().zip(v.weights) {
                                if w > 0. {
                                    used.insert(model.nodes[id as usize].name.as_str());
                                }
                            }
                        }
                    }
                }
                assert!(volume > 0.);
                assert_eq!(count, source.len());
                assert_eq!(blended, item == Item::Hammer);
                let expected: &[&str] = match (item, fp) {
                    (Item::Pistol, _) => &["frame gun", "frame cover", "frame face"],
                    (Item::Spiker, true) => &["gun", "barrel_1", "barrel_2", "slide", "ammo_drum"],
                    (Item::Spiker, false) => &["gun"],
                    (Item::Shot, _) => &["gun", "body", "barrel", "slide"],
                    (Item::Hammer, _) => &["hammer", "shaft"],
                };
                assert_eq!(used, expected.iter().copied().collect::<BTreeSet<_>>());
                mode::convert_model(&model, "fixture", &mode::ModelOptions::default()).unwrap();
            }
        }
    }

    #[test]
    fn spiker_grip_reaches_the_curled_fingers_in_both_views() {
        // In the idle pose the Spartan and Elite fingers close behind the
        // model origin. Measure the two sides of the wrap at knuckle height.
        for fp in [false, true] {
            let mut model = rig(Item::Spiker, fp);
            fit(Item::Spiker, fp, &mut model).unwrap();
            let wrap = model
                .geometries
                .iter()
                .flat_map(|g| &g.parts)
                .filter(|p| p.shader as usize == Paint::Grip as usize)
                .flat_map(|p| &p.vertices)
                .map(|v| v.position);
            for side in [-1., 1.] {
                assert!(wrap.clone().any(|[x, y, z]| {
                    (-0.042..-0.028).contains(&x)
                        && y * side > 0.01
                        && (-0.026..-0.012).contains(&z)
                }));
            }
        }
    }

    #[test]
    fn shot_world_and_fp_tips_meet_their_distinct_effect_markers() {
        for (fp, expected) in [
            (false, [0.12183, 0.01866, 0.214639]),
            (true, [0.245701, 0.000016, 0.023315]),
        ] {
            let tip = position(Item::Shot, fp, [101., 814., 0.]);
            for i in 0..3 {
                assert!((tip[i] - expected[i]).abs() < 0.00002);
            }
        }
    }

    #[test]
    fn incomplete_rigs_fail_without_rewriting_their_tables() {
        let mut model = rig(Item::Spiker, true);
        model.nodes.retain(|n| n.name != "barrel_2");
        let old = model.clone();
        assert!(fit(Item::Spiker, true, &mut model).is_err());
        assert_eq!(model, old);
        let mut model = rig(Item::Pistol, false);
        model.shaders.clear();
        assert!(fit(Item::Pistol, false, &mut model).is_err());
        assert!(fit(Item::Shot, false, &mut model).is_err());
    }
}
